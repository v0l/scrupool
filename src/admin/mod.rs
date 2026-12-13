pub mod auth;
pub mod metrics;
pub mod read;
pub mod token;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{Extension, Query, State};
use axum::http::{header, StatusCode};
use axum::middleware::from_fn_with_state;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::serve::ListenerExt;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::coordinator::{now_unix_secs, NodeAndTemplatePulse, PoolCoordinator};
use crate::web::SiteInfo;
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
    Ok(Router::new()
        .route("/admin/api/v1/whoami", get(whoami))
        .route("/admin/api/v1/health", get(health))
        .route("/admin/api/v1/audit", get(audit))
        .route("/admin/api/v1/audit.jsonl", get(audit_jsonl))
        .route("/admin/api/v1/miners", get(miners))
        .route("/admin/api/v1/shares", get(shares))
        .route("/admin/api/v1/blocks", get(blocks))
        .route("/admin/api/v1/ledger", get(ledger_state))
        .route("/admin/api/v1/wallet", get(wallet))
        .layer(from_fn_with_state(auth, require_admin))
        .with_state(state))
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
