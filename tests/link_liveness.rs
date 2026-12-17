mod support;

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use scruple::pool::PoolClientMsg;
use support::link::{soak, LinkMode, LinkProxy};
use support::*;
use tokio_tungstenite::tungstenite::Message;

const KEEPALIVE_SECS: u64 = 1;
const MISSED_KEEPALIVES: u32 = 2;

fn link_args() -> Vec<String> {
    vec![
        "--keepalive-secs".into(),
        KEEPALIVE_SECS.to_string(),
        "--missed-keepalives".into(),
        MISSED_KEEPALIVES.to_string(),
        "--verify-threads".into(),
        "1".into(),
    ]
}

fn derived_limit() -> Duration {
    Duration::from_secs(KEEPALIVE_SECS) * MISSED_KEEPALIVES
}

async fn pool_on_fake_node(tag: &str) -> (FakeNode, Pool) {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir(tag);
    let args = link_args();
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let pool = start_pool(pool_config(&node.addr, &dir, &refs)).await;
    (node, pool)
}

fn disconnects(pool: &Pool) -> Vec<(&'static str, u64)> {
    pool.coord
        .metrics
        .snapshot()
        .disconnects_by_reason
        .into_iter()
        .filter(|r| r.count > 0)
        .map(|r| (r.reason, r.count))
        .collect()
}

fn client_ping() -> Message {
    let ping = PoolClientMsg::Ping {
        ts: 1,
        reported_hps: 1000,
    };
    Message::Text(serde_json::to_string(&ping).unwrap().into())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trickling_link_slower_than_one_frame_per_limit_stays_connected() {
    let (_node, pool) = pool_on_fake_node("trickle").await;
    let gap = Duration::from_millis(80);
    let proxy = LinkProxy::start(pool.addr, gap).await;
    let address = devnet_address();
    let (miner, _) = FakeMiner::connect(proxy.addr, &address, "trickle").await;
    let frame_bytes = client_ping().len() as u32 + 6;
    assert!(
        gap * frame_bytes > derived_limit(),
        "one client frame must take longer than the limit to cross the link"
    );
    proxy.set_mode(LinkMode::Trickle);

    let (mut tx, mut rx) = miner.ws.split();
    let reader = tokio::spawn(async move {
        let mut frames = 0u64;
        while let Some(Ok(_)) = rx.next().await {
            frames += 1;
        }
        frames
    });
    let writer = tokio::spawn(async move {
        loop {
            if tx.send(client_ping()).await.is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    });

    let started = Instant::now();
    while started.elapsed() < soak() {
        assert!(
            pool.coord.worker_state(&miner.worker_id).is_some(),
            "worker dropped after {:?} while bytes trickled, disconnects {:?}",
            started.elapsed(),
            disconnects(&pool)
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(disconnects(&pool).is_empty(), "{:?}", disconnects(&pool));
    assert!(proxy.to_upstream.load(std::sync::atomic::Ordering::Relaxed) > 0);
    writer.abort();
    assert!(!reader.is_finished(), "the pool closed a trickling session");
    reader.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_miner_waiting_on_a_slow_share_verify_keeps_getting_keepalives() {
    let (_node, pool) = pool_on_fake_node("verify_stall").await;
    let address = devnet_address();
    let (mut miner, _) = FakeMiner::connect(pool.addr, &address, "stalled").await;

    let held = pool.coord.verifiers().checkout().await;
    let job = miner.job.clone();
    send_msg(
        &mut miner.ws,
        &PoolClientMsg::Submit {
            req_id: 1,
            job_id: job.job_id.clone(),
            nonce: job.nonce_start,
            hash_hex: String::new(),
            reported_hps: 0,
        },
    )
    .await;
    while pool.coord.verifiers().waiting() == 0 {
        tokio::task::yield_now().await;
    }

    let hold = derived_limit() * 3;
    let started = Instant::now();
    let mut pings = 0u32;
    while started.elapsed() < hold {
        match tokio::time::timeout(Duration::from_millis(200), miner.ws.next()).await {
            Ok(Some(Ok(Message::Ping(p)))) => {
                pings += 1;
                miner.ws.send(Message::Pong(p)).await.unwrap();
            }
            Ok(Some(Ok(_))) | Err(_) => {}
            Ok(None) | Ok(Some(Err(_))) => panic!("pool closed the session during a verify stall"),
        }
    }
    drop(held);
    let expected = (hold.as_secs() / KEEPALIVE_SECS) as u32 - 1;
    assert!(
        pings >= expected,
        "the miner saw {pings} pool pings in {hold:?} of verify stall, expected at least {expected}"
    );
    assert!(disconnects(&pool).is_empty(), "{:?}", disconnects(&pool));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_live_but_silent_miner_is_kept_by_its_pong_replies() {
    let (_node, pool) = pool_on_fake_node("silent").await;
    let address = devnet_address();
    let (miner, _) = FakeMiner::connect(pool.addr, &address, "silent").await;
    let (mut tx, mut rx) = miner.ws.split();
    let ponger = tokio::spawn(async move {
        while let Some(Ok(msg)) = rx.next().await {
            if let Message::Ping(p) = msg {
                if tx.send(Message::Pong(p)).await.is_err() {
                    return;
                }
            }
        }
    });
    tokio::time::sleep(derived_limit() * 4).await;
    assert!(pool.coord.worker_state(&miner.worker_id).is_some());
    assert!(disconnects(&pool).is_empty(), "{:?}", disconnects(&pool));
    ponger.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_neither_reads_nor_writes_is_dropped_within_the_derived_limit() {
    let (_node, pool) = pool_on_fake_node("hung").await;
    let address = devnet_address();
    let (miner, _) = FakeMiner::connect(pool.addr, &address, "hung").await;
    let started = Instant::now();
    while pool.coord.worker_state(&miner.worker_id).is_some() {
        assert!(
            started.elapsed() < derived_limit() * 2 + Duration::from_secs(2),
            "hung client still registered after {:?}",
            started.elapsed()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(disconnects(&pool), vec![("idle_no_bytes", 1)]);
    drop(miner);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dead_peer_is_dropped_within_the_derived_limit() {
    if std::env::var_os("LINK_NETNS").is_none() {
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new("unshare")
            .args(["-rn"])
            .arg(exe)
            .args([
                "--exact",
                "a_dead_peer_is_dropped_within_the_derived_limit",
                "--nocapture",
            ])
            .env("LINK_NETNS", "1")
            .output()
            .expect("unshare -rn is needed to drop packets in a private network namespace");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "{text}");
        assert!(text.contains("1 passed"), "{text}");
        return;
    }
    let sh = |cmd: &str| {
        let ok = std::process::Command::new("sh")
            .args(["-c", cmd])
            .env("PATH", "/usr/sbin:/sbin:/usr/bin:/bin")
            .status()
            .unwrap()
            .success();
        assert!(ok, "{cmd}");
    };
    sh("ip link set lo up");

    let (_node, pool) = pool_on_fake_node("dead").await;
    let address = devnet_address();
    let (miner, _) = FakeMiner::connect(pool.addr, &address, "dead").await;
    let port = pool.addr.port();
    sh("nft add table inet linkdrop");
    sh("nft add chain inet linkdrop out '{ type filter hook output priority 0; }'");
    sh(&format!(
        "nft add rule inet linkdrop out tcp sport {port} drop"
    ));
    sh(&format!(
        "nft add rule inet linkdrop out tcp dport {port} drop"
    ));
    let dropped_at = Instant::now();

    while pool.coord.worker_state(&miner.worker_id).is_some() {
        assert!(
            dropped_at.elapsed() < derived_limit() + Duration::from_secs(2),
            "dead peer still registered after {:?}",
            dropped_at.elapsed()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let took = dropped_at.elapsed();
    assert!(
        took >= derived_limit() - Duration::from_millis(100),
        "dropped too early: {took:?}"
    );
    assert_eq!(disconnects(&pool), vec![("idle_no_bytes", 1)]);
    drop(miner);
}
