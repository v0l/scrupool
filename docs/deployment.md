# Deployment

## Current servers

Two virtual machines run Debian 13, one for mainnet and one for testnet. Each runs three services under systemd as the `scruple` user:

| Unit | What it runs |
|---|---|
| `scruple.service` | the Scruple full node, with `--txindex` and `--seed-mode` |
| `scruple-pool.service` | the pool binary `/usr/local/bin/scruple-pool` |
| `caddy.service` | TLS, the proxy to the pool, and the static dashboard |

`scruple-pool.service` carries the old name, and so do its paths. The binary is still built under the old name, and the older copy is kept next to it as `scruple-pool.prev`. The pool unit has a drop in, `scruple-pool.service.d/min-payout.conf`, that sets `SCRUPLE_POOL_MIN_PAYOUT_GRAINS=1000000`.

State lives in two directories owned by `scruple`:

| Path | Content |
|---|---|
| `/var/lib/scruple` | node data and the node `.cookie` |
| `/var/lib/scruple-pool` | `pool.redb`, `pool-wallet.json`, `pool-wallet.mnemonic` |

On these servers Caddy serves the dashboard from `/var/www/scruple-pool` and proxies `/ws`, `/api/*` and `/healthz` to `127.0.0.1:8334`. Since the dashboard is now embedded in the binary, a server can proxy everything to the pool instead, as the compose setup does.

Mainnet runs with a 1 percent fee to a fee address and the pool name `scruple.eu`. Testnet charges no fee. The pool unit is sandboxed with `ProtectSystem=strict`, can only write `/var/lib/scruple-pool`, and reads the node cookie from `/var/lib/scruple`.

## Updating the binary in place

```bash
cd web && bun run build && cd ..
cargo build --release
scp target/release/scrupool user@host:/tmp/scrupool.new
ssh user@host 'sudo cp /usr/local/bin/scruple-pool /usr/local/bin/scruple-pool.prev \
  && sudo install -m 0755 /tmp/scrupool.new /usr/local/bin/scruple-pool \
  && rm /tmp/scrupool.new && sudo systemctl restart scruple-pool'
```

Restarting drops miner connections for a few seconds and they reconnect. To roll back, copy `scruple-pool.prev` over `scruple-pool` and restart.

The build machine and the server need the same glibc, and the binary embeds the dashboard, so build the dashboard first.

## Docker Compose

`compose.yaml` runs the node and the pool as containers, with their state in host directories and no systemd units. Copy `.env.example` to `.env`, set the values, then:

```bash
docker compose up -d --build
docker compose ps
curl -s http://127.0.0.1:8334/healthz
```

Point `NODE_DATA` and `POOL_DATA` at existing state directories to keep a ledger and wallet, and set `DATA_UID` and `DATA_GID` to their owner so the containers can write them. The node and pool containers share the node data directory, so the pool reads the cookie from `/node/.cookie`. Put a reverse proxy with TLS in front of `127.0.0.1:${POOL_PORT}`, proxying every path to the pool.

## Moving a server to the new name

The service name and the data directories keep the old name until someone does this. The steps keep the ledger and wallet and take a short outage.

1. Back up first. Copy `/var/lib/scruple-pool` somewhere safe, and make sure the mnemonic is stored off the server.
2. Install the new binary as `/usr/local/bin/scrupool`. Leave the old one in place.
3. Stop the pool: `sudo systemctl stop scruple-pool`. The node keeps running.
4. Move the state: `sudo mv /var/lib/scruple-pool /var/lib/scrupool`, then check that the owner is still `scruple` and `pool-wallet.mnemonic` is mode 0600.
5. Create `/etc/systemd/system/scrupool.service` from the old unit with these changes: `ExecStart=/usr/local/bin/scrupool` with `--data-dir /var/lib/scrupool`, and `ReadWritePaths=/var/lib/scrupool`. Add the site URL with `--site-url`. Copy the drop in to `scrupool.service.d/` or move its setting into the unit.
6. Reload and switch: `sudo systemctl disable scruple-pool`, `sudo systemctl daemon-reload`, `sudo systemctl enable --now scrupool`.
7. Check `systemctl is-active scrupool`, `curl -s https://<host>/api/v1/stats`, and that a miner reconnects and `pool.redb` is growing.
8. Remove the old unit file and `/usr/local/bin/scruple-pool` only after a day of normal payouts. Keep the `.prev` copy until then.

Do not change `pool.redb` by hand and never run two pool processes on the same data directory.
