mod support;

use scruple::pool::{PoolClientMsg, PoolServerMsg};
use support::*;

#[tokio::test(flavor = "multi_thread")]
async fn lagging_miner_gets_the_latest_job_exactly_once() {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("lagging");
    let pool = start_pool(pool_config(
        &node.addr,
        &dir,
        &["--verify-threads", "1", "--initial-share-diff", "1", "--min-share-diff", "1"],
    ))
    .await;
    let address = devnet_address();
    let (mut miner, _) = FakeMiner::connect(pool.addr, &address, "slow").await;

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

    for i in 0..100 {
        if i % 10 == 0 {
            node.advance_tip();
        }
        pool.coord.refresh_template(true).await.unwrap();
    }
    let latest = pool.coord.current_job().unwrap().job_id;
    drop(held);

    let mut before_ack = Vec::new();
    loop {
        let msg = read_msg(&mut miner.ws).await.expect("pool closed");
        if matches!(msg, PoolServerMsg::ShareAck { .. }) {
            break;
        }
        if let Some(j) = job_frame(&msg) {
            before_ack.push(j);
        }
    }
    assert!(before_ack.is_empty(), "session sent jobs while blocked in a submit");

    node.advance_tip();
    pool.coord.refresh_template(true).await.unwrap();
    let next = pool.coord.current_job().unwrap().job_id;

    let mut frames = Vec::new();
    loop {
        let j = miner.next_job().await;
        let done = j.job_id == next;
        frames.push(j);
        if done {
            break;
        }
    }
    let latest_frames: Vec<_> = frames.iter().filter(|j| j.job_id == latest).collect();
    let other: Vec<_> = frames
        .iter()
        .filter(|j| j.job_id != latest && j.job_id != next)
        .map(|j| j.job_id.clone())
        .collect();
    assert!(other.is_empty(), "lagging miner received superseded jobs {other:?}");
    assert_eq!(
        latest_frames.len(),
        1,
        "lagging miner should get the latest job once, got it {} times among {} frames",
        latest_frames.len(),
        frames.len()
    );
    assert!(latest_frames[0].clean_jobs, "the tip changed during the burst, so the job must be clean");
    assert!(frames.last().unwrap().clean_jobs);

    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn forced_refresh_and_tip_change_reach_the_miner_as_clean_jobs() {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("sametip");
    let pool = start_pool(pool_config(&node.addr, &dir, &[])).await;
    let address = devnet_address();
    let (mut miner, _) = FakeMiner::connect(pool.addr, &address, "a").await;
    assert!(miner.job.clean_jobs);

    pool.coord.refresh_template(true).await.unwrap();
    let refreshed = pool.coord.current_job().unwrap().job_id;
    let j = miner.next_job().await;
    assert_eq!(j.job_id, refreshed);
    assert!(j.clean_jobs, "a forced refresh is announced as clean, as before");

    node.advance_tip();
    pool.coord.refresh_template(false).await.unwrap();
    let after_tip = miner.next_job().await;
    assert!(after_tip.clean_jobs);
    assert_eq!(after_tip.job_id, pool.coord.current_job().unwrap().job_id);

    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}
