mod support;

use std::sync::{Arc, Mutex};

use support::*;

#[tokio::test(flavor = "multi_thread")]
async fn found_block_reaches_the_node_before_the_share_is_written() {
    let node = FakeNode::start(EASY_BITS).await;
    let dir = temp_dir("block_order");
    let pool = start_pool(pool_config(
        &node.addr,
        &dir,
        &["--initial-share-diff", "1", "--min-share-diff", "1"],
    ))
    .await;
    let address = devnet_address();

    let shares_at_submit: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let coord = Arc::clone(&pool.coord);
        let seen = Arc::clone(&shares_at_submit);
        let addr = address.clone();
        node.state.lock().unwrap().on_submit = Some(Box::new(move || {
            let accepted = coord
                .ledger
                .get_miner(&addr)
                .ok()
                .flatten()
                .map_or(0, |m| m.accepted_shares);
            seen.lock().unwrap().push(accepted);
        }));
    }

    let worker = pool.coord.register_worker(address.clone(), "rig".into(), "test".into(), 0);
    let job = pool.coord.current_job().unwrap();
    let (ns, _) = worker.nonce_range();
    let mut nonce = ns;
    let outcome = loop {
        let o = pool.coord.handle_submit_share(&worker.worker_id, &job.job_id, nonce, 0).await;
        assert!(o.accepted, "share rejected: {:?}", o.reason);
        if o.block_found {
            break o;
        }
        nonce += 1;
    };
    let accepted_before = nonce - ns;

    assert_eq!(
        *shares_at_submit.lock().unwrap(),
        vec![accepted_before],
        "submit_block must be sent before the winning share's ledger write"
    );
    assert_eq!(outcome.account.accepted_shares, accepted_before + 1);
    let blocks = pool.coord.ledger.list_blocks().unwrap();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].finder_address, address);

    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}
