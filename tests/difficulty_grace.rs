mod support;

use std::time::Duration;

use scruple::pow::{hash_difficulty_approx, RandomXEngine};
use support::*;

struct Nonces {
    below_first_step: Vec<u64>,
    between_steps: Vec<u64>,
}

fn find_nonces(job: &scrupool::coordinator::BlockTemplateJob, start: u64, first_step: u64, second_step: u64) -> Nonces {
    let mut engine = RandomXEngine::new();
    let mut found = Nonces { below_first_step: Vec::new(), between_steps: Vec::new() };
    let mut nonce = start;
    while found.below_first_step.len() < 2 || found.between_steps.len() < 2 {
        let mut header = job.block.header.clone();
        header.nonce = nonce;
        let d = hash_difficulty_approx(&engine.hash_header(job.seed, &header).unwrap());
        if d < first_step && found.below_first_step.len() < 2 {
            found.below_first_step.push(nonce);
        } else if d >= first_step && d < second_step && found.between_steps.len() < 2 {
            found.between_steps.push(nonce);
        }
        nonce += 1;
    }
    found
}

fn count(pool: &Pool, label: &str) -> u64 {
    pool.coord
        .metrics
        .snapshot()
        .rejects_by_reason
        .iter()
        .find(|r| r.reason == label)
        .map_or(0, |r| r.count)
}

#[tokio::test(flavor = "multi_thread")]
async fn websocket_miner_gets_grace_for_one_measured_round_trip_after_learning_the_new_difficulty() {
    use scruple::pool::PoolClientMsg;

    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("grace_ws");
    let pool = start_pool(pool_config(
        &node.addr,
        &dir,
        &["--initial-share-diff", "1", "--min-share-diff", "1", "--target-share-secs", "20", "--keepalive-secs", "10", "--missed-keepalives", "3"],
    ))
    .await;
    let (mut miner, _) = FakeMiner::connect(pool.addr, &devnet_address(), "ws").await;
    let job = pool.coord.current_job().unwrap();
    let nonces = find_nonces(&job, miner.job.nonce_start, 20, 400);

    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let _ = tokio::time::timeout(Duration::from_millis(100), read_msg(&mut miner.ws)).await;
            if pool.coord.worker_state(&miner.worker_id).unwrap().grace_rtt().is_some() {
                break;
            }
        }
    })
    .await
    .expect("pool never measured a ping round trip");
    let measured = pool.coord.worker_state(&miner.worker_id).unwrap().grace_rtt().unwrap();
    println!("measured ping round trip on loopback: {measured:?}");
    pool.coord.note_worker_rtt(&miner.worker_id, Duration::from_secs(3600));

    for hps in [1u64, 20] {
        send_msg(&mut miner.ws, &PoolClientMsg::Ping { ts: 0, reported_hps: hps }).await;
        let j = miner.next_job().await;
        println!("job announced difficulty {}", j.share_difficulty);
    }
    assert_eq!(miner.job.share_difficulty, 400);

    let job_id = job.job_id.clone();
    let inside = miner.submit(1, &job_id, nonces.below_first_step[0]).await;
    let inside_older = miner.submit(2, &job_id, nonces.between_steps[0]).await;
    let tiny = Duration::from_nanos(1);
    for _ in 0..4 {
        pool.coord.note_worker_rtt(&miner.worker_id, tiny);
    }
    assert_eq!(pool.coord.worker_state(&miner.worker_id).unwrap().grace_rtt(), Some(tiny));
    let outside = miner.submit(3, &job_id, nonces.between_steps[1]).await;
    let accepted = |m: &scruple::pool::PoolServerMsg| matches!(m, scruple::pool::PoolServerMsg::ShareAck { accepted: true, .. });
    for (label, ack) in [("older step 1, right after job", &inside), ("older step 20, right after job", &inside_older), ("older step 20, one round trip later", &outside)] {
        println!("{label:<40} accepted={}", accepted(ack));
    }
    assert!(accepted(&inside));
    assert!(accepted(&inside_older));
    assert!(!accepted(&outside));

    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn share_found_at_an_older_step_inside_the_window_is_credited_at_that_step() {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("grace_history");
    let pool = start_pool(pool_config(
        &node.addr,
        &dir,
        &["--initial-share-diff", "1", "--min-share-diff", "1", "--target-share-secs", "20"],
    ))
    .await;
    let address = devnet_address();
    let worker = pool.coord.register_worker(address.clone(), "rig".into(), "test".into(), 0);
    let job = pool.coord.current_job().unwrap();
    let nonces = find_nonces(&job, worker.nonce_range().0, 20, 400);
    pool.coord.update_worker_hps(&worker.worker_id, 1);
    pool.coord.update_worker_hps(&worker.worker_id, 20);

    let work = || {
        pool.coord
            .ledger
            .worker_stats_for(&address)
            .unwrap()
            .get("rig")
            .map_or(0, |s| s.accepted_work)
    };
    let oldest = pool.coord.handle_submit_share(&worker.worker_id, &job.job_id, nonces.below_first_step[0], 0).await;
    assert!(oldest.accepted, "{:?}", oldest.reason);
    assert_eq!(work(), 1);
    let middle = pool.coord.handle_submit_share(&worker.worker_id, &job.job_id, nonces.between_steps[0], 0).await;
    assert!(middle.accepted, "{:?}", middle.reason);
    assert_eq!(work(), 21);

    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_after_two_retargets_are_counted_by_cause() {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("grace_measure");
    let pool = start_pool(pool_config(
        &node.addr,
        &dir,
        &["--initial-share-diff", "1", "--min-share-diff", "1", "--target-share-secs", "20"],
    ))
    .await;
    let address = devnet_address();
    let worker = pool.coord.register_worker(address, "rig".into(), "test".into(), 0);
    let job = pool.coord.current_job().unwrap();
    let nonces = find_nonces(&job, worker.nonce_range().0, 20, 400);

    assert_eq!(pool.coord.update_worker_hps(&worker.worker_id, 1), Some(20));
    assert_eq!(pool.coord.update_worker_hps(&worker.worker_id, 20), Some(400));

    let mut table = Vec::new();
    let submit = |label: &'static str, nonce: u64| {
        let coord = pool.coord.clone();
        let id = worker.worker_id.clone();
        let job_id = job.job_id.clone();
        async move {
            let o = coord.handle_submit_share(&id, &job_id, nonce, 0).await;
            (label, o.accepted, o.reason)
        }
    };
    table.push(submit("found at diff 1 (two steps back)", nonces.below_first_step[0]).await);
    table.push(submit("found at diff 20 (one step back)", nonces.between_steps[0]).await);
    for row in &table {
        println!("{:<40} accepted={} reason={:?}", row.0, row.1, row.2);
    }
    assert!(table[0].1);
    assert!(table[1].1);
    assert_eq!(count(&pool, "low_difficulty"), 0);

    pool.coord.note_worker_rtt(&worker.worker_id, Duration::from_millis(50));
    pool.coord.note_difficulty_announced(&worker.worker_id, 400);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let late = submit("found at diff 20, 200 ms after ack, rtt 50 ms", nonces.between_steps[1]).await;
    println!("{:<40} accepted={} reason={:?}", late.0, late.1, late.2);
    assert!(!late.1);
    assert_eq!(late.2.as_deref(), Some("low difficulty share (outside grace window)"));
    assert_eq!(count(&pool, "low_difficulty_outside_grace"), 1);
    assert_eq!(count(&pool, "low_difficulty"), 0);

    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}
