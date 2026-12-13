use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

const URL_PLACEHOLDER: &str = "https://__SITE_URL__.invalid";
const NAME_PLACEHOLDER: &str = "__SITE_NAME__";

#[derive(RustEmbed)]
#[folder = "web/dist/"]
struct Assets;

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

    fn resolve_url(&self, headers: &HeaderMap) -> String {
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

fn respond(path: &str, bytes: Vec<u8>, status: StatusCode) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mut resp = Response::new(Body::from(bytes));
    *resp.status_mut() = status;
    let headers = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(mime.as_ref()) {
        headers.insert(header::CONTENT_TYPE, v);
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control(path)),
    );
    resp
}

pub async fn serve_spa(
    State(site): State<SiteInfo>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let path = uri.path();
    if path.starts_with("/api/") || path.starts_with("/ws") {
        return (StatusCode::NOT_FOUND, "not found\n").into_response();
    }
    for candidate in candidate_paths(path) {
        let Some(file) = Assets::get(&candidate) else {
            continue;
        };
        if is_text_template(&candidate) {
            let text = String::from_utf8_lossy(&file.data);
            let filled = fill_placeholders(&text, &site.resolve_url(&headers), &site.name);
            return respond(&candidate, filled.into_bytes(), StatusCode::OK);
        }
        return respond(&candidate, file.data.into_owned(), StatusCode::OK);
    }
    if path.rsplit('/').next().is_some_and(|last| last.contains('.')) {
        return (StatusCode::NOT_FOUND, "not found\n").into_response();
    }
    match Assets::get("index.html") {
        Some(file) => {
            let text = String::from_utf8_lossy(&file.data);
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
}
