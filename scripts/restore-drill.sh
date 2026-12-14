#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo"

started=$SECONDS
work="$(mktemp -d /tmp/scrupool-drill.XXXXXX)"
export COMPOSE_PROJECT_NAME=scrupool-drill
export NETWORK=devnet
export P2P_PORT=48333
export RPC_PORT=48332
export POOL_PORT=48334
export EXTERNAL_ADDR=127.0.0.1:48333
export NODE_DATA="$work/node-data"
export POOL_DATA="$work/pool-data"
export DATA_UID="$(id -u)"
export DATA_GID="$(id -g)"
export POOL_IMAGE=scrupool-drill
export NODE_IMAGE=scrupool-drill-node
export MIN_PAYOUT_GRAINS=1000000
export INITIAL_SHARE_DIFF=16
export PAYOUT_INTERVAL_SECS=2
export ADMIN_PUBKEYS=
LEGACY_REF="${LEGACY_REF:-6fbc280}"

mkdir -p "$NODE_DATA" "$POOL_DATA"
: > "$work/empty.env"

cat > "$work/ports.yaml" <<EOF
services:
  node:
    ports: !override
      - "127.0.0.1:${P2P_PORT}:${P2P_PORT}"
      - "127.0.0.1:${RPC_PORT}:${RPC_PORT}"
  pool:
    ports: !override
      - "127.0.0.1:${POOL_PORT}:8334"
EOF

export COMPOSE_FILE="$repo/compose.yaml:$work/ports.yaml"
compose_main_files="$COMPOSE_FILE"
compose() { docker compose --env-file "$work/empty.env" "$@"; }
scr() { docker run --rm --user "$DATA_UID:$DATA_GID" --network host -v "$work:/w" -v "$NODE_DATA:/node:ro" --entrypoint scruple "$NODE_IMAGE" "$@"; }

step() { printf '\n== [%ss] %s\n' "$((SECONDS - started))" "$*"; }
die() { printf 'DRILL FAILED: %s\n' "$*" >&2; exit 1; }

cleanup() {
  status=$?
  docker rm -f "${COMPOSE_PROJECT_NAME}-miner" >/dev/null 2>&1 || true
  compose down -v >/dev/null 2>&1 || true
  docker rmi "$POOL_IMAGE" "$POOL_IMAGE:prev" "$POOL_IMAGE:guarded" "$POOL_IMAGE:legacy" "$NODE_IMAGE" >/dev/null 2>&1 || true
  if [ "${KEEP:-0}" = 1 ]; then echo "kept $work"; else rm -rf "$work"; fi
  echo "elapsed $((SECONDS - started))s, exit $status"
}
trap cleanup EXIT

wait_for() {
  local what="$1" tries="$2"; shift 2
  for _ in $(seq "$tries"); do
    if "$@" >/dev/null 2>&1; then return 0; fi
    sleep 2
  done
  die "timed out waiting for $what"
}

pool_healthy() { [ "$(curl -fsS "http://127.0.0.1:${POOL_PORT}/healthz")" = ok ]; }
pool_api() { curl -fsS "http://127.0.0.1:${POOL_PORT}$1"; }
chain_height() { scr info --network "$NETWORK" --rpc "127.0.0.1:${RPC_PORT}" --data-dir /node | awk '/^height:/ {print $2}'; }
mempool_empty() { scr info --network "$NETWORK" --rpc "127.0.0.1:${RPC_PORT}" --data-dir /node | grep -q '^mempool: *0 txs'; }

backup() {
  local dir="$1"
  mkdir -p "$dir"
  compose stop pool
  cp "$POOL_DATA/pool.redb" "$POOL_DATA/pool-wallet.json" "$POOL_DATA/pool-wallet.mnemonic" "$dir/"
  compose start pool
  wait_for "pool healthy" 30 pool_healthy
}

ledger_verify() {
  compose run --rm --no-deps -T -v "$1:/backup" --entrypoint scrupool pool \
    ledger verify --network "$NETWORK" --ledger /backup/pool.redb --node-rpc "node:${RPC_PORT}" --rpc-cookie /node/.cookie
}

wallet_balance() {
  compose run --rm --no-deps -T -v "$POOL_DATA:/pool" --entrypoint scruple node \
    balance --network "$NETWORK" --rpc "node:${RPC_PORT}" --data-dir /data --wallet /pool/pool-wallet.json
}

summary() {
  local backup_dir="$1"
  echo "--- ledger verify"
  ledger_verify "$backup_dir"
  echo "--- miner account"
  pool_api "/api/v1/miner/$MINER_ADDR" | jq -S -c '.account | {pending_grains, paid_grains, accepted_shares, rejected_shares, blocks_found}'
  echo "--- payouts"
  pool_api /api/v1/payouts | jq -S -c 'sort_by(.id)[] | {id, txid_hex, total_grains, fee_paid_grains, recipient_count}'
  echo "--- blocks"
  pool_api /api/v1/blocks | jq -S -c 'sort_by(.height)[] | {height, hash_hex, status, settled, reward_grains}'
  echo "--- pool wallet"
  wallet_balance
}

capture() {
  local name="$1"
  backup "$work/backup-$name"
  summary "$work/backup-$name" > "$work/summary-$name.txt"
  cat "$work/summary-$name.txt"
}

same_summary() {
  diff -u "$work/summary-$1.txt" "$work/summary-$2.txt" || die "summary $2 differs from $1"
  echo "summary $2 matches $1"
}

build_variant() {
  local name="$1" edit="$2"
  local dir="$work/tree-$name"
  mkdir -p "$dir"
  git ls-files -z --cached --others --exclude-standard | rsync -a --from0 --files-from=- ./ "$dir/"
  eval "$edit"
  echo "$dir/compose.yaml:$work/ports.yaml"
}

step "build and start image A from the tree"
mkdir -p "$work"
compose up -d --build
wait_for "pool healthy" 60 pool_healthy
version_a="$(docker run --rm --entrypoint scrupool "$POOL_IMAGE" --version)"
echo "image A: $version_a"

step "create a miner wallet and mine through the pool"
scr wallet new --wallet /w/miner.json > "$work/miner-wallet.txt"
MINER_ADDR="$(scr wallet list --network "$NETWORK" --wallet /w/miner.json | grep -o 'dxsl1[a-z0-9]*' | head -1)"
[ -n "$MINER_ADDR" ] || die "no miner address"
docker run -d --name "${COMPOSE_PROJECT_NAME}-miner" --user "$DATA_UID:$DATA_GID" --network host --entrypoint scruple "$NODE_IMAGE" \
  mine --network "$NETWORK" --pool "ws://127.0.0.1:${POOL_PORT}/ws" --to "$MINER_ADDR" --threads 4 >/dev/null
payouts_seen() { [ "$(pool_api /api/v1/payouts | jq length)" -ge 1 ] && [ "$(pool_api /api/v1/blocks | jq '[.[] | select(.settled)] | length')" -ge 6 ]; }
wait_for "settled blocks and a payout" 90 payouts_seen
docker rm -f "${COMPOSE_PROJECT_NAME}-miner" >/dev/null

step "settle the chain: confirm every payout, wait for a quiet ledger"
ledger_fingerprint() { pool_api /api/v1/payouts | jq -S -c 'length'; pool_api /api/v1/blocks | jq -S -c '[.[] | .status]'; }
for round in 1 2 3 4 5 6; do
  scr mine --network "$NETWORK" --rpc "127.0.0.1:${RPC_PORT}" --data-dir /node --blocks 2 --to "$MINER_ADDR" >/dev/null
  sleep 6
  before="$(ledger_fingerprint)"
  sleep 6
  after="$(ledger_fingerprint)"
  if [ "$before" = "$after" ] && mempool_empty; then break; fi
done
mempool_empty || die "mempool never emptied"
echo "chain height $(chain_height), payouts $(pool_api /api/v1/payouts | jq length)"

step "record the ledger and wallet state"
capture before
grep -q 'spendable: ℈0.00000000 XSL (0 grains' "$work/summary-before.txt" && die "pool wallet holds nothing, drill proves little"
grep -q '"paid_grains":[1-9]' "$work/summary-before.txt" || die "no payout recorded"
grep -q 'blocks_checked=[1-9]' "$work/summary-before.txt" || die "no blocks in ledger"
grep -q 'mismatched_not_orphaned=0' "$work/summary-before.txt" || die "ledger verify found mismatches"

step "restore drill: stop pool, delete pool data, recover wallet from mnemonic, rescan, copy ledger back"
compose stop pool
rm -rf "${POOL_DATA:?}"/* "${POOL_DATA:?}"/.[!.]* 2>/dev/null || true
[ -z "$(ls -A "$POOL_DATA")" ] || die "pool data dir not empty"
compose run --rm --no-deps -T -v "$POOL_DATA:/pool" --entrypoint scruple node \
  wallet recover --wallet /pool/pool-wallet.json < "$work/backup-before/pool-wallet.mnemonic"
compose run --rm --no-deps -T -v "$POOL_DATA:/pool" --entrypoint scruple node \
  wallet rescan --network "$NETWORK" --rpc "node:${RPC_PORT}" --data-dir /data --wallet /pool/pool-wallet.json
cp "$work/backup-before/pool-wallet.mnemonic" "$work/backup-before/pool.redb" "$POOL_DATA/"
chmod 600 "$POOL_DATA/pool-wallet.mnemonic"
compose start pool
wait_for "pool healthy after restore" 30 pool_healthy
capture restored
same_summary before restored

step "rollback drill: back up, tag the running image as prev, upgrade to image B (version bump only)"
backup "$work/backup-prev"
docker tag "$POOL_IMAGE" "$POOL_IMAGE:prev"
build_variant b "sed -i '0,/^version = \"0.1.0\"/s//version = \"0.1.1\"/' \"\$dir/Cargo.toml\"" > "$work/b.files"
export COMPOSE_FILE="$(cat "$work/b.files")"
compose up -d --build pool
wait_for "pool B healthy" 60 pool_healthy
version_b="$(docker run --rm --entrypoint scrupool "$POOL_IMAGE" --version)"
echo "image B: $version_b"
[ "$version_a" != "$version_b" ] || die "image B is not a different build"
capture upgraded
same_summary before upgraded

step "roll back to image A: retag prev, compose up without building"
export COMPOSE_FILE="$compose_main_files"
compose stop pool
docker tag "$POOL_IMAGE:prev" "$POOL_IMAGE"
compose up -d --no-build pool
wait_for "pool A healthy after rollback" 60 pool_healthy
[ "$(docker run --rm --entrypoint scrupool "$POOL_IMAGE" --version)" = "$version_a" ] || die "rollback did not restore image A"
capture rolledback
same_summary before rolledback

step "pre-guard rollback: image A stamped the ledger, roll back to the build from $LEGACY_REF that has no schema guard"
mkdir -p "$work/tree-legacy"
git archive "$LEGACY_REF" | tar -x -C "$work/tree-legacy"
grep -q LEDGER_SCHEMA_VERSION "$work/tree-legacy/src/ledger.rs" && die "$LEGACY_REF already has a schema guard"
docker tag "$POOL_IMAGE" "$POOL_IMAGE:guarded"
docker build -q -t "$POOL_IMAGE:legacy" "$work/tree-legacy" >/dev/null
[ "$(docker image inspect -f '{{.Id}}' "$POOL_IMAGE:legacy")" != "$(docker image inspect -f '{{.Id}}' "$POOL_IMAGE:guarded")" ] || die "legacy image equals image A"
backup "$work/backup-stamped"
compose stop pool
docker tag "$POOL_IMAGE:legacy" "$POOL_IMAGE"
compose up -d --no-build pool
wait_for "pre-guard pool healthy on a stamped ledger" 60 pool_healthy
capture preguard
same_summary before preguard
compose stop pool
docker tag "$POOL_IMAGE:guarded" "$POOL_IMAGE"
compose up -d --no-build pool
wait_for "guarded pool healthy again" 60 pool_healthy
capture reguarded
same_summary before reguarded

step "schema drill: image C moves the ledger schema, rollback to A must refuse to start"
build_variant c "sed -i 's/^pub const LEDGER_SCHEMA_VERSION: u64 = 1;/pub const LEDGER_SCHEMA_VERSION: u64 = 2;/' \"\$dir/src/ledger.rs\"" > "$work/c.files"
grep -q 'LEDGER_SCHEMA_VERSION: u64 = 2' "$work/tree-c/src/ledger.rs" || die "schema edit did not apply"
backup "$work/backup-schema-prev"
docker tag "$POOL_IMAGE" "$POOL_IMAGE:prev"
export COMPOSE_FILE="$(cat "$work/c.files")"
compose up -d --build pool
wait_for "pool C healthy" 60 pool_healthy
export COMPOSE_FILE="$compose_main_files"
compose stop pool
mkdir -p "$work/moved" && cp "$POOL_DATA/pool.redb" "$work/moved/pool.redb"
verify_moved="$(ledger_verify "$work/moved")"
docker tag "$POOL_IMAGE:prev" "$POOL_IMAGE"
compose up -d --no-build pool
refused=0
for _ in $(seq 20); do
  if [ "$(docker inspect -f '{{.State.Status}}' "${COMPOSE_PROJECT_NAME}-pool-1")" != running ] || docker logs "${COMPOSE_PROJECT_NAME}-pool-1" 2>&1 | grep -q 'newer than this build'; then refused=1; break; fi
  sleep 1
done
[ "$refused" = 1 ] || die "image A started on a ledger from a newer schema"
docker logs "${COMPOSE_PROJECT_NAME}-pool-1" 2>&1 | grep 'newer than this build' | head -1
compose stop pool
mkdir -p "$work/after-refused" && cp "$POOL_DATA/pool.redb" "$work/after-refused/pool.redb"
[ "$verify_moved" = "$(ledger_verify "$work/after-refused")" ] || die "refused start changed the ledger"
echo "ledger content unchanged by the refused start"
cp "$work/backup-schema-prev/pool.redb" "$POOL_DATA/pool.redb"
compose start pool
wait_for "pool A healthy after ledger restore" 60 pool_healthy
capture schema_restored
same_summary before schema_restored

step "drill passed"
