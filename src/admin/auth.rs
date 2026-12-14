use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;

use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use secp256k1::schnorr::Signature;
use secp256k1::{Secp256k1, VerifyOnly, XOnlyPublicKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::{Choice, ConstantTimeEq};

use crate::http::client_ip;
use crate::web::SiteInfo;

pub const NIP98_KIND: u64 = 27235;
pub const NIP98_WINDOW_SECS: u64 = 60;
pub const MAX_AUTH_HEADER_BYTES: usize = 8 * 1024;
pub const MAX_BODY_BYTES: usize = 16 * 1024;
const MAX_TAGS: usize = 16;
const MAX_TAG_ITEMS: usize = 8;
const MAX_SEEN_EVENTS: usize = 4096;
const MAX_TRACKED_SOURCES: usize = 4096;

pub type PubKey = [u8; 32];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NostrEvent {
    pub id: String,
    pub pubkey: String,
    pub created_at: u64,
    pub kind: u64,
    pub tags: Vec<Vec<String>>,
    pub content: String,
    pub sig: String,
}

pub fn event_id(
    pubkey: &str,
    created_at: u64,
    kind: u64,
    tags: &[Vec<String>],
    content: &str,
) -> [u8; 32] {
    let serialized = serde_json::json!([0, pubkey, created_at, kind, tags, content]).to_string();
    Sha256::digest(serialized.as_bytes()).into()
}

pub fn parse_pubkey(entry: &str) -> Result<PubKey, String> {
    let entry = entry.trim();
    let bytes = if entry.starts_with("npub1") {
        let (hrp, data) = bech32::decode(entry).map_err(|e| e.to_string())?;
        if hrp.as_str() != "npub" {
            return Err("not an npub".into());
        }
        data
    } else {
        hex::decode(entry).map_err(|e| e.to_string())?
    };
    let key: PubKey = bytes
        .try_into()
        .map_err(|_| "a public key is 32 bytes".to_owned())?;
    XOnlyPublicKey::from_slice(&key).map_err(|_| "not a valid public key".to_owned())?;
    Ok(key)
}

pub fn parse_allow_list(entries: &[String]) -> Result<Vec<PubKey>, String> {
    let mut keys: Vec<PubKey> = Vec::new();
    for entry in entries.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        let key = parse_pubkey(entry)
            .map_err(|e| format!("invalid admin pubkey {entry:?}: {e}"))?;
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    Ok(keys)
}

pub fn npub(key: &PubKey) -> String {
    let hrp = bech32::Hrp::parse("npub").expect("static hrp");
    bech32::encode::<bech32::Bech32>(hrp, key).expect("32 bytes encode")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminIdentity {
    pub pubkey_hex: String,
    pub event_id_hex: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthError {
    RateLimited,
    MissingHeader,
    Malformed,
    WrongKind,
    Stale,
    WrongUrl,
    WrongMethod,
    MissingPayload,
    PayloadMismatch,
    NotAllowed,
    BadSignature,
    Replay,
    ReplayCacheFull,
}

impl AuthError {
    pub fn status(self) -> StatusCode {
        match self {
            Self::RateLimited | Self::ReplayCacheFull => StatusCode::TOO_MANY_REQUESTS,
            Self::NotAllowed => StatusCode::FORBIDDEN,
            _ => StatusCode::UNAUTHORIZED,
        }
    }

    pub fn reason(self) -> &'static str {
        match self {
            Self::RateLimited => "too many failed attempts",
            Self::MissingHeader => "missing Authorization: Nostr header",
            Self::Malformed => "malformed authorization event",
            Self::WrongKind => "event kind must be 27235",
            Self::Stale => "created_at outside the allowed window",
            Self::WrongUrl => "u tag does not match the request url",
            Self::WrongMethod => "method tag does not match the request method",
            Self::MissingPayload => "payload tag required for a request with a body or a write",
            Self::PayloadMismatch => "payload tag does not match the body",
            Self::NotAllowed => "pubkey is not an admin",
            Self::BadSignature => "bad event id or signature",
            Self::Replay => "event already used",
            Self::ReplayCacheFull => "too many recent events",
        }
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        (
            self.status(),
            axum::Json(serde_json::json!({ "error": self.reason() })),
        )
            .into_response()
    }
}

struct SeenEvents {
    expires: HashMap<[u8; 32], u64>,
}

fn host_origin(headers: &HeaderMap) -> String {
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

impl SeenEvents {
    fn admit(&mut self, id: [u8; 32], now: u64, expires_at: u64) -> Result<(), AuthError> {
        if self.expires.get(&id).is_some_and(|&exp| exp > now) {
            return Err(AuthError::Replay);
        }
        if self.expires.len() >= MAX_SEEN_EVENTS {
            self.expires.retain(|_, &mut exp| exp > now);
            if self.expires.len() >= MAX_SEEN_EVENTS {
                return Err(AuthError::ReplayCacheFull);
            }
        }
        self.expires.insert(id, expires_at);
        Ok(())
    }
}

struct FailureLimiter {
    sources: HashMap<IpAddr, (u32, u64)>,
}

impl FailureLimiter {
    fn locked(&self, ip: IpAddr, now: u64, max: u32, window: u64) -> bool {
        self.sources
            .get(&ip)
            .is_some_and(|&(count, since)| now < since.saturating_add(window) && count >= max)
    }

    fn record(&mut self, ip: IpAddr, now: u64, window: u64) {
        if self.sources.len() >= MAX_TRACKED_SOURCES && !self.sources.contains_key(&ip) {
            self.sources
                .retain(|_, &mut (_, since)| now < since.saturating_add(window));
            if self.sources.len() >= MAX_TRACKED_SOURCES {
                if let Some(oldest) = self
                    .sources
                    .iter()
                    .min_by_key(|(_, &(_, since))| since)
                    .map(|(ip, _)| *ip)
                {
                    self.sources.remove(&oldest);
                }
            }
        }
        let entry = self.sources.entry(ip).or_insert((0, now));
        if now >= entry.1.saturating_add(window) {
            *entry = (0, now);
        }
        entry.0 = entry.0.saturating_add(1);
    }
}

pub struct AdminAuth {
    allow: Vec<PubKey>,
    window_secs: u64,
    max_failures: u32,
    site: SiteInfo,
    trusted_proxies: Vec<IpAddr>,
    secp: Secp256k1<VerifyOnly>,
    seen: Mutex<SeenEvents>,
    failures: Mutex<FailureLimiter>,
}

impl AdminAuth {
    pub fn new(allow: Vec<PubKey>, window_secs: u64, max_failures: u32, site: SiteInfo, trusted_proxies: Vec<IpAddr>) -> Self {
        Self {
            allow,
            window_secs: window_secs.clamp(1, NIP98_WINDOW_SECS),
            max_failures: max_failures.max(1),
            site,
            trusted_proxies,
            secp: Secp256k1::verification_only(),
            seen: Mutex::new(SeenEvents {
                expires: HashMap::new(),
            }),
            failures: Mutex::new(FailureLimiter {
                sources: HashMap::new(),
            }),
        }
    }

    pub fn trusted_proxy_ips(&self) -> &[IpAddr] {
        &self.trusted_proxies
    }

    pub fn is_enabled(&self) -> bool {
        !self.allow.is_empty()
    }

    pub fn window_secs(&self) -> u64 {
        self.window_secs
    }

    pub fn allow_list_npubs(&self) -> Vec<String> {
        self.allow.iter().map(npub).collect()
    }

    pub fn tracked_replay_ids(&self) -> usize {
        self.seen.lock().unwrap().expires.len()
    }

    fn is_listed(&self, key: &PubKey) -> bool {
        self.allow
            .iter()
            .fold(Choice::from(0), |acc, k| acc | k.ct_eq(key))
            .into()
    }

    pub fn expected_urls(&self, headers: &HeaderMap, path_and_query: &str) -> Vec<String> {
        let mut urls = vec![format!("{}{}", host_origin(headers), path_and_query)];
        if let Some(configured) = &self.site.url {
            urls.push(format!("{configured}{path_and_query}"));
        }
        urls
    }

    pub fn authorize(
        &self,
        source: IpAddr,
        authorization: Option<&str>,
        method: &str,
        urls: &[String],
        body: &[u8],
        now: u64,
    ) -> Result<AdminIdentity, AuthError> {
        if self
            .failures
            .lock()
            .unwrap()
            .locked(source, now, self.max_failures, self.window_secs)
        {
            return Err(AuthError::RateLimited);
        }
        let outcome = self.check(authorization, method, urls, body, now);
        if outcome.is_err() {
            self.failures
                .lock()
                .unwrap()
                .record(source, now, self.window_secs);
        }
        outcome
    }

    fn check(
        &self,
        authorization: Option<&str>,
        method: &str,
        urls: &[String],
        body: &[u8],
        now: u64,
    ) -> Result<AdminIdentity, AuthError> {
        let raw = authorization.ok_or(AuthError::MissingHeader)?;
        if raw.len() > MAX_AUTH_HEADER_BYTES {
            return Err(AuthError::Malformed);
        }
        let token = raw
            .strip_prefix("Nostr ")
            .ok_or(AuthError::Malformed)?
            .trim();
        let json = BASE64.decode(token).map_err(|_| AuthError::Malformed)?;
        let event: NostrEvent = serde_json::from_slice(&json).map_err(|_| AuthError::Malformed)?;
        if event.tags.len() > MAX_TAGS || event.tags.iter().any(|t| t.len() > MAX_TAG_ITEMS) {
            return Err(AuthError::Malformed);
        }

        if event.kind != NIP98_KIND {
            return Err(AuthError::WrongKind);
        }
        if event.created_at.abs_diff(now) > self.window_secs {
            return Err(AuthError::Stale);
        }
        let u_tag = single_tag(&event.tags, "u").ok_or(AuthError::Malformed)?;
        if !urls.iter().any(|u| u == u_tag) {
            return Err(AuthError::WrongUrl);
        }
        if single_tag(&event.tags, "method").ok_or(AuthError::Malformed)? != method {
            return Err(AuthError::WrongMethod);
        }
        let payload = single_tag(&event.tags, "payload");
        let is_write = !matches!(method, "GET" | "HEAD");
        if is_write || !body.is_empty() {
            let tag = payload.ok_or(AuthError::MissingPayload)?;
            let digest = hex::encode(Sha256::digest(body));
            if !bool::from(tag.to_ascii_lowercase().as_bytes().ct_eq(digest.as_bytes())) {
                return Err(AuthError::PayloadMismatch);
            }
        }

        let pubkey: PubKey = hex::decode(&event.pubkey)
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or(AuthError::Malformed)?;
        if !self.is_listed(&pubkey) {
            return Err(AuthError::NotAllowed);
        }

        let id = event_id(
            &event.pubkey,
            event.created_at,
            event.kind,
            &event.tags,
            &event.content,
        );
        let claimed_id: [u8; 32] = hex::decode(&event.id)
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or(AuthError::Malformed)?;
        if !bool::from(id.ct_eq(&claimed_id)) {
            return Err(AuthError::BadSignature);
        }
        let sig = hex::decode(&event.sig)
            .ok()
            .and_then(|b| Signature::from_slice(&b).ok())
            .ok_or(AuthError::Malformed)?;
        let xonly = XOnlyPublicKey::from_slice(&pubkey).map_err(|_| AuthError::Malformed)?;
        self.secp
            .verify_schnorr(&sig, &id, &xonly)
            .map_err(|_| AuthError::BadSignature)?;

        self.seen
            .lock()
            .unwrap()
            .admit(id, now, event.created_at.saturating_add(self.window_secs) + 1)?;

        Ok(AdminIdentity {
            pubkey_hex: event.pubkey,
            event_id_hex: event.id,
        })
    }
}

fn single_tag<'a>(tags: &'a [Vec<String>], name: &str) -> Option<&'a str> {
    let mut found = tags
        .iter()
        .filter(|t| t.first().map(String::as_str) == Some(name));
    let first = found.next()?;
    if found.next().is_some() {
        return None;
    }
    first.get(1).map(String::as_str)
}

pub async fn require_admin(
    State(auth): State<std::sync::Arc<AdminAuth>>,
    req: Request,
    next: Next,
) -> Response {
    let (parts, body) = req.into_parts();
    let peer = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map_or(IpAddr::from([0, 0, 0, 0]), |c| c.0.ip());
    let forwarded = parts
        .headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok());
    let source = client_ip(peer, auth.trusted_proxy_ips(), forwarded);
    let now = crate::coordinator::now_unix_secs();

    let Ok(bytes) = to_bytes(body, MAX_BODY_BYTES).await else {
        auth.record_failure(source, now);
        return (StatusCode::PAYLOAD_TOO_LARGE, "body too large").into_response();
    };
    let path_and_query = parts
        .uri
        .path_and_query()
        .map_or("/", |pq| pq.as_str())
        .to_owned();
    let urls = auth.expected_urls(&parts.headers, &path_and_query);
    let authorization = parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    match auth.authorize(source, authorization, parts.method.as_str(), &urls, &bytes, now) {
        Ok(identity) => {
            let mut req = Request::from_parts(parts, Body::from(bytes));
            req.extensions_mut().insert(identity);
            next.run(req).await
        }
        Err(e) => e.into_response(),
    }
}

impl AdminAuth {
    fn record_failure(&self, source: IpAddr, now: u64) {
        self.failures
            .lock()
            .unwrap()
            .record(source, now, self.window_secs);
    }
}
