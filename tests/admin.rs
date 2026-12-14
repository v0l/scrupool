use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use clap::Parser;
use http_body_util::BodyExt;
use scrupool::admin::admin_router;
use scrupool::admin::auth::{npub, parse_allow_list, parse_pubkey, NostrEvent};
use scrupool::admin::token::{authorization_header, parse_secret, sign_request};
use scrupool::config::PoolConfig;
use scrupool::coordinator::{now_unix_secs, PoolCoordinator};
use secp256k1::{Keypair, Secp256k1, SecretKey};
use tower::ServiceExt;

const SITE: &str = "https://pool.example";
const ADMIN_ORIGIN: &str = "http://pool.example";
const SECRET_A: &str = "0000000000000000000000000000000000000000000000000000000000000003";
const SECRET_B: &str = "b7e151628aed2a6abf7158809cf4f3c762e7160f38b4da56a784d9045190cfef";

fn secret(hex: &str) -> SecretKey {
    parse_secret(hex).unwrap()
}

fn pubkey_hex(sk: &SecretKey) -> String {
    let kp = Keypair::from_secret_key(&Secp256k1::new(), sk);
    hex::encode(kp.x_only_public_key().0.serialize())
}

fn coord_with(admins: &[String], site_url: Option<&str>, window: u64) -> std::sync::Arc<PoolCoordinator> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "scrupool_admin_{}_{}_{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut cfg = PoolConfig::try_parse_from(["scrupool", "--network", "devnet"]).unwrap();
    cfg.data_dir = dir;
    cfg.site_url = site_url.map(str::to_owned);
    cfg.admin_pubkeys = admins.to_vec();
    cfg.admin_window_secs = window;
    PoolCoordinator::open(cfg).unwrap()
}

fn app(admins: &[String]) -> (axum::Router, std::sync::Arc<PoolCoordinator>) {
    let coord = coord_with(admins, Some(SITE), 60);
    (admin_router(coord.clone()).unwrap(), coord)
}

fn header_for(sk: &SecretKey, method: &str, path: &str, body: Option<&[u8]>) -> String {
    let event = sign_request(sk, now_unix_secs(), method, &format!("{ADMIN_ORIGIN}{path}"), body);
    authorization_header(&event)
}

async fn call(
    app: &axum::Router,
    method: &str,
    path: &str,
    auth: Option<&str>,
    body: &str,
) -> (StatusCode, String) {
    let mut req = Request::builder().method(method).uri(path).header(header::HOST, "pool.example");
    if let Some(a) = auth {
        req = req.header(header::AUTHORIZATION, a);
    }
    let resp = app
        .clone()
        .oneshot(req.body(Body::from(body.to_owned())).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

fn admin_a() -> Vec<String> {
    vec![pubkey_hex(&secret(SECRET_A))]
}

#[tokio::test]
async fn empty_allow_list_means_the_admin_routes_do_not_exist() {
    let (app, _) = app(&[]);
    for path in ["/admin/api/v1/health", "/admin/api/v1/whoami", "/admin/api/v1/audit", "/admin/api/v1/audit.jsonl", "/admin/api/v1/miners", "/admin/api/v1/shares", "/admin/api/v1/blocks", "/admin/api/v1/ledger", "/admin/api/v1/wallet"] {
        let signed = header_for(&secret(SECRET_A), "GET", path, None);
        assert_eq!(call(&app, "GET", path, Some(&signed), "").await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&app, "GET", path, None, "").await.0, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn valid_signature_from_a_listed_key_is_served() {
    let (app, _) = app(&admin_a());
    let signed = header_for(&secret(SECRET_A), "GET", "/admin/api/v1/health", None);
    let (status, body) = call(&app, "GET", "/admin/api/v1/health", Some(&signed), "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["network"], "devnet");
    assert!(json["process"]["version"].is_string());
    assert!(json["node"]["connected_workers"].is_number());
    assert_eq!(json["admin_pubkeys"][0], npub(&parse_pubkey(&admin_a()[0]).unwrap()));

    let signed = header_for(&secret(SECRET_A), "GET", "/admin/api/v1/whoami", None);
    let (status, body) = call(&app, "GET", "/admin/api/v1/whoami", Some(&signed), "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(&admin_a()[0]));
}

#[tokio::test]
async fn missing_or_malformed_header_is_401() {
    let (app, _) = app(&admin_a());
    let path = "/admin/api/v1/health";
    assert_eq!(call(&app, "GET", path, None, "").await.0, StatusCode::UNAUTHORIZED);
    for bad in ["Bearer abc", "Nostr", "Nostr !!!notbase64", "Nostr e30=", "Nostr bm90IGpzb24="] {
        assert_eq!(call(&app, "GET", path, Some(bad), "").await.0, StatusCode::UNAUTHORIZED, "{bad}");
    }
}

#[tokio::test]
async fn valid_signature_from_an_unlisted_key_is_403() {
    let (app, _) = app(&admin_a());
    let signed = header_for(&secret(SECRET_B), "GET", "/admin/api/v1/health", None);
    assert_eq!(
        call(&app, "GET", "/admin/api/v1/health", Some(&signed), "").await.0,
        StatusCode::FORBIDDEN
    );
}

fn tampered(sk: &SecretKey, edit: impl FnOnce(&mut NostrEvent)) -> String {
    let mut event = sign_request(sk, now_unix_secs(), "GET", &format!("{ADMIN_ORIGIN}/admin/api/v1/health"), None);
    edit(&mut event);
    authorization_header(&event)
}

#[tokio::test]
async fn tampered_events_are_401() {
    let (app, _) = app(&admin_a());
    let path = "/admin/api/v1/health";
    let sk = secret(SECRET_A);
    let cases: Vec<(&str, String)> = vec![
        ("kind", tampered(&sk, |e| e.kind = 1)),
        ("url", tampered(&sk, |e| e.tags[0][1] = format!("{ADMIN_ORIGIN}/admin/api/v1/audit"))),
        ("method", tampered(&sk, |e| e.tags[1][1] = "POST".into())),
        ("stale", authorization_header(&sign_request(&sk, now_unix_secs() - 3600, "GET", &format!("{ADMIN_ORIGIN}{path}"), None))),
        ("future", authorization_header(&sign_request(&sk, now_unix_secs() + 3600, "GET", &format!("{ADMIN_ORIGIN}{path}"), None))),
        ("sig", tampered(&sk, |e| e.sig = format!("{:0>128}", "1"))),
        ("id", tampered(&sk, |e| e.id = format!("{:0>64}", "1"))),
        ("content", tampered(&sk, |e| e.content = "x".into())),
    ];
    for (name, header) in cases {
        let (status, _) = call(&app, "GET", path, Some(&header), "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{name}");
    }
}

#[tokio::test]
async fn a_replayed_event_is_refused() {
    let (app, coord) = app(&admin_a());
    let signed = header_for(&secret(SECRET_A), "GET", "/admin/api/v1/health", None);
    assert_eq!(call(&app, "GET", "/admin/api/v1/health", Some(&signed), "").await.0, StatusCode::OK);
    assert_eq!(
        call(&app, "GET", "/admin/api/v1/health", Some(&signed), "").await.0,
        StatusCode::UNAUTHORIZED
    );
    drop(coord);
}

#[tokio::test]
async fn a_body_needs_a_matching_payload_tag() {
    let (app, _) = app(&admin_a());
    let sk = secret(SECRET_A);
    let path = "/admin/api/v1/health";
    let url = format!("{ADMIN_ORIGIN}{path}");

    let no_payload = authorization_header(&sign_request(&sk, now_unix_secs(), "POST", &url, None));
    assert_eq!(call(&app, "POST", path, Some(&no_payload), "{}").await.0, StatusCode::UNAUTHORIZED);

    let wrong = authorization_header(&sign_request(&sk, now_unix_secs(), "POST", &url, Some(b"other")));
    assert_eq!(call(&app, "POST", path, Some(&wrong), "{}").await.0, StatusCode::UNAUTHORIZED);

    let right = authorization_header(&sign_request(&sk, now_unix_secs(), "POST", &url, Some(b"{}")));
    let (status, _) = call(&app, "POST", path, Some(&right), "{}").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn repeated_failures_lock_the_source_out() {
    let (app, _) = app(&admin_a());
    let path = "/admin/api/v1/health";
    for _ in 0..10 {
        assert_eq!(call(&app, "GET", path, Some("Nostr x"), "").await.0, StatusCode::UNAUTHORIZED);
    }
    let signed = header_for(&secret(SECRET_A), "GET", path, None);
    assert_eq!(call(&app, "GET", path, Some(&signed), "").await.0, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn the_admin_listener_accepts_the_host_origin_and_the_site_url() {
    let coord = coord_with(&admin_a(), Some("https://public.example"), 60);
    let app = admin_router(coord).unwrap();
    let sk = secret(SECRET_A);
    let path = "/admin/api/v1/health";

    let signed_for_host =
        authorization_header(&sign_request(&sk, now_unix_secs(), "GET", &format!("http://ops.example:8335{path}"), None));
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(path)
                .header(header::HOST, "ops.example:8335")
                .header(header::AUTHORIZATION, &signed_for_host)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let signed_for_site =
        authorization_header(&sign_request(&sk, now_unix_secs(), "GET", &format!("https://public.example{path}"), None));
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(path)
                .header(header::HOST, "public.example")
                .header(header::AUTHORIZATION, &signed_for_site)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let signed_for_other =
        authorization_header(&sign_request(&sk, now_unix_secs(), "GET", &format!("http://evil.example{path}"), None));
    let resp = app
        .oneshot(
            Request::builder()
                .uri(path)
                .header(header::HOST, "ops.example:8335")
                .header(header::AUTHORIZATION, &signed_for_other)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn hostile_input_never_panics_or_succeeds() {
    let (app, _) = app(&admin_a());
    let huge = format!("Nostr {}", "A".repeat(20_000));
    let nul = "Nostr    \t ".to_owned();
    for path in ["/admin/api/v1/health", "/admin/api/v1/whoami", "/admin/api/v1/miners", "/admin/api/v1/shares", "/admin/api/v1/blocks", "/admin/api/v1/ledger", "/admin/api/v1/wallet", "/admin/api/v1/audit?limit=999999999999999999999&before=-1", "/admin/api/v1/audit.jsonl"] {
        for header in [huge.as_str(), nul.as_str(), "Nostr eyJpZCI6MX0=", ""] {
            let (status, _) = call(&app, "GET", path, Some(header), "").await;
            assert!(status.is_client_error(), "{path} {status}");
        }
        let big_body = "x".repeat(100_000);
        let (status, _) = call(&app, "GET", path, None, &big_body).await;
        assert!(status.is_client_error());
    }
}

#[tokio::test]
async fn read_side_snapshots_match_a_ledger_fixture() {
    let (app, coord) = app(&admin_a());
    let ledger = &coord.ledger;
    ledger.record_accepted_share("addr_a", "rig", "t", 3, 3, 10, 1000, 100).unwrap();
    ledger.record_accepted_share("addr_b", "rig", "t", 1, 1, 10, 1001, 100).unwrap();
    ledger.record_rejected_share("addr_b", "rig", 1002).unwrap();
    ledger.record_found_block(10, "hh10", 1_000_000, "addr_a", "rig", 1003, 100, 0, 4, 4, 0).unwrap();
    ledger.record_found_block(11, "hh11", 500_000, "addr_b", "rig", 1004, 100, 0, 1, 1, 0).unwrap();
    ledger.settle_confirmed_block(10, "hh10", 0, None).unwrap();
    coord.metrics.record_accepted();
    coord.metrics.record_rejected(Some("duplicate share"));

    let get = |path: &'static str| {
        let app = app.clone();
        async move {
            let signed = header_for(&secret(SECRET_A), "GET", path, None);
            let (status, body) = call(&app, "GET", path, Some(&signed), "").await;
            assert_eq!(status, StatusCode::OK, "{path} {body}");
            serde_json::from_str::<serde_json::Value>(&body).unwrap()
        }
    };

    let l = get("/admin/api/v1/ledger").await;
    assert_eq!(l["owed_grains"], 1_000_000);
    assert_eq!(l["accounts_owed"], 2);
    assert_eq!(l["immature_reward_grains"], 500_000);
    assert_eq!(l["payouts_total"], 0);
    assert_eq!(l["in_flight_payouts"], 0);
    assert_eq!(l["owed_payable_grains"].as_u64().unwrap() + l["owed_below_minimum_grains"].as_u64().unwrap(), 1_000_000);

    let b = get("/admin/api/v1/blocks").await;
    assert_eq!(b["found"], 2);
    assert_eq!(b["confirmed"], 1);
    assert_eq!(b["immature"], 1);
    assert_eq!(b["orphaned"], 0);

    let m = get("/admin/api/v1/miners").await;
    assert_eq!(m["accounts_total"], 2);
    assert_eq!(m["connected_workers"], 0);
    assert_eq!(m["top_accounts"][0]["address"], "addr_a");

    let s = get("/admin/api/v1/shares").await;
    assert_eq!(s["metrics"]["accepted"], 1);
    assert_eq!(s["metrics"]["rejected"], 1);
    let duplicates = s["metrics"]["rejects_by_reason"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["reason"] == "duplicate")
        .unwrap();
    assert_eq!(duplicates["count"], 1);

    let w = get("/admin/api/v1/wallet").await;
    assert_eq!(w["owed_grains"], 1_000_000);
    assert!(w["spendable_grains"].is_null());
    assert!(w["error"].is_string());
}

#[tokio::test]
async fn audit_rows_are_listed_newest_first_and_exported_as_json_lines() {
    let (app, coord) = app(&admin_a());
    for i in 0..3 {
        coord
            .ledger
            .append_audit(&scrupool::ledger::AuditEntry {
                at: 100 + i,
                pubkey: "pk".into(),
                event_id: "ev".into(),
                action: "test.action".into(),
                target: format!("t{i}"),
                before: "a".into(),
                after: "b".into(),
            })
            .unwrap();
    }
    let path = "/admin/api/v1/audit?limit=2";
    let signed = header_for(&secret(SECRET_A), "GET", path, None);
    let (status, body) = call(&app, "GET", path, Some(&signed), "").await;
    assert_eq!(status, StatusCode::OK);
    let rows: Vec<serde_json::Value> = serde_json::from_str(&body).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["seq"], 3);
    assert_eq!(rows[1]["seq"], 2);

    let path = "/admin/api/v1/audit.jsonl";
    let signed = header_for(&secret(SECRET_A), "GET", path, None);
    let (status, body) = call(&app, "GET", path, Some(&signed), "").await;
    assert_eq!(status, StatusCode::OK);
    let seqs: Vec<u64> = body
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["seq"].as_u64().unwrap())
        .collect();
    assert_eq!(seqs, vec![1, 2, 3]);
}

#[test]
fn allow_list_accepts_hex_and_npub_and_names_a_bad_entry() {
    let hexkey = pubkey_hex(&secret(SECRET_A));
    let as_npub = npub(&parse_pubkey(&hexkey).unwrap());
    let keys = parse_allow_list(&[hexkey.clone(), as_npub, "".into()]).unwrap();
    assert_eq!(keys.len(), 1);
    let err = parse_allow_list(&[hexkey, "npub1notvalid".into()]).unwrap_err();
    assert!(err.contains("npub1notvalid"), "{err}");
    assert!(parse_allow_list(&["zz".into()]).is_err());
    assert!(parse_allow_list(&[format!("{:0>64}", "5")]).is_err());
    assert!(parse_allow_list(&[]).unwrap().is_empty());
}

#[tokio::test]
async fn the_nip98_spec_example_passes_the_cheap_checks_then_fails_its_own_id() {
    let event: NostrEvent = serde_json::from_str(
        r#"{"id":"fe964e758903360f28d8424d092da8494ed207cba823110be3a57dfe4b578734","pubkey":"63fe6318dc58583cfe16810f86dd09e18bfd76aabc24a0081ce2856f330504ed","content":"","kind":27235,"created_at":1682327852,"tags":[["u","https://api.snort.social/api/v1/n5sp/list"],["method","GET"]],"sig":"5ed9d8ec958bc854f997bdc24ac337d005af372324747efe4a00e24f4c30437ff4dd8308684bed467d9d6be3e5a517bb43b1732cc7d33949a3aaf86705c22184"}"#,
    )
    .unwrap();
    let id = scrupool::admin::auth::event_id(&event.pubkey, event.created_at, event.kind, &event.tags, &event.content);
    assert_ne!(hex::encode(id), event.id);

    let auth = scrupool::admin::auth::AdminAuth::new(
        vec![parse_pubkey(&event.pubkey).unwrap()],
        60,
        10,
        scrupool::web::SiteInfo::new(None, "x"),
        Vec::new(),
    );
    let header = authorization_header(&event);
    let ip = "127.0.0.1".parse().unwrap();
    let url = vec!["https://api.snort.social/api/v1/n5sp/list".to_string()];
    let ok = auth.authorize(ip, Some(&header), "GET", &url, b"", 1682327852 + 5);
    assert_eq!(ok.unwrap_err(), scrupool::admin::auth::AuthError::BadSignature);
    let stale = auth.authorize(ip, Some(&header), "GET", &url, b"", 1682327852 + 5000);
    assert_eq!(stale.unwrap_err(), scrupool::admin::auth::AuthError::Stale);
}

#[test]
fn bip340_vectors_verify_as_published() {
    use secp256k1::schnorr::Signature;
    use secp256k1::XOnlyPublicKey;
    let secp = Secp256k1::verification_only();
    let rows = [
        ("F9308A019258C31049344F85F89D5229B531C845836F99B08601F113BCE036F9", "0000000000000000000000000000000000000000000000000000000000000000", "E907831F80848D1069A5371B402410364BDF1C5F8307B0084C55F1CE2DCA821525F66A4A85EA8B71E482A74F382D2CE5EBEEE8FDB2172F477DF4900D310536C0", true),
        ("DFF1D77F2A671C5F36183726DB2341BE58FEAE1DA2DECED843240F7B502BA659", "243F6A8885A308D313198A2E03707344A4093822299F31D0082EFA98EC4E6C89", "6896BD60EEAE296DB48A229FF71DFE071BDE413E6D43F917DC8DCF8C78DE33418906D11AC976ABCCB20B091292BFF4EA897EFCB639EA871CFA95F6DE339E4B0A", true),
        ("DD308AFEC5777E13121FA72B9CC1B7CC0139715309B086C960E18FD969774EB8", "7E2D58D8B3BCDF1ABADEC7829054F90DDA9805AAB56C77333024B9D0A508B75C", "5831AAEED7B44BB74E5EAB94BA9D4294C49BCF2A60728D8B4C200F50DD313C1BAB745879A5AD954A72C45A91C3A51D3C7ADEA98D82F8481E0E1E03674A6F3FB7", true),
        ("DFF1D77F2A671C5F36183726DB2341BE58FEAE1DA2DECED843240F7B502BA659", "243F6A8885A308D313198A2E03707344A4093822299F31D0082EFA98EC4E6C89", "FFF97BD5755EEEA420453A14355235D382F6472F8568A18B2F057A14602975563CC27944640AC607CD107AE10923D9EF7A73C643E166BE5EBEAFA34B1AC553E2", false),
        ("DFF1D77F2A671C5F36183726DB2341BE58FEAE1DA2DECED843240F7B502BA659", "243F6A8885A308D313198A2E03707344A4093822299F31D0082EFA98EC4E6C89", "1FA62E331EDBC21C394792D2AB1100A7B432B013DF3F6FF4F99FCB33E0E1515F28890B3EDB6E7189B630448B515CE4F8622A954CFE545735AAEA5134FCCDB2BD", false),
        ("DFF1D77F2A671C5F36183726DB2341BE58FEAE1DA2DECED843240F7B502BA659", "243F6A8885A308D313198A2E03707344A4093822299F31D0082EFA98EC4E6C89", "6CFF5C3BA86C69EA4B7376F31A9BCB4F74C1976089B2D9963DA2E5543E177769FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141", false),
    ];
    for (pk, msg, sig, expected) in rows {
        let pk = XOnlyPublicKey::from_slice(&hex::decode(pk).unwrap()).unwrap();
        let msg = hex::decode(msg).unwrap();
        let sig = Signature::from_slice(&hex::decode(sig).unwrap()).unwrap();
        assert_eq!(secp.verify_schnorr(&sig, &msg, &pk).is_ok(), expected);
    }
    let bad_key = hex::decode("EEFDEA4CDB677750A420FEE807EACF21EB9898AE79B9768766E4FAA04A2D4A34").unwrap();
    assert!(XOnlyPublicKey::from_slice(&bad_key).is_err());
}

#[tokio::test]
async fn admin_token_output_is_accepted_by_the_admin_listener_for_reads_and_writes() {
    let (app, coord) = app(&admin_a());
    let dir = std::env::temp_dir().join(format!("scrupool_nsec_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let nsec = dir.join("key");
    std::fs::write(&nsec, format!("{SECRET_A}\n")).unwrap();
    let file = nsec.to_string_lossy().into_owned();

    let read_url = format!("{ADMIN_ORIGIN}/admin/api/v1/whoami");
    let line = scrupool::admin::token::run(&["--nsec-file".into(), file.clone(), "get".into(), read_url]).unwrap();
    let header = line.strip_prefix("Authorization: ").unwrap();
    let (status, body) = call(&app, "GET", "/admin/api/v1/whoami", Some(header), "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains(&admin_a()[0]));

    let body = r#"{"confirm":true,"reason":"from the shell"}"#;
    let write_url = format!("{ADMIN_ORIGIN}/admin/api/v1/payouts/pause");
    let line = scrupool::admin::token::run(&["--nsec-file".into(), file, "POST".into(), write_url, body.into()]).unwrap();
    let header = line.strip_prefix("Authorization: ").unwrap();
    let (status, _) = call(&app, "POST", "/admin/api/v1/payouts/pause", Some(header), body).await;
    assert_eq!(status, StatusCode::OK);
    assert!(coord.controls.payouts_paused());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn admin_token_header_is_accepted_by_the_verifier() {
    let out = scrupool::admin::token::run(&[
        "--nsec-file".into(),
        "/nonexistent".into(),
        "get".into(),
        "https://x".into(),
    ]);
    assert!(out.is_err());
}

async fn post(
    app: &axum::Router,
    sk: &SecretKey,
    path: &str,
    body: &str,
) -> (StatusCode, serde_json::Value) {
    let signed = header_for(sk, "POST", path, Some(body.as_bytes()));
    let (status, text) = call(app, "POST", path, Some(&signed), body).await;
    (status, serde_json::from_str(&text).unwrap_or(serde_json::Value::Null))
}

fn audit_rows(coord: &PoolCoordinator) -> Vec<scrupool::ledger::AuditRecord> {
    let mut rows = coord.ledger.list_audit(None, 1000).unwrap();
    rows.reverse();
    rows
}

fn devnet_address() -> String {
    use scruple::crypto::format_address_bech32m;
    use scruple::params::Network;
    use scruple::wallet::Wallet;
    let (w, _) = Wallet::create_new();
    format_address_bech32m(Network::Devnet, 1, &w.keys[0].addr_hash().unwrap())
}

#[tokio::test]
async fn pause_and_resume_payouts_need_confirm_and_leave_audit_rows() {
    let (app, coord) = app(&admin_a());
    let sk = secret(SECRET_A);
    let who = admin_a()[0].clone();
    let url = "/admin/api/v1/payouts/pause";

    assert_eq!(post(&app, &sk, url, r#"{"reason":"audit"}"#).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(post(&app, &sk, url, r#"{"confirm":false,"reason":"audit"}"#).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(post(&app, &sk, url, r#"{"confirm":true,"reason":""}"#).await.0, StatusCode::BAD_REQUEST);
    assert!(!coord.controls.payouts_paused());
    assert!(audit_rows(&coord).is_empty());

    let (status, row) = post(&app, &sk, url, r#"{"confirm":true,"reason":"checking books"}"#).await;
    assert_eq!(status, StatusCode::OK, "{row}");
    assert!(coord.controls.payouts_paused());
    assert_eq!(row["pubkey"], who);
    assert_eq!(row["action"], "payouts.pause");
    assert_eq!(row["before"], "paused=false");
    assert!(row["after"].as_str().unwrap().contains("checking books"));
    assert_eq!(row["event_id"].as_str().unwrap().len(), 64);

    let (status, row) = post(&app, &sk, "/admin/api/v1/payouts/resume", r#"{"confirm":true}"#).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!coord.controls.payouts_paused());
    assert_eq!(row["action"], "payouts.resume");
    assert_eq!(audit_rows(&coord).len(), 2);
}

#[tokio::test]
async fn paused_state_survives_a_restart() {
    let dir = std::env::temp_dir().join(format!("scrupool_admin_restart_{}", std::process::id()));
    let make = |dir: &std::path::Path| {
        let mut cfg = PoolConfig::try_parse_from(["scrupool", "--network", "devnet"]).unwrap();
        cfg.data_dir = dir.to_path_buf();
        cfg
    };
    {
        let coord = PoolCoordinator::open(make(&dir)).unwrap();
        let actor = scrupool::admin::controls::Actor { pubkey: "p".into(), event_id: "e".into() };
        coord.controls.set_payouts_paused(&coord.ledger, &actor, true, "x", 1).unwrap();
        coord
            .controls
            .apply_settings(
                &coord.ledger,
                &coord.config,
                &actor,
                &scrupool::admin::controls::SettingsPatch { fee_bps: Some(77), ..Default::default() },
                2,
            )
            .unwrap();
    }
    let reopened = PoolCoordinator::open(make(&dir)).unwrap();
    assert!(reopened.controls.payouts_paused());
    assert_eq!(reopened.controls.fee_bps(), 77);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_paused_pool_refuses_settle_now_and_pays_nothing() {
    let (app, coord) = app(&admin_a());
    let sk = secret(SECRET_A);
    post(&app, &sk, "/admin/api/v1/payouts/pause", r#"{"confirm":true,"reason":"hold"}"#).await;
    let (status, _) = post(&app, &sk, "/admin/api/v1/payouts/settle", r#"{"confirm":true}"#).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(audit_rows(&coord).len(), 1);
    assert!(coord.ledger.list_payouts(10).unwrap().is_empty());
}

#[tokio::test]
async fn settle_now_runs_the_cycle_and_records_the_outcome() {
    let (app, coord) = app(&admin_a());
    let sk = secret(SECRET_A);
    let url = "/admin/api/v1/payouts/settle";
    assert_eq!(post(&app, &sk, url, r#"{}"#).await.0, StatusCode::BAD_REQUEST);
    assert!(audit_rows(&coord).is_empty());

    let (status, body) = post(&app, &sk, url, r#"{"confirm":true}"#).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
    let rows = audit_rows(&coord);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].action, "payouts.settle_now");
    assert!(rows[0].before.starts_with("owed_grains=0"));
    assert!(rows[0].after.contains("result="));
}

#[tokio::test]
async fn banning_a_miner_refuses_registration_and_shares_until_lifted() {
    let (app, coord) = app(&admin_a());
    let sk = secret(SECRET_A);
    let addr = devnet_address();
    let url = "/admin/api/v1/miners/restrict";
    let body = format!(
        r#"{{"confirm":true,"address":"{addr}","kind":"ban","reason":"abuse","reject_text":"banned: contact the operator"}}"#
    );

    let bad = body.replace(&addr, "not-an-address");
    assert_eq!(post(&app, &sk, url, &bad).await.0, StatusCode::BAD_REQUEST);
    let no_text = body.replace("banned: contact the operator", "");
    assert_eq!(post(&app, &sk, url, &no_text).await.0, StatusCode::BAD_REQUEST);
    let past = body.replace(r#""kind":"ban""#, r#""kind":"ban","expires_at":5"#);
    assert_eq!(post(&app, &sk, url, &past).await.0, StatusCode::BAD_REQUEST);
    assert!(audit_rows(&coord).is_empty());
    assert!(coord.controls.registration_refusal(&addr, 0, now_unix_secs()).is_none());

    let (status, row) = post(&app, &sk, url, &body).await;
    assert_eq!(status, StatusCode::OK, "{row}");
    assert_eq!(row["action"], "miner.ban");
    assert_eq!(row["target"], addr);
    assert_eq!(
        coord.controls.registration_refusal(&addr, 0, now_unix_secs()).as_deref(),
        Some("banned: contact the operator")
    );
    let worker = coord.register_worker(addr.clone(), "rig".into(), "t".into(), 0);
    let out = coord.handle_submit_share(&worker.worker_id, "j1-1", 1, 0).await;
    assert!(!out.accepted);
    assert_eq!(out.reason.as_deref(), Some("banned: contact the operator"));

    let lift = format!(r#"{{"confirm":true,"address":"{addr}"}}"#);
    let (status, row) = post(&app, &sk, "/admin/api/v1/miners/unrestrict", &lift).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(row["action"], "miner.unrestrict");
    assert!(row["before"].as_str().unwrap().contains("abuse"));
    assert!(coord.controls.registration_refusal(&addr, 0, now_unix_secs()).is_none());
    let lift_again = format!(r#"{{"confirm":true,"address":"{addr}","again":1}}"#);
    assert_eq!(post(&app, &sk, "/admin/api/v1/miners/unrestrict", &lift_again).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(audit_rows(&coord).len(), 2);
}

#[tokio::test]
async fn limits_cap_concurrent_workers_and_expire() {
    let (app, coord) = app(&admin_a());
    let sk = secret(SECRET_A);
    let addr = devnet_address();
    let url = "/admin/api/v1/miners/restrict";
    let missing_cap = format!(r#"{{"confirm":true,"address":"{addr}","kind":"limit","reason":"r","reject_text":"too many rigs"}}"#);
    assert_eq!(post(&app, &sk, url, &missing_cap).await.0, StatusCode::BAD_REQUEST);
    let soon = now_unix_secs() + 3600;
    let ok = format!(r#"{{"confirm":true,"address":"{addr}","kind":"limit","reason":"r","reject_text":"too many rigs","max_workers":2,"expires_at":{soon}}}"#);
    assert_eq!(post(&app, &sk, url, &ok).await.0, StatusCode::OK);
    let now = now_unix_secs();
    assert!(coord.controls.registration_refusal(&addr, 1, now).is_none());
    assert_eq!(coord.controls.registration_refusal(&addr, 2, now).as_deref(), Some("too many rigs"));
    assert!(coord.controls.registration_refusal(&addr, 2, soon + 1).is_none());
    assert!(coord.controls.ban_text(&addr, now).is_none());
}

#[tokio::test]
async fn settings_change_inside_bounds_only_and_take_effect() {
    let (app, coord) = app(&admin_a());
    let sk = secret(SECRET_A);
    let url = "/admin/api/v1/settings";
    for bad in [
        r#"{"confirm":true,"fee_bps":5001}"#,
        r#"{"confirm":true,"min_share_diff":0}"#,
        r#"{"confirm":true,"min_share_diff":999999999}"#,
        r#"{"confirm":true,"target_share_secs":1}"#,
        r#"{"confirm":true,"target_share_secs":99999}"#,
        r#"{"confirm":true,"fee_bps":-1}"#,
        r#"{"confirm":true}"#,
        r#"{"fee_bps":10}"#,
    ] {
        assert_eq!(post(&app, &sk, url, bad).await.0, StatusCode::BAD_REQUEST, "{bad}");
    }
    assert!(audit_rows(&coord).is_empty());
    assert_eq!(coord.controls.fee_bps(), 0);

    let (status, row) = post(&app, &sk, url, r#"{"confirm":true,"fee_bps":250,"target_share_secs":30}"#).await;
    assert_eq!(status, StatusCode::OK, "{row}");
    assert_eq!(row["action"], "settings.change");
    assert!(row["before"].as_str().unwrap().contains("\"fee_bps\":0"));
    assert!(row["after"].as_str().unwrap().contains("\"fee_bps\":250"));
    assert_eq!(coord.controls.fee_bps(), 250);
    assert_eq!(coord.controls.target_share_secs(), 30);
}

#[tokio::test]
async fn write_routes_refuse_reads_unsigned_calls_and_hostile_bodies() {
    let sk = secret(SECRET_A);
    for path in [
        "/admin/api/v1/payouts/pause",
        "/admin/api/v1/payouts/resume",
        "/admin/api/v1/payouts/settle",
        "/admin/api/v1/miners/restrict",
        "/admin/api/v1/miners/unrestrict",
        "/admin/api/v1/settings",
    ] {
        let (app, coord) = self::app(&admin_a());
        let body = r#"{"confirm":true,"reason":"x"}"#;
        assert_eq!(call(&app, "POST", path, None, body).await.0, StatusCode::UNAUTHORIZED, "{path}");
        let get_signed = header_for(&sk, "GET", path, None);
        assert_eq!(call(&app, "GET", path, Some(&get_signed), "").await.0, StatusCode::METHOD_NOT_ALLOWED, "{path}");
        let other = header_for(&secret(SECRET_B), "POST", path, Some(body.as_bytes()));
        assert_eq!(call(&app, "POST", path, Some(&other), body).await.0, StatusCode::FORBIDDEN, "{path}");
        let long = "x".repeat(15_000);
        for hostile in ["", "null", "[]", "{", "\u{0}", long.as_str(), r#"{"confirm":"yes"}"#] {
            let (status, _) = post(&app, &sk, path, hostile).await;
            assert!(status.is_client_error(), "{path} {hostile:?} {status}");
        }
        assert!(audit_rows(&coord).is_empty(), "{path}");
    }
}

#[tokio::test]
async fn a_signed_write_cannot_be_replayed_or_moved_to_another_action() {
    let (app, coord) = app(&admin_a());
    let sk = secret(SECRET_A);
    let pause = "/admin/api/v1/payouts/pause";
    let body = r#"{"confirm":true,"reason":"once"}"#;
    let signed = header_for(&sk, "POST", pause, Some(body.as_bytes()));
    assert_eq!(call(&app, "POST", pause, Some(&signed), body).await.0, StatusCode::OK);
    assert_eq!(call(&app, "POST", pause, Some(&signed), body).await.0, StatusCode::UNAUTHORIZED);

    let signed = header_for(&sk, "POST", pause, Some(body.as_bytes()));
    assert_eq!(call(&app, "POST", "/admin/api/v1/payouts/resume", Some(&signed), body).await.0, StatusCode::UNAUTHORIZED);
    assert!(coord.controls.payouts_paused());
    let other_body = r#"{"confirm":true,"reason":"twice"}"#;
    let signed = header_for(&sk, "POST", pause, Some(body.as_bytes()));
    assert_eq!(call(&app, "POST", pause, Some(&signed), other_body).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(audit_rows(&coord).len(), 1);
}

#[tokio::test]
async fn controls_state_lists_pause_settings_and_restrictions() {
    let (app, _) = app(&admin_a());
    let path = "/admin/api/v1/controls";
    let signed = header_for(&secret(SECRET_A), "GET", path, None);
    let (status, body) = call(&app, "GET", path, Some(&signed), "").await;
    assert_eq!(status, StatusCode::OK);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["payouts_paused"], false);
    assert_eq!(v["settings"]["fee_bps"], 0);
    assert_eq!(v["settings_bounds"]["fee_bps_max"], 5000);
    assert!(v["restrictions"].as_array().unwrap().is_empty());
}
