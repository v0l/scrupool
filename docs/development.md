# Development

## Layout

| Path | Content |
|---|---|
| `src/` | the pool library and binary, see `architecture.md` |
| `tests/` | integration tests |
| `web/` | the dashboard: Vite, Preact, TypeScript, bun |
| `docker/node.Dockerfile` | image for the Scruple node used by `compose.yaml` |
| `Dockerfile` | image for the pool, with the dashboard embedded |

## Build and run

```bash
cd web && bun install --frozen-lockfile && bun run build && cd ..
cargo build --release
target/release/scrupool --help
```

Build the dashboard first, because the binary embeds `web/dist` at compile time. If `web/dist` is missing, `build.rs` writes a placeholder page and the build still works.

Cargo builds compile RandomX and need cmake and clang, and they use a lot of memory. Give the build several GB.

## Tests

```bash
cargo test --release
```

| Target | Covers |
|---|---|
| unit tests in `src/` | ledger, PPLNS split, earnings, hashrate maths, fee allocation, pool tag, dashboard serving helpers |
| `tests/payout_settlement.rs` | settlement and payouts against a real in process devnet node, including crash recovery and orphaned blocks |
| `tests/site.rs` | the dashboard served through the real router, with placeholders filled, caching and 404s |
| `tests/pool_roundtrip.rs` | a real pool miner mining devnet blocks through the pool, then maturity and a payout |

The test `end_to_end_pool_mining_maturity_and_fee_batch_payout` in `pool_roundtrip.rs` currently fails on a share count check after the pool tag check passes. Cargo stops at the first failing target, so run the others with:

```bash
cargo test --release --lib --test payout_settlement --test site
```

Dashboard tests:

```bash
cd web
bun test
bun run check
```

## Dashboard development

```bash
cd web
bun install
POOL_URL=https://your-pool.example bun run dev
```

`POOL_URL` is the pool the dev server proxies `/api` and `/healthz` to. It defaults to `https://scruple.eu`.

`bun run build` runs the type check, the Vite build and the prerender step. The prerender step writes one HTML file per page with the placeholders `https://__SITE_URL__.invalid` and `__SITE_NAME__`, which `src/web.rs` replaces on each request. `bun run og` regenerates `public/og.png` and needs Chrome.

## Docker

```bash
docker build -t scrupool .
docker build -t scrupool-node -f docker/node.Dockerfile .
docker compose --env-file .env.example build
```

The pool image builds the dashboard with bun, builds the binary with Rust on Debian bookworm, and copies the binary into a slim image that runs as user 10001, with `/data` as its volume. The node image builds `scruple` from the git revision named by the `SCRUPLE_REV` build argument, which matches the `scruple` revision in `Cargo.lock`.

The `scruple` dependency is pinned by `Cargo.lock`. Update it with `cargo update -p scruple` and change `SCRUPLE_REV` in `docker/node.Dockerfile` to match.
