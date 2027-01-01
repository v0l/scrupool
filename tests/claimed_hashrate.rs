mod support;

use support::*;

#[tokio::test(flavor = "multi_thread")]
async fn a_claimed_hashrate_changes_neither_difficulty_nor_the_shown_rate() {
    use scruple::pool::PoolClientMsg;

    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("claimed_hps");
    let pool = start_pool(pool_config(&node.addr, &dir, &["--initial-share-diff", "64", "--min-share-diff", "1"])).await;
    let (mut miner, _) = FakeMiner::connect(pool.addr, &devnet_address(), "liar").await;

    send_msg(&mut miner.ws, &PoolClientMsg::Ping { ts: 1, reported_hps: 1_000_000_000_000 }).await;
    loop {
        if matches!(read_msg(&mut miner.ws).await, Some(scruple::pool::PoolServerMsg::Pong { .. })) {
            break;
        }
    }

    assert_eq!(pool.coord.worker_state(&miner.worker_id).unwrap().share_difficulty, 64);
    assert_eq!(pool.coord.stats_snapshot().pool_hashrate_hps, 0);
    assert_eq!(pool.coord.worker_rows()[0].hashrate_hps, 0);
}
