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
