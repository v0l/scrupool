# scrupool

A PPLNS mining pool for [Scruple](https://scruple.money) (XSL). One Rust binary runs the pool, the miner WebSocket endpoint, the public JSON API and the dashboard website.

The miner wire protocol is still called `scruple-pool-v1`. That name is kept on purpose so existing miners keep working.

## Connecting a miner

```bash
scruple mine --pool wss://your-pool.example/ws --to xsl1... --threads 8 --full-mem
```

The payout address is the login. There are no accounts or passwords. In the Scruple GUI, switch the miner toggle to Pool Mining, choose Add Pool and paste the endpoint. Use `ws://` only for a pool on a trusted network.

## Running

The pool needs a Scruple node with its RPC reachable and its `.cookie` file readable.

```bash
cd web && bun install --frozen-lockfile && bun run build && cd ..
cargo build --release

scruple node --network mainnet --data-dir ./node-data --txindex
target/release/scrupool \
  --network mainnet \
  --data-dir ./pool-data \
  --node-rpc 127.0.0.1:18332 \
  --rpc-cookie ./node-data/.cookie \
  --pool-name "My Pool" \
  --site-url https://pool.example
```

The pool looks up its own payout transactions with the node's `get_tx` call, which needs the node to run with `--txindex`. That flag cannot be combined with `--prune`.

### Scruple version

The pool links the `scruple` crate from `https://github.com/v0l/scruple.git` (upstream plus full memory share verification) and the node image builds the same repository, both pinned to the same commit. The pool library and the node it talks to must be the same line, so they are always bumped together.

The rev is written in `Cargo.toml` (`rev = "..."`), in `Cargo.lock` and once in `docker/node.Dockerfile` (`ARG SCRUPLE_REV`). To bump it, change those, run `cargo update -p scruple` (never a blanket update) and check them with:

```bash
scripts/check-scruple-rev.sh
```

The same check runs in `cargo test --test scruple_rev`. The current pin is the upstream master merge of the `wait_tip` and shared verifier work, commit `dfd6d91aef9c41b175edddad2f033bd7c819b7d4`.

### Docker

```bash
cp .env.example .env
docker compose up -d --build
```

`compose.yaml` starts two services, `node` (a Scruple full node built from `docker/node.Dockerfile`) and `pool` (built from `Dockerfile`). Settings come from `.env`, see `.env.example`. The pool listens on `127.0.0.1:${POOL_PORT}` and expects a reverse proxy in front for TLS. The node's P2P port is published, its RPC port is not.

| Variable | Used for | Default |
|---|---|---|
| `NETWORK` | `mainnet`, `testnet` or `devnet` | `mainnet` |
| `P2P_PORT` | node P2P port | `18333` |
| `RPC_PORT` | node RPC port | `18332` |
| `EXTERNAL_ADDR` | node public address, required | none |
| `POOL_PORT` | host port for the pool | `8334` |
| `POOL_NAME` | pool name | `Scruple Pool` |
| `SITE_URL`, `FEE_ADDRESS` | site URL, fee address | empty |
| `FEE_BPS` | pool fee in basis points | `0` |
| `MIN_PAYOUT_GRAINS` | smallest payout | `1000000` |
| `MAX_CONNS_PER_IP` | connections per source IP | `32` |
| `NODE_DATA`, `POOL_DATA` | host directories for node and pool state | `./node-data`, `./pool-data` |
| `DATA_UID`, `DATA_GID` | user the containers run as | `10001` |
| `POOL_IMAGE`, `NODE_IMAGE` | image names the services build and run | `scrupool`, `scrupool-node` |
| `INITIAL_SHARE_DIFF` | starting share difficulty for a new worker | `8192` |
| `PAYOUT_INTERVAL_SECS` | how often maturity and payouts are checked | `15` |
| `PAYOUT_COOLDOWN_SECS` | minimum seconds between batch payout transactions, `0` disables | `1800` |

The `pool` image alone is also usable. It runs as user 10001, keeps state in the `/data` volume and listens on `0.0.0.0:8334`.

### Backup, restore and rollback

`scripts/restore-drill.sh` runs every step below against a throwaway devnet stack (temp directories, its own compose project and ports, nothing leaves the machine) and fails on the first mismatch. It needs docker, jq and rsync and takes about six minutes. Set `KEEP=1` to keep its temp directory, and `LEGACY_REF` (default `6fbc280`) to the last commit before the schema guard, which it rolls back to on a ledger the guarded build has stamped.

Back up with the pool stopped, so the ledger file is consistent. Copy the ledger, the wallet and the mnemonic, and keep the mnemonic offline too:

```bash
docker compose stop pool
mkdir -p backup && cp "$POOL_DATA/pool.redb" "$POOL_DATA/pool-wallet.json" "$POOL_DATA/pool-wallet.mnemonic" backup/
docker compose start pool
```

Check a backup against the node without touching the live ledger:

```bash
docker compose run --rm --no-deps -T -v "$PWD/backup:/backup" --entrypoint scrupool pool \
  ledger verify --network "$NETWORK" --ledger /backup/pool.redb --node-rpc "node:${RPC_PORT}" --rpc-cookie /node/.cookie
```

Restore after losing the pool data directory. The wallet is rebuilt from the mnemonic with the node image's `wallet recover`, then `wallet rescan` finds its outputs on the node, then the ledger and mnemonic are copied back:

```bash
docker compose stop pool
docker compose run --rm --no-deps -T -v "$POOL_DATA:/pool" --entrypoint scruple node \
  wallet recover --wallet /pool/pool-wallet.json < backup/pool-wallet.mnemonic
docker compose run --rm --no-deps -T -v "$POOL_DATA:/pool" --entrypoint scruple node \
  wallet rescan --network "$NETWORK" --rpc "node:${RPC_PORT}" --data-dir /data --wallet /pool/pool-wallet.json
cp backup/pool-wallet.mnemonic backup/pool.redb "$POOL_DATA/"
chmod 600 "$POOL_DATA/pool-wallet.mnemonic"
docker compose start pool
```

Upgrade with a backup and a `prev` tag of the running image, roll back by putting the tag back:

```bash
docker tag scrupool scrupool:prev
docker compose up -d --build pool

docker compose stop pool
docker tag scrupool:prev scrupool
docker compose up -d --no-build pool
```

The ledger stores a schema number in its `meta` table. A build refuses to open a ledger with a newer schema than it knows: the pool exits with `ledger schema N is newer than this build supports` and leaves the ledger content unchanged. If an upgrade moved the schema, a rollback therefore needs the ledger backup taken before the upgrade: stop the pool, copy `pool.redb` back, and start it. Shares and payouts made after that backup are lost from the ledger, so pause payouts before upgrading a schema.

## Settings

Every setting is a flag, an environment variable, or a key in a TOML file passed with `--config <file>` (or `SCRUPLE_POOL_CONFIG`). A flag wins, then the environment, then the file. `scrupool config check` prints the settings that end up in force with the fee address masked and the passphrase redacted, and an unknown key in the file is an error that names the key.

| Flag | Environment variable | Default | Meaning |
|---|---|---|---|
| `--network` | `SCRUPLE_POOL_NETWORK` | `mainnet` | `mainnet`, `testnet` or `devnet` |
| `--listen` | `SCRUPLE_POOL_LISTEN` | `0.0.0.0:8334` | HTTP and WebSocket bind address |
| `--data-dir` | `SCRUPLE_POOL_DATA_DIR` | `./pool-data` | state directory |
| `--node-rpc` | `SCRUPLE_POOL_NODE_RPC` | `127.0.0.1:18332` | node JSON-RPC host and port |
| `--rpc-cookie` | `SCRUPLE_POOL_RPC_COOKIE` | none | node `.cookie` file, or the raw 64 character token |
| `--pool-name` | `SCRUPLE_POOL_NAME` | `Scruple Pool` | name shown in the welcome message, stats and page titles |
| `--site-url` | `SCRUPLE_POOL_SITE_URL` | none | public URL for canonical links, Open Graph tags and the sitemap. Without it the request host is used |
| `--web-dir` | `SCRUPLE_POOL_WEB_DIR` | `web/dist` | directory holding the built dashboard, read on each request. A blank value means the default. Relative paths are relative to the working directory. The image sets `/app/web` |
| `--fee-bps` | `SCRUPLE_POOL_FEE_BPS` | `0` | pool fee in basis points, capped at 5000 |
| `--fee-address` | `SCRUPLE_POOL_FEE_ADDRESS` | none | address that receives the fee. With no fee address no fee is charged |
| `--fee-address-file` | `SCRUPLE_POOL_FEE_ADDRESS_FILE` | none | file holding the fee address, read again before each block settles |
| `--min-payout-grains` | `SCRUPLE_POOL_MIN_PAYOUT_GRAINS` | `10000000` | smallest pending balance that gets paid. 1 XSL is 100000000 grains. The code never goes below the node's dust floor of 5000 |
| `--pplns-shares` | `SCRUPLE_POOL_PPLNS_SHARES` | `200000` | most recent shares looked at when a block is found |
| `--pplns-window-factor` | `SCRUPLE_POOL_PPLNS_WINDOW_FACTOR` | `2` | window length as a multiple of one block's expected work, 0 means the share cap only |
| `--initial-share-diff` | `SCRUPLE_POOL_INITIAL_SHARE_DIFF` | `8192` | starting share difficulty for a new worker |
| `--min-share-diff` | `SCRUPLE_POOL_MIN_SHARE_DIFF` | `4` | lowest share difficulty |
| `--target-share-secs` | `SCRUPLE_POOL_TARGET_SHARE_SECS` | `20` | seconds between shares that difficulty retargeting aims for |
| `--max-conns-per-ip` | `SCRUPLE_POOL_MAX_CONNS_PER_IP` | `32` | WebSocket connections per source IP |
| `--template-poll-ms` | `SCRUPLE_POOL_TEMPLATE_POLL_MS` | `0` | extra pause between template polls, at most 10000. The pool waits for the longest of this, the last `info` round trip and 25 ms (the measured stock node round trip), so it polls at most 40 times a second. After failed polls the wait doubles each time, up to 1500 ms |
| `--verify-threads` | `SCRUPLE_POOL_VERIFY_THREADS` | `0` | most RandomX verifications running at once. All of them share one light cache of about 258 MB per seed (two seeds at most). 0 means the CPU count |
| `--verify-full-mem` | `SCRUPLE_POOL_VERIFY_FULL_MEM` | `false` | verify against a full RandomX dataset, several times faster when shares arrive in bursts. Needs about 2.1 GB more memory. Light mode is used while the dataset builds |
| `--payout-interval-secs` | `SCRUPLE_POOL_PAYOUT_INTERVAL_SECS` | `15` | how often maturity and payouts are checked, kept between 1 and 300 |
| `--payout-cooldown-secs` | `SCRUPLE_POOL_PAYOUT_COOLDOWN_SECS` | `1800` | minimum seconds between batch payout transactions, so payouts batch up instead of paying out right away. 0 disables it, at most 3600. Block maturity and settlement keep running every cycle |
| `--trusted-proxies` | `SCRUPLE_POOL_TRUSTED_PROXIES` | none | comma separated proxy addresses whose `X-Forwarded-For` is trusted for the per-IP connection cap. Loopback is always trusted. Set this to your reverse proxy's address when it is not on loopback, for example the Docker bridge gateway `172.18.0.1` |
| `--keepalive-secs` | `SCRUPLE_POOL_KEEPALIVE_SECS` | `15` | the pool sends each worker a WebSocket ping this often. 15 s is the cadence the pool and the released miner already used, and a peer that pings more slowly widens the limit. Zero is refused at start |
| `--missed-keepalives` | `SCRUPLE_POOL_MISSED_KEEPALIVES` | `6` | a worker is dropped only after this many keepalive periods, plus the measured round trip, pass with no byte moving in either direction. The default keeps the old 90 s limit of `--worker-idle-secs` (15 s x 6), so a deployment that set `SCRUPLE_POOL_WORKER_IDLE_SECS=N` should set `SCRUPLE_POOL_MISSED_KEEPALIVES` to N / 15. Zero is refused at start |
| `--wallet-passphrase` | `SCRUPLE_POOL_WALLET_PASSPHRASE` | none | encrypts `pool-wallet.json` at rest |
| `--expose-public-miners` | `SCRUPLE_POOL_EXPOSE_PUBLIC_MINERS` | `false` | show shortened addresses, worker names and the fee address on the public API |
| `--admin-pubkeys` | `SCRUPLE_POOL_ADMIN_PUBKEYS` | none | comma separated hex or npub keys allowed to call the admin API. Empty means the admin routes do not exist. A bad entry stops the start |
| `--admin-window-secs` | `SCRUPLE_POOL_ADMIN_WINDOW_SECS` | `60` | how far a signed request time may differ from now, at most 60 |
| `--log-level` | `SCRUPLE_POOL_LOG_LEVEL` | `info` | `error`, `warn`, `info`, `debug` or `trace`, or a filter like `scrupool=debug` |
| `--log-file` | `SCRUPLE_POOL_LOG_FILE` | `<data-dir>/scrupool.log` | path of the rotating log file. Empty or unset means stdout only |
| `--log-free-share` | `SCRUPLE_POOL_LOG_FREE_SHARE` | `20` | denominator of the free space of the data directory's file system that the log may use. The shown `--log-keep-days` default is that share divided by the measured daily log volume in the Logging section below. 20 (a twentieth) is a chosen default, not a measurement: it keeps the log budget at a twentieth of the disk |

## Logging

Diagnostics go through `tracing` with `tracing_subscriber`, the standard facade the pool already used. File logging and rotation come from a maintained library. The pick and the runner up:

| Candidate | Licence | Last release | Platforms | What it adds to the build |
|---|---|---|---|---|
| `tracing-appender` (picked) | MIT | 0.2.6, 2026-12-15 | Linux, Windows, macOS (tokio project) | A small `time` dependency, a non blocking writer thread, rolling files with retention by count |
| `flexi_logger` (runner up) | MIT | 0.32, 2025 | Linux, Windows, macOS | Its own `log` facade and a size rotation option, but a second facade next to `tracing` |

`tracing-appender` was picked because the pool already builds on `tracing`: one facade and one formatting path for both streams, and rolling files with retention out of the box. `flexi_logger` would add a second facade for the size rotation it offers, which the pool does not need. Rotation is daily, writes go through a non blocking worker so a slow disk never stalls share handling, and the number of kept files comes from `--log-keep-days` (environment `SCRUPLE_POOL_LOG_KEEP_DAYS`), whose shown default is computed at start: the free space of the data directory's file system (`statvfs`) divided by `--log-free-share` (`SCRUPLE_POOL_LOG_FREE_SHARE`, default 20), divided by the shipped daily log volume, never below 1 day.

The shipped daily volume is the larger of two measured figures. The churn figure is the one that sizes retention: the pool writes nothing at info in steady operation, and 736 bytes a reconnect at the churn rate is about 100 MB a day.

- 100,631,459 bytes a day, the reconnect churn figure, from the one churn run that passed on 16 Dec 2026 on this build (`journalctl --user -u ib-sp2776-record5`, the unit of `cargo test --release --test latency -- --ignored --nocapture --test-threads 1 churn_log_volume_stays_within`, the line `log volume with 50 miners reconnecting every 10s at info level: 699056 bytes over 10.0 minutes and 950 reconnects = 69883 bytes per minute, 100631459 bytes per day, 736 bytes per reconnect`): 699,056 log bytes over 600 s, 50 fake miners disconnecting and reconnecting every 10 s against the fake node at the default level, 950 reconnects, 699,056 / 600 x 86400 = 100,631,459 bytes a day, 736 bytes per reconnect. Re-measure with `cargo test --release --test latency -- --ignored --nocapture --test-threads 1 churn_log_volume`.
- 84,537 bytes a day, the deployed mainnet pool, `docker logs --since 24h scrupool 2>&1 | wc -c` on the mainnet host, 84,537 bytes in 465 lines over 24 h, taken 16 Dec 2026 by the supervisor. The deployed image is the build from before issue 2737 (`scrupool:0771e27`), so this is the old `println` volume, not the new log; re-measure on the new build after the next deploy. The testnet host in the same window wrote 551 bytes (4 lines).

The keep days default is the free space of the data directory's file system divided by `--log-free-share`, divided by the larger of those two figures, never below 1 day. A day of the churn case needs about 2 GB of free space at a share of 20; 100 GB free keeps 49 days (a 5 GB budget); 5 GB free keeps 2. The value 20 is a chosen default, not a measurement: it keeps the log budget at a twentieth of the disk.

The service normally runs in Docker Compose, where stdout is the log that `docker logs` and the log shipper see; the file is for debugging on the host without a log shipper, and lives in the data directory next to the ledger. Set `--log-file` to an empty value for stdout only.

The level is set by `SCRUPLE_POOL_LOG_LEVEL` or `--log-level` at start. `scrupool log` reads the file from the command line:

```bash
scrupool log path              # where the log file is
scrupool log tail [lines]      # last lines, 100 by default
scrupool log export <output>   # every rotated file concatenated, oldest first
scrupool log level [level]     # print the level, or set it for this process
```

A panic writes its location, payload and backtrace to the log before the process ends. Wallet files, the mnemonic, RPC cookies and full payout addresses are never logged: a canary test in `src/logging.rs` sends a passphrase and a full address through `config check` and checks neither survives. Addresses that must appear in a log line are shortened by `src/redact.rs`.

## Disconnect reasons

Every worker session ends with one `worker disconnected` warning and one count in the operator dashboard table `Disconnect reason`. The `end=` field and the table use these words:

| Word | Meaning |
|---|---|
| `peer_closed` | the miner sent a close frame or the stream ended cleanly |
| `read_error` | reading the websocket failed, see below |
| `write_error` | sending to the miner failed |
| `idle_no_bytes` | no byte moved either way for the idle limit (`--keepalive-secs` x `--missed-keepalives` plus the round trip) |
| `job_feed_closed` | the pool stopped publishing jobs, normally a shutdown |

A `read_error` also carries `error_kind=` and `error=` in the log line, and a count in the `Read error kind` table. `error=` is the library error text cut to 160 characters, never payload bytes or tokens. The kinds are `protocol` (a bad frame or handshake rule, for example an unmasked client frame), `io_reset` (the connection was reset or cut without a close frame), `utf8` (a text frame that was not UTF-8), `capacity` (a message over the size limit) and `other`.

The pool also counts connections and read errors per source address in a window of `--keepalive-secs` x `--missed-keepalives` seconds (90 s by default, the idle limit). When one address passes `--max-conns-per-ip` connections or read errors inside a window, the pool logs `address connection churn over limit` once for that window, with the counts and the first and last time (unix seconds). The operator dashboard lists the top addresses. The pool never bans on its own: use the ban and limit actions.

## Operator API

The admin API is served on the main listener under `/admin`, and only when `--admin-pubkeys` is set. Every request carries `Authorization: Nostr <base64 event>`, a NIP-98 event (kind 27235) with the absolute `u` URL, the `method`, and for any request with a body or a write a `payload` tag holding the sha256 of the body. A key outside the list gets 403, a bad or reused event 401, and ten failures from one address within the window lock it out for the rest of the window.

The URL that is signed comes from the `Host` and `X-Forwarded-Proto` headers of the request, and `--site-url` is accepted as well when set. The operator page signs against the address it is opened on, so the admin works at whatever host you reach it through.

For a shell, `scrupool admin-token --nsec-file <path or -> GET <url> [body]` prints the header. It reads the secret key from a file or stdin, is for local use only, and the key never goes on the command line.

```bash
curl -H "$(scrupool admin-token --nsec-file ~/.nsec GET https://pool.example/admin/api/v1/health)" https://pool.example/admin/api/v1/health
```

Write routes, all `POST` with a JSON body that must contain `"confirm": true`, and every one adds an audit row with the signer, the event id, and the before and after values:

| Route | Body fields | Effect |
|---|---|---|
| `/admin/api/v1/payouts/pause` | `reason` | stops the settlement cycle from paying. Survives a restart |
| `/admin/api/v1/payouts/resume` | none | resumes payouts |
| `/admin/api/v1/payouts/settle` | none | runs one settlement cycle now, refused while paused |
| `/admin/api/v1/miners/restrict` | `address`, `kind` (`ban` or `limit`), `reason`, `reject_text`, optional `expires_at`, `max_workers` for a limit | the miner sees `reject_text` when refused |
| `/admin/api/v1/miners/unrestrict` | `address` | lifts a ban or limit |
| `/admin/api/v1/settings` | any of `fee_bps` (at most 5000), `min_share_diff`, `target_share_secs` (5 to 300) | applies at once and survives a restart |

`GET /admin/api/v1/controls` shows the pause flag, the current settings, their bounds and the restrictions. There is no route that edits balances, exports the wallet or spends outside the settlement code.

The operator page is `web/admin`, built by `bun run build` into `web/dist-admin` and served from `--admin-web-dir` under `/admin` on the main listener. Sign in with a NIP-07 browser extension if you have one, or paste the operator nsec into the sign-in box; the key stays in that browser tab and is never sent to the pool. With the compose file, set `ADMIN_PUBKEYS` in `.env` and open `https://your-pool/admin` through the same proxy and TLS as the public dashboard; the admin is no longer on a separate port.

Read routes, all `GET`: `/admin/api/v1/whoami`, `health` (node, template, process), `miners`, `shares` (rates, rejects by reason, verify queue and latency), `blocks`, `ledger` (balances owed, payouts, fees), `wallet` (spendable balance and solvency, read from the node), `audit` and `audit.jsonl`.

## Dashboard

The website in `web/` is built with Vite, Preact and TypeScript. The pool serves the built files from `--web-dir` on the same port as the API. Both dashboards have a light and dark theme toggle that follows the system setting by default and keeps the chosen theme in `localStorage` under `scruple-theme`, applied before first paint by an inline script that the Vite configs add to each page.

| Page | Content |
|---|---|
| `/` | live hashrate, history charts, network figures, a notice with a link to pools.scruple.money when the pool holds over 33% of the network hashrate, recent blocks, payouts and a leaderboard |
| `/connect` | the endpoint, a mining command for your address and the pool terms |
| `/miner/<address>` | workers, balances, hashrate history, payout history and a table of how each block was split |

The pages are prerendered with placeholders for the site URL and name, and the pool fills those in per request. It also serves `robots.txt` and `sitemap.xml`. The `/miner` pages are marked `noindex`.

The binary does not contain the dashboard. Build it with `bun run build` in `web/`, then run `cargo run` from the repo root, which finds `web/dist`, or point `--web-dir` at another build. Files are read on each request and cached by modified time, so a rebuild shows without a restart. Dotfiles, paths with `..`, backslashes or NUL, and symlinks that leave the directory are never served. If the directory has no `index.html` the pool logs the path at start, keeps the API and WebSocket up, and answers dashboard routes with 404 `dashboard not built`.

The Docker image builds `web/` in its own stage and copies `web/dist` to `/app/web`, with `SCRUPLE_POOL_WEB_DIR=/app/web`. The Rust layer does not depend on `web/`, so a dashboard change does not rebuild the binary. `scripts/check-web-types.sh [dir]` fails if a built file has an extension the pool has no content type for.

## Public API

All routes are `GET` and need no login.

| Route | Returns |
|---|---|
| `/healthz` | `ok` |
| `/api/v1/stats` | pool and network figures, the leaderboard, recent hashrate points |
| `/api/v1/blocks`, `/api/v1/payouts` | the latest 50 blocks and 50 payouts |
| `/api/v1/history?range=24h&points=288` | pool and network hashrate samples. `range` takes hours, days or weeks, for example `24h`, `30d`, `2w`, up to a year. `points` is 2 to 2000 |
| `/api/v1/miner/<address>` | that address's workers, balances, accepted and rejected shares and its estimated share of the next block |
| `/api/v1/miner/<address>/history` | that address's hashrate series, per worker. Takes `range` and `points` |
| `/api/v1/miner/<address>/earnings` | the address's payouts and, for each block it earned from, its share and credit |
| `/ws`, `/ws/pool` | the miner WebSocket |

Miner addresses are not shown publicly. The leaderboard identifies a miner by the first 8 hex characters of a blake3 hash of its address, and block finders and payout recipients are blanked unless `--expose-public-miners` is set. The per address routes need the full address.

## Data directory

| File | Content |
|---|---|
| `pool.redb` | the ledger: shares, found blocks with their payout weights, miner balances, payouts and unfinished payouts, per worker counters, 5 minute work buckets for hashrate history, and hashrate samples |
| `pool-wallet.json` | the pool's HD wallet, which receives block rewards and signs payouts. Encrypted if a passphrase is set |
| `pool-wallet.mnemonic` | the 24 word seed, written once when the wallet is created, mode 0600 |

Back up the mnemonic. It restores the wallet, and nothing else can pay out the balances recorded in the ledger.

To check a ledger against a node without changing it, run `scrupool ledger verify --ledger <pool.redb copy> --node-rpc <host:port> --rpc-cookie <cookie or node data dir> [--fee-address <address>]`. It prints every recorded block with its hash, the node's hash at that height, and the grains credited, still unpaid and already paid for blocks that are not on the node's chain.

## How payouts work

1. Every accepted share is stored with its difficulty. A worker's difficulty is retargeted so shares arrive about every `--target-share-secs`.
2. When a share meets the full network target, the pool submits the block to the node and records it. At that moment it fixes the payout weights: the most recent shares, newest first, until their difficulty adds up to `--pplns-window-factor` times the block's expected work or until `--pplns-shares` shares are used. Weights are summed per address. Who found the block does not matter, unless no shares exist yet, in which case the finder gets it all.
3. The block stays immature until it has the network's coinbase maturity (24 blocks on mainnet, 6 on testnet). Each payout check compares the stored hash with the node's chain. A match settles the block, a mismatch marks it orphaned and credits nothing. A settled block keeps being compared for 288 more blocks after maturity, a day of blocks at the 5 minute target. The node has no fixed reorg depth limit: it follows any chain with more work unless it is pruned, and a pruned node keeps at least 288 blocks of undo data (`MIN_PRUNE_KEEP`). If it has left the chain, it is orphaned, the credit still pending is taken back, and the part already paid out is recorded on the block as `unrecovered_grains`, since a payout cannot be clawed back.
4. Settling takes the fee (`--fee-bps` of the reward, only if a fee address is set) and credits it to the fee address. The rest is split by weight and added to each miner's pending balance. Integer rounding leaves a few grains, which go to the miner with the largest weight.
5. Miners whose pending balance is at least `--min-payout-grains` are paid in batches of up to 64 recipients, from the pool wallet's mature outputs. The on chain transaction fee is taken from the paid miners in proportion to their balances, and no miner pays more than one twentieth of their balance. A payout is written to the ledger before it is broadcast, and unfinished ones are reconciled at the next check, so a crash cannot pay twice or lose a balance.

The numbers on the site come straight from the ledger. `total_paid_grains` is the sum of recorded payouts. The per block table on `/miner/<address>` recomputes each credit with the same split code the settlement uses.

## Tests

```bash
cargo test --release
cd web && bun test && bun run check
```

The Rust tests include a payout settlement suite, a site test that serves the dashboard through the real router, and `tests/job_feed.rs` and `tests/block_submit.rs` for job delivery and found block ordering. The end to end test `end_to_end_pool_mining_maturity_and_fee_batch_payout` in `tests/pool_roundtrip.rs` currently fails on a share count check and stops the rest of that file, so run `cargo test --release --lib --test payout_settlement --test site --test job_feed --test block_submit` for a clean result.

The latency benches are ignored by default. Run them with:

```bash
ulimit -n 65536
cargo test --release --test latency -- --ignored --nocapture --test-threads 1
```

They start the pool against a fake node and fake miners inside the test process, plus a real devnet node for the RPC numbers. Results and the changes they led to are in `docs/latency.md`.

The wire protocol is in `docs/protocol.md`.

## Licence

MIT, see `LICENSE`.
