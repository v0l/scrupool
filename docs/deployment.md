# Deployment

## Current servers

Two virtual machines run Debian 13, one for mainnet and one for testnet.

| Server | How it runs |
|---|---|
| mainnet | systemd, described below |
| testnet | Docker Compose, described in the next section |

## Testnet: Docker Compose

The testnet VM runs the node and the pool as two containers from `/opt/scrupool/compose.yaml`, with settings in `/opt/scrupool/.env` (mode 0600). Docker and Compose come from the Debian packages `docker.io` and `docker-compose`, so the command is `docker-compose`. The images are `scrupool` and `scrupool-node`, built on a workstation and copied over with `docker save` and `docker load`.

The containers use the existing state directories, `/var/lib/scruple` for the node and `/var/lib/scruple-pool` for the pool, and run as the `scruple` user (uid 999, gid 989). The pool reads the node cookie through a read only mount of the node directory. Only the node's P2P port 28333 is public. The pool listens on `127.0.0.1:8334`, and Caddy proxies every path to it, so Caddy no longer serves static files.

The old systemd units `scruple.service` and `scruple-pool.service` are stopped and disabled but not removed. `/etc/caddy/Caddyfile.systemd-era` is the previous Caddy config. A verified copy of both state directories from just before the switch is in the directory named by `/var/backups/scruple-latest` (`node/` and `pool/` inside).

Day to day:

```bash
cd /opt/scrupool
sudo docker-compose ps
sudo docker-compose logs --tail 50 pool
sudo docker-compose up -d
```

Update the pool image: build it, `docker save scrupool | gzip`, copy it over, `docker load`, then `sudo docker-compose up -d` in `/opt/scrupool`.

### Rolling testnet back to systemd

The old binaries stay in `/usr/local/bin`. Run this on the VM:

```bash
cd /opt/scrupool && sudo docker-compose down
sudo cp /etc/caddy/Caddyfile.systemd-era /etc/caddy/Caddyfile
sudo systemctl reload caddy
sudo systemctl enable --now scruple scruple-pool
systemctl is-active scruple scruple-pool
```

The state directories are shared, so the old services continue from the current ledger and chain. Only if the state is damaged, restore the backup first:

```bash
B=$(cat /var/backups/scruple-latest)
sudo systemctl stop scruple scruple-pool
sudo rm -rf /var/lib/scruple /var/lib/scruple-pool
sudo cp -a $B/node /var/lib/scruple
sudo cp -a $B/pool /var/lib/scruple-pool
sudo systemctl start scruple scruple-pool
```

The restore throws away anything the containers recorded after the switch, such as shares and balances, so use it only as a last step.

## Mainnet: systemd

Mainnet runs three services under systemd as the `scruple` user:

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

On the mainnet server Caddy serves the dashboard from `/var/www/scruple-pool` and proxies `/ws`, `/api/*` and `/healthz` to `127.0.0.1:8334`. Since the dashboard is now embedded in the binary, a server can proxy everything to the pool instead, as the testnet setup does.

Mainnet runs with a 1 percent fee to a fee address and the pool name `scruple.eu`. The pool unit is sandboxed with `ProtectSystem=strict`, can only write `/var/lib/scruple-pool`, and reads the node cookie from `/var/lib/scruple`.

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
