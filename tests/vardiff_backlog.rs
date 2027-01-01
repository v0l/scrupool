mod support;

use support::*;

#[tokio::test(flavor = "multi_thread")]
async fn shares_queued_before_a_retarget_do_not_speed_up_the_new_difficulty() {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("backlog");
    let pool = start_pool(pool_config(&node.addr, &dir, &["--initial-share-diff", "1", "--min-share-diff", "1"])).await;
    let worker = pool.coord.register_worker(devnet_address(), "rig".into(), "test".into());
    let job = pool.coord.current_job().unwrap();

    let mut held = Vec::new();
    for _ in 0..pool.coord.verifiers().capacity() {
        held.push(pool.coord.verifiers().checkout().await);
    }
    let queued: Vec<_> = (0..12)
        .map(|i| {
            let (coord, id, job_id) = (pool.coord.clone(), worker.worker_id.clone(), job.job_id.clone());
            let nonce = worker.nonce_range().0 + i;
            tokio::spawn(async move { coord.handle_submit_share(&id, &job_id, nonce).await })
        })
        .collect();
    while pool.coord.verifiers().waiting() < 12 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    pool.coord.set_worker_difficulty(&worker.worker_id, 2);
    drop(held);
    for share in queued {
        assert!(share.await.unwrap().accepted);
    }

    let after = pool.coord.worker_state(&worker.worker_id).unwrap();
    assert_eq!((after.share_difficulty, after.window_shares), (2, 0));
}
