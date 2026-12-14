use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use clap::Parser;
use http_body_util::BodyExt;
use scrupool::config::PoolConfig;
use scrupool::coordinator::PoolCoordinator;
use scrupool::http::build_router;
use std::path::{Path, PathBuf};
use tower::ServiceExt;

fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "scruple_pool_{tag}_{}_{}_{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

const INDEX_HTML: &str = "<!doctype html><html><head><link rel=\"canonical\" href=\"https://__SITE_URL__.invalid/\" /><title>__SITE_NAME__</title><script type=\"module\" src=\"/assets/index-abc.js\"></script></head><body><div id=\"app\"></div></body></html>";

fn write(root: &Path, rel: &str, body: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn fixture_web_dir() -> PathBuf {
    let root = temp_dir("web");
    write(&root, "index.html", INDEX_HTML.as_bytes());
    write(
        &root,
        "connect/index.html",
        INDEX_HTML
            .replace("https://__SITE_URL__.invalid/", "https://__SITE_URL__.invalid/connect")
            .as_bytes(),
    );
    write(&root, "assets/index-abc.js", b"console.log(1)");
    write(&root, "assets/font-abc.woff2", b"wOF2");
    write(&root, "favicon.svg", b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>");
    write(
        &root,
        "robots.txt",
        b"User-agent: *\nSitemap: https://__SITE_URL__.invalid/sitemap.xml\n",
    );
    write(
        &root,
        "sitemap.xml",
        b"<urlset><url><loc>https://__SITE_URL__.invalid/connect</loc></url></urlset>",
    );
    write(&root, ".env", b"TOP_SECRET");
    write(&root, "assets/.hidden.js", b"TOP_SECRET");
    root
}

fn router_with(web_dir: PathBuf, site_url: Option<&str>) -> axum::Router {
    let mut cfg = PoolConfig::try_parse_from(["scrupool", "--network", "mainnet"]).unwrap();
    cfg.data_dir = temp_dir("data");
    cfg.pool_name = "scruple.eu".into();
    cfg.site_url = site_url.map(str::to_owned);
    cfg.web_dir = web_dir;
    build_router(PoolCoordinator::open(cfg).unwrap())
}

fn router_with_admin(web_dir: PathBuf, admin_web_dir: PathBuf) -> axum::Router {
    let mut cfg = PoolConfig::try_parse_from(["scrupool", "--network", "mainnet"]).unwrap();
    cfg.data_dir = temp_dir("data");
    cfg.pool_name = "scruple.eu".into();
    cfg.web_dir = web_dir;
    cfg.admin_web_dir = admin_web_dir;
    cfg.admin_pubkeys = vec!["0000000000000000000000000000000000000000000000000000000000000003".into()];
    build_router(PoolCoordinator::open(cfg).unwrap())
}

fn router(site_url: Option<&str>) -> axum::Router {
    router_with(fixture_web_dir(), site_url)
}

struct Reply {
    status: StatusCode,
    cache: String,
    kind: String,
    body: String,
}

async fn fetch(app: &axum::Router, path: &str, host: &str) -> Reply {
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
    let text = |name| {
        resp.headers()
            .get(name)
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default()
    };
    let cache = text(header::CACHE_CONTROL);
    let kind = text(header::CONTENT_TYPE);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    Reply {
        status,
        cache,
        kind,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

async fn get(app: &axum::Router, path: &str, host: &str) -> (StatusCode, String, String) {
    let reply = fetch(app, path, host).await;
    (reply.status, reply.cache, reply.body)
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

#[tokio::test]
async fn admin_paths_are_never_served_on_the_public_port() {
    let app = router(None);
    for path in ["/admin", "/admin/", "/admin/api/v1/health", "/admin/index.html"] {
        let (status, _, body) = get(&app, path, "scruple.eu").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(!body.contains("<html"), "{path}");
    }
}

#[tokio::test]
async fn the_admin_ui_and_api_are_served_on_the_main_listener_when_pubkeys_are_set() {
    let admin_web = temp_dir("admin_web");
    write(
        &admin_web,
        "index.html",
        b"<!doctype html><html><head><title>Pool operator</title></head><body><div id=\"app\"></div></body></html>",
    );
    let app = router_with_admin(fixture_web_dir(), admin_web);

    let (status, _, body) = get(&app, "/admin", "scruple.eu").await;
    assert_eq!(status, StatusCode::OK, "/admin must serve the operator page");
    assert!(body.contains("Pool operator"), "{body}");

    let (status, _, body) = get(&app, "/admin/api/v1/health", "scruple.eu").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "the API still needs a signed request");
    assert!(body.contains("error"), "{body}");

    let (status, _, _) = get(&app, "/", "scruple.eu").await;
    assert_eq!(status, StatusCode::OK, "the public dashboard is unaffected");
}

#[tokio::test]
async fn content_types_and_cache_rules_hold_for_every_fixture_file() {
    let app = router(None);
    let expected = [
        ("/", "text/html", "no-cache"),
        ("/connect", "text/html", "no-cache"),
        ("/assets/index-abc.js", "text/javascript", "public, max-age=31536000, immutable"),
        ("/assets/font-abc.woff2", "font/woff2", "public, max-age=31536000, immutable"),
        ("/favicon.svg", "image/svg+xml", "public, max-age=86400"),
        ("/robots.txt", "text/plain", "no-cache"),
        ("/sitemap.xml", "text/xml", "no-cache"),
    ];
    for (path, kind, cache) in expected {
        let reply = fetch(&app, path, "scruple.eu").await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert_eq!(reply.kind, kind, "{path}");
        assert_eq!(reply.cache, cache, "{path}");
    }
}

fn collect(dir: &Path, base: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, base, out);
        } else {
            out.push(path.strip_prefix(base).unwrap().to_string_lossy().into_owned());
        }
    }
}

#[test]
fn every_served_file_has_a_specific_content_type() {
    let root = fixture_web_dir();
    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    let served: Vec<&String> = files
        .iter()
        .filter(|rel| !rel.split('/').any(|part| part.starts_with('.')))
        .collect();
    assert!(served.len() >= 7);
    for rel in served {
        assert_ne!(scrupool::web::content_type(rel), "application/octet-stream", "{rel}");
    }
}

#[tokio::test]
async fn hostile_paths_never_reach_files_outside_the_web_dir() {
    let root = fixture_web_dir();
    let outside = temp_dir("outside");
    write(&outside, "secret", b"TOP_SECRET");
    std::os::unix::fs::symlink(outside.join("secret"), root.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("linkdir")).unwrap();
    let app = router_with(root, None);
    let long = format!("/{}", "a".repeat(5000));
    let long_file = format!("/{}.js", "a".repeat(5000));
    let paths = [
        "/../etc/passwd",
        "/assets/../../etc/passwd",
        "/%2e%2e/secret",
        "/%2E%2E/%2e%2e/etc/passwd",
        "//etc/passwd",
        "/assets//index-abc.js",
        "/assets%5c..%5cindex.html",
        "/link.txt",
        "/linkdir/secret",
        "/linkdir",
        "/.env",
        "/assets/.hidden.js",
        "/%2eenv",
        "/assets/%00",
        "/assets/index-abc.js%00.png",
        long.as_str(),
        long_file.as_str(),
    ];
    for path in paths {
        let reply = fetch(&app, path, "scruple.eu").await;
        assert!(!reply.body.contains("TOP_SECRET"), "{path} leaked");
        assert!(!reply.body.contains("root:"), "{path} leaked");
        assert!(
            reply.status == StatusCode::NOT_FOUND || reply.body.contains("<div id=\"app\">"),
            "{path} gave {}",
            reply.status
        );
    }
    for path in ["/.env", "/assets/.hidden.js", "/link.txt", "/assets//index-abc.js", long_file.as_str()] {
        let reply = fetch(&app, path, "scruple.eu").await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn a_directory_request_serves_its_index_or_the_spa_never_a_listing() {
    let app = router(None);
    for path in ["/assets", "/assets/", "/connect/"] {
        let reply = fetch(&app, path, "scruple.eu").await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert!(reply.body.contains("<div id=\"app\">"), "{path}");
        assert!(!reply.body.contains("index-abc.js\n"), "{path}");
    }
}

#[tokio::test]
async fn edits_to_a_file_show_without_a_restart() {
    let root = fixture_web_dir();
    let app = router_with(root.clone(), None);
    let before = fetch(&app, "/assets/index-abc.js", "scruple.eu").await;
    assert_eq!(before.body, "console.log(1)");
    let file = root.join("assets/index-abc.js");
    std::fs::write(&file, b"console.log(22)").unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(later)
        .unwrap();
    let after = fetch(&app, "/assets/index-abc.js", "scruple.eu").await;
    assert_eq!(after.body, "console.log(22)");
}

#[tokio::test]
async fn a_missing_web_dir_leaves_the_api_up_and_the_dashboard_unbuilt() {
    let app = router_with(temp_dir("missing"), None);
    for path in ["/", "/connect", "/miner/xsl1p"] {
        let reply = fetch(&app, path, "scruple.eu").await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(reply.body, "dashboard not built\n", "{path}");
    }
    let reply = fetch(&app, "/healthz", "scruple.eu").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, "ok\n");
    let reply = fetch(&app, "/api/v1/stats", "scruple.eu").await;
    assert_eq!(reply.status, StatusCode::OK);
}

#[tokio::test]
async fn a_web_dir_without_an_index_is_unbuilt_too() {
    let root = temp_dir("noindex");
    write(&root, "assets/a.js", b"x");
    let app = router_with(root, None);
    let reply = fetch(&app, "/miner/xsl1p", "scruple.eu").await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.body, "dashboard not built\n");
}

#[test]
fn a_blank_web_dir_setting_means_the_default() {
    let default = PathBuf::from("web/dist");
    let blank = PoolConfig::try_parse_from(["scrupool", "--web-dir", "  "])
        .unwrap()
        .normalized();
    assert_eq!(blank.web_dir, default);
    let unset = PoolConfig::try_parse_from(["scrupool"]).unwrap().normalized();
    assert_eq!(unset.web_dir, default);
    let set = PoolConfig::try_parse_from(["scrupool", "--web-dir", "/app/web"])
        .unwrap()
        .normalized();
    assert_eq!(set.web_dir, PathBuf::from("/app/web"));
}
