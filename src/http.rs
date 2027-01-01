use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{ConnectInfo, Path, Query, State, WebSocketUpgrade};
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use scruple::pool::{PoolClientMsg, PoolServerMsg, PROTOCOL_VERSION};
use scruple::pow::{difficulty_to_target, effective_share_target};

use crate::coordinator::{
    canonicalize_pool_address, now_unix_secs, BlockTemplateJob, PoolCoordinator,
};
use crate::liveness::{
    peer_addr, CountingListener, LinkCounters, LinkWatch, PeerConn, PeerPath, ReadFailure, SessionEnd,
};
use crate::web::{serve_spa, SiteInfo, WebState};

const MAX_WS_MSG_BYTES: usize = 16 * 1024;

pub fn client_ip(peer: IpAddr, trusted: &[IpAddr], forwarded_for: Option<&str>) -> IpAddr {
    if !peer.is_loopback() && !trusted.contains(&peer) {
        return peer;
    }
    forwarded_for
        .and_then(|v| v.rsplit(',').next())
        .and_then(|v| v.trim().parse::<IpAddr>().ok())
        .unwrap_or(peer)
}

pub fn build_router(coord: Arc<PoolCoordinator>) -> Router {
    let site = SiteInfo::new(coord.config.site_url.as_deref(), &coord.config.pool_name);
    let web = WebState::new(site, coord.config.web_dir.clone());
    let spa = Router::new().fallback(get(serve_spa)).with_state(web);
    let admin = crate::admin::admin_router(Arc::clone(&coord)).unwrap_or_default();
    api_router(coord).merge(admin).merge(spa)
}

pub async fn serve(listener: tokio::net::TcpListener, coord: Arc<PoolCoordinator>) -> std::io::Result<()> {
    axum::serve(
        CountingListener::new(listener),
        build_router(coord).into_make_service_with_connect_info::<PeerConn>(),
    )
    .await
}

pub fn prepare_accepted_socket(socket: &mut tokio::net::TcpStream) {
    if let Err(e) = socket.set_nodelay(true) {
        tracing::debug!(%e, "set_nodelay on accepted socket");
    }
}

fn api_router(coord: Arc<PoolCoordinator>) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/metrics", get(metrics_handler))
        .route("/ws", get(ws_handler))
        .route("/ws/pool", get(ws_handler))
        .route("/api/v1/stats", get(stats_handler))
        .route("/api/v1/blocks", get(blocks_handler))
        .route("/api/v1/payouts", get(payouts_handler))
        .route("/api/v1/history", get(history_handler))
        .route("/api/v1/miner/{address}", get(miner_handler))
        .route("/api/v1/miner/{address}/history", get(miner_history_handler))
        .route("/api/v1/miner/{address}/earnings", get(miner_earnings_handler))
        .with_state(coord)
}

async fn metrics_handler(State(coord): State<Arc<PoolCoordinator>>) -> impl IntoResponse {
    let verifiers = coord.verifiers();
    let body = coord
        .metrics
        .render_prometheus(verifiers.waiting(), verifiers.capacity(), coord.worker_count());
    ([(axum::http::header::CONTENT_TYPE, "text/plain; version=0.0.4")], body)
}

async fn healthz() -> impl IntoResponse {
    (StatusCode::OK, "ok\n")
}

async fn stats_handler(State(coord): State<Arc<PoolCoordinator>>) -> impl IntoResponse {
    Json(coord.stats_snapshot())
}

const HISTORY_MAX_RANGE_SECS: u64 = 365 * 24 * 3600;
const HISTORY_DEFAULT_RANGE_SECS: u64 = 24 * 3600;
const HISTORY_DEFAULT_POINTS: usize = 288;
const HISTORY_MAX_POINTS: usize = 2000;

#[derive(serde::Deserialize)]
struct HistoryQuery {
    range: Option<String>,
    points: Option<usize>,
}

pub fn parse_history_range(raw: &str) -> Option<u64> {
    let (num, unit) = raw.split_at(raw.len().checked_sub(1)?);
    let n: u64 = num.parse().ok()?;
    let secs = match unit {
        "h" => n.checked_mul(3600)?,
        "d" => n.checked_mul(86_400)?,
        "w" => n.checked_mul(7 * 86_400)?,
        _ => return None,
    };
    (secs > 0).then_some(secs.min(HISTORY_MAX_RANGE_SECS))
}

async fn history_handler(
    State(coord): State<Arc<PoolCoordinator>>,
    Query(q): Query<HistoryQuery>,
) -> impl IntoResponse {
    let range = q
        .range
        .as_deref()
        .and_then(parse_history_range)
        .unwrap_or(HISTORY_DEFAULT_RANGE_SECS);
    let points = q
        .points
        .unwrap_or(HISTORY_DEFAULT_POINTS)
        .clamp(2, HISTORY_MAX_POINTS);
    Json(coord.history(range, points))
}

async fn blocks_handler(State(coord): State<Arc<PoolCoordinator>>) -> impl IntoResponse {
    Json(coord.recent_blocks(50))
}

async fn payouts_handler(State(coord): State<Arc<PoolCoordinator>>) -> impl IntoResponse {
    Json(coord.recent_payouts(50))
}

async fn miner_history_handler(
    State(coord): State<Arc<PoolCoordinator>>,
    Path(address): Path<String>,
    Query(q): Query<HistoryQuery>,
) -> impl IntoResponse {
    let range = q
        .range
        .as_deref()
        .and_then(parse_history_range)
        .unwrap_or(HISTORY_DEFAULT_RANGE_SECS);
    let points = q
        .points
        .unwrap_or(HISTORY_DEFAULT_POINTS)
        .clamp(2, HISTORY_MAX_POINTS);
    match coord.miner_history(address.trim(), range, points) {
        Some(h) => Json(h).into_response(),
        None => (StatusCode::BAD_REQUEST, "invalid address").into_response(),
    }
}

async fn miner_earnings_handler(
    State(coord): State<Arc<PoolCoordinator>>,
    Path(address): Path<String>,
) -> impl IntoResponse {
    match coord.miner_earnings(address.trim(), 50) {
        Some(e) => Json(e).into_response(),
        None => (StatusCode::BAD_REQUEST, "invalid address").into_response(),
    }
}

async fn miner_handler(
    State(coord): State<Arc<PoolCoordinator>>,
    Path(address): Path<String>,
) -> impl IntoResponse {
    Json(coord.lookup_miner(address.trim()))
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    extensions: Extensions,
    headers: HeaderMap,
    State(coord): State<Arc<PoolCoordinator>>,
) -> impl IntoResponse {
    let Some(peer) = peer_addr(&extensions) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "no peer address").into_response();
    };
    let link = extensions
        .get::<ConnectInfo<PeerConn>>()
        .map_or_else(|| Arc::new(LinkCounters::default()), |c| Arc::clone(&c.0.link));
    let forwarded = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok());
    let trusted = coord.trusted_proxy_ips();
    let client = client_ip(peer.ip(), &trusted, forwarded);
    let path = if client == peer.ip() { PeerPath::Direct } else { PeerPath::Proxied };
    let ip = client.to_string();
    if !coord.try_acquire_ip_slot(&ip) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "too many pool connections from IP",
        )
            .into_response();
    }
    ws.max_message_size(MAX_WS_MSG_BYTES)
        .max_frame_size(MAX_WS_MSG_BYTES)
        .on_upgrade(move |socket| handle_worker_socket(socket, coord, ip, link, path))
}

fn job_to_server_msg(
    job: &BlockTemplateJob,
    share_difficulty: u64,
    nonce_start: u64,
    nonce_end: u64,
    clean_jobs: bool,
) -> PoolServerMsg {
    let share_target =
        effective_share_target(share_difficulty.max(1), job.block.header.target_bits)
            .unwrap_or_else(|_| difficulty_to_target(share_difficulty.max(1)));
    PoolServerMsg::Job {
        job_id: job.job_id.clone(),
        height: job.height,
        header_hex: hex::encode(job.block.header.to_bytes()),
        seed_hash: hex::encode(job.seed),
        network_target_bits: Some(job.block.header.target_bits),
        share_target_hex: hex::encode(share_target.to_be_bytes()),
        share_difficulty: share_difficulty.max(1),
        nonce_start,
        nonce_end,
        clean_jobs,
    }
}

async fn send_json(ws: &mut WebSocket, msg: &PoolServerMsg) -> bool {
    let Ok(txt) = serde_json::to_string(msg) else {
        return false;
    };
    ws.send(Message::Text(txt.into())).await.is_ok()
}

async fn send_live(ws: &mut WebSocket, watch: &mut LinkWatch, msg: Message) -> Result<(), SessionEnd> {
    match watch.guard(ws.send(msg)).await {
        Some(Ok(())) => Ok(()),
        Some(Err(_)) => Err(SessionEnd::WriteError),
        None => Err(SessionEnd::Idle),
    }
}

async fn send_json_live(ws: &mut WebSocket, watch: &mut LinkWatch, msg: &PoolServerMsg) -> Result<(), SessionEnd> {
    let txt = serde_json::to_string(msg).map_err(|_| SessionEnd::WriteError)?;
    send_live(ws, watch, Message::Text(txt.into())).await
}

async fn keep_alive_while<F: std::future::Future>(
    ws: &mut WebSocket,
    watch: &mut LinkWatch,
    keepalive: &mut tokio::time::Interval,
    ping_sent_at: &mut Option<tokio::time::Instant>,
    work: F,
) -> Result<F::Output, SessionEnd> {
    tokio::pin!(work);
    loop {
        tokio::select! {
            out = &mut work => return Ok(out),
            _ = keepalive.tick() => {
                send_live(ws, watch, Message::Ping(Vec::new().into())).await?;
                ping_sent_at.get_or_insert_with(tokio::time::Instant::now);
            }
        }
    }
}

async fn handle_worker_socket(
    mut ws: WebSocket,
    coord: Arc<PoolCoordinator>,
    ip: String,
    link: Arc<LinkCounters>,
    path: PeerPath,
) {
    struct IpGuard(Arc<PoolCoordinator>, String);
    impl Drop for IpGuard {
        fn drop(&mut self) {
            self.0.release_ip_slot(&self.1);
        }
    }
    let _ip_guard = IpGuard(Arc::clone(&coord), ip.clone());
    coord.churn.record_connection(&ip, now_unix_secs());
    let mut watch = LinkWatch::new(
        link,
        path,
        coord.config.keepalive_interval(),
        coord.config.missed_keepalives,
    );

    // Wait up to 10s for initial `Hello`.
    let hello = match tokio::time::timeout(Duration::from_secs(10), ws.recv()).await {
        Ok(Some(Ok(Message::Text(txt)))) => serde_json::from_str::<PoolClientMsg>(&txt).ok(),
        _ => None,
    };

    let Some(PoolClientMsg::Hello {
        protocol,
        address,
        worker,
        agent,
        reported_hps,
    }) = hello
    else {
        let _ = send_json(
            &mut ws,
            &PoolServerMsg::Error {
                code: "invalid_hello".into(),
                message: "first frame must be scruple-pool-v1 `hello`".into(),
            },
        )
        .await;
        return;
    };

    if protocol != PROTOCOL_VERSION {
        let _ = send_json(
            &mut ws,
            &PoolServerMsg::Error {
                code: "unsupported_protocol".into(),
                message: format!("expected `{PROTOCOL_VERSION}`, got `{protocol}`"),
            },
        )
        .await;
        return;
    }

    let canon_addr = match canonicalize_pool_address(&address, coord.config.network) {
        Ok(c) => c,
        Err(e) => {
            let _ = send_json(
                &mut ws,
                &PoolServerMsg::Error {
                    code: "invalid_address".into(),
                    message: format!("invalid reward address for {:?}: {e}", coord.config.network),
                },
            )
            .await;
            return;
        }
    };

    if let Some(text) = coord.controls.registration_refusal(
        &canon_addr,
        coord.connected_workers_for(&canon_addr),
        now_unix_secs(),
    ) {
        let _ = send_json(
            &mut ws,
            &PoolServerMsg::Error {
                code: "restricted".into(),
                message: text,
            },
        )
        .await;
        return;
    }

    let agent_label = agent.clone();
    let worker_state = coord.register_worker(
        canon_addr.clone(),
        if worker.trim().is_empty() {
            "default".into()
        } else {
            worker.trim().to_owned()
        },
        agent,
        reported_hps,
    );
    let worker_id = worker_state.worker_id.clone();
    tracing::info!(
        worker_id = %worker_id,
        ip = %ip,
        worker_name = %worker_state.worker_name,
        agent = %agent_label,
        reported_hps = worker_state.reported_hps,
        share_difficulty = worker_state.share_difficulty,
        "worker connected"
    );

    struct WorkerGuard(Arc<PoolCoordinator>, String);
    impl Drop for WorkerGuard {
        fn drop(&mut self) {
            self.0.unregister_worker(&self.1);
        }
    }
    let _w_guard = WorkerGuard(Arc::clone(&coord), worker_id.clone());

    let welcome = PoolServerMsg::Welcome {
        protocol: PROTOCOL_VERSION.to_string(),
        pool_name: coord.config.pool_name.clone(),
        network: format!("{:?}", coord.params.network).to_lowercase(),
        fee_bps: coord.controls.fee_bps(),
        maturity: coord.params.coinbase_maturity,
        min_payout_grains: coord.config.min_payout_grains,
        worker_id: worker_id.clone(),
        share_difficulty: worker_state.share_difficulty,
    };
    if let Err(end) = send_json_live(&mut ws, &mut watch, &welcome).await {
        coord.metrics.record_disconnect(end);
        tracing::warn!(
            worker_id = %worker_id,
            ip = %ip,
            end = %end.label(),
            bytes_in = watch.report().bytes_in,
            bytes_out = watch.report().bytes_out,
            since_last_byte_s = watch.report().since_last_byte.as_secs_f64(),
            limit_s = watch.report().limit.as_secs_f64(),
            path = %watch.report().path.label(),
            session_s = watch.report().session.as_secs_f64(),
            "worker disconnected"
        );
        return;
    }

    let mut job_rx = coord.job_feed.subscribe();
    let first = job_rx.borrow_and_update().clone();
    let mut sent_clean_epoch = first.clean_epoch;
    if let Some(job) = first.job {
        let (ns, ne) = worker_state.nonce_range();
        let jmsg = job_to_server_msg(&job, worker_state.share_difficulty, ns, ne, true);
        if let Err(end) = send_json_live(&mut ws, &mut watch, &jmsg).await {
            coord.metrics.record_disconnect(end);
            tracing::warn!(
                worker_id = %worker_id,
                ip = %ip,
                end = %end.label(),
                bytes_in = watch.report().bytes_in,
                bytes_out = watch.report().bytes_out,
                since_last_byte_s = watch.report().since_last_byte.as_secs_f64(),
                limit_s = watch.report().limit.as_secs_f64(),
                path = %watch.report().path.label(),
                session_s = watch.report().session.as_secs_f64(),
                "worker disconnected"
            );
            return;
        }
    }
    let mut keepalive = tokio::time::interval(coord.config.keepalive_interval());
    keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut liveness_check = tokio::time::interval(watch.check_every());
    liveness_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut ping_sent_at: Option<tokio::time::Instant> = None;
    let mut last_peer_ping: Option<tokio::time::Instant> = None;

    let mut read_failure: Option<ReadFailure> = None;
    let end = loop {
        tokio::select! {
            _ = liveness_check.tick() => {
                if watch.is_idle() {
                    break SessionEnd::Idle;
                }
            }
            _ = keepalive.tick() => {
                if let Err(end) = send_live(&mut ws, &mut watch, Message::Ping(Vec::new().into())).await {
                    break end;
                }
                ping_sent_at.get_or_insert_with(tokio::time::Instant::now);
            }
            changed = job_rx.changed() => {
                if changed.is_err() {
                    break SessionEnd::JobFeedClosed;
                }
                let feed = job_rx.borrow_and_update().clone();
                let clean = feed.clean_epoch != sent_clean_epoch;
                sent_clean_epoch = feed.clean_epoch;
                if let (Some(job), Some(cur_w)) = (feed.job, coord.worker_state(&worker_id)) {
                    let (ns, ne) = cur_w.nonce_range();
                    let msg = job_to_server_msg(&job, cur_w.share_difficulty, ns, ne, clean);
                    if let Err(end) = send_json_live(&mut ws, &mut watch, &msg).await {
                        break end;
                    }
                    coord.note_difficulty_announced(&worker_id, cur_w.share_difficulty);
                }
            }
            incoming = ws.recv() => {
                watch.frame_received();
                match incoming {
                    Some(Ok(Message::Text(txt))) => {
                        let Ok(cmsg) = serde_json::from_str::<PoolClientMsg>(&txt) else {
                            continue;
                        };
                        match cmsg {
                            PoolClientMsg::Hello { .. } => {}
                            PoolClientMsg::Ping { ts, reported_hps } => {
                                let now = tokio::time::Instant::now();
                                if let Some(prev) = last_peer_ping.replace(now) {
                                    watch.peer_ping_gap(now - prev);
                                }
                                let adjusted_diff = coord.update_worker_hps(&worker_id, reported_hps);
                                let stats = coord.stats_snapshot();
                                let acct = coord.ledger.get_miner(&canon_addr).ok().flatten().unwrap_or_default();
                                let pong = PoolServerMsg::Pong {
                                    ts: if ts == 0 { now_unix_secs() } else { ts },
                                    pool_hps: Some(stats.pool_hashrate_hps),
                                    workers: Some(stats.active_workers),
                                    pending_grains: Some(acct.pending_grains),
                                };
                                if let Err(end) = send_json_live(&mut ws, &mut watch, &pong).await {
                                    break end;
                                }
                                if let Some(new_diff) = adjusted_diff {
                                    if let (Some(job), Some(cur_w)) = (coord.current_job(), coord.worker_state(&worker_id)) {
                                        let (ns, ne) = cur_w.nonce_range();
                                        let jmsg = job_to_server_msg(&job, new_diff, ns, ne, false);
                                        if let Err(end) = send_json_live(&mut ws, &mut watch, &jmsg).await {
                                            break end;
                                        }
                                        coord.note_difficulty_announced(&worker_id, new_diff);
                                    }
                                }
                            }
                            PoolClientMsg::Submit { req_id, job_id, nonce, hash_hex, reported_hps } => {
                                let verify = coord.handle_submit_share(&worker_id, &job_id, nonce, reported_hps);
                                let out = match keep_alive_while(&mut ws, &mut watch, &mut keepalive, &mut ping_sent_at, verify).await {
                                    Ok(out) => out,
                                    Err(end) => break end,
                                };
                                if !out.accepted && out.reason.as_deref().is_some_and(|r| r.starts_with("low difficulty share")) {
                                    let claimed = hex::decode(&hash_hex)
                                        .ok()
                                        .and_then(|b| <[u8; 32]>::try_from(b).ok())
                                        .map(|h| scruple::pow::hash_difficulty_approx(&h));
                                    tracing::warn!(
                                        job_id = %job_id,
                                        nonce = nonce,
                                        miner_claimed_hash = %hash_hex[..hash_hex.len().min(16)],
                                        miner_claimed_difficulty = ?claimed,
                                        "low difficulty share"
                                    );
                                }
                                let out_difficulty = out.share_difficulty;
                                let ack = PoolServerMsg::ShareAck {
                                    req_id,
                                    accepted: out.accepted,
                                    block_found: out.block_found,
                                    share_difficulty: Some(out.share_difficulty),
                                    pending_grains: Some(out.account.pending_grains),
                                    paid_grains: Some(out.account.paid_grains),
                                    accepted_shares: Some(out.account.accepted_shares),
                                    rejected_shares: Some(out.account.rejected_shares),
                                    reason: out.reason,
                                };
                                if let Err(end) = send_json_live(&mut ws, &mut watch, &ack).await {
                                    break end;
                                }
                                coord.note_difficulty_announced(&worker_id, out_difficulty);
                            }
                        }
                    }
                    Some(Ok(Message::Ping(p))) => {
                        if let Err(end) = send_live(&mut ws, &mut watch, Message::Pong(p)).await {
                            break end;
                        }
                    }
                    Some(Ok(Message::Pong(_))) => {
                        if let Some(sent) = ping_sent_at.take() {
                            let rtt = sent.elapsed();
                            watch.app_round_trip(rtt);
                            coord.note_worker_rtt(&worker_id, rtt);
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break SessionEnd::PeerClosed,
                    Some(Err(err)) => {
                        read_failure = Some(ReadFailure::from_error(&err));
                        break SessionEnd::ReadError;
                    }
                    Some(Ok(_)) => {}
                }
            }
        }
    };
    coord.metrics.record_disconnect(end);
    if let Some(failure) = &read_failure {
        coord.metrics.record_read_error(failure.kind);
        coord.churn.record_read_error(&ip, now_unix_secs());
    }
    tracing::warn!(
        worker_id = %worker_id,
        ip = %ip,
        end = %end.label(),
        error_kind = read_failure.as_ref().map_or("", |f| f.kind.label()),
        error = read_failure.as_ref().map_or("", |f| f.text.as_str()),
        bytes_in = watch.report().bytes_in,
        bytes_out = watch.report().bytes_out,
        since_last_byte_s = watch.report().since_last_byte.as_secs_f64(),
        limit_s = watch.report().limit.as_secs_f64(),
        path = %watch.report().path.label(),
        session_s = watch.report().session.as_secs_f64(),
        "worker disconnected"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[tokio::test]
    async fn accepted_sockets_disable_nagle() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let client = tokio::net::TcpStream::connect(addr).await.unwrap();
        let (mut accepted, _) = listener.accept().await.unwrap();
        assert!(!accepted.nodelay().unwrap());
        prepare_accepted_socket(&mut accepted);
        assert!(accepted.nodelay().unwrap());
        drop(client);
    }

    #[test]
    fn history_range_parses_units_and_caps() {
        assert_eq!(parse_history_range("24h"), Some(86_400));
        assert_eq!(parse_history_range("7d"), Some(604_800));
        assert_eq!(parse_history_range("2w"), Some(1_209_600));
        assert_eq!(parse_history_range("9999d"), Some(HISTORY_MAX_RANGE_SECS));
        assert_eq!(parse_history_range("0d"), None);
        assert_eq!(parse_history_range("d"), None);
        assert_eq!(parse_history_range(""), None);
        assert_eq!(parse_history_range("5x"), None);
    }

    #[test]
    fn forwarded_for_from_loopback_proxy_is_used() {
        assert_eq!(client_ip(ip("127.0.0.1"), &[], Some("203.0.113.9")), ip("203.0.113.9"));
        assert_eq!(client_ip(ip("::1"), &[], Some("2001:db8::7")), ip("2001:db8::7"));
    }

    #[test]
    fn client_supplied_forwarded_entries_cannot_spoof_the_address() {
        assert_eq!(
            client_ip(ip("127.0.0.1"), &[], Some("1.2.3.4, 5.6.7.8, 203.0.113.9")),
            ip("203.0.113.9")
        );
    }

    #[test]
    fn forwarded_for_is_ignored_when_peer_is_not_loopback() {
        assert_eq!(client_ip(ip("198.51.100.4"), &[], Some("203.0.113.9")), ip("198.51.100.4"));
    }

    #[test]
    fn forwarded_for_is_used_from_a_trusted_proxy_on_a_private_network() {
        let trusted = vec![ip("172.18.0.1")];
        assert_eq!(client_ip(ip("172.18.0.1"), &trusted, Some("203.0.113.9")), ip("203.0.113.9"));
        assert_eq!(client_ip(ip("172.18.0.9"), &trusted, Some("203.0.113.9")), ip("172.18.0.9"));
    }

    #[test]
    fn missing_or_garbage_header_falls_back_to_the_peer() {
        assert_eq!(client_ip(ip("127.0.0.1"), &[], None), ip("127.0.0.1"));
        assert_eq!(client_ip(ip("127.0.0.1"), &[], Some("not-an-ip")), ip("127.0.0.1"));
        assert_eq!(client_ip(ip("127.0.0.1"), &[], Some("")), ip("127.0.0.1"));
    }
}
