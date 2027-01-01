mod support;

use support::*;

#[tokio::test(flavor = "multi_thread")]
async fn a_share_is_never_credited_more_work_than_the_network_asks_of_a_block() {
    let node = FakeNode::start(EASY_BITS).await;
    let dir = temp_dir("credit_cap");
    let pool = start_pool(pool_config(&node.addr, &dir, &["--initial-share-diff", "1", "--min-share-diff", "1"])).await;
    let worker = pool.coord.register_worker(devnet_address(), "liar".into(), "test".into(), 1_000_000_000_000);
    let job = pool.coord.current_job().unwrap();
    let network = scruple::pow::work_from_bits(job.block.header.target_bits).unwrap().0[0];
    let (start, end) = worker.nonce_range();

    let mut accepted = 0;
    for nonce in (start..=end).take(64) {
        if pool.coord.submit_share_timed(&worker.worker_id, &job.job_id, nonce, 1_000_000_000_000, &mut Default::default()).await.accepted {
            accepted += 1;
        }
        if accepted == 4 {
            break;
        }
    }
    assert_eq!(accepted, 4);
    let (shares, work) = pool.coord.ledger.work_since_timestamp(0).unwrap();
    assert_eq!(shares, 4);
    assert!(work <= 4 * network, "credited {work} for {shares} shares at network difficulty {network}");
}
