# Notes for agents

## Build and test

```bash
cd web && bun install --frozen-lockfile && bun run build && cd ..
cargo build --release
cargo test --release --lib --test payout_settlement --test site --test job_feed --test block_submit
cd web && bun test && bun run check
```

`cargo test --release` also runs `tests/pool_roundtrip.rs`. Its end to end test currently fails on a share count check and stops cargo, so run the targets above to get a clean result. Do not try to fix it as a side effect of other work.

Cargo builds compile RandomX. Run them with a memory cap of several GB.

## Rules

- This is a standalone repo with no upstream. Never push. Do not add remotes.
- Do not move, rename or delete the repo directory. The harness keeps its path.
- Web code is TypeScript in strict mode, Preact, Vite, bun. Use bun, commit `bun.lock`, no npm, yarn or pnpm. No hand written JavaScript.
- Do not write code comments. Name things so they read on their own. Leave existing comments alone.
- Every fact in the docs must be checked against the code. If you change a flag, default, route or path, change `README.md` and `docs/` in the same commit.
- A bug fix needs a regression test that fails first.
- Commit messages are a short subject with no prefix and no trailers.
- Write plain words in docs and UI text, with no em dashes or en dashes.
- Run Docker, browsers and anything with a window headless. Never open windows on the user's screen.
- Check any dashboard change at desktop width (1280) and phone width (390).

## Names that must not change

- `scruple-pool-v1` is the wire protocol name. The released miner sends it and the node crate defines it. Renaming it breaks every miner.
- The prefix `scruple-pool-miner-id-v1\0` in `miner_public_id` in `src/coordinator.rs` is hashed with the payout address to make the public miner id. Renaming it changes every leaderboard id.

## Where things are

See `docs/protocol.md` for the wire protocol and `docs/latency.md` for the latency benches (`tests/latency.rs`, ignored by default) and what they measured.

The operator API lives in `src/admin/` (NIP-98 auth, read routes, audited write actions) and its UI in `web/admin/`. It is served only on `--admin-listen` and does not exist without `--admin-pubkeys`. See the Operator API section of `README.md`.
