use secp256k1::{Keypair, Secp256k1, SecretKey};
use sha2::{Digest, Sha256};

use super::auth::{event_id, NostrEvent, NIP98_KIND};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;

pub fn parse_secret(raw: &str) -> Result<SecretKey, String> {
    let raw = raw.trim();
    let bytes = if raw.starts_with("nsec1") {
        let (hrp, data) = bech32::decode(raw).map_err(|e| e.to_string())?;
        if hrp.as_str() != "nsec" {
            return Err("not an nsec".into());
        }
        data
    } else {
        hex::decode(raw).map_err(|e| e.to_string())?
    };
    SecretKey::from_slice(&bytes).map_err(|_| "not a valid secret key".to_owned())
}

pub fn sign_request(
    secret: &SecretKey,
    created_at: u64,
    method: &str,
    url: &str,
    body: Option<&[u8]>,
) -> NostrEvent {
    let secp = Secp256k1::new();
    let keypair = Keypair::from_secret_key(&secp, secret);
    let pubkey = hex::encode(keypair.x_only_public_key().0.serialize());
    let mut tags = vec![
        vec!["u".to_owned(), url.to_owned()],
        vec!["method".to_owned(), method.to_owned()],
    ];
    if let Some(body) = body {
        tags.push(vec!["payload".to_owned(), hex::encode(Sha256::digest(body))]);
    }
    let id = event_id(&pubkey, created_at, NIP98_KIND, &tags, "");
    let sig = secp.sign_schnorr_no_aux_rand(&id, &keypair);
    NostrEvent {
        id: hex::encode(id),
        pubkey,
        created_at,
        kind: NIP98_KIND,
        tags,
        content: String::new(),
        sig: hex::encode(sig.as_ref()),
    }
}

pub fn authorization_header(event: &NostrEvent) -> String {
    let json = serde_json::to_vec(event).expect("event serialises");
    format!("Nostr {}", BASE64.encode(json))
}

pub fn run(args: &[String]) -> Result<String, String> {
    let usage = "usage: scrupool admin-token --nsec-file <path|-> <METHOD> <URL> [body]";
    let mut rest = args.iter();
    if rest.next().map(String::as_str) != Some("--nsec-file") {
        return Err(usage.into());
    }
    let source = rest.next().ok_or(usage)?;
    let method = rest.next().ok_or(usage)?.to_ascii_uppercase();
    let url = rest.next().ok_or(usage)?;
    let body = rest.next();
    if rest.next().is_some() {
        return Err(usage.into());
    }
    let raw = if source == "-" {
        let mut line = String::new();
        std::io::stdin()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        line
    } else {
        std::fs::read_to_string(source).map_err(|e| format!("read {source}: {e}"))?
    };
    let secret = parse_secret(&raw)?;
    let now = crate::coordinator::now_unix_secs();
    let event = sign_request(&secret, now, &method, url, body.map(|b| b.as_bytes()));
    Ok(format!("Authorization: {}", authorization_header(&event)))
}
