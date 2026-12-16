#![allow(dead_code)]

pub mod link;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use clap::Parser;
use futures_util::{SinkExt, StreamExt};
use scruple::chain::ChainState;
use scruple::crypto::{format_address_bech32m, Hash32};
use scruple::params::{Network, NetworkParams};
use scruple::pool::{PoolClientMsg, PoolServerMsg, PROTOCOL_VERSION};
use scruple::rpc::ChainInfo;
use scruple::types::Block;
use scruple::wallet::Wallet;
use scrupool::config::PoolConfig;
use scrupool::coordinator::PoolCoordinator;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub const HARD_BITS: u32 = 0x1d00_ffff;
pub const EASY_BITS: u32 = 0x207f_ffff;

pub fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let p = std::env::temp_dir().join(format!("scrupool_{tag}_{}_{nanos}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

pub fn devnet_address() -> String {
    let (w, _) = Wallet::create_new();
    let h = w.keys[0].addr_hash().unwrap();
    format_address_bech32m(Network::Devnet, 1, &h)
}

pub struct FakeNodeState {
    pub tip: Hash32,
    pub height: u64,
    pub block: Block,
    pub seed: Hash32,
    pub target_bits: u32,
    pub info_calls: u64,
    pub template_calls: u64,
    pub submitted_at: Vec<Instant>,
    pub last_template_at: Option<Instant>,
    pub accept_blocks: bool,
    pub wait_tip_supported: bool,
    pub wait_tip_calls: u64,
    pub wait_tip_timeout_ms: u64,
    pub forget_tip_once: bool,
    pub fail_next_calls: u32,    pub on_submit: Option<Box<dyn Fn() + Send>>,
}

pub struct FakeNode {
    pub addr: String,
    pub state: Arc<Mutex<FakeNodeState>>,
    pub template_served: Arc<Notify>,
}

impl FakeNode {
    pub async fn start(target_bits: u32) -> FakeNode {
        let params = NetworkParams::for_network(Network::Devnet);
        let chain = ChainState::new_in_memory(params);
        let (block, seed, height) = chain.try_build_block_template_to(1, [7u8; 32]).unwrap();
        let tip = block.header.prev_hash;
        let state = Arc::new(Mutex::new(FakeNodeState {
            tip,
            height,
            block,
            seed,
            target_bits,
            info_calls: 0,
            template_calls: 0,
            submitted_at: Vec::new(),
            last_template_at: None,
            accept_blocks: true,
            wait_tip_supported: true,
            wait_tip_calls: 0,
            wait_tip_timeout_ms: 300,
            forget_tip_once: false,
            fail_next_calls: 0,
            on_submit: None,
        }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let template_served = Arc::new(Notify::new());
        let st = Arc::clone(&state);
        let served = Arc::clone(&template_served);
        tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else {
                    break;
                };
                let st = Arc::clone(&st);
                let served = Arc::clone(&served);
                tokio::spawn(async move {
                    let _ = serve_one(sock, st, served).await;
                });
            }
        });
        FakeNode {
            addr,
            state,
            template_served,
        }
    }

    pub fn advance_tip(&self) -> Instant {
        let mut st = self.state.lock().unwrap();
        let mut next = [0u8; 32];
        next[..8].copy_from_slice(&st.height.to_le_bytes());
        next[8] = 0xa5;
        next[9..17].copy_from_slice(&(Instant::now().elapsed().as_nanos() as u64).to_le_bytes());
        next[17..25].copy_from_slice(&rand_u64().to_le_bytes());
        st.tip = next;
        st.height += 1;
        Instant::now()
    }

    pub fn set_target_bits(&self, bits: u32) {
        self.state.lock().unwrap().target_bits = bits;
    }

    pub fn info_calls(&self) -> u64 {
        self.state.lock().unwrap().info_calls
    }

    pub fn wait_tip_calls(&self) -> u64 {
        self.state.lock().unwrap().wait_tip_calls
    }

    pub fn fail_next_calls(&self, n: u32) {
        self.state.lock().unwrap().fail_next_calls = n;
    }

    pub fn forget_tip_once(&self) {
        self.state.lock().unwrap().forget_tip_once = true;
    }

    pub fn set_wait_tip_supported(&self, supported: bool) {
        self.state.lock().unwrap().wait_tip_supported = supported;
    }
}

fn rand_u64() -> u64 {
    use rand::RngCore;
    rand::rngs::OsRng.next_u64()
}

async fn serve_one(
    mut sock: TcpStream,
    st: Arc<Mutex<FakeNodeState>>,
    served: Arc<Notify>,
) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let (head_end, content_len) = loop {
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]).to_ascii_lowercase();
            let len = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            break (pos + 4, len);
        }
    };
    while buf.len() < head_end + content_len {
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let req: serde_json::Value =
        serde_json::from_slice(&buf[head_end..head_end + content_len]).unwrap_or_default();
    let method = req["method"].as_str().unwrap_or("").to_owned();
    let mut fail_now = {
        let mut s = st.lock().unwrap();
        let fail = s.fail_next_calls > 0;
        s.fail_next_calls = s.fail_next_calls.saturating_sub(1);
        fail
    };
    let reply = if std::mem::take(&mut fail_now) {
        Err("injected node failure".to_owned())
    } else if method == "wait_tip" {
        answer_wait_tip(&req["params"], &st, &served).await
    } else {
        Ok(respond(&method, &req["params"], &st, &served))
    };
    let body = match reply {
        Ok(result) => serde_json::json!({ "ok": true, "result": result }),
        Err(error) => serde_json::json!({ "ok": false, "error": error }),
    }
    .to_string();
    let http = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    sock.write_all(http.as_bytes()).await?;
    sock.shutdown().await?;
    Ok(())
}

async fn answer_wait_tip(
    params: &serde_json::Value,
    st: &Arc<Mutex<FakeNodeState>>,
    served: &Arc<Notify>,
) -> Result<serde_json::Value, String> {
    let known = params["tip_hash"].as_str().unwrap_or("").to_owned();
    let (timeout_ms, supported, forgotten) = {
        let mut s = st.lock().unwrap();
        if s.wait_tip_supported {
            s.wait_tip_calls += 1;
        }
        let applied = params["timeout_ms"]
            .as_u64()
            .unwrap_or(s.wait_tip_timeout_ms)
            .min(s.wait_tip_timeout_ms);
        let forgotten = std::mem::take(&mut s.forget_tip_once);
        (applied, s.wait_tip_supported, forgotten)
    };
    if !supported {
        return Err("unknown RPC method: wait_tip".into());
    }
    if forgotten {
        return Err("unknown tip_hash: no such block header on this node".into());
    }
    let started = Instant::now();
    loop {
        let current = hex::encode(st.lock().unwrap().tip);
        if current != known || started.elapsed() >= Duration::from_millis(timeout_ms) {
            break;
        }
        tokio::time::sleep(Duration::from_micros(200)).await;
    }
    let mut value = respond("info", &serde_json::Value::Null, st, served);
    st.lock().unwrap().info_calls -= 1;
    let changed = value["tip_hash"].as_str() != Some(known.as_str());
    value["changed"] = changed.into();
    value["timeout_ms_applied"] = timeout_ms.into();
    value["timeout_clamped"] = false.into();
    value["waited_ms"] = (started.elapsed().as_millis() as u64).into();
    Ok(value)
}

fn respond(
    method: &str,
    params: &serde_json::Value,
    st: &Arc<Mutex<FakeNodeState>>,
    served: &Arc<Notify>,
) -> serde_json::Value {
    let mut s = st.lock().unwrap();
    match method {
        "info" => {
            s.info_calls += 1;
            let info = ChainInfo {
                height: s.height - 1,
                header_height: s.height - 1,
                tip_hash: hex::encode(s.tip),
                genesis_hash: String::new(),
                mempool_len: 0,
                mempool_bytes: 0,
                utxo_count: 0,
                pruned_below_height: 0,
                next_target_bits: format!("0x{:08x}", s.target_bits),
                peers: Vec::new(),
                connected_peers: 1,
                ban_count: 0,
                network: "devnet".into(),
                coinbase_maturity: 2,
                block_reward: 0,
                dust_floor: 0,
                txindex: false,
                clock_skew_warnings: 0,
                dsproof_count: 0,
            };
            serde_json::to_value(info).unwrap()
        }
        "get_headers" => {
            let h = s.height - 1;
            serde_json::json!({
                "tip_height": h,
                "headers": [
                    { "height": h.saturating_sub(1), "timestamp": 1_000, "work": hex::encode([0u8; 32]) },
                    { "height": h, "timestamp": 1_300, "work": hex::encode({ let mut w = [0u8; 32]; w[31] = 16; w }) },
                ],
            })
        }
        "mempool" => serde_json::json!({ "txs": [] }),
        "seen_addresses" => serde_json::json!([]),
        "get_block_template" => {
            s.template_calls += 1;
            s.last_template_at = Some(Instant::now());
            let mut block = s.block.clone();
            block.header.prev_hash = s.tip;
            block.header.target_bits = s.target_bits;
            let out = serde_json::json!({
                "height": s.height,
                "target_bits_u32": s.target_bits,
                "seed_hash": hex::encode(s.seed),
                "block_hex": hex::encode(block.to_bytes()),
            });
            served.notify_waiters();
            out
        }
        "submit_block" => {
            s.submitted_at.push(Instant::now());
            if let Some(hook) = s.on_submit.as_ref() {
                hook();
            }
            let raw = hex::decode(params["block_hex"].as_str().unwrap_or("")).unwrap_or_default();
            let block = Block::from_bytes(&raw).ok();
            let hash = block
                .as_ref()
                .map(|b| b.header.block_hash())
                .unwrap_or([0u8; 32]);
            let height = s.height;
            if s.accept_blocks {
                s.tip = hash;
                s.height += 1;
            }
            serde_json::json!({ "height": height, "hash": hex::encode(hash), "became_tip": true })
        }
        _ => serde_json::Value::Null,
    }
}

pub fn pool_config(node_rpc: &str, data_dir: &std::path::Path, extra: &[&str]) -> PoolConfig {
    let mut args: Vec<String> = vec![
        "scrupool".into(),
        "--network".into(),
        "devnet".into(),
        "--listen".into(),
        "127.0.0.1:0".into(),
        "--data-dir".into(),
        data_dir.display().to_string(),
        "--node-rpc".into(),
        node_rpc.into(),
        "--rpc-cookie".into(),
        "fake-cookie-token".into(),
        "--max-conns-per-ip".into(),
        "100000".into(),
    ];
    args.extend(extra.iter().map(|s| s.to_string()));
    PoolConfig::parse_from(args)
}

pub struct Pool {
    pub coord: Arc<PoolCoordinator>,
    pub addr: SocketAddr,
    pub server: tokio::task::JoinHandle<()>,
}

pub async fn start_pool(config: PoolConfig) -> Pool {
    let coord = PoolCoordinator::open(config).unwrap();
    coord.refresh_template(true).await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let c = Arc::clone(&coord);
    let server = tokio::spawn(async move {
        let _ = scrupool::http::serve(listener, c).await;
    });
    Pool {
        coord,
        addr,
        server,
    }
}

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Debug, Clone)]
pub struct JobFrame {
    pub job_id: String,
    pub header_hex: String,
    pub nonce_start: u64,
    pub nonce_end: u64,
    pub share_difficulty: u64,
    pub clean_jobs: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ConnectTimes {
    pub upgrade: Duration,
    pub hello_to_welcome: Duration,
    pub welcome_to_job: Duration,
    pub total: Duration,
}

pub struct FakeMiner {
    pub ws: Ws,
    pub worker_id: String,
    pub job: JobFrame,
}

pub fn job_frame(msg: &PoolServerMsg) -> Option<JobFrame> {
    match msg {
        PoolServerMsg::Job {
            job_id,
            header_hex,
            nonce_start,
            nonce_end,
            share_difficulty,
            clean_jobs,
            ..
        } => Some(JobFrame {
            job_id: job_id.clone(),
            header_hex: header_hex.clone(),
            nonce_start: *nonce_start,
            nonce_end: *nonce_end,
            share_difficulty: *share_difficulty,
            clean_jobs: *clean_jobs,
        }),
        _ => None,
    }
}

pub async fn read_msg(ws: &mut Ws) -> Option<PoolServerMsg> {
    loop {
        match ws.next().await? {
            Ok(Message::Text(t)) => return serde_json::from_str(&t).ok(),
            Ok(Message::Ping(p)) => {
                let _ = ws.send(Message::Pong(p)).await;
            }
            Ok(Message::Close(_)) | Err(_) => return None,
            Ok(_) => {}
        }
    }
}

pub async fn send_msg(ws: &mut Ws, msg: &PoolClientMsg) {
    ws.send(Message::Text(serde_json::to_string(msg).unwrap().into()))
        .await
        .unwrap();
}

impl FakeMiner {
    pub async fn connect(
        pool: SocketAddr,
        address: &str,
        worker: &str,
    ) -> (FakeMiner, ConnectTimes) {
        let started = Instant::now();
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{pool}/ws"))
            .await
            .unwrap();
        let upgraded = Instant::now();
        send_msg(
            &mut ws,
            &PoolClientMsg::Hello {
                protocol: PROTOCOL_VERSION.into(),
                address: address.into(),
                worker: worker.into(),
                agent: "latency-bench".into(),
                reported_hps: 0,
            },
        )
        .await;
        let worker_id = match read_msg(&mut ws).await {
            Some(PoolServerMsg::Welcome { worker_id, .. }) => worker_id,
            other => panic!("expected welcome, got {other:?}"),
        };
        let welcomed = Instant::now();
        let job = loop {
            if let Some(j) = read_msg(&mut ws).await.as_ref().and_then(job_frame) {
                break j;
            }
        };
        let got_job = Instant::now();
        (
            FakeMiner { ws, worker_id, job },
            ConnectTimes {
                upgrade: upgraded - started,
                hello_to_welcome: welcomed - upgraded,
                welcome_to_job: got_job - welcomed,
                total: got_job - started,
            },
        )
    }

    pub async fn submit(&mut self, req_id: u64, job_id: &str, nonce: u64) -> PoolServerMsg {
        send_msg(
            &mut self.ws,
            &PoolClientMsg::Submit {
                req_id,
                job_id: job_id.into(),
                nonce,
                hash_hex: String::new(),
                reported_hps: 0,
            },
        )
        .await;
        loop {
            let msg = read_msg(&mut self.ws).await.expect("pool closed");
            if let Some(j) = job_frame(&msg) {
                self.job = j;
                continue;
            }
            if matches!(msg, PoolServerMsg::ShareAck { .. }) {
                return msg;
            }
        }
    }

    pub async fn next_job(&mut self) -> JobFrame {
        loop {
            let msg = read_msg(&mut self.ws).await.expect("pool closed");
            if let Some(j) = job_frame(&msg) {
                self.job = j.clone();
                return j;
            }
        }
    }
}

pub fn percentile(sorted: &[Duration], p: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

pub fn load_avg() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| s.split_whitespace().next().map(str::to_owned))
        .unwrap_or_default()
}

pub fn rss_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse::<f64>().ok())
        })
        .map(|kb| kb / 1024.0)
        .unwrap_or(0.0)
}

pub fn fmt_ms(d: Duration) -> String {
    let ms = d.as_secs_f64() * 1000.0;
    if ms >= 100.0 {
        format!("{ms:.0}")
    } else if ms >= 1.0 {
        format!("{ms:.2}")
    } else {
        format!("{ms:.3}")
    }
}

pub fn row(label: &str, samples: &mut [Duration]) -> String {
    samples.sort();
    format!(
        "| {label} | {} | {} | {} | {} | {} |",
        samples.len(),
        fmt_ms(percentile(samples, 0.5)),
        fmt_ms(percentile(samples, 0.95)),
        fmt_ms(percentile(samples, 0.99)),
        load_avg()
    )
}

pub const TABLE_HEAD: &str =
    "| measurement | samples | p50 ms | p95 ms | p99 ms | load |\n|---|---|---|---|---|---|";

pub const LOG_CHURN_BYTES_PER_DAY_RUN_1: u64 = 0;
pub const LOG_CHURN_BYTES_PER_DAY_RUN_2: u64 = 0;
pub const LOG_CHURN_BYTES_PER_DAY_RUN_3: u64 = 0;
pub const CHURN_SPREAD_WINDOW_SECS: u64 = 600;
pub const CHURN_SPREAD_RUNS: u64 = 3;
pub const SPREAD_RATIO: f64 = 1.5;
