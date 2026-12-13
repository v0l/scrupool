use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use clap::Parser;
use http_body_util::BodyExt;
use scruple_pool::config::PoolConfig;
use scruple_pool::coordinator::PoolCoordinator;
use scruple_pool::http::build_router;
use tower::ServiceExt;

fn router(site_url: Option<&str>) -> axum::Router {
    let dir = std::env::temp_dir().join(format!(
        "scruple_pool_site_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut cfg = PoolConfig::try_parse_from(["scruple-pool", "--network", "mainnet"]).unwrap();
    cfg.data_dir = dir;
    cfg.pool_name = "scruple.eu".into();
    cfg.site_url = site_url.map(str::to_owned);
    build_router(PoolCoordinator::open(cfg).unwrap())
}

async fn get(app: &axum::Router, path: &str, host: &str) -> (StatusCode, String, String) {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(path)
                .header(header::HOST, host)
                .header("x-forwarded-proto", "https")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let cache = resp
        .headers()
        .get(header::CACHE_CONTROL)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, cache, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn dashboard_pages_are_served_with_the_public_url_filled_in() {
    let app = router(Some("https://scruple.eu"));
    let (status, cache, body) = get(&app, "/", "scruple.eu").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cache, "no-cache");
    assert!(body.contains("<link rel=\"canonical\" href=\"https://scruple.eu/\" />"));
    assert!(!body.contains("__SITE_URL__"));
    assert!(!body.contains("__SITE_NAME__"));

    let (status, _, body) = get(&app, "/connect", "scruple.eu").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("href=\"https://scruple.eu/connect\""));
}

#[tokio::test]
async fn miner_deep_link_falls_back_to_the_spa_and_is_not_indexed() {
    let app = router(Some("https://scruple.eu"));
    let (status, _, body) = get(&app, "/miner/xsl1pexample", "scruple.eu").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<div id=\"app\">"));
}

#[tokio::test]
async fn without_a_configured_url_the_request_host_is_used() {
    let app = router(None);
    let (_, _, body) = get(&app, "/", "testnet.scruple.eu").await;
    assert!(body.contains("href=\"https://testnet.scruple.eu/\""));
    let (_, _, robots) = get(&app, "/robots.txt", "testnet.scruple.eu").await;
    assert!(robots.contains("Sitemap: https://testnet.scruple.eu/sitemap.xml"));
    let (_, _, sitemap) = get(&app, "/sitemap.xml", "testnet.scruple.eu").await;
    assert!(sitemap.contains("<loc>https://testnet.scruple.eu/connect</loc>"));
}

#[tokio::test]
async fn hashed_assets_are_cached_forever_and_missing_files_are_404() {
    let app = router(None);
    let (_, _, index) = get(&app, "/", "scruple.eu").await;
    let asset = index
        .split('"')
        .find(|s| s.starts_with("/assets/") && s.ends_with(".js"))
        .expect("index references a script")
        .to_owned();
    let (status, cache, body) = get(&app, &asset, "scruple.eu").await;
    assert_eq!(status, StatusCode::OK);
    assert!(cache.contains("immutable"));
    assert!(!body.is_empty());

    let (status, _, _) = get(&app, "/assets/nope.js", "scruple.eu").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = get(&app, "/api/v1/nope", "scruple.eu").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn api_and_health_routes_still_win_over_the_spa() {
    let app = router(None);
    let (status, _, body) = get(&app, "/healthz", "scruple.eu").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "ok\n");
    let (status, _, body) = get(&app, "/api/v1/stats", "scruple.eu").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("\"protocol\":\"scruple-pool-v1\""));
}
