import {
  authEventTemplate,
  authorizationHeader,
  clearNsec,
  needsPayload,
  nsecToHex,
  schnorrSign,
  secretKeyPublicHex,
  sha256Hex,
  storedNsec,
  storeNsec,
  type Nip07Signer,
  type SignedEvent,
  type UnsignedEvent,
} from './nip98';

export class AdminApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

export function nip07Signer(): Nip07Signer | null {
  const candidate = (window as unknown as { nostr?: Nip07Signer }).nostr;
  return candidate && typeof candidate.signEvent === 'function' ? candidate : null;
}

function localSigner(nsec: string): Nip07Signer {
  const secret = Uint8Array.from((nsecToHex(nsec) ?? '').match(/../g)?.map((h) => parseInt(h, 16)) ?? []);
  if (secret.length !== 32) throw new AdminApiError(0, 'That is not a valid nsec.');
  const pubkey = secretKeyPublicHex(secret);
  return {
    getPublicKey: async () => pubkey,
    signEvent: async (event: UnsignedEvent): Promise<SignedEvent> => {
      const serialized = JSON.stringify([0, pubkey, event.created_at, event.kind, event.tags, event.content]);
      const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(serialized));
      const id = Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, '0')).join('');
      const sig = await schnorrSign(new Uint8Array(digest), secret);
      return {
        ...event,
        id,
        pubkey,
        sig: Array.from(sig, (b) => b.toString(16).padStart(2, '0')).join(''),
      };
    },
  };
}

let activeSigner: Nip07Signer | null = null;
let activeNsec: string | null = null;

export function signer(): Nip07Signer | null {
  const extension = nip07Signer();
  if (extension) return extension;
  const nsec = storedNsec();
  if (nsec && nsec === activeNsec) return activeSigner;
  if (!nsec) return null;
  try {
    activeSigner = localSigner(nsec);
    activeNsec = nsec;
    return activeSigner;
  } catch {
    return null;
  }
}

export function signIn(nsec: string): void {
  storeNsec(nsec);
  activeSigner = null;
  activeNsec = null;
}

export function signOut(): void {
  clearNsec();
  activeSigner = null;
  activeNsec = null;
}

export function hasLocalKey(): boolean {
  return storedNsec() !== null;
}

export async function adminFetchText(path: string, method = 'GET', body?: object): Promise<string> {
  const nostr = signer();
  if (!nostr) throw new AdminApiError(0, 'Not signed in.');
  const text = body === undefined ? '' : JSON.stringify(body);
  const url = `${window.location.origin}${path}`;
  const payload = needsPayload(method) ? await sha256Hex(text) : undefined;
  const event = await nostr.signEvent(authEventTemplate(url, method, Math.floor(Date.now() / 1000), payload));
  const res = await fetch(path, {
    method,
    headers: { Authorization: authorizationHeader(event), 'Content-Type': 'application/json' },
    body: needsPayload(method) ? text : undefined,
  });
  const raw = await res.text();
  if (!res.ok) {
    let reason = raw;
    try {
      reason = (JSON.parse(raw) as { error?: string }).error ?? raw;
    } catch {
      reason = raw || res.statusText;
    }
    throw new AdminApiError(res.status, reason);
  }
  return raw;
}

export async function adminFetch<T>(path: string, method = 'GET', body?: object): Promise<T> {
  return JSON.parse(await adminFetchText(path, method, body)) as T;
}

export interface Overview {
  health: Health;
  shares: Shares;
  payouts_paused: boolean;
  restrictions: number;
}

export interface Health {
  now_unix: number;
  network: string;
  node: {
    chain_height: number;
    connected_peers: number;
    mempool_txs: number;
    mempool_bytes: number;
    last_poll_error: string | null;
    last_poll_ok_unix: number;
    last_poll_millis: number;
    connected_workers: number;
    template: { height: number; tip_hash_hex: string; age_secs: number } | null;
  };
  process: {
    version: string;
    uptime_secs: number;
    db_bytes: number;
    rss_bytes: number;
    verifier_engines: number;
    verify_queue_depth: number;
  };
  admin_pubkeys: string[];
}

export interface Shares {
  churn?: {
    limit: number;
    window_secs: number;
    top: { address: string; connections: number; read_errors: number; first_unix: number; last_unix: number; over_limit: boolean }[];
  };
  accepted_last_minute: number;
  verify_queue_depth: number;
  verifier_engines: number;
  verifier_engines_created: number;
  metrics: {
    accepted: number;
    rejected: number;
    stale_rate: number;
    worker_registrations: number;
    rejects_by_reason: { reason: string; count: number }[];
    disconnects_by_reason: { reason: string; count: number }[];
    read_errors_by_kind?: { reason: string; count: number }[];
    verify_latency: { samples: number; p50_micros: number; p95_micros: number; p99_micros: number };
  };
}

export interface WorkerRow {
  worker_id: string;
  address: string;
  worker_name: string;
  agent: string;
  reported_hps: number;
  share_difficulty: number;
  connected_secs: number;
  last_share_age_secs: number;
}

export interface Account {
  address: string;
  pending_grains: number;
  paid_grains: number;
  accepted_shares: number;
  rejected_shares: number;
  last_seen: number;
}

export interface Miners {
  connected_workers: number;
  connected_miners: number;
  workers: WorkerRow[];
  top_accounts: Account[];
  accounts_total: number;
}

export interface LedgerState {
  owed_grains: number;
  owed_payable_grains: number;
  owed_below_minimum_grains: number;
  accounts_owed: number;
  paid_grains_total: number;
  fees_charged_grains_total: number;
  payouts_total: number;
  last_payout_unix: number;
  in_flight_payouts: number;
  immature_reward_grains: number;
  min_payout_grains: number;
  fee_bps: number;
  fee_address: string | null;
  payout_interval_secs: number;
  payout_cooldown_secs: number;
  next_payout_unix: number;
}

export interface WalletState {
  spendable_grains: number | null;
  immature_grains: number | null;
  owed_grains: number;
  solvency_grains: number | null;
  error: string | null;
}

export interface BlocksState {
  found: number;
  immature: number;
  confirmed: number;
  orphaned: number;
}

export interface Restriction {
  address: string;
  kind: 'ban' | 'limit';
  reason: string;
  reject_text: string;
  created_at: number;
  expires_at: number | null;
  max_workers: number | null;
}

export interface Controls {
  payouts_paused: boolean;
  settings: { fee_bps: number; min_share_diff: number; target_share_secs: number };
  restrictions: Restriction[];
  settings_bounds: { fee_bps_max: number; target_share_secs_min: number; target_share_secs_max: number; min_share_diff_max: number };
}

export interface AuditRow {
  seq: number;
  at: number;
  pubkey: string;
  event_id: string;
  action: string;
  target: string;
  before: string;
  after: string;
}

export interface WhoAmI {
  pubkey: string;
  npub: string;
}
