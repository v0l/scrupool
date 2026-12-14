use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::SystemTime;

const URL_PLACEHOLDER: &str = "https://__SITE_URL__.invalid";
const NAME_PLACEHOLDER: &str = "__SITE_NAME__";

const MAX_PATH_BYTES: usize = 1024;

#[derive(Clone, PartialEq, Eq)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
    device: u64,
    inode: u64,
}

impl FileStamp {
    fn of(meta: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            modified: meta.modified().ok(),
            len: meta.len(),
            device: meta.dev(),
            inode: meta.ino(),
        }
    }
}

type CachedAsset = (FileStamp, Arc<Vec<u8>>);

pub struct WebAssets {
    root: PathBuf,
    cache: RwLock<HashMap<String, CachedAsset>>,
}

impl WebAssets {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            cache: RwLock::new(HashMap::new()),
        }
    }

    pub fn is_built(&self) -> bool {
        self.root.join("index.html").is_file()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn get(&self, relative: &str) -> Option<Arc<Vec<u8>>> {
        if !is_safe_relative(relative) {
            return None;
        }
        let path = self.root.join(relative);
        let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
        let stamp = FileStamp::of(&meta);
        if let Some((cached, data)) = self.cache.read().ok()?.get(relative) {
            if *cached == stamp {
                return Some(data.clone());
            }
        }
        let real = path.canonicalize().ok()?;
        if !real.starts_with(self.root.canonicalize().ok()?) {
            return None;
        }
        let data = Arc::new(std::fs::read(&real).ok()?);
        self.cache
            .write()
            .ok()?
            .insert(relative.to_owned(), (stamp, data.clone()));
        Some(data)
    }
}

fn is_safe_relative(relative: &str) -> bool {
    !relative.is_empty()
        && relative.len() <= MAX_PATH_BYTES
        && !relative.contains(['\\', '\0'])
        && relative
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.'))
}

#[derive(Clone)]
pub struct WebState {
    pub site: SiteInfo,
    pub assets: Arc<WebAssets>,
}

impl WebState {
    pub fn new(site: SiteInfo, web_dir: PathBuf) -> Self {
        let assets = Arc::new(WebAssets::new(web_dir));
        if !assets.is_built() {
            eprintln!(
                "[pool] dashboard not built: no index.html in {}, serving the API only (run bun run build in web/ or set --web-dir)",
                assets.root().display()
            );
        }
        Self { site, assets }
    }
}

#[derive(Debug, Clone)]
pub struct SiteInfo {
    pub url: Option<String>,
    pub name: String,
}

impl SiteInfo {
    pub fn new(configured_url: Option<&str>, pool_name: &str) -> Self {
        let url = configured_url
            .map(|u| u.trim().trim_end_matches('/').to_owned())
            .filter(|u| !u.is_empty());
        Self {
            url,
            name: pool_name.to_owned(),
        }
    }

    pub fn resolve_url(&self, headers: &HeaderMap) -> String {
        if let Some(url) = &self.url {
            return url.clone();
        }
        let host = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .filter(|h| {
                !h.is_empty()
                    && h.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
            })
            .unwrap_or("localhost");
        let scheme = headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .filter(|p| matches!(*p, "http" | "https"))
            .unwrap_or("http");
        format!("{scheme}://{host}")
    }
}

pub fn fill_placeholders(body: &str, site_url: &str, site_name: &str) -> String {
    let name = site_name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    body.replace(URL_PLACEHOLDER, site_url)
        .replace(NAME_PLACEHOLDER, &name)
}

pub fn candidate_paths(path: &str) -> Vec<String> {
    let clean = path.trim_matches('/');
    if clean.is_empty() {
        return vec!["index.html".to_owned()];
    }
    vec![clean.to_owned(), format!("{clean}/index.html")]
}

fn is_text_template(path: &str) -> bool {
    path.ends_with(".html") || path == "robots.txt" || path == "sitemap.xml"
}

fn cache_control(path: &str) -> &'static str {
    if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else if path == "og.png" || path == "favicon.svg" {
        "public, max-age=86400"
    } else {
        "no-cache"
    }
}

const CONTENT_TYPES: &[(&str, &str)] = &[
    ("html", "text/html"),
    ("js", "text/javascript"),
    ("mjs", "application/javascript"),
    ("css", "text/css"),
    ("xml", "text/xml"),
    ("txt", "text/plain"),
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("webp", "image/webp"),
    ("gif", "image/gif"),
    ("ico", "image/x-icon"),
    ("woff", "application/font-woff"),
    ("woff2", "font/woff2"),
    ("json", "application/json"),
    ("map", "text/plain"),
    ("webmanifest", "application/manifest+json"),
];

pub fn content_type(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .and_then(|(_, ext)| {
            CONTENT_TYPES
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(ext))
        })
        .map_or("application/octet-stream", |(_, mime)| mime)
}

fn respond(path: &str, bytes: Vec<u8>, status: StatusCode) -> Response {
    let mut resp = Response::new(Body::from(bytes));
    *resp.status_mut() = status;
    let headers = resp.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type(path)));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control(path)),
    );
    resp
}

pub async fn serve_spa(
    State(WebState { site, assets }): State<WebState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let path = uri.path();
    if path.starts_with("/api/") || path.starts_with("/ws") || path == "/admin" || path.starts_with("/admin/") {
        return (StatusCode::NOT_FOUND, "not found\n").into_response();
    }
    for candidate in candidate_paths(path) {
        let Some(file) = assets.get(&candidate) else {
            continue;
        };
        if is_text_template(&candidate) {
            let text = String::from_utf8_lossy(&file);
            let filled = fill_placeholders(&text, &site.resolve_url(&headers), &site.name);
            return respond(&candidate, filled.into_bytes(), StatusCode::OK);
        }
        return respond(&candidate, file.to_vec(), StatusCode::OK);
    }
    if path.rsplit('/').next().is_some_and(|last| last.contains('.')) {
        return (StatusCode::NOT_FOUND, "not found\n").into_response();
    }
    match assets.get("index.html") {
        Some(file) => {
            let text = String::from_utf8_lossy(&file);
            let filled = fill_placeholders(&text, &site.resolve_url(&headers), &site.name);
            respond("index.html", filled.into_bytes(), StatusCode::OK)
        }
        None => (StatusCode::NOT_FOUND, "dashboard not built\n").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(host: &str, proto: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_str(host).unwrap());
        if let Some(p) = proto {
            h.insert("x-forwarded-proto", HeaderValue::from_str(p).unwrap());
        }
        h
    }

    #[test]
    fn placeholders_become_the_site_url_and_an_escaped_name() {
        let body = format!("<link href=\"{URL_PLACEHOLDER}/connect\"><title>{NAME_PLACEHOLDER}</title>");
        let out = fill_placeholders(&body, "https://scruple.eu", "A \"pool\" <1>");
        assert_eq!(
            out,
            "<link href=\"https://scruple.eu/connect\"><title>A &quot;pool&quot; &lt;1&gt;</title>"
        );
    }

    #[test]
    fn configured_site_url_wins_over_the_host_header() {
        let site = SiteInfo::new(Some("https://scruple.eu/"), "p");
        assert_eq!(site.resolve_url(&headers("evil.example", Some("http"))), "https://scruple.eu");
    }

    #[test]
    fn site_url_falls_back_to_host_and_forwarded_proto() {
        let site = SiteInfo::new(None, "p");
        assert_eq!(
            site.resolve_url(&headers("testnet.scruple.eu", Some("https"))),
            "https://testnet.scruple.eu"
        );
        assert_eq!(site.resolve_url(&headers("127.0.0.1:8334", None)), "http://127.0.0.1:8334");
    }

    #[test]
    fn hostile_host_headers_are_not_reflected() {
        let site = SiteInfo::new(None, "p");
        assert_eq!(
            site.resolve_url(&headers("x\"><script>", Some("javascript"))),
            "http://localhost"
        );
    }

    #[test]
    fn paths_map_to_files_or_directory_indexes() {
        assert_eq!(candidate_paths("/"), vec!["index.html"]);
        assert_eq!(candidate_paths("/connect"), vec!["connect", "connect/index.html"]);
        assert_eq!(candidate_paths("/connect/"), vec!["connect", "connect/index.html"]);
        assert_eq!(candidate_paths("/assets/a.js"), vec!["assets/a.js", "assets/a.js/index.html"]);
    }

    #[test]
    fn cache_policy_is_immutable_for_hashed_assets_only() {
        assert!(cache_control("assets/index-abc.js").contains("immutable"));
        assert_eq!(cache_control("index.html"), "no-cache");
        assert_eq!(cache_control("connect/index.html"), "no-cache");
    }

    #[test]
    fn unsafe_relative_paths_are_rejected() {
        for bad in ["", "../x", "a/../x", "a//b", "/a", "a\\b", "a\0b", ".env", "a/.b", ".", "a/./b"] {
            assert!(!is_safe_relative(bad), "{bad:?}");
        }
        assert!(!is_safe_relative(&"a".repeat(MAX_PATH_BYTES + 1)));
        for good in ["index.html", "assets/index-a.js", "connect/index.html", "v1.2/app.js"] {
            assert!(is_safe_relative(good), "{good:?}");
        }
    }

    #[test]
    fn content_types_follow_the_lowercase_extension() {
        let table = [
            ("index.html", "text/html"),
            ("connect/index.HTML", "text/html"),
            ("assets/index-abc.js", "text/javascript"),
            ("assets/worker.mjs", "application/javascript"),
            ("assets/index-abc.CSS", "text/css"),
            ("favicon.svg", "image/svg+xml"),
            ("og.png", "image/png"),
            ("a.jpg", "image/jpeg"),
            ("a.JPEG", "image/jpeg"),
            ("a.webp", "image/webp"),
            ("a.gif", "image/gif"),
            ("favicon.ico", "image/x-icon"),
            ("f.woff", "application/font-woff"),
            ("assets/f-abc.woff2", "font/woff2"),
            ("data.json", "application/json"),
            ("site.webmanifest", "application/manifest+json"),
            ("sitemap.xml", "text/xml"),
            ("robots.txt", "text/plain"),
            ("assets/index-abc.js.map", "text/plain"),
            ("LICENSE", "application/octet-stream"),
            ("v1.2/LICENSE", "application/octet-stream"),
            ("v1.2/app.js", "text/javascript"),
            (".hidden", "application/octet-stream"),
            ("a.exe", "application/octet-stream"),
            ("", "application/octet-stream"),
        ];
        for (path, expected) in table {
            assert_eq!(content_type(path), expected, "{path}");
        }
    }
}
