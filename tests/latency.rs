mod support;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use scruple::chain::ChainState;
use scruple::p2p::{NodeContext, NodeContextConfig};
use scruple::params::{Network, NetworkParams};
use scruple::pool::{PoolClientMsg, PoolServerMsg};
use scruple::pow::{RandomXEngine, RandomXMiner, RandomXMode, U256};
use scruple::types::BlockHeader;
use scrupool::coordinator::{ShareStageTimes, PoolCoordinator};
use scrupool::ledger::PoolLedger;
use scrupool::logging;
use support::*;
use tokio::sync::mpsc;

fn print_table(title: &str, rows: &[String]) {
    println!("\n### {title}\n\n{TABLE_HEAD}");
    for r in rows {
        println!("{r}");
    }
}

async fn spawn_reader(
    mut miner: FakeMiner,
    tx: mpsc::UnboundedSender<(usize, String, Instant)>,
    idx: usize,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(msg) = read_msg(&mut miner.ws).await {
            if let Some(j) = job_frame(&msg) {
                let _ = tx.send((idx, j.job_id, Instant::now()));
            }
        }
    })
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn bench_template_fanout_and_accept() {
    let poll_ms = std::env::var("BENCH_TEMPLATE_POLL_MS").unwrap_or_else(|_| "25".into());
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("lat_tpl");
    let pool = start_pool(pool_config(&node.addr, &dir, &["--template-poll-ms", &poll_ms])).await;
    let poll = pool.coord.config.template_poll_interval().max(Duration::from_millis(25));
    let poller = tokio::spawn(Arc::clone(&pool.coord).run_template_poller());
    let address = devnet_address();

    let mut tip_rows = Vec::new();
    let mut accept_rows = Vec::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut readers = Vec::new();
    let mut connected = 0usize;
    let rss_before = rss_mb();

    for (n, rounds) in [(1usize, 20usize), (10, 20), (100, 10), (1000, 5)] {
        while connected < n {
            let (m, _) = FakeMiner::connect(pool.addr, &address, &format!("w{connected}")).await;
            readers.push(spawn_reader(m, tx.clone(), connected).await);
            connected += 1;
        }
        while rx.try_recv().is_ok() {}
        if n == 1000 {
            println!(
                "rss with {n} miners connected (both ends in one process): {:.0} MB, {:.1} kB per miner",
                rss_mb(),
                (rss_mb() - rss_before) * 1024.0 / n as f64
            );
        }

        let mut tip_to_template = Vec::new();
        let mut template_to_first = Vec::new();
        let mut tip_to_each = Vec::new();
        let mut tip_to_last = Vec::new();
        for _ in 0..rounds {
            let phase = Duration::from_micros(rand::random::<u64>() % poll.as_micros() as u64);
            tokio::time::sleep(phase).await;
            let t0 = node.advance_tip();
            let job_prefix = format!("j{}-", node.state.lock().unwrap().height);
            let mut seen = vec![false; n];
            let mut got = 0usize;
            let mut first: Option<Instant> = None;
            while got < n {
                let (idx, job_id, at) = rx.recv().await.unwrap();
                if idx >= n || seen[idx] || !job_id.starts_with(&job_prefix) {
                    continue;
                }
                seen[idx] = true;
                got += 1;
                first.get_or_insert(at);
                tip_to_each.push(at - t0);
                if got == n {
                    tip_to_last.push(at - t0);
                }
            }
            let served = node.state.lock().unwrap().last_template_at.unwrap();
            tip_to_template.push(served - t0);
            template_to_first.push(first.unwrap() - served);
        }
        tip_rows.push(row(&format!("{n} miners: tip change to node served template (poll wait + info RPC)"), &mut tip_to_template));
        tip_rows.push(row(&format!("{n} miners: template served to first miner holding job"), &mut template_to_first));
        tip_rows.push(row(&format!("{n} miners: tip change to each miner holding job"), &mut tip_to_each));
        tip_rows.push(row(&format!("{n} miners: tip change to last miner holding job"), &mut tip_to_last));

        if [1usize, 100, 1000].contains(&n) {
            let mut up = Vec::new();
            let mut hello = Vec::new();
            let mut job = Vec::new();
            let mut total = Vec::new();
            let mut reconnect = Vec::new();
            for i in 0..30 {
                let (m, t) = FakeMiner::connect(pool.addr, &address, &format!("probe{i}")).await;
                up.push(t.upgrade);
                hello.push(t.hello_to_welcome);
                job.push(t.welcome_to_job);
                total.push(t.total);
                drop(m);
                let (m2, t2) = FakeMiner::connect(pool.addr, &address, &format!("probe{i}")).await;
                reconnect.push(t2.total);
                drop(m2);
            }
            accept_rows.push(row(&format!("{n} connected: TCP connect and websocket upgrade"), &mut up));
            accept_rows.push(row(&format!("{n} connected: hello sent to welcome received (parse, address check, register)"), &mut hello));
            accept_rows.push(row(&format!("{n} connected: welcome to first job received (job build and send)"), &mut job));
            accept_rows.push(row(&format!("{n} connected: connect to first job, total"), &mut total));
            accept_rows.push(row(&format!("{n} connected: reconnect same address and worker to first job"), &mut reconnect));
        }
    }
    println!("template poll interval {poll:?}, info calls {}", node.info_calls());
    print_table("Template distribution", &tip_rows);
    print_table("Accept to first job", &accept_rows);
    poller.abort();
    pool.server.abort();
    for r in readers {
        r.abort();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

async fn share_stage_round(coord: &Arc<PoolCoordinator>, address: &str, concurrency: usize, per_task: usize) -> Vec<ShareStageTimes> {
    let mut tasks = Vec::new();
    for t in 0..concurrency {
        let coord = Arc::clone(coord);
        let address = address.to_owned();
        tasks.push(tokio::spawn(async move {
            let mut out = Vec::new();
            let mut worker = coord.register_worker(address.clone(), format!("s{t}"), "bench".into(), 0);
            let mut registered = Instant::now();
            let mut i = 0u64;
            while out.len() < per_task {
                if registered.elapsed() > Duration::from_millis(1500) {
                    coord.unregister_worker(&worker.worker_id);
                    worker = coord.register_worker(address.clone(), format!("s{t}"), "bench".into(), 0);
                    registered = Instant::now();
                    i = 0;
                }
                let job = coord.current_job().unwrap();
                let (ns, _) = worker.nonce_range();
                let mut times = ShareStageTimes::default();
                let o = coord
                    .submit_share_timed(&worker.worker_id, &job.job_id, ns + i, 0, &mut times)
                    .await;
                i += 1;
                assert!(o.accepted, "share rejected: {:?}", o.reason);
                out.push(times);
            }
            coord.unregister_worker(&worker.worker_id);
            out
        }));
    }
    let mut all = Vec::new();
    for t in tasks {
        all.extend(t.await.unwrap());
    }
    all
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn bench_share_submission() {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("lat_share");
    let pool = start_pool(pool_config(
        &node.addr,
        &dir,
        &["--initial-share-diff", "1", "--min-share-diff", "1"],
    ))
    .await;
    let address = devnet_address();
    let warm_started = Instant::now();
    share_stage_round(&pool.coord, &address, 1, 1).await;
    println!("first share on a fresh seed (RandomX light cache init): {} ms", fmt_ms(warm_started.elapsed()));

    let mut rows = Vec::new();
    for (c, per_task) in [(1usize, 60usize), (4, 30), (16, 12)] {
        let warm_started = Instant::now();
        share_stage_round(&pool.coord, &address, c, 1).await;
        println!("{c} submitters: warm up round (new verifier engines build their light cache) {} ms", fmt_ms(warm_started.elapsed()));
        let all = share_stage_round(&pool.coord, &address, c, per_task).await;
        let pick = |f: fn(&ShareStageTimes) -> Duration| -> Vec<Duration> { all.iter().map(f).collect() };
        rows.push(row(&format!("{c} submitters: coordinator state lock wait"), &mut pick(|t| t.state_lock_wait)));
        rows.push(row(&format!("{c} submitters: verifier pool wait"), &mut pick(|t| t.verify_permit_wait)));
        rows.push(row(&format!("{c} submitters: RandomX light hash"), &mut pick(|t| t.randomx_hash)));
        rows.push(row(&format!("{c} submitters: ledger commit"), &mut pick(|t| t.ledger_commit)));
        rows.push(row(&format!("{c} submitters: coordinator total"), &mut pick(|t| t.total)));
        let wall: Duration = all.iter().map(|t| t.total).sum();
        println!("{c} submitters: {} shares, mean coordinator time {} ms", all.len(), fmt_ms(wall / all.len() as u32));
    }

    for (c, per_task) in [(1usize, 60usize), (4, 30), (16, 12)] {
        let mut tasks = Vec::new();
        for t in 0..c {
            let addr = pool.addr;
            let address = address.clone();
            tasks.push(tokio::spawn(async move {
                let mut out = Vec::new();
                let mut req = 0u64;
                while out.len() < per_task {
                    let (mut m, _) = FakeMiner::connect(addr, &address, &format!("e{t}")).await;
                    let opened = Instant::now();
                    let mut i = 0;
                    while out.len() < per_task && opened.elapsed() < Duration::from_millis(1500) {
                        let job = m.job.clone();
                        req += 1;
                        let sent = Instant::now();
                        let ack = m.submit(req, &job.job_id, job.nonce_start + i).await;
                        out.push(sent.elapsed());
                        i += 1;
                        match ack {
                            PoolServerMsg::ShareAck { accepted: true, .. } => {}
                            other => panic!("share not accepted: {other:?}"),
                        }
                    }
                }
                out
            }));
        }
        let mut all = Vec::new();
        for t in tasks {
            all.extend(t.await.unwrap());
        }
        rows.push(row(&format!("{c} submitters: websocket submit sent to ack received"), &mut all));
    }

    let ledger = PoolLedger::open(&dir.join("isolated.redb")).unwrap();
    let mut commits = Vec::new();
    for i in 0..200u64 {
        let s = Instant::now();
        ledger
            .record_accepted_share(&address, "w", "bench", 1, 1, 1, 1_700_000_000 + i, 200_000)
            .unwrap();
        commits.push(s.elapsed());
    }
    rows.push(row("ledger record_accepted_share alone, sequential", &mut commits));

    for (name, durability) in [
        ("Immediate", redb::Durability::Immediate),
        ("Eventual", redb::Durability::Eventual),
        ("None", redb::Durability::None),
    ] {
        const T: redb::TableDefinition<u64, &[u8]> = redb::TableDefinition::new("t");
        let db = redb::Database::create(dir.join(format!("durability_{name}.redb"))).unwrap();
        let payload = vec![7u8; 200];
        let mut v = Vec::new();
        for i in 0..200u64 {
            let s = Instant::now();
            let mut tx = db.begin_write().unwrap();
            tx.set_durability(durability);
            tx.open_table(T).unwrap().insert(i, payload.as_slice()).unwrap();
            tx.commit().unwrap();
            v.push(s.elapsed());
        }
        rows.push(row(&format!("redb commit of one 200 byte row, Durability::{name}"), &mut v));
    }

    let submit = serde_json::to_string(&PoolClientMsg::Submit {
        req_id: 7,
        job_id: "j123-45".into(),
        nonce: 1 << 41,
        hash_hex: hex::encode([0xabu8; 32]),
        reported_hps: 1234,
    })
    .unwrap();
    let mut parse = Vec::new();
    for _ in 0..2000 {
        let s = Instant::now();
        let m: PoolClientMsg = serde_json::from_str(&submit).unwrap();
        std::hint::black_box(m);
        parse.push(s.elapsed());
    }
    rows.push(row("parse one submit message", &mut parse));
    let job = pool.coord.current_job().unwrap();
    let mut build = Vec::new();
    for _ in 0..2000 {
        let s = Instant::now();
        let msg = PoolServerMsg::Job {
            job_id: job.job_id.clone(),
            height: job.height,
            header_hex: hex::encode(job.block.header.to_bytes()),
            seed_hash: hex::encode(job.seed),
            network_target_bits: Some(job.block.header.target_bits),
            share_target_hex: hex::encode(
                scruple::pow::effective_share_target(8192, job.block.header.target_bits)
                    .unwrap()
                    .to_be_bytes(),
            ),
            share_difficulty: 8192,
            nonce_start: 1 << 40,
            nonce_end: (2 << 40) - 1,
            clean_jobs: true,
        };
        std::hint::black_box(serde_json::to_string(&msg).unwrap());
        build.push(s.elapsed());
    }
    rows.push(row("build and serialize one job message", &mut build));
    print_table("Share submission", &rows);
    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn bench_block_found() {
    let node = FakeNode::start(EASY_BITS).await;
    let dir = temp_dir("lat_block");
    let pool = start_pool(pool_config(
        &node.addr,
        &dir,
        &["--initial-share-diff", "1", "--min-share-diff", "1"],
    ))
    .await;
    let address = devnet_address();
    let mut until_submit = Vec::new();
    let mut submit_rpc = Vec::new();
    let mut total = Vec::new();
    let mut blocks = 0;
    let mut nonce = 0u64;
    let mut worker = pool.coord.register_worker(address.clone(), "b".into(), "bench".into(), 0);
    let mut registered = Instant::now();
    let mut warm = true;
    while blocks < 12 {
        if registered.elapsed() > Duration::from_millis(1500) {
            pool.coord.unregister_worker(&worker.worker_id);
            worker = pool.coord.register_worker(address.clone(), "b".into(), "bench".into(), 0);
            registered = Instant::now();
            nonce = 0;
        }
        let job = pool.coord.current_job().unwrap();
        let (ns, _) = worker.nonce_range();
        let mut times = ShareStageTimes::default();
        let o = pool
            .coord
            .submit_share_timed(&worker.worker_id, &job.job_id, ns + nonce, 0, &mut times)
            .await;
        nonce += 1;
        if o.block_found {
            if warm {
                warm = false;
                continue;
            }
            blocks += 1;
            until_submit.push(times.until_block_submit.unwrap());
            submit_rpc.push(times.block_submit_rpc);
            total.push(times.total);
        }
    }
    let rows = vec![
        row("share received to submit_block sent", &mut until_submit),
        row("submit_block RPC to the fake node", &mut submit_rpc),
        row("share received to ack ready on a block (incl. found block record, address rotation, new template)", &mut total),
    ];
    print_table("Block found", &rows);
    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn bench_node_rpc() {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("lat_rpc");
    let coord = PoolCoordinator::open(pool_config(&node.addr, &dir.join("fake"), &[])).unwrap();
    let mut rows = Vec::new();
    let mut fake = Vec::new();
    for _ in 0..300 {
        let s = Instant::now();
        coord.node_rpc_call("info", serde_json::json!({})).await.unwrap();
        fake.push(s.elapsed());
    }
    rows.push(row("info via node_rpc_call, fake node, new TCP connection per call", &mut fake));

    let node_dir = dir.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let ctx = NodeContext::new_with_config(
        ChainState::new_in_memory(NetworkParams::for_network(Network::Devnet)),
        NodeContextConfig {
            listen_addr: "127.0.0.1:0".into(),
            initial_peers: Vec::new(),
            external_addr: None,
            dns_seeds: Vec::new(),
            peers_file: None,
            max_inbound: None,
            no_announce: true,
            seed_mode: false,
        },
    );
    let (rpc_addr, _) = scruple::rpc::start_rpc_with_addr(Arc::clone(&ctx), "127.0.0.1:0", &node_dir).unwrap();
    let mut real_cfg = pool_config(&rpc_addr.to_string(), &dir.join("real"), &[]);
    real_cfg.rpc_cookie = Some(node_dir.join(".cookie"));
    let real = PoolCoordinator::open(real_cfg).unwrap();
    for (method, params, samples) in [
        ("info", serde_json::json!({}), 200usize),
        ("get_block_template", serde_json::json!({ "address": real.current_mining_address() }), 100),
    ] {
        let mut v = Vec::new();
        for _ in 0..samples {
            let s = Instant::now();
            real.node_rpc_call(method, params.clone()).await.unwrap();
            v.push(s.elapsed());
        }
        rows.push(row(&format!("{method} via node_rpc_call, in process scruple devnet node"), &mut v));
    }
    print_table("Node RPC", &rows);
    ctx.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

fn process_cpu() -> Duration {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let after = stat.rsplit(')').next().unwrap_or("");
    let f: Vec<&str> = after.split_whitespace().collect();
    let ticks: u64 = f.get(11).and_then(|v| v.parse().ok()).unwrap_or(0)
        + f.get(12).and_then(|v| v.parse().ok()).unwrap_or(0);
    Duration::from_millis(ticks * 10)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn bench_template_real_node() {
    let dir = temp_dir("lat_real");
    let node_dir = dir.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let ctx = NodeContext::new_with_config(
        ChainState::new_in_memory(NetworkParams::for_network(Network::Devnet)),
        NodeContextConfig {
            listen_addr: "127.0.0.1:0".into(),
            initial_peers: Vec::new(),
            external_addr: None,
            dns_seeds: Vec::new(),
            peers_file: None,
            max_inbound: None,
            no_announce: true,
            seed_mode: false,
        },
    );
    let (rpc_addr, _) = scruple::rpc::start_rpc_with_addr(Arc::clone(&ctx), "127.0.0.1:0", &node_dir).unwrap();
    let mut cfg = pool_config(&rpc_addr.to_string(), &dir.join("pool"), &[]);
    cfg.rpc_cookie = Some(node_dir.join(".cookie"));
    let pool = start_pool(cfg).await;
    let poll = pool.coord.config.template_poll_interval();

    let cpu_window = Duration::from_secs(10);
    let idle_cpu_start = process_cpu();
    tokio::time::sleep(cpu_window).await;
    let idle_cpu = process_cpu() - idle_cpu_start;
    let poller = tokio::spawn(Arc::clone(&pool.coord).run_template_poller());
    let poll_cpu_start = process_cpu();
    tokio::time::sleep(cpu_window).await;
    let poll_cpu = process_cpu() - poll_cpu_start;
    println!(
        "poll interval {poll:?}: pool and node CPU over {cpu_window:?}: idle {idle_cpu:?}, polling {poll_cpu:?}, so polling costs {:.2} percent of one core",
        (poll_cpu.as_secs_f64() - idle_cpu.as_secs_f64()).max(0.0) / cpu_window.as_secs_f64() * 100.0
    );

    let address = devnet_address();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut readers = Vec::new();
    let mut rows = Vec::new();
    let mut connected = 0usize;
    for (n, rounds) in [(1usize, 6usize), (100, 4)] {
        while connected < n {
            let (m, _) = FakeMiner::connect(pool.addr, &address, &format!("w{connected}")).await;
            readers.push(spawn_reader(m, tx.clone(), connected).await);
            connected += 1;
        }
        let mut tip_to_last = Vec::new();
        let mut tip_to_each = Vec::new();
        for _ in 0..rounds {
            let phase = Duration::from_micros(rand::random::<u64>() % poll.as_micros().max(1) as u64);
            tokio::time::sleep(phase).await;
            let ctx_m = Arc::clone(&ctx);
            let (height, t0) = tokio::task::spawn_blocking(move || {
                let (mut block, seed, h) = ctx_m
                    .chain
                    .lock()
                    .unwrap()
                    .try_build_block_template_to(1, [0x99; 32])
                    .unwrap();
                let mut miner = RandomXMiner::new(RandomXMode::Light);
                let cancel = Arc::new(AtomicBool::new(false));
                let found = miner
                    .mine_header(seed, block.header.clone(), 16, cancel, Arc::new(AtomicU64::new(0)))
                    .unwrap()
                    .unwrap();
                block.header = found.0;
                ctx_m.submit_local_block(block).unwrap();
                (h, Instant::now())
            })
            .await
            .unwrap();
            let prefix = format!("j{}-", height + 1);
            let mut seen = vec![false; n];
            let mut got = 0;
            while got < n {
                let (idx, job_id, at) = rx.recv().await.unwrap();
                if idx >= n || seen[idx] || !job_id.starts_with(&prefix) {
                    continue;
                }
                seen[idx] = true;
                got += 1;
                tip_to_each.push(at.saturating_duration_since(t0));
                if got == n {
                    tip_to_last.push(at.saturating_duration_since(t0));
                }
            }
        }
        rows.push(row(&format!("real devnet node, {n} miners: block connected on node to each miner holding job"), &mut tip_to_each));
        rows.push(row(&format!("real devnet node, {n} miners: block connected on node to last miner holding job"), &mut tip_to_last));
    }
    print_table("Template distribution against a real devnet node", &rows);
    poller.abort();
    pool.server.abort();
    for r in readers {
        r.abort();
    }
    ctx.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn bench_poll_rate_fast_node() {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("lat_pollrate");
    let poll_ms = std::env::var("BENCH_TEMPLATE_POLL_MS").unwrap_or_else(|_| "0".into());
    let pool = start_pool(pool_config(&node.addr, &dir, &["--template-poll-ms", &poll_ms])).await;
    let window = Duration::from_secs(5);
    let idle_start = process_cpu();
    tokio::time::sleep(window).await;
    let idle = process_cpu() - idle_start;
    let calls_before = node.info_calls();
    let poller = tokio::spawn(Arc::clone(&pool.coord).run_template_poller());
    let cpu_start = process_cpu();
    tokio::time::sleep(window).await;
    let busy = process_cpu() - cpu_start;
    let calls = node.info_calls() - calls_before;
    poller.abort();
    let time_wait = std::fs::read_to_string("/proc/net/tcp")
        .unwrap_or_default()
        .lines()
        .filter(|l| l.split_whitespace().nth(3) == Some("06"))
        .count();
    println!(
        "fake node info in 0.05 ms, --template-poll-ms {poll_ms}: {:.0} info calls per second, pool and fake node CPU {:.1} percent of one core (idle {:.1}), host TIME_WAIT sockets after {window:?}: {time_wait}",
        calls as f64 / window.as_secs_f64(),
        busy.as_secs_f64() / window.as_secs_f64() * 100.0,
        idle.as_secs_f64() / window.as_secs_f64() * 100.0,
    );
    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

fn sample_header(seed_byte: u8) -> BlockHeader {
    BlockHeader {
        version: 1,
        prev_hash: [seed_byte; 32],
        merkle_root: [3u8; 32],
        timestamp: 1_700_000_000,
        target_bits: HARD_BITS,
        nonce: 0,
    }
}

fn throughput(mode: RandomXMode, miner: &mut RandomXMiner, seed: [u8; 32], threads: usize, window: Duration) -> f64 {
    let cancel = Arc::new(AtomicBool::new(false));
    let counter = Arc::new(AtomicU64::new(0));
    let (tx, _rx) = std::sync::mpsc::channel();
    let c = Arc::clone(&cancel);
    let stopper = std::thread::spawn(move || {
        let deadline = Instant::now() + window;
        while Instant::now() < deadline {
            std::thread::park_timeout(deadline - Instant::now());
        }
        c.store(true, Ordering::Release);
    });
    let started = Instant::now();
    miner
        .mine_pool_range(seed, sample_header(9), 0, u64::MAX, U256::from_u64(0), threads, cancel, Arc::clone(&counter), None, tx)
        .unwrap();
    let secs = started.elapsed().as_secs_f64();
    stopper.join().unwrap();
    let _ = mode;
    counter.load(Ordering::Relaxed) as f64 / secs
}

#[test]
#[ignore]
fn bench_randomx_modes() {
    let seed = [0x42u8; 32];
    let mut rows = Vec::new();
    let rss0 = rss_mb();
    let mut engine = RandomXEngine::new();
    let s = Instant::now();
    engine.hash_header(seed, &sample_header(1)).unwrap();
    let engine_init = s.elapsed();
    let rss_engine = rss_mb();
    let mut v = Vec::new();
    for n in 0..200u64 {
        let mut h = sample_header(1);
        h.nonce = n;
        let s = Instant::now();
        engine.hash_header(seed, &h).unwrap();
        v.push(s.elapsed());
    }
    rows.push(row("RandomXEngine light hash_header (the pool today, VM reused)", &mut v));

    let mut light = RandomXMiner::new(RandomXMode::Light);
    let mut v = Vec::new();
    for n in 0..100u64 {
        let mut h = sample_header(1);
        h.nonce = n;
        let s = Instant::now();
        light.hash_header(seed, &h).unwrap();
        v.push(s.elapsed());
    }
    rows.push(row("RandomXMiner light hash_header (new VM per call)", &mut v));

    let light_tp: Vec<(usize, f64)> = [1usize, 4, 16]
        .iter()
        .map(|&t| (t, throughput(RandomXMode::Light, &mut light, seed, t, Duration::from_secs(4))))
        .collect();
    drop(light);

    let rss_before_full = rss_mb();
    let mut full = RandomXMiner::new(RandomXMode::FullMemory);
    let s = Instant::now();
    full.ensure_seed(seed).unwrap();
    let dataset_init = s.elapsed();
    let rss_full = rss_mb();
    let mut v = Vec::new();
    for n in 0..100u64 {
        let mut h = sample_header(1);
        h.nonce = n;
        let s = Instant::now();
        full.hash_header(seed, &h).unwrap();
        v.push(s.elapsed());
    }
    rows.push(row("RandomXMiner full memory hash_header (new VM per call)", &mut v));
    let full_tp: Vec<(usize, f64)> = [1usize, 4, 16]
        .iter()
        .map(|&t| (t, throughput(RandomXMode::FullMemory, &mut full, seed, t, Duration::from_secs(4))))
        .collect();
    print_table("RandomX verification", &rows);
    println!("\nRandomXEngine first hash on a new seed (light cache init): {} ms, RSS +{:.0} MB", fmt_ms(engine_init), rss_engine - rss0);
    println!("FullMemory dataset init: {} ms, RSS +{:.0} MB, large pages {}", fmt_ms(dataset_init), rss_full - rss_before_full, full.using_large_pages());
    println!("\n| threads | light hashes/s | full memory hashes/s | load |\n|---|---|---|---|");
    for ((t, l), (_, f)) in light_tp.iter().zip(full_tp.iter()) {
        println!("| {t} | {l:.0} | {f:.0} | {} |", load_avg());
    }
}

fn concurrent_hashes_per_sec<F>(threads: usize, window: Duration, hash: F) -> f64
where
    F: Fn(usize, u64) + Send + Sync + 'static,
{
    let hash = Arc::new(hash);
    let stop = Arc::new(AtomicBool::new(false));
    let total = Arc::new(AtomicU64::new(0));
    let started = Instant::now();
    let workers: Vec<_> = (0..threads)
        .map(|t| {
            let hash = Arc::clone(&hash);
            let stop = Arc::clone(&stop);
            let total = Arc::clone(&total);
            std::thread::spawn(move || {
                let mut n = 0u64;
                while !stop.load(Ordering::Acquire) {
                    hash(t, n);
                    n += 1;
                }
                total.fetch_add(n, Ordering::Relaxed);
            })
        })
        .collect();
    std::thread::sleep(window);
    stop.store(true, Ordering::Release);
    for w in workers {
        w.join().unwrap();
    }
    total.load(Ordering::Relaxed) as f64 / started.elapsed().as_secs_f64()
}

#[test]
#[ignore]
fn bench_verifier_engine_pool_vs_shared_verifier() {
    let seed = [0x42u8; 32];
    let window = Duration::from_secs(4);
    let header_for = |n: u64| {
        let mut h = sample_header(1);
        h.nonce = n;
        h
    };
    println!("\n| submitters | engine pool hashes/s | engine pool RSS MB | shared verifier hashes/s | shared verifier RSS MB |\n|---|---|---|---|---|");
    for threads in [1usize, 4, 16] {
        let rss0 = rss_mb();
        let engines: Arc<Vec<std::sync::Mutex<RandomXEngine>>> =
            Arc::new((0..threads).map(|_| std::sync::Mutex::new(RandomXEngine::new())).collect());
        for e in engines.iter() {
            e.lock().unwrap().hash_header(seed, &header_for(0)).unwrap();
        }
        let pool_rss = rss_mb() - rss0;
        let e2 = Arc::clone(&engines);
        let pool_rate = concurrent_hashes_per_sec(threads, window, move |t, n| {
            e2[t].lock().unwrap().hash_header(seed, &header_for(n)).unwrap();
        });
        drop(engines);

        let rss1 = rss_mb();
        let shared = Arc::new(scruple::pow::SharedVerifier::new());
        shared.hash_header(seed, &header_for(0)).unwrap();
        let s2 = Arc::clone(&shared);
        let shared_rate = concurrent_hashes_per_sec(threads, window, move |_, n| {
            s2.hash_header(seed, &header_for(n)).unwrap();
        });
        let shared_rss = rss_mb() - rss1;
        println!("| {threads} | {pool_rate:.0} | {pool_rss:.0} | {shared_rate:.0} | {shared_rss:.0} |");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn bench_template_external_node() {
    let rpc = std::env::var("BENCH_NODE_RPC").expect("BENCH_NODE_RPC");
    let node_dir = std::path::PathBuf::from(std::env::var("BENCH_NODE_DIR").expect("BENCH_NODE_DIR"));
    let node_bin = std::env::var("BENCH_NODE_BIN").expect("BENCH_NODE_BIN");
    let dir = temp_dir("lat_ext");
    let mut cfg = pool_config(&rpc, &dir, &[]);
    cfg.rpc_cookie = Some(node_dir.join(".cookie"));
    let pool = start_pool(cfg).await;
    let poller = tokio::spawn(Arc::clone(&pool.coord).run_template_poller());
    let (mut miner, _) = FakeMiner::connect(pool.addr, &devnet_address(), "w0").await;
    let cpu_window = Duration::from_secs(10);
    let cpu_start = process_cpu();
    tokio::time::sleep(cpu_window).await;
    let idle_pool_cpu = process_cpu() - cpu_start;
    let mut samples = Vec::new();
    let tip_seen_at = Arc::new(std::sync::Mutex::new((String::new(), Instant::now())));
    let watcher = {
        let coord = Arc::clone(&pool.coord);
        let seen = Arc::clone(&tip_seen_at);
        tokio::spawn(async move {
            loop {
                if let Ok(v) = coord.node_rpc_call("info", serde_json::json!({})).await {
                    let tip = v["tip_hash"].as_str().unwrap_or("").to_owned();
                    let mut guard = seen.lock().unwrap();
                    if guard.0 != tip {
                        *guard = (tip, Instant::now());
                    }
                }
                tokio::time::sleep(Duration::from_micros(500)).await;
            }
        })
    };
    for _ in 0..8 {
        let before = miner.job.job_id.clone();
        let status = tokio::task::spawn_blocking({
            let node_bin = node_bin.clone();
            let rpc = rpc.clone();
            let node_dir = node_dir.clone();
            let to = devnet_address();
            move || {
                std::process::Command::new(node_bin)
                    .args(["mine", "--network", "devnet", "--rpc", &rpc, "--data-dir"])
                    .arg(&node_dir)
                    .args(["--to", &to, "--blocks", "1", "--threads", "2"])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
            }
        })
        .await
        .unwrap()
        .unwrap();
        assert!(status.success());
        let mut job_at = None;
        while job_at.is_none() {
            let msg = tokio::time::timeout(Duration::from_secs(5), read_msg(&mut miner.ws))
                .await
                .expect("no job within 5 s of a block")
                .expect("pool closed");
            if let Some(j) = job_frame(&msg) {
                if j.job_id != before {
                    miner.job = j;
                    job_at = Some(Instant::now());
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        let node_at = tip_seen_at.lock().unwrap().1;
        samples.push(job_at.unwrap().saturating_duration_since(node_at));
    }
    watcher.abort();
    println!(
        "pool CPU over {cpu_window:?} idle with a connected miner: {:.2} percent of one core",
        idle_pool_cpu.as_secs_f64() / cpu_window.as_secs_f64() * 100.0
    );
    let pulse = pool.coord.node_and_template_pulse();
    println!("last poll error: {:?}, last poll ms: {}", pulse.last_poll_error, pulse.last_poll_millis);
    print_table("Pool against an external node, block mined to job at miner", &[row("external node", &mut samples)]);
    poller.abort();
    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn measure_log_volume_debug() {
    measure_log_volume_for("debug").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn measure_log_volume_churn() {
    churn_bench("info", 600).await;
}

async fn measure_log_volume_for(level: &str) {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("lat_log");
    let log_file = dir.join("scrupool.log");
    std::env::set_var(logging::LOG_FILE_ENV, &log_file);
    std::env::set_var(logging::LOG_LEVEL_ENV, level);
    logging::init_with(None, Some(log_file.clone()), logging::DEFAULT_LOG_FREE_SHARE);

    let address = devnet_address();
    let pool = start_pool(pool_config(&node.addr, &dir, &["--template-poll-ms", "1000"])).await;
    let poller = tokio::spawn(Arc::clone(&pool.coord).run_template_poller());
    let (mut miner, _) = FakeMiner::connect(pool.addr, &address, "measure").await;
    let _job = miner.next_job().await;

    let started = Instant::now();
    let window = Duration::from_secs(600);
    let mut next_report = 60u64;
    while started.elapsed() < window {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let secs = started.elapsed().as_secs();
        if secs >= next_report {
            let bytes = std::fs::metadata(&log_file).map(|m| m.len()).unwrap_or(0);
            println!("{secs}s in, {bytes} bytes");
            next_report += 60;
        }
    }
    let bytes = std::fs::metadata(&log_file).map(|m| m.len()).unwrap_or(0);
    let minutes = started.elapsed().as_secs_f64() / 60.0;
    println!(
        "log volume with one miner connected at {level} level: {bytes} bytes over {minutes:.1} minutes = {per_minute:.0} bytes per minute, {per_day:.0} bytes per day",
        per_minute = bytes as f64 / minutes,
        per_day = bytes as f64 / minutes * 1440.0
    );
    poller.abort();
    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

pub async fn churn_bench(level: &str, window_secs: u64) -> (u64, f64) {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("lat_churn");
    let log_file = dir.join("scrupool.log");
    std::env::set_var(logging::LOG_FILE_ENV, &log_file);
    std::env::set_var(logging::LOG_LEVEL_ENV, level);
    logging::init_with(None, Some(log_file.clone()), logging::DEFAULT_LOG_FREE_SHARE);
    let pool = start_pool(pool_config(&node.addr, &dir, &["--template-poll-ms", "1000"])).await;
    let poller = tokio::spawn(Arc::clone(&pool.coord).run_template_poller());

    let miners = 50usize;
    let reconnect = Duration::from_secs(10);
    let address = devnet_address();
    let counters: Arc<Vec<AtomicU64>> = Arc::new((0..miners).map(|_| AtomicU64::new(0)).collect());
    let handles: Vec<tokio::task::JoinHandle<()>> = {
        let mut handles = Vec::new();
        for i in 0..miners {
            let addr = pool.addr;
            let worker = format!("churn{i}");
            let address = address.clone();
            let counter = Arc::clone(&counters);
            let index = i;
            handles.push(tokio::spawn(async move {
                loop {
                    let (mut miner, _) = FakeMiner::connect(addr, &address, &worker).await;
                    let _job = miner.next_job().await;
                    tokio::time::sleep(reconnect).await;
                    drop(miner);
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    counter[index].fetch_add(1, Ordering::Relaxed);
                }
            }));
        }
        handles
    };

    let started = Instant::now();
    let window = Duration::from_secs(window_secs);
    let mut next_report = 60u64;
    while started.elapsed() < window {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let secs = started.elapsed().as_secs();
        if secs >= next_report {
            let bytes = std::fs::metadata(&log_file).map(|m| m.len()).unwrap_or(0);
            println!("{secs}s in, {bytes} bytes file, {} stdout bytes", journalctl_unit_bytes());
            next_report += 60;
        }
    }
    let reconnects = reconnects_of(&counters);
    let minutes = started.elapsed().as_secs_f64() / 60.0;
    let stdout_bytes = journalctl_unit_bytes();
    let per_minute = stdout_bytes as f64 / minutes;
    let per_day = per_minute * 1440.0;
    println!(
        "log volume with {miners} miners reconnecting every {reconnect:?} at {level} level: {stdout_bytes} stdout bytes over {minutes:.1} minutes and {reconnects} reconnects = {per_minute:.0} bytes per minute, {per_day:.0} bytes per day, {per_reconnect:.0} bytes per reconnect",
        per_reconnect = stdout_bytes as f64 / reconnects.max(1) as f64
    );
    poller.abort();
    for h in handles {
        h.abort();
    }
    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
    (stdout_bytes, per_day)
}

fn journalctl_unit_bytes() -> u64 {
    let Ok(output) = std::process::Command::new("journalctl")
        .args(["--user", "-u", "ib-sp2776-churn", "--no-pager", "-o", "short-iso"])
        .output()
    else {
        return 0;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() as u64 + 1)
        .sum()
}

fn reconnects_of(counters: &[AtomicU64]) -> u64 {
    counters.iter().map(|c| c.load(Ordering::Relaxed)).sum()
}

#[test]
#[ignore]
fn churn_log_volume_stays_within_its_observed_spread() {
    let observed = [
        LOG_CHURN_BYTES_PER_DAY_RUN_1,
        LOG_CHURN_BYTES_PER_DAY_RUN_2,
        LOG_CHURN_BYTES_PER_DAY_RUN_3,
    ];
    println!("observed churn bytes per day: {observed:?}");
    let results = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async move {
            let mut results = Vec::new();
            for run in 1..=CHURN_SPREAD_RUNS {
                let (bytes, per_day) = churn_bench("info", CHURN_SPREAD_WINDOW_SECS).await;
                println!("run {run}: {bytes} stdout bytes, {per_day:.0} bytes per day");
                results.push(per_day);
            }
            results
        });
    let mut sorted = results.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = sorted[sorted.len() / 2];
    for (i, value) in results.iter().enumerate() {
        let ratio = value / median;
        println!("run {}: {ratio:.2} times the median", i + 1);
        assert!(
            ratio <= SPREAD_RATIO,
            "run {} at {value:.0} bytes per day is more than {SPREAD_RATIO} times the median {median:.0}",
            i + 1
        );
    }
}

