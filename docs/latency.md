# Latency

How long the pool takes to hand miners new work, to accept a share, and to pass a found block to the node. Every number here comes from `tests/latency.rs`, and every change made because of it has a before and an after row.

## How to run it

```bash
ulimit -n 65536
cargo test --release --test latency -- --ignored --nocapture --test-threads 1
```

The benches are ignored in a normal `cargo test` run. They start the real pool code (`scrupool::http::serve`, `PoolCoordinator::run_template_poller`, `handle_submit_share`) against a small fake node RPC server in the test process, and connect fake miners as websocket clients that note the time each frame arrives. Nothing outside the test process is touched: each bench uses a temporary data dir and free ports. `bench_node_rpc` also starts a real Scruple devnet node in process to time its RPC. The 1000 miner case needs about 2000 open sockets, hence the `ulimit`.

| Bench | Measures |
|---|---|
| `bench_template_fanout_and_accept` | node tip change to every miner holding the new job, at 1, 10, 100 and 1000 connected miners. Connect to first job, split into stages, and reconnect with the same address and worker name, at 1, 100 and 1000 connected |
| `bench_share_submission` | a valid share, split into coordinator lock wait, verify semaphore wait, RandomX engine wait, RandomX hash and ledger commit, at 1, 4 and 16 concurrent submitters. Also submit to ack over a real websocket, the ledger write alone, and the JSON cost of one submit and one job message |
| `bench_block_found` | share received to `submit_block` sent, and to the ack being ready |
| `bench_node_rpc` | one `info` through `node_rpc_call`, against the fake node and against a real devnet node |
| `bench_randomx_modes` | the node crate's `RandomXEngine` (what the pool uses) against `RandomXMiner` in light and full memory mode: per hash latency, init time, memory, and hashes per second at 1, 4 and 16 threads |

## Machine

AMD Ryzen Threadripper 9960X, 24 cores and 48 threads, 62 GB RAM, Linux 6.12, release build. The host was busy on purpose during every run (a desktop miner and other work): the load average is printed next to every row, and was about 60 on 48 threads. Absolute numbers on an idle server will be lower. Ratios between rows taken in the same run are what the changes below are judged on.

## Summary: before and after

Before: 2026-12-13 at `d4f8101`, load about 60. After: 2026-12-13 at `d747eb4`, load 63 to 66, every bench rerun at that commit. Milliseconds, p50 / p95. The row by row tables and the reasons are below.

| measurement | before | after |
|---|---|---|
| real devnet node, 1 miner: block on node to miner holding job | 691 / 1367 | 25.4 / 42.3 |
| real devnet node, 100 miners: block on node to last miner holding job | 879 / 1028 | 24.0 / 24.3 |
| fake node, 1 miner: tip change to miner holding job | 1136 / 1414 | 18.7 / 24.6 |
| fake node, 10 miners: tip change to last miner holding job | 539 / 1437 | 10.2 / 22.8 |
| fake node, 100 miners: tip change to last miner holding job | 1189 / 1471 | 16.3 / 23.9 |
| fake node, 1000 miners: tip change to last miner holding job | 292 / 1258 | 35.0 / 37.9 |
| 1 connected: connect to first job | 45.98 / 48.01 | 0.098 / 0.361 |
| 100 connected: connect to first job | 47.93 / 51.95 | 0.099 / 1.99 |
| 1000 connected: connect to first job | 43.96 / 51.45 | 0.079 / 0.744 |
| 1000 connected: reconnect same address and worker to first job | 44.01 / 48.03 | 0.079 / 1.54 |
| 1 submitter: share, coordinator total | 27.07 / 33.22 | 29.85 / 39.72 |
| 4 submitters: share, coordinator total | 99.56 / 120 | 29.36 / 37.14 |
| 16 submitters: share, coordinator total | 382 / 417 | 69.01 / 101 |
| 1 submitter: websocket submit to ack | 28.11 / 37.58 | 28.86 / 36.58 |
| 4 submitters: websocket submit to ack | 101 / 115 | 30.97 / 43.44 |
| 16 submitters: websocket submit to ack | 381 / 421 | 68.57 / 87.58 |
| share received to `submit_block` sent | 28.89 / 31.90 | 30.77 / 34.40 |
| `info` via `node_rpc_call`, real devnet node | 25.16 / 28.02 | 25.17 / 28.32 |
| ledger commit per share | 1.74 / 6.19 | 1.74 / 6.05 |
| RandomX light hash | 24.72 / 27.49 | 26.82 / 35.40 |

The 16 submitter after run had 8 verifier engines, because the host had about 4 GB available at that moment and the pool sizes itself by memory (an earlier run with 10 GB available had 22 engines and 0.001 ms pool wait), so 35 ms of its 69 ms is waiting for an engine. The share to `submit_block` time is the RandomX hash in both runs; the ledger write it no longer waits on is about 1.7 ms, inside the noise of a 24 to 27 ms hash on a host at load 65. The `info` round trip and the per share hash and ledger costs did not change on purpose: they are the node's 25 ms accept sleep, RandomX light mode and one fsync, discussed under decisions.

## Before

Measured on 2026-12-13 at commit `d4f8101` (the bench added, pool code unchanged apart from timing hooks).

### Template distribution

| measurement | samples | p50 ms | p95 ms | p99 ms | load |
|---|---|---|---|---|---|
| 1 miner: tip change to node served template (poll wait and info RPC) | 20 | 1136 | 1414 | 1490 | 60.35 |
| 1 miner: template served to miner holding job | 20 | 0.123 | 0.238 | 2.40 | 60.35 |
| 1 miner: tip change to miner holding job | 20 | 1136 | 1414 | 1490 | 60.35 |
| 10 miners: tip change to node served template | 20 | 539 | 1436 | 1440 | 59.60 |
| 10 miners: template served to first miner holding job | 20 | 0.300 | 2.83 | 3.16 | 59.60 |
| 10 miners: tip change to each miner holding job | 200 | 539 | 1437 | 1441 | 59.60 |
| 10 miners: tip change to last miner holding job | 20 | 539 | 1437 | 1441 | 59.60 |
| 100 miners: tip change to node served template | 10 | 1188 | 1468 | 1468 | 62.90 |
| 100 miners: template served to first miner holding job | 10 | 0.534 | 1.10 | 1.10 | 62.90 |
| 100 miners: tip change to each miner holding job | 1000 | 1188 | 1471 | 1471 | 62.90 |
| 100 miners: tip change to last miner holding job | 10 | 1189 | 1471 | 1471 | 62.90 |
| 1000 miners: tip change to node served template | 5 | 279 | 1246 | 1246 | 58.29 |
| 1000 miners: template served to first miner holding job | 5 | 0.707 | 2.89 | 2.89 | 58.29 |
| 1000 miners: tip change to each miner holding job | 5000 | 288 | 1256 | 1258 | 58.29 |
| 1000 miners: tip change to last miner holding job | 5 | 292 | 1258 | 1258 | 58.29 |

The tip change is placed at a random point inside the poll interval (1500 ms default), so the poll wait is uniform between 0 and 1500 ms and its p50 moves with the small sample. Once the template exists, the last of 1000 miners holds it within about 13 ms (292 against 279).

### Accept to first job

| measurement | samples | p50 ms | p95 ms | p99 ms | load |
|---|---|---|---|---|---|
| 1 connected: TCP connect and websocket upgrade | 30 | 0.236 | 1.37 | 4.97 | 59.20 |
| 1 connected: hello sent to welcome received (parse, address check, register) | 30 | 0.076 | 3.65 | 3.68 | 59.20 |
| 1 connected: welcome to first job received | 30 | 43.72 | 47.73 | 49.86 | 59.20 |
| 1 connected: connect to first job, total | 30 | 45.98 | 48.01 | 50.19 | 59.20 |
| 1 connected: reconnect same address and worker to first job | 30 | 44.03 | 48.01 | 48.01 | 59.20 |
| 100 connected: TCP connect and websocket upgrade | 30 | 0.253 | 3.61 | 4.42 | 62.90 |
| 100 connected: hello sent to welcome received | 30 | 0.080 | 0.754 | 1.18 | 62.90 |
| 100 connected: welcome to first job received | 30 | 46.62 | 47.73 | 48.23 | 62.90 |
| 100 connected: connect to first job, total | 30 | 47.93 | 51.95 | 52.31 | 62.90 |
| 100 connected: reconnect same address and worker to first job | 30 | 47.96 | 51.95 | 51.95 | 62.90 |
| 1000 connected: TCP connect and websocket upgrade | 30 | 0.255 | 2.18 | 3.80 | 57.95 |
| 1000 connected: hello sent to welcome received | 30 | 0.079 | 0.167 | 0.379 | 57.95 |
| 1000 connected: welcome to first job received | 30 | 43.62 | 48.15 | 51.57 | 57.95 |
| 1000 connected: connect to first job, total | 30 | 43.96 | 51.45 | 51.90 | 57.95 |
| 1000 connected: reconnect same address and worker to first job | 30 | 44.01 | 48.03 | 48.04 | 57.95 |

### Share submission

| measurement | samples | p50 ms | p95 ms | p99 ms | load |
|---|---|---|---|---|---|
| 1 submitter: coordinator state lock wait | 60 | 0.000 | 0.000 | 0.000 | 60.69 |
| 1 submitter: verify semaphore wait | 60 | 0.001 | 0.001 | 0.001 | 60.69 |
| 1 submitter: RandomX engine mutex wait | 60 | 0.000 | 0.000 | 0.001 | 60.69 |
| 1 submitter: RandomX light hash | 60 | 24.72 | 27.49 | 30.72 | 60.69 |
| 1 submitter: ledger commit | 60 | 1.74 | 6.19 | 9.77 | 60.69 |
| 1 submitter: coordinator total | 60 | 27.07 | 33.22 | 36.39 | 60.69 |
| 4 submitters: coordinator state lock wait | 120 | 0.000 | 0.000 | 0.000 | 60.80 |
| 4 submitters: verify semaphore wait | 120 | 0.001 | 0.001 | 0.001 | 60.80 |
| 4 submitters: RandomX engine mutex wait | 120 | 71.66 | 87.35 | 147 | 60.80 |
| 4 submitters: RandomX light hash | 120 | 24.31 | 31.10 | 36.55 | 60.80 |
| 4 submitters: ledger commit | 120 | 1.74 | 5.61 | 6.82 | 60.80 |
| 4 submitters: coordinator total | 120 | 99.56 | 120 | 171 | 60.80 |
| 16 submitters: coordinator state lock wait | 192 | 0.000 | 0.000 | 0.000 | 60.81 |
| 16 submitters: verify semaphore wait | 192 | 285 | 313 | 322 | 60.81 |
| 16 submitters: RandomX engine mutex wait | 192 | 68.00 | 79.58 | 155 | 60.81 |
| 16 submitters: RandomX light hash | 192 | 23.33 | 28.05 | 30.03 | 60.81 |
| 16 submitters: ledger commit | 192 | 1.71 | 6.15 | 8.82 | 60.81 |
| 16 submitters: coordinator total | 192 | 382 | 417 | 472 | 60.81 |
| 1 submitter: websocket submit sent to ack received | 60 | 28.11 | 37.58 | 72.11 | 60.81 |
| 4 submitters: websocket submit sent to ack received | 120 | 101 | 115 | 179 | 60.43 |
| 16 submitters: websocket submit sent to ack received | 192 | 381 | 421 | 442 | 60.47 |
| ledger `record_accepted_share` alone, sequential | 200 | 1.55 | 5.09 | 6.17 | 60.47 |
| parse one submit message | 2000 | 0.000 | 0.001 | 0.001 | 60.47 |
| build and serialize one job message | 2000 | 0.001 | 0.002 | 0.002 | 60.47 |

### Block found

| measurement | samples | p50 ms | p95 ms | p99 ms | load |
|---|---|---|---|---|---|
| share received to `submit_block` sent (hash and ledger share write first) | 12 | 28.89 | 31.90 | 32.03 | 60.69 |
| `submit_block` RPC to the fake node | 12 | 0.392 | 3.98 | 6.55 | 60.69 |
| share received to ack ready on a block (found block record, address rotation, new template) | 12 | 51.98 | 57.25 | 62.42 | 60.69 |

### Node RPC

| measurement | samples | p50 ms | p95 ms | p99 ms | load |
|---|---|---|---|---|---|
| `info` via `node_rpc_call`, fake node, new TCP connection per call | 300 | 0.053 | 0.489 | 3.76 | 64.50 |
| `info` via `node_rpc_call`, in process Scruple devnet node | 200 | 25.16 | 28.02 | 30.72 | 63.42 |
| `get_block_template` via `node_rpc_call`, in process Scruple devnet node | 100 | 25.15 | 28.78 | 31.92 | 63.42 |

### RandomX verification

| measurement | samples | p50 ms | p95 ms | p99 ms | load |
|---|---|---|---|---|---|
| `RandomXEngine` light `hash_header` (the pool today, VM reused) | 200 | 22.63 | 25.49 | 26.08 | 62.19 |
| `RandomXMiner` light `hash_header` (new VM per call) | 100 | 22.30 | 24.50 | 32.03 | 62.19 |
| `RandomXMiner` full memory `hash_header` (new VM per call) | 100 | 2.76 | 3.17 | 3.38 | 62.96 |

| threads | light hashes/s | full memory hashes/s | load |
|---|---|---|---|
| 1 | 44 | 354 | 62.30 |
| 4 | 179 | 1511 | 62.30 |
| 16 | 592 | 4794 | 62.30 |

`RandomXEngine` first hash on a new seed (light cache init): 393 ms, RSS up 258 MB. Full memory dataset init: 38704 ms, RSS up 2336 MB, no large pages on this host.

## Changes

Each change is one commit. Before and after rows come from the same bench, run on the same host on the same day.

### TCP_NODELAY on accepted sockets

`axum::serve` does not set `TCP_NODELAY`, so the pool's welcome frame and first job frame went out as two small writes and the second one waited for the client's delayed ACK. `http::serve` now wraps the listener with `tap_io(prepare_accepted_socket)`, which turns Nagle off on every accepted socket. This applies to share acks and job frames too.

| measurement | before p50 | before p99 | after p50 | after p99 |
|---|---|---|---|---|
| 1 connected: welcome to first job received | 43.72 | 49.86 | 0.001 | 0.014 |
| 1 connected: connect to first job, total | 45.98 | 50.19 | 0.099 | 1.36 |
| 1 connected: reconnect same address and worker to first job | 44.03 | 48.01 | 0.104 | 3.38 |
| 100 connected: connect to first job, total | 47.93 | 52.31 | 0.106 | 1.73 |
| 100 connected: reconnect to first job | 47.96 | 51.95 | 0.111 | 2.52 |
| 1000 connected: connect to first job, total | 43.96 | 51.90 | 0.112 | 2.55 |
| 1000 connected: reconnect to first job | 44.01 | 48.04 | 0.105 | 4.07 |

Load during the after run was 72 to 86. A reconnect with the same address and worker name now costs the same as a fresh connect: the pool registers it as a new session with a fresh nonce slot, and nothing treats it as a duplicate.

### Template poll paced by the info round trip

The node has no push for a new tip. Its RPC (`rpc.rs` in the node crate) answers one request per TCP connection with `Connection: close`, has no long poll and no subscription, and its accept loop sleeps 25 ms whenever no connection is waiting. So one `info` call to a stock node costs 25 ms (table above), however fast the pool asks. The poller used to wait a fixed 1500 ms between polls. Now it waits `max(--template-poll-ms, duration of the last poll, 25 ms)`, and the default for `--template-poll-ms` is 0.

The rule, and where each part comes from:

1. Never sooner than the last poll took. A node that answers slowly is never asked again while it is still busy with the last call.
2. Never sooner than 25 ms (`STOCK_NODE_INFO_ROUND_TRIP`), the `info` round trip measured against the stock node. Against a stock node this floor costs nothing, because the round trip is already 25 ms. Against a node that answers in 0.05 ms (the fake node, or a node whose accept loop no longer sleeps) it caps the pool at 40 polls a second, the same rate a stock node gets. Without the floor, `bench_poll_rate_fast_node` measured 595 `info` calls a second, 10.8 percent of a core for pool and fake node together, and about 3000 new TCP connections left in TIME_WAIT every 5 s (the node client opens one connection per call). With the floor it measured 37 calls a second and 1.2 percent of a core. `template_poll_rate_is_bounded_and_backs_off_on_errors` checks that a 0.05 ms node cannot exceed 40 polls a second.
3. After a failed poll the wait doubles from that paced value on each failure in a row, up to 1500 ms, which is the previous fixed interval: a node that is down or restarting gets no more load than before this change, and a single failed call costs one extra round trip, not 1500 ms. A larger `--template-poll-ms` is still respected.

Headers and the template are still fetched only when the tip hash changes or the job is 30 s old.

`bench_template_real_node` mines blocks on an in process devnet node and times block connected on the node to each miner holding the new job. `bench_template_fanout_and_accept` runs against the fake node, where the 25 ms floor sets the pace.

| measurement | before p50 | before p95 | after p50 | after p95 |
|---|---|---|---|---|
| real devnet node, 1 miner: block on node to miner holding job | 691 | 1367 | 27.20 | 46.01 |
| real devnet node, 100 miners: block on node to last miner holding job | 879 | 1028 | 36.16 | 43.51 |
| fake node, 1 miner: tip change to miner holding job | 1136 | 1414 | 12.54 | 21.50 |
| fake node, 100 miners: tip change to last miner holding job | 1189 | 1471 | 7.72 | 34.36 |
| fake node, 1000 miners: tip change to last miner holding job | 292 | 1258 | 30.60 | 43.53 |

The real node before row was taken with the 1500 ms poll and 6 blocks, so its p50 is one sample from a uniform wait. On a tip change the template is now built and sent before the `get_headers` and `mempool` calls that feed the dashboard; before, each of those cost one more 25 ms node round trip ahead of the miners (the after p50 was 45.93 ms with the old order, 27.20 ms with the new one). What is left is about one `info` wait (0 to 25 ms) plus one `get_block_template` (25 ms). The cost: pool and node CPU together over 10 s went from 0.3 percent of one core at 1500 ms to 1.3 to 2.0 percent at the paced rate (two runs). A 1000 miner fanout after the template is built takes about 13 to 16 ms (first to last miner).

### RandomX verifier pool

The pool verified every share on one `RandomXEngine` behind one mutex, under a semaphore of 4. Four shares in flight queued on the mutex, and the rest queued on the semaphore. `src/verify.rs` now keeps a pool of engines: a share takes an idle engine, or creates one if fewer than the capacity exist, and returns it when done. Each engine keeps its own `RandomXVM` per seed, so a hash never waits on another hash.

The capacity is `min(available CPUs, available memory / (258 MB x 2))`, worked out once at start, or `--verify-threads` when set. Available memory is `MemAvailable`, or the cgroup headroom (`memory.max` minus `memory.current`) when that is smaller, so a container with a memory limit is sized by its limit. 258 MB is the RSS growth measured for one light engine on its first seed (`bench_randomx_modes`). The factor 2 is because an engine keeps up to two seeds (`MAX_CACHED_RANDOMX_VMS` in the node crate) across an epoch boundary. On this host it came to 22 (memory bound, about 10 GB available). On a 2 vCPU, 4 GB server it is 2. Engines are created only when shares actually arrive at the same time, so a quiet pool still holds one. A new engine pays the light cache init once, measured at about 400 ms alone and 2 s when 16 are built at once on this loaded host.

The verification is unchanged: `RandomXEngine::hash_header` from the node crate on the job's seed and the share's header, the same call and the same reject reasons. `concurrent_hashes_use_separate_engines_and_agree` checks that pooled engines give the same hash as a fresh engine.

| measurement | before p50 | before p95 | after p50 | after p95 |
|---|---|---|---|---|
| 1 submitter: coordinator total | 27.07 | 33.22 | 28.80 | 35.85 |
| 4 submitters: wait for an engine (semaphore and mutex before, pool after) | 71.66 | 87.35 | 0.001 | 0.002 |
| 4 submitters: coordinator total | 99.56 | 120 | 40.62 | 74.81 |
| 16 submitters: wait for an engine | 353 | 393 | 0.001 | 0.002 |
| 16 submitters: coordinator total | 382 | 417 | 76.16 | 185 |
| 4 submitters: websocket submit sent to ack received | 101 | 115 | 36.68 | 115 |
| 16 submitters: websocket submit sent to ack received | 381 | 421 | 113 | 203 |

The before engine wait is the sum of the semaphore and mutex rows. Load during the after run was 82 to 109 on 48 threads, against 60 before. The after hash time rises with concurrency (26 ms alone, 47 ms p50 at 16) because 16 RandomX hashes now really run at once on a host that is already full. The ledger commit also rises under concurrency (1.8 ms alone, 17.8 ms p50 at 16), because shares that used to arrive one at a time now reach the ledger's single write lock together. That is the next queue.

### A lagging miner gets the latest job once

The pool told miner sessions about new jobs on a `broadcast::channel(64)` that carried only the `clean_jobs` flag, and each session then read `current_job()` under the coordinator lock. When a session fell 64 notifications behind (it was busy in a slow share verification, or its socket was slow), `RecvError::Lagged` was ignored and it then replayed every notification still queued, sending the same current job up to 64 times. The `clean_jobs` flag of the dropped notifications was lost, so a tip change hidden in the lag could reach the miner as a non clean job.

`lagging_miner_gets_the_latest_job_exactly_once` (in `tests/job_feed.rs`) reproduces it. It holds the one verifier engine so the miner's session is stuck in a submit, publishes 100 templates with 10 tip changes, then releases the engine. Before the fix it failed with "got it 64 times among 65 frames". Now the coordinator publishes on a `watch` channel holding the latest job as an `Arc<BlockTemplateJob>` and a counter of clean jobs. A session that wakes up reads only the newest value, sends that job once, and marks it clean if the counter moved since its last send. It never replays superseded jobs, and it no longer takes the coordinator lock to read the job. The first job on connect also comes from the feed, after subscribing, so a job published during the handshake cannot be missed. `forced_refresh_and_tip_change_reach_the_miner_as_clean_jobs` covers the normal path.

A slow miner only blocks its own session task: the send happens inside that session's `select!` loop and holds no shared lock. Fanout cost is unchanged within noise: template served to the last of 1000 miners holding it took 14 to 20 ms in three runs after, 13 to 16 ms before.

### Found block goes to the node before the bookkeeping

A winning share waited for its ledger write (1.7 ms alone, up to 17.8 ms p50 under 16 concurrent submitters) and the vardiff update before `submit_block` went out. Now `submit_block` is sent right after the hash check. The share is then written and the found block recorded in the same order as before, so the PPLNS snapshot in `record_found_block` still includes the winning share. If the winning share's ledger write fails after the node accepted the block, the block is still recorded (before, a failed share write returned early and lost the block record too). `found_block_reaches_the_node_before_the_share_is_written` (in `tests/block_submit.rs`) failed before the change: the ledger already held the winning share when the fake node saw `submit_block`.

What runs before the submit is unchanged and still all of it: unknown worker, nonce outside the worker's slice, unknown or expired job, duplicate nonce (inserted into the job's nonce set under the coordinator lock, so two copies of a share cannot both pass), the RandomX hash, and the share target check. A share on a superseded job (the tip moved, inside the 2 s grace) is still credited as a share and is never submitted as a block. Tests: `duplicate_winning_share_is_rejected_before_submit_block` (the same winning nonce twice: one `submit_block`, one accepted share, one rejected share with reason `duplicate share`; out of slice and unknown job reasons unchanged) and `winning_share_on_a_superseded_job_is_credited_but_never_submitted`.

Crash and failure cases, and what each does to PPLNS:

1. The pool dies after `submit_block` and before the share write. Neither the winning share nor the block is in the ledger, so they cannot disagree after a restart: the share and the block record are each one redb transaction, and the block record is only written after the share. The block is on chain paying the pool wallet but not in the ledger, so its reward is not split to miners until the operator records it. That was already true before this change for a crash between `submit_block` and `record_found_block`; the window now also covers the share write, about 1.7 ms longer. `pool_killed_after_submit_block_restarts_with_share_and_block_both_absent` stops the pool while the fake node is inside `submit_block`, restarts it on the same data dir, and checks that the ledger holds neither the winning share nor a block, that the other miner's 3 shares are intact, and that the next block found pays only shares the ledger holds.
2. The node accepted the block, then the share write fails twice (disk full, I/O error). Before this change that returned early and the block was never recorded at all. Now the block is recorded without the winning share, and the log line names the address, worker, difficulty, height and timestamp, so the operator can add it by hand. The loss to the finder is one share's weight: its difficulty divided by the window work (`--pplns-window-factor` times the expected block work, 2 blocks of work by default). Because vardiff keeps share difficulty near `--target-share-secs` of a worker's hashrate, that is about 20 s of the finder's work out of a window of two block times, so a fraction of a percent of the reward. If the share write fails, the found block write on the same database is likely to fail too, and then the log line `block ... is NOT in the ledger; credit it manually` already covers it.

The ledger itself is written in the same order and with the same values as before. `share_sequence_replayed_in_the_old_order_gives_the_same_ledger_state` sends 40 shares from three miners through the live pool on an easy target (so several of them are blocks), then replays the same sequence (address, credited difficulty, block found) through the ledger calls in the old order, share then block, into a second ledger, and compares every block's PPLNS weights, reward and finder and every miner's accepted shares, blocks found and pending balance.

| measurement | before p50 | before p99 | after p50 | after p99 |
|---|---|---|---|---|
| share received to `submit_block` sent | 28.89 | 32.03 | 25.94 | 27.50 |
| share received to ack ready on a block | 51.98 | 62.42 | 49.78 | 70.37 |

What is left before the submit is the RandomX light hash (about 24 ms). The final run at `d747eb4` measured 30.77 ms p50 on a busier host, so the 1.7 ms saved is smaller than the run to run noise of the hash; the change matters most under concurrency, where the ledger lock wait reached 17.8 ms p50. The ack on a block still waits for the found block record, the pool address rotation (a `seen_addresses` RPC) and a fresh template (a `get_block_template` RPC), so the new job reaches miners straight after the block. Against a stock node those two RPCs cost about 25 ms each.

## Decisions with numbers, nothing changed

### Connection cost, keepalive and idle timeout

With 1000 miners connected, the test process (pool and all fake miners together) grew by 265 kB per miner, so the pool side is at most that. Each miner is one tokio task and one socket. Accept to first job is 0.08 to 0.11 ms p50 at 1, 100 and 1000 connected, and a reconnect costs the same, so a dropped connection costs a miner about one round trip plus its own reconnect backoff.

The pool pings every `min(--worker-idle-secs / 3, 15 s)` and drops a miner after `--worker-idle-secs` (90 s) with nothing received. Both match the released miner's own timers in the node crate's `pool.rs`: the miner pings every 15 s (`PING_INTERVAL`) and drops the pool after 45 s with nothing received (`IDLE_READ_TIMEOUT`). The pool's 15 s ping means the miner sees traffic three times inside its 45 s window, and the pool's 90 s limit is six missed miner pings. Nothing measured here argues for other values, so they stay.

### Ledger durability stays immediate

Each accepted share is one redb write transaction with `Durability::Immediate`, so one `fsync`. Measured on this host's NVMe (ext4), one 200 byte commit:

| durability | p50 ms | p95 ms | p99 ms |
|---|---|---|---|
| `Immediate` | 1.52 | 5.12 | 5.52 |
| `Eventual` | 1.55 | 5.12 | 5.44 |
| `None` | 0.026 | 0.037 | 0.537 |

`Eventual` saves nothing on Linux: in redb 2.6 it only differs on macOS (`F_BARRIERFSYNC`), and on Linux both call `fdatasync` (`file_backend/unix.rs`). The only cheaper level is `None`, which writes nothing durable until a later durable commit, and redb grows the file without bound if only `None` commits run. Using it for shares would mean a background task issuing a durable commit every so often, and a crash would lose every share since the last one: miners would lose credited work in the PPLNS window and their accepted counts would go backwards. The gain is about 1.5 ms per share at p50 against a 24 ms RandomX hash, or 6 percent of a share's time. At 16 concurrent submitters the ledger wait is larger (17.8 ms p50) because the single write lock serialises the fsyncs, but 16 shares arriving within one hash time is far above this pool's rate (next section). Not worth losing shares in a crash. Block found and payout records were never in scope and stay immediate.

### Verification stays in light mode

Full memory mode hashes in 2.76 ms against 22.6 ms for light, but it needs a 2.3 GB dataset that took 38.7 s to build on this host, rebuilt every RandomX epoch (2048 blocks, about 7 days at 300 s blocks) and at every pool restart. Light mode with the verifier pool reaches 44 hashes a second per engine, 592 at 16 threads (shared cache, `bench_randomx_modes`).

The share rate is set by vardiff: `--target-share-secs` defaults to 20 s per worker. So 1000 connected workers send about 50 shares a second. One light engine can verify 44 a second, and the pool now runs as many as the host allows, so even 1000 workers need about 2 busy engines. Full memory would cut per share latency by about 20 ms, but the price is 2.3 GB of RAM (more than half of a 4 GB server like the testnet box), 39 s without verification at every start and every epoch (shares would queue or be refused), and no throughput gain the pool needs. Light mode stays. If the pool ever needs it, the right shape is one shared dataset with per thread VMs, which needs the node crate API below.

### The node crate as a library

The pool already links the node crate (`scruple` in `Cargo.toml`, pinned by `Cargo.lock` to rev `77932b4` of the `TekkadanPlays/scruple` repository, which is that repository's current head; the `scruple-money/scruple` line is at `93795da`). It uses `pow::RandomXEngine`, the target helpers, `rpc::call_rpc`, `ChainInfo`, the pool protocol types and the wallet. What the crate offers that the pool does not use yet, and what is missing:

1. `RandomXMiner` (`pow.rs`) has light and full memory modes and shares one cache or dataset across worker threads, but only inside its own mining loops. Its public `hash_header` takes `&mut self` and creates a new VM on every call; it measured the same as `RandomXEngine` in light mode (22.30 against 22.63 ms p50), so VM creation is cheap next to a light hash. The shared cache types (`SharedCache`, `SharedDataset`) are private, so a pool cannot hold one cache and hand a VM to each thread. That is why the verifier pool keeps one `RandomXEngine`, and so one 258 MB cache, per engine. A `Send + Sync` verifier in the node crate would let N threads share one cache (258 MB total instead of 258 MB per engine) or one dataset. Suggested API, additive:

```rust
pub struct RandomXVerifier { /* Arc of the shared cache or dataset per seed, a pool of VMs */ }
impl RandomXVerifier {
    pub fn new(mode: RandomXMode) -> Self;
    pub fn hash_header(&self, seed: Hash32, header: &BlockHeader) -> Result<Hash32, PowError>;
}
unsafe impl Send for RandomXVerifier {}
unsafe impl Sync for RandomXVerifier {}
```

   `hash_header(&self)` would take a VM from an internal free list (creating one from the shared cache when empty) and return it after the hash. The memory saving on this host would be up to 21 x 258 MB with 22 engines.

2. `rpc::call_rpc` opens a new TCP connection per call, sends `Connection: close`, and sets no `TCP_NODELAY`. The server side (`start_rpc_with_addr`) accepts on a non blocking listener and sleeps 25 ms whenever no connection is waiting, so every call from any client costs up to 25 ms. That one sleep is the floor of every number in the template path. Two changes in the node crate would remove it, and the first is enough: (a) a blocking accept, or a poll based wait, instead of `thread::sleep(25 ms)` on `WouldBlock`; (b) a long poll call that answers when the tip changes:

```text
method: wait_tip
params: { "known_tip": "<hex>", "timeout_ms": <u64> }
result: the same object as `info`, sent as soon as the tip differs from known_tip, or after timeout_ms
```

   With `wait_tip` the pool would learn a new tip as soon as the node connects the block, with one open request instead of 40 polls a second. What it would save, from today's numbers: the remaining 27 to 36 ms p50 from block on the node to miners is about one poll wait (0 to 25 ms) plus one `get_block_template` call (25 ms, nearly all of it the accept sleep). Fix (a) alone takes the 25 ms sleep out of both calls; (b) also takes out the poll wait.

3. Following the chain in process. The node binary builds its state as `ChainState::open_with_config(params, data_dir, ...)`, wraps it in `NodeContext::new_with_config(chain, NodeContextConfig { peers, listen, ... })`, then `start_p2p` and `start_rpc_with_token` (`main.rs` of the node). All of these are public, and `tests/pool_roundtrip.rs` already runs a whole devnet node inside the pool's test process. A pool binary could do the same and read the tip and build templates from its own `ChainState`, with no RPC at all. Costs: a second full copy of chain state next to the existing node (the mainnet `chain.redb` is about 17 MB now, plus the node's own RandomX engine of 258 MB or more for block validation), its own P2P connections and initial sync, and the pool binary would carry consensus code. The real risk is consensus: the pool's linked rev and the node the operator runs are separate builds, and the `scruple-money/scruple` line (head `93795da`) does not contain the pinned rev at all. A pool that validates blocks with an older consensus could follow a different chain from the node next to it, and build templates on a block the network rejected, so every block it found would be orphaned. With RPC the node is the only judge of validity, and that must not change for a gain of about 30 ms. Not recommended. The node side fixes in point 2 give most of the gain with none of the risk.
