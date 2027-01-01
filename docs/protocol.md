# Wire protocol

Miners talk to the pool over a WebSocket at `/ws` (also `/ws/pool`). Every frame is one JSON text message with a `type` field in snake case. The protocol name is `scruple-pool-v1`. It is defined in the `scruple` crate (`scruple::pool`), and this pool does not rename it, because the shipped miner sends and checks that exact string.

## Session

1. The client connects and must send `hello` within 10 seconds.
2. The pool replies `welcome`, then a `job` for the current block template.
3. The client mines inside its nonce range and sends `submit` for each share. The pool answers each with `share_ack`.
4. The pool sends a new `job` whenever the template changes, and a `job` with the new difficulty when retargeting changes it.
5. The client sends `ping` now and then and gets `pong`.

An invalid first frame, a wrong protocol string or an address that is not valid for the pool's network gets an `error` frame and the connection is closed.

## Client messages

| `type` | Fields |
|---|---|
| `hello` | `protocol`, `address`, `worker`, `agent`, `reported_hps` |
| `submit` | `req_id`, `job_id`, `nonce`, `hash_hex`, `reported_hps` |
| `ping` | `ts`, `reported_hps` |

The pool ignores `reported_hps`. Hashrate and share difficulty come only from accepted shares.

`address` is the payout address. An empty `worker` becomes `default`. `hash_hex` is accepted but the pool recomputes the hash itself.

## Pool messages

| `type` | Fields |
|---|---|
| `welcome` | `protocol`, `pool_name`, `network`, `fee_bps`, `maturity`, `min_payout_grains`, `worker_id`, `share_difficulty` |
| `job` | `job_id`, `height`, `header_hex`, `seed_hash`, `network_target_bits`, `share_target_hex`, `share_difficulty`, `nonce_start`, `nonce_end`, `clean_jobs` |
| `share_ack` | `req_id`, `accepted`, `block_found`, `share_difficulty`, `pending_grains`, `paid_grains`, `accepted_shares`, `rejected_shares`, `reason` |
| `pong` | `ts`, `pool_hps`, `workers`, `pending_grains` |
| `error` | `code`, `message` |

`clean_jobs` is true when the previous work is stale and must be dropped. `reason` on a rejected share is one of: unknown worker session, nonce outside assigned worker slice, stale or unknown job_id, duplicate share, low difficulty share (above target), low difficulty share (outside grace window), or a RandomX verify error.

## Nonces and difficulty

Each connected worker gets a slot, and its nonce range is `slot << 40` up to that value with the low 40 bits set, so no two workers search the same nonces. A share counts when the hash is at or below the target for the worker's share difficulty. A share under a difficulty the worker has since moved off is still accepted, and credited at the highest older difficulty it meets, until the pool has told the worker the new difficulty (job or share ack) and one measured ping round trip for that worker has passed. A worker with no measured round trip yet gets the keepalive interval. The pool retargets difficulty so a worker sends a share about every `--target-share-secs` seconds.

## Limits

- Messages and frames larger than 16 KB are refused.
- At most `--max-conns-per-ip` connections per source IP. When the peer is a loopback proxy, the last address in `X-Forwarded-For` is used as the client address.
- A session is closed only when no byte has been received from the peer for `missed keepalives x cadence + round trip`. Bytes count as they arrive in the kernel and as the application reads them; the pool's own writes and the kernel's acknowledgements of them never count, so a silent client whose kernel still acks pings is dropped. The cadence is the longer of `--keepalive-secs` and the gap between the miner's own `ping` messages, and the round trip is the larger of the TCP smoothed RTT and the last WebSocket ping to pong time. The pool sends a WebSocket ping every `--keepalive-secs`, also while a share is being verified. Each closed session logs one line with the reason, bytes in and out and seconds since the last byte, and the operator dashboard counts disconnects by reason.
