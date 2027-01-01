mod support;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use clap::Parser;
use http_body_util::BodyExt;
use scrupool::admin::metrics::RejectReason;
use scrupool::config::PoolConfig;
use scrupool::coordinator::PoolCoordinator;
use scrupool::http::build_router;
use scrupool::liveness::{ReadErrorKind, SessionEnd};
use tower::ServiceExt;

#[tokio::test]
async fn metrics_exposes_the_verify_queue_and_every_counter() {
    let mut cfg = PoolConfig::try_parse_from(["scrupool", "--network", "devnet"]).unwrap();
    cfg.data_dir = support::temp_dir("metrics");
    let coord = PoolCoordinator::open(cfg).unwrap();
    coord.metrics.record_verify_latency(std::time::Duration::from_millis(33));
    coord.metrics.record_queue_wait(std::time::Duration::from_millis(5));

    let response = build_router(Arc::clone(&coord))
        .oneshot(Request::get("/metrics").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8(body.to_vec()).unwrap();

    let mut wanted = vec![
        "scrupool_verify_queue_depth 0".to_string(),
        format!("scrupool_verifiers {}", coord.verifiers().capacity()),
        "scrupool_workers_connected 0".to_string(),
        "scrupool_shares_accepted_total 0".to_string(),
        "scrupool_verify_latency_seconds_count 1".to_string(),
        "scrupool_verify_latency_seconds_sum 0.033".to_string(),
        "scrupool_verify_latency_seconds_bucket{le=\"+Inf\"} 1".to_string(),
        "scrupool_verify_queue_wait_seconds_total 0.005".to_string(),
    ];
    wanted.extend(RejectReason::ALL.iter().map(|r| format!("scrupool_shares_rejected_total{{reason=\"{}\"}} 0", r.label())));
    wanted.extend(SessionEnd::ALL.iter().map(|r| format!("scrupool_disconnects_total{{reason=\"{}\"}} 0", r.label())));
    wanted.extend(ReadErrorKind::ALL.iter().map(|r| format!("scrupool_read_errors_total{{kind=\"{}\"}} 0", r.label())));
    for line in wanted {
        assert!(text.lines().any(|l| l == line), "missing `{line}` in:\n{text}");
    }
}
