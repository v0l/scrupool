pub mod auth;
pub mod controls;
pub mod metrics;
pub mod read;
pub mod token;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Extension, Query, State};
use axum::http::{header, StatusCode, Uri};
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::serve::ListenerExt;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::coordinator::{canonicalize_pool_address, now_unix_secs, NodeAndTemplatePulse, PoolCoordinator};
use controls::{Actor, RestrictionKind, SettingsPatch};
use crate::web::{SiteInfo, WebAssets};
use auth::{npub, require_admin, AdminAuth, AdminIdentity};

const AUDIT_PAGE_DEFAULT: usize = 100;
const AUDIT_PAGE_MAX: usize = 1000;
const FAILURES_BEFORE_LOCKOUT: u32 = 10;

#[derive(Clone)]
pub struct AdminState {
    pub coord: Arc<PoolCoordinator>,
    pub auth: Arc<AdminAuth>,
}

pub fn build_auth(coord: &PoolCoordinator) -> Result<AdminAuth, String> {
    let allow = auth::parse_allow_list(&coord.config.admin_pubkeys)?;
    let site = SiteInfo::new(coord.config.site_url.as_deref(), &coord.config.pool_name);
    Ok(AdminAuth::new(
        allow,
        coord.config.admin_window_secs,
        FAILURES_BEFORE_LOCKOUT,
        site,
    ))
}

pub fn admin_router(coord: Arc<PoolCoordinator>) -> Result<Router, String> {
    let auth = Arc::new(build_auth(&coord)?);
    if !auth.is_enabled() {
        return Ok(Router::new());
    }
    let state = AdminState {
        coord,
        auth: Arc::clone(&auth),
    };
    let assets = Arc::new(WebAssets::new(state.coord.config.admin_web_dir.clone()));
    if !assets.is_built() {
        eprintln!(
            "[pool] admin dashboard not built: no index.html in {}, serving the admin API only",
            assets.root().display()
        );
    }
    let api = Router::new()
        .route("/admin/api/v1/whoami", get(whoami))
        .route("/admin/api/v1/health", get(health))
        .route("/admin/api/v1/overview", get(overview))
        .route("/admin/api/v1/audit", get(audit))
        .route("/admin/api/v1/audit.jsonl", get(audit_jsonl))
        .route("/admin/api/v1/miners", get(miners))
        .route("/admin/api/v1/shares", get(shares))
        .route("/admin/api/v1/blocks", get(blocks))
        .route("/admin/api/v1/ledger", get(ledger_state))
        .route("/admin/api/v1/wallet", get(wallet))
        .route("/admin/api/v1/controls", get(controls_state))
        .route("/admin/api/v1/payouts/pause", post(pause_payouts))
        .route("/admin/api/v1/payouts/resume", post(resume_payouts))
        .route("/admin/api/v1/payouts/settle", post(settle_now))
        .route("/admin/api/v1/miners/restrict", post(restrict_miner))
        .route("/admin/api/v1/miners/unrestrict", post(unrestrict_miner))
        .route("/admin/api/v1/settings", post(change_settings))
        .layer(from_fn_with_state(auth, require_admin))
        .with_state(state);
    Ok(api.fallback(get(serve_admin_page).with_state(assets)))
}

async fn serve_admin_page(State(assets): State<Arc<WebAssets>>, uri: Uri) -> Response {
    let path = uri.path();
    if path.starts_with("/admin/api/") {
        return (StatusCode::NOT_FOUND, "not found\n").into_response();
    }
    let relative = path.trim_matches('/');
    let relative = relative.strip_prefix("admin").map_or(relative, |r| r.trim_matches('/'));
    let served = if relative.is_empty() { "index.html" } else { relative };
    let (name, file) = match assets.get(served) {
        Some(file) => (served, file),
        None if served.rsplit('/').next().is_some_and(|last| last.contains('.')) => {
            return (StatusCode::NOT_FOUND, "not found\n").into_response();
        }
        None => match assets.get("index.html") {
            Some(file) => ("index.html", file),
            None => return (StatusCode::NOT_FOUND, "admin dashboard not built\n").into_response(),
        },
    };
    let cache = if name.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    (
        [
            (header::CONTENT_TYPE, crate::web::content_type(name)),
            (header::CACHE_CONTROL, cache),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        file.to_vec(),
    )
        .into_response()
}

pub async fn serve_admin(
    listener: tokio::net::TcpListener,
    coord: Arc<PoolCoordinator>,
) -> Result<(), String> {
    let router = admin_router(coord)?;
    axum::serve(
        listener.tap_io(crate::http::prepare_accepted_socket),
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct WhoAmI {
    pubkey: String,
    npub: String,
}

async fn whoami(Extension(id): Extension<AdminIdentity>) -> impl IntoResponse {
    let npub = auth::parse_pubkey(&id.pubkey_hex)
        .map(|k| npub(&k))
        .unwrap_or_default();
    Json(WhoAmI {
        pubkey: id.pubkey_hex,
        npub,
    })
}

#[derive(Serialize)]
pub struct ProcessHealth {
    pub version: &'static str,
    pub uptime_secs: u64,
    pub db_bytes: u64,
    pub rss_bytes: u64,
    pub verifier_engines: usize,
    pub verify_queue_depth: usize,
    pub admin_replay_ids: usize,
}

#[derive(Serialize)]
pub struct HealthResponse {
    pub now_unix: u64,
    pub network: String,
    pub node: NodeAndTemplatePulse,
    pub process: ProcessHealth,
    pub admin_pubkeys: Vec<String>,
}

pub fn resident_bytes() -> u64 {
    let pages = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()))
        .unwrap_or(0);
    pages.saturating_mul(4096)
}

pub fn health_snapshot(state: &AdminState) -> HealthResponse {
    let coord = &state.coord;
    let now = now_unix_secs();
    let db_bytes = std::fs::metadata(coord.config.data_dir.join("pool.redb"))
        .map(|m| m.len())
        .unwrap_or(0);
    HealthResponse {
        now_unix: now,
        network: format!("{:?}", coord.config.network).to_lowercase(),
        node: coord.node_and_template_pulse(),
        process: ProcessHealth {
            version: env!("CARGO_PKG_VERSION"),
            uptime_secs: now.saturating_sub(coord.started_at_unix),
            db_bytes,
            rss_bytes: resident_bytes(),
            verifier_engines: coord.verifiers().capacity(),
            verify_queue_depth: coord.verifiers().waiting(),
            admin_replay_ids: state.auth.tracked_replay_ids(),
        },
        admin_pubkeys: state.auth.allow_list_npubs(),
    }
}

async fn health(State(state): State<AdminState>) -> impl IntoResponse {
    Json(health_snapshot(&state))
}

#[derive(Serialize)]
struct Overview {
    health: HealthResponse,
    shares: read::SharesResponse,
    payouts_paused: bool,
    restrictions: usize,
}

async fn overview(State(state): State<AdminState>) -> impl IntoResponse {
    Json(Overview {
        health: health_snapshot(&state),
        shares: read::shares_snapshot(&state.coord),
        payouts_paused: state.coord.controls.payouts_paused(),
        restrictions: state.coord.controls.restrictions().len(),
    })
}

async fn miners(State(state): State<AdminState>) -> impl IntoResponse {
    match read::miners_snapshot(&state.coord) {
        Ok(v) => Json(v).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn shares(State(state): State<AdminState>) -> impl IntoResponse {
    Json(read::shares_snapshot(&state.coord))
}

async fn blocks(State(state): State<AdminState>) -> impl IntoResponse {
    match read::blocks_snapshot(&state.coord.ledger) {
        Ok(v) => Json(v).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn ledger_state(State(state): State<AdminState>) -> impl IntoResponse {
    let coord = &state.coord;
    match read::ledger_snapshot(&coord.ledger, &coord.config, coord.active_fee_address()) {
        Ok(v) => Json(v).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn wallet(State(state): State<AdminState>) -> impl IntoResponse {
    let owed = match state.coord.ledger.list_miners() {
        Ok(m) => m.iter().map(|a| a.pending_grains).sum(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    Json(read::wallet_snapshot(&state.coord, owed).await).into_response()
}

async fn controls_state(State(state): State<AdminState>) -> impl IntoResponse {
    let c = &state.coord.controls;
    Json(serde_json::json!({
        "payouts_paused": c.payouts_paused(),
        "settings": c.settings(),
        "restrictions": c.restrictions(),
        "settings_bounds": {
            "fee_bps_max": controls::FEE_BPS_MAX,
            "target_share_secs_min": controls::TARGET_SHARE_SECS_MIN,
            "target_share_secs_max": controls::TARGET_SHARE_SECS_MAX,
            "min_share_diff_max": state.coord.config.initial_share_diff.max(state.coord.config.min_share_diff).max(1),
        },
    }))
}

fn refuse(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": message.into() }))).into_response()
}

fn parse_confirmed<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Response> {
    #[derive(Deserialize)]
    struct Confirm {
        confirm: bool,
    }
    let confirm: Confirm = serde_json::from_slice(body)
        .map_err(|_| refuse(StatusCode::BAD_REQUEST, "body must be json with confirm: true"))?;
    if !confirm.confirm {
        return Err(refuse(StatusCode::BAD_REQUEST, "confirm must be true"));
    }
    serde_json::from_slice(body).map_err(|e| refuse(StatusCode::BAD_REQUEST, e.to_string()))
}

fn actor(id: AdminIdentity) -> Actor {
    Actor {
        pubkey: id.pubkey_hex,
        event_id: id.event_id_hex,
    }
}

fn audited(result: Result<crate::ledger::AuditRecord, String>) -> Response {
    match result {
        Ok(record) => Json(record).into_response(),
        Err(e) => refuse(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct PauseBody {
    reason: String,
}

async fn pause_payouts(
    State(state): State<AdminState>,
    Extension(id): Extension<AdminIdentity>,
    body: Bytes,
) -> Response {
    let req: PauseBody = match parse_confirmed(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    audited(state.coord.controls.set_payouts_paused(
        &state.coord.ledger,
        &actor(id),
        true,
        &req.reason,
        now_unix_secs(),
    ))
}

async fn resume_payouts(
    State(state): State<AdminState>,
    Extension(id): Extension<AdminIdentity>,
    body: Bytes,
) -> Response {
    if let Err(r) = parse_confirmed::<serde_json::Value>(&body) {
        return r;
    }
    audited(state.coord.controls.set_payouts_paused(
        &state.coord.ledger,
        &actor(id),
        false,
        "",
        now_unix_secs(),
    ))
}

async fn settle_now(
    State(state): State<AdminState>,
    Extension(id): Extension<AdminIdentity>,
    body: Bytes,
) -> Response {
    if let Err(r) = parse_confirmed::<serde_json::Value>(&body) {
        return r;
    }
    let coord = &state.coord;
    if coord.controls.payouts_paused() {
        return refuse(StatusCode::CONFLICT, "payouts are paused");
    }
    let owed = |c: &PoolCoordinator| -> u64 {
        c.ledger
            .list_miners()
            .map(|m| m.iter().map(|a| a.pending_grains).sum())
            .unwrap_or(0)
    };
    let payouts = |c: &PoolCoordinator| c.ledger.list_payouts(usize::MAX).map(|p| p.len()).unwrap_or(0);
    let before = format!("owed_grains={} payouts={}", owed(coord), payouts(coord));
    let outcome = crate::payouts::run_settlement_cycle(coord).await;
    let after = format!(
        "owed_grains={} payouts={} result={}",
        owed(coord),
        payouts(coord),
        match &outcome {
            Ok(()) => "ok".to_owned(),
            Err(e) => e.chars().take(200).collect(),
        }
    );
    let record = coord.ledger.append_audit(&crate::ledger::AuditEntry {
        at: now_unix_secs(),
        pubkey: id.pubkey_hex,
        event_id: id.event_id_hex,
        action: "payouts.settle_now".into(),
        target: "payouts".into(),
        before,
        after,
    });
    match (outcome, record) {
        (Ok(()), Ok(record)) => Json(record).into_response(),
        (Err(e), _) => refuse(StatusCode::BAD_GATEWAY, e),
        (_, Err(e)) => refuse(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct RestrictBody {
    address: String,
    kind: RestrictionKind,
    reason: String,
    reject_text: String,
    expires_at: Option<u64>,
    max_workers: Option<usize>,
}

async fn restrict_miner(
    State(state): State<AdminState>,
    Extension(id): Extension<AdminIdentity>,
    body: Bytes,
) -> Response {
    let req: RestrictBody = match parse_confirmed(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let coord = &state.coord;
    let Ok(address) = canonicalize_pool_address(&req.address, coord.config.network) else {
        return refuse(StatusCode::BAD_REQUEST, "invalid miner address");
    };
    audited(coord.controls.restrict(
        &coord.ledger,
        &actor(id),
        address,
        req.kind,
        &req.reason,
        &req.reject_text,
        req.expires_at,
        req.max_workers,
        now_unix_secs(),
    ))
}

#[derive(Deserialize)]
struct UnrestrictBody {
    address: String,
}

async fn unrestrict_miner(
    State(state): State<AdminState>,
    Extension(id): Extension<AdminIdentity>,
    body: Bytes,
) -> Response {
    let req: UnrestrictBody = match parse_confirmed(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let coord = &state.coord;
    let Ok(address) = canonicalize_pool_address(&req.address, coord.config.network) else {
        return refuse(StatusCode::BAD_REQUEST, "invalid miner address");
    };
    audited(coord.controls.lift(&coord.ledger, &actor(id), &address, now_unix_secs()))
}

async fn change_settings(
    State(state): State<AdminState>,
    Extension(id): Extension<AdminIdentity>,
    body: Bytes,
) -> Response {
    let patch: SettingsPatch = match parse_confirmed(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let coord = &state.coord;
    audited(coord.controls.apply_settings(
        &coord.ledger,
        &coord.config,
        &actor(id),
        &patch,
        now_unix_secs(),
    ))
}

#[derive(Deserialize)]
struct AuditQuery {
    before: Option<u64>,
    limit: Option<usize>,
}

async fn audit(State(state): State<AdminState>, Query(q): Query<AuditQuery>) -> impl IntoResponse {
    let limit = q.limit.unwrap_or(AUDIT_PAGE_DEFAULT).clamp(1, AUDIT_PAGE_MAX);
    match state.coord.ledger.list_audit(q.before, limit) {
        Ok(rows) => Json(rows).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn audit_jsonl(State(state): State<AdminState>) -> impl IntoResponse {
    let mut newest_first = Vec::new();
    let mut before = None;
    loop {
        let Ok(rows) = state.coord.ledger.list_audit(before, AUDIT_PAGE_MAX) else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        let Some(last) = rows.last() else { break };
        before = Some(last.seq);
        newest_first.extend(rows);
    }
    let mut out = String::new();
    for row in newest_first.iter().rev() {
        if let Ok(line) = serde_json::to_string(row) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    (
        [(header::CONTENT_TYPE, "application/x-ndjson")],
        out,
    )
        .into_response()
}
