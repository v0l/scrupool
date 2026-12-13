# Architecture

scrupool is one binary built from a library crate (`src/lib.rs`) and a small `main`. The browser site in `web/` is compiled into it.

## Modules in `src/`

| File | Owns |
|---|---|
| `main.rs` | Parses `PoolConfig`, opens the coordinator, starts three things: the HTTP server, a loop that polls the node for block templates, and a loop that runs payouts. |
| `config.rs` | `PoolConfig`, every flag and environment variable, and the clamped intervals derived from them. |
| `coordinator.rs` | `PoolCoordinator`, the live state. Connected workers and their nonce slots, the current and recent block templates, share validation, difficulty retargeting, block submission, the pool wallet, hashrate figures, and the response types for the public API (stats, leaderboard, miner lookup, miner history, earnings). |
| `ledger.rs` | `PoolLedger`, the redb database. Shares, found blocks, miner balances, payouts, unfinished payouts, worker counters, hashrate buckets and samples. Also the PPLNS weight snapshot, the split function used by settlement, and the per miner earnings calculation. Every write takes one lock and one transaction. |
| `payouts.rs` | The settlement cycle: reconcile unfinished payouts, settle or orphan matured blocks, pick eligible miners, build and sign the batch transaction, record it, broadcast it. Also the transaction fee allocation across recipients. |
| `http.rs` | The axum router and the miner WebSocket session. API handlers are thin wrappers over coordinator methods. |
| `web.rs` | Serves the embedded dashboard: file lookup, SPA fallback, cache headers, and replacing the site URL and name placeholders. |
| `pooltag.rs` | Writes and reads the pool tag output in a block's coinbase. |
| `lib.rs` | Declares the modules. |

`build.rs` creates a placeholder `web/dist/index.html` when the dashboard has not been built, so the embed always has a folder to read.

## Data flow

1. The template loop asks the node for `get_block_template` when the chain tip changes or the template is stale. The coordinator adds the pool tag, keeps the job, and broadcasts it to every worker session.
2. A worker sends `submit` with a nonce. The coordinator checks the nonce is inside the worker's slice, the job is current, the nonce was not used before, and runs RandomX to verify the hash. The share is credited at the worker's difficulty.
3. If the hash also meets the network target, the block goes to the node with `submit_block`, and the ledger records the block with its PPLNS weights.
4. The payout loop settles blocks that reached maturity, then pays miners above the minimum.
5. The API handlers read the ledger and the coordinator and return JSON. The dashboard reads the same JSON.

## Dashboard

`web/` is a Vite and Preact app in TypeScript. `bun run build` type checks, builds, and then `scripts/prerender.ts` writes one HTML file per page with placeholders for the site URL and name. `rust-embed` packs `web/dist` into the binary and `web.rs` serves it.
