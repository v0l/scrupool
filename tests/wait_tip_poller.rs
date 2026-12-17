mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use support::*;

async fn job_after_tip_change(pool: &Pool, node: &FakeNode, within: Duration) -> Option<Duration> {
    let before = pool.coord.current_job().unwrap().job_id;
    let t0 = node.advance_tip();
    while t0.elapsed() < within {
        if pool.coord.current_job().unwrap().job_id != before {
            return Some(t0.elapsed());
        }
        tokio::time::sleep(Duration::from_micros(200)).await;
    }
    None
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_tip_reaches_the_job_through_wait_tip_without_info_polling() {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("wt_long");
    let pool = start_pool(pool_config(&node.addr, &dir, &[])).await;
    let poller = tokio::spawn(Arc::clone(&pool.coord).run_template_poller());
    tokio::time::sleep(Duration::from_millis(100)).await;
    let info_before = node.info_calls();
    for _ in 0..3 {
        let took = job_after_tip_change(&pool, &node, Duration::from_millis(250)).await;
        assert!(took.is_some(), "no new job within 250 ms of a tip change");
    }
    assert!(node.wait_tip_calls() >= 3);
    assert!(
        node.info_calls() - info_before <= 1,
        "info was polled {} times while wait_tip was available",
        node.info_calls() - info_before
    );
    poller.abort();
    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_wait_tip_is_called_again_at_once_not_after_a_sleep() {
    let node = FakeNode::start(HARD_BITS).await;
    node.state.lock().unwrap().wait_tip_timeout_ms = 20;
    let dir = temp_dir("wt_idle");
    let pool = start_pool(pool_config(&node.addr, &dir, &["--template-poll-ms", "2000"])).await;
    let poller = tokio::spawn(Arc::clone(&pool.coord).run_template_poller());
    let started = Instant::now();
    tokio::time::sleep(Duration::from_millis(400)).await;
    let calls = node.wait_tip_calls();
    assert!(calls >= 10, "only {calls} wait_tip calls in {:?}", started.elapsed());
    poller.abort();
    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_without_wait_tip_is_polled_with_info_and_still_follows_the_tip() {
    let node = FakeNode::start(HARD_BITS).await;
    node.set_wait_tip_supported(false);
    let dir = temp_dir("wt_old");
    let pool = start_pool(pool_config(&node.addr, &dir, &[])).await;
    let poller = tokio::spawn(Arc::clone(&pool.coord).run_template_poller());
    tokio::time::sleep(Duration::from_millis(100)).await;
    for _ in 0..3 {
        let took = job_after_tip_change(&pool, &node, Duration::from_millis(500)).await;
        assert!(took.is_some(), "fallback info polling missed a tip change");
    }
    assert!(node.info_calls() >= 3);
    poller.abort();
    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_gains_wait_tip_after_a_failed_call_is_long_polled_again() {
    let node = FakeNode::start(HARD_BITS).await;
    node.set_wait_tip_supported(false);
    let dir = temp_dir("wt_upgrade");
    let pool = start_pool(pool_config(&node.addr, &dir, &[])).await;
    let poller = tokio::spawn(Arc::clone(&pool.coord).run_template_poller());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(node.wait_tip_calls(), 0);
    node.set_wait_tip_supported(true);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(node.wait_tip_calls(), 0, "reprobed with no sign that the node changed");
    node.fail_next_calls(1);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(node.wait_tip_calls() > 0, "never tried wait_tip after the node came back");
    poller.abort();
    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_tip_hash_rereads_info_and_keeps_long_polling() {
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir("wt_unknown");
    let pool = start_pool(pool_config(&node.addr, &dir, &[])).await;
    let poller = tokio::spawn(Arc::clone(&pool.coord).run_template_poller());
    tokio::time::sleep(Duration::from_millis(100)).await;
    node.forget_tip_once();
    tokio::time::sleep(Duration::from_millis(400)).await;
    let calls_after_reset = node.wait_tip_calls();
    let took = job_after_tip_change(&pool, &node, Duration::from_millis(250)).await;
    assert!(took.is_some());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while node.wait_tip_calls() <= calls_after_reset && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(node.wait_tip_calls() > calls_after_reset);
    let last_error = pool.coord.node_and_template_pulse().last_poll_error;
    assert!(last_error.is_none(), "{last_error:?}");
    poller.abort();
    pool.server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}
