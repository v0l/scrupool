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

fn winning_nonces(job: &scrupool::coordinator::BlockTemplateJob, start: u64, want: usize) -> Vec<u64> {
    let mut engine = scruple::pow::RandomXEngine::new();
    let mut out = Vec::new();
    let mut nonce = start;
    while out.len() < want {
        let mut header = job.block.header.clone();
        header.nonce = nonce;
        let hash = engine.hash_header(job.seed, &header).unwrap();
        if scruple::pow::hash_meets_target(&hash, header.target_bits).unwrap() {
            out.push(nonce);
        }
        nonce += 1;
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn duplicate_winning_share_is_rejected_before_submit_block() {
    let node = FakeNode::start(EASY_BITS).await;
    let dir = temp_dir("dup_block");
    let pool = start_pool(pool_config(&node.addr, &dir, &["--initial-share-diff", "1", "--min-share-diff", "1"])).await;
    node.state.lock().unwrap().accept_blocks = false;
    let address = devnet_address();
    let worker = pool.coord.register_worker(address.clone(), "rig".into(), "test".into(), 0);
    let job = pool.coord.current_job().unwrap();
    let winner = winning_nonces(&job, worker.nonce_range().0, 1)[0];

    let first = pool.coord.handle_submit_share(&worker.worker_id, &job.job_id, winner, 0).await;
    assert!(first.accepted);
    assert_eq!(node.state.lock().unwrap().submitted_at.len(), 1);
    let again = pool.coord.handle_submit_share(&worker.worker_id, &job.job_id, winner, 0).await;
    assert!(!again.accepted);
    assert_eq!(again.reason.as_deref(), Some("duplicate share"));
    assert!(!again.block_found);
    assert_eq!(node.state.lock().unwrap().submitted_at.len(), 1, "a duplicate must never reach submit_block");
    let miner = pool.coord.ledger.get_miner(&address).unwrap().unwrap();
    assert_eq!((miner.accepted_shares, miner.rejected_shares), (1, 1));

    let outside = pool.coord.handle_submit_share(&worker.worker_id, &job.job_id, 1, 0).await;
    assert_eq!(outside.reason.as_deref(), Some("nonce outside assigned worker slice"));
    let unknown = pool.coord.handle_submit_share(&worker.worker_id, "j0-0", winner + 1, 0).await;
    assert_eq!(unknown.reason.as_deref(), Some("stale or unknown job_id"));
    assert_eq!(node.state.lock().unwrap().submitted_at.len(), 1);

    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn winning_share_on_a_superseded_job_is_credited_but_never_submitted() {
    let node = FakeNode::start(EASY_BITS).await;
    let dir = temp_dir("stale_block");
    let pool = start_pool(pool_config(&node.addr, &dir, &["--initial-share-diff", "1", "--min-share-diff", "1"])).await;
    let address = devnet_address();
    let worker = pool.coord.register_worker(address.clone(), "rig".into(), "test".into(), 0);
    let old_job = pool.coord.current_job().unwrap();
    let winners = winning_nonces(&old_job, worker.nonce_range().0, 3);
    {
        let mut warm = pool.coord.verifiers().checkout().await;
        warm.hash_header(old_job.seed, old_job.block.header.clone()).await.unwrap().unwrap();
    }

    node.advance_tip();
    pool.coord.refresh_template(false).await.unwrap();
    assert_ne!(pool.coord.current_job().unwrap().job_id, old_job.job_id);

    for nonce in winners {
        let o = pool.coord.handle_submit_share(&worker.worker_id, &old_job.job_id, nonce, 0).await;
        assert!(o.accepted, "inside the 2 s grace a superseded job's share is still credited: {:?}", o.reason);
        assert!(!o.block_found);
    }
    assert!(node.state.lock().unwrap().submitted_at.is_empty(), "a superseded template must never be submitted");
    assert!(pool.coord.ledger.list_blocks().unwrap().is_empty());

    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn pool_killed_after_submit_block_restarts_with_share_and_block_both_absent() {
    let node = FakeNode::start(EASY_BITS).await;
    let dir = temp_dir("kill_block");
    let args = ["--initial-share-diff", "1", "--min-share-diff", "1", "--pplns-shares", "256"];
    let address = devnet_address();
    let other = devnet_address();

    let pool = start_pool(pool_config(&node.addr, &dir, &args)).await;
    let worker = pool.coord.register_worker(address.clone(), "rig".into(), "test".into(), 0);
    let helper = pool.coord.register_worker(other.clone(), "h".into(), "test".into(), 0);
    let job = pool.coord.current_job().unwrap();
    let mut engine = scruple::pow::RandomXEngine::new();
    let mut losing = Vec::new();
    let mut n = helper.nonce_range().0;
    while losing.len() < 3 {
        let mut h = job.block.header.clone();
        h.nonce = n;
        if !scruple::pow::hash_meets_target(&engine.hash_header(job.seed, &h).unwrap(), h.target_bits).unwrap() {
            losing.push(n);
        }
        n += 1;
    }
    for nonce in &losing {
        let o = pool.coord.handle_submit_share(&helper.worker_id, &job.job_id, *nonce, 0).await;
        assert!(o.accepted && !o.block_found);
    }
    let winner = winning_nonces(&job, worker.nonce_range().0, 1)[0];

    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    {
        let release_rx = Mutex::new(release_rx);
        let entered_tx = Mutex::new(entered_tx);
        node.state.lock().unwrap().on_submit = Some(Box::new(move || {
            let _ = entered_tx.lock().unwrap().send(());
            let _ = release_rx.lock().unwrap().recv();
        }));
    }
    let coord = Arc::clone(&pool.coord);
    let wid = worker.worker_id.clone();
    let job_id = job.job_id.clone();
    let submitting = tokio::spawn(async move { coord.handle_submit_share(&wid, &job_id, winner, 0).await });
    tokio::task::spawn_blocking(move || entered_rx.recv().unwrap()).await.unwrap();
    submitting.abort();
    assert!(submitting.await.unwrap_err().is_cancelled());
    pool.server.abort();
    let _ = pool.server.await;
    drop(pool.coord);
    drop(release_tx);
    node.state.lock().unwrap().on_submit = None;

    let restarted = start_pool(pool_config(&node.addr, &dir, &args)).await;
    assert!(restarted.coord.ledger.list_blocks().unwrap().is_empty());
    assert!(restarted.coord.ledger.get_miner(&address).unwrap().is_none(), "the winning share must not be half written");
    assert_eq!(restarted.coord.ledger.get_miner(&other).unwrap().unwrap().accepted_shares, 3);

    let w2 = restarted.coord.register_worker(other.clone(), "h".into(), "test".into(), 0);
    let job2 = restarted.coord.current_job().unwrap();
    let next_winner = winning_nonces(&job2, w2.nonce_range().0, 1)[0];
    let o = restarted.coord.handle_submit_share(&w2.worker_id, &job2.job_id, next_winner, 0).await;
    assert!(o.block_found);
    let blocks = restarted.coord.ledger.list_blocks().unwrap();
    assert_eq!(blocks.len(), 1);
    let weights: Vec<_> = blocks[0].pplns_weights.keys().cloned().collect();
    assert_eq!(weights, vec![other.clone()], "the next round pays only shares the ledger holds");

    restarted.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn share_sequence_replayed_in_the_old_order_gives_the_same_ledger_state() {
    let node = FakeNode::start(EASY_BITS).await;
    let dir = temp_dir("replay");
    let pool = start_pool(pool_config(
        &node.addr,
        &dir,
        &["--initial-share-diff", "1", "--min-share-diff", "1", "--pplns-shares", "256"],
    ))
    .await;
    let addresses = [devnet_address(), devnet_address(), devnet_address()];
    let workers: Vec<_> = addresses
        .iter()
        .enumerate()
        .map(|(i, a)| pool.coord.register_worker(a.clone(), format!("rig{i}"), "test".into(), 0))
        .collect();
    let mut next_nonce: Vec<u64> = workers.iter().map(|w| w.nonce_range().0).collect();

    let mut sequence: Vec<(usize, u64, bool)> = Vec::new();
    for step in 0..40usize {
        let w = [0usize, 1, 0, 2, 1, 0][step % 6];
        let job = pool.coord.current_job().unwrap();
        let stats_key = format!("rig{w}");
        let work_before = pool
            .coord
            .ledger
            .worker_stats_for(&addresses[w])
            .unwrap()
            .get(&stats_key)
            .map_or(0, |s| s.accepted_work);
        let o = pool
            .coord
            .handle_submit_share(&workers[w].worker_id, &job.job_id, next_nonce[w], 0)
            .await;
        next_nonce[w] += 1;
        if !o.accepted {
            assert_eq!(o.reason.as_deref(), Some("low difficulty share (above target)"));
            continue;
        }
        let credited = pool
            .coord
            .ledger
            .worker_stats_for(&addresses[w])
            .unwrap()
            .get(&stats_key)
            .map_or(0, |s| s.accepted_work)
            - work_before;
        sequence.push((w, credited, o.block_found));
    }
    let live_blocks = {
        let mut b = pool.coord.ledger.list_blocks().unwrap();
        b.sort_by_key(|r| r.height);
        b
    };
    assert!(live_blocks.len() >= 2, "want several blocks in the sequence, got {}", live_blocks.len());

    let replay = scrupool::ledger::PoolLedger::open(&dir.join("replay.redb")).unwrap();
    let mut blocks = live_blocks.iter();
    for (w, diff, found) in &sequence {
        let addr = &addresses[*w];
        replay
            .record_accepted_share(addr, &format!("rig{w}"), "test", *diff, 1, 0, 1_700_000_000, 256)
            .unwrap();
        if *found {
            let b = blocks.next().unwrap();
            replay
                .record_found_block(
                    b.height,
                    &b.hash_hex,
                    b.reward_grains,
                    &b.finder_address,
                    &b.finder_worker,
                    b.timestamp,
                    256,
                    pool.coord.config.pplns_window_work(b.expected_work),
                    b.round_work,
                    b.expected_work,
                    pool.coord.config.fee_bps,
                )
                .unwrap();
        }
    }
    let replay_blocks = {
        let mut b = replay.list_blocks().unwrap();
        b.sort_by_key(|r| r.height);
        b
    };
    assert_eq!(replay_blocks.len(), live_blocks.len());
    for (live, old) in live_blocks.iter().zip(&replay_blocks) {
        assert_eq!(live.height, old.height);
        assert_eq!(live.pplns_weights, old.pplns_weights, "PPLNS weights for block {}", live.height);
        assert_eq!(live.reward_grains, old.reward_grains);
        assert_eq!(live.finder_address, old.finder_address);
    }
    for addr in &addresses {
        let live = pool.coord.ledger.get_miner(addr).unwrap().unwrap();
        let old = replay.get_miner(addr).unwrap().unwrap();
        assert_eq!(live.accepted_shares, old.accepted_shares);
        assert_eq!(live.blocks_found, old.blocks_found);
        assert_eq!(live.pending_grains, old.pending_grains);
    }

    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}
