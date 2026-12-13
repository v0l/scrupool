export interface MinerAccount {
  address: string;
  pending_grains: number;
  paid_grains: number;
  accepted_shares: number;
  rejected_shares: number;
  best_difficulty: number;
  best_difficulty_agent: string;
  best_difficulty_at: number;
  blocks_found: number;
  last_seen: number;
}

export interface WorkerSummary {
  worker_id: string;
  address_short: string;
  worker_name: string;
  agent: string;
  reported_hps: number;
  share_difficulty: number;
  best_difficulty: number;
  connected_secs: number;
}

export interface LeaderboardEntry {
  id: string;
  blocks_found: number;
  hashrate_hps: number;
  workers: number;
  peak_hashrate_hps: number;
  best_difficulty: number;
  paid_grains: number;
  hashrate_7d: number[];
}

export interface HashratePoint {
  timestamp: number;
  hashrate_hps: number;
  active_workers: number;
}

export interface PoolStats {
  protocol: string;
  pool_name: string;
  network: string;
  fee_bps: number;
  coinbase_maturity: number;
  min_payout_grains: number;
  height: number;
  active_workers: number;
  unique_miners_connected: number;
  pool_hashrate_hps: number;
  pool_hashrate_1h_hps: number;
  uptime_secs: number;
  pool_round_shares: number;
  pool_round_work: number;
  current_effort_pct: number;
  network_difficulty_hashes: number;
  network_hashrate_hps: number;
  pool_network_share_pct: number;
  expected_block_eta_secs: number;
  avg_block_time_secs: number;
  target_block_time_secs: number;
  last_block_timestamp: number;
  block_reward_grains: number;
  circulating_supply_grains: number;
  connected_peers: number;
  blocks_found: number;
  blocks_confirmed: number;
  total_paid_grains: number;
  leaderboard: LeaderboardEntry[];
  hashrate_history: HashratePoint[];
  top_miners: MinerAccount[];
  active_worker_list: WorkerSummary[];
}

export type BlockStatus = 'immature' | 'confirmed' | 'orphaned';

export interface PoolBlock {
  height: number;
  hash_hex: string;
  reward_grains: number;
  fee_grains: number;
  finder_address: string;
  finder_worker: string;
  timestamp: number;
  status: BlockStatus;
  settled: boolean;
  round_work: number;
  expected_work: number;
  effort_pct: number;
}

export interface PoolPayout {
  id: number;
  txid_hex: string;
  total_grains: number;
  fee_paid_grains: number;
  recipient_count: number;
  timestamp: number;
}

export interface WorkerTotals {
  worker_name: string;
  accepted_shares: number;
  rejected_shares: number;
  accepted_work: number;
  last_share_at: number;
  online: boolean;
}

export interface MinerLookup {
  found: boolean;
  account: MinerAccount;
  active_workers: WorkerSummary[];
  worker_totals?: WorkerTotals[];
  estimated_pplns_share_pct: number;
  estimated_next_block_grains: number;
}

export interface RatePoint {
  timestamp: number;
  hps: number;
  accepted: number;
  rejected: number;
}

export interface MinerHistory {
  address: string;
  window_secs: number;
  miner: RatePoint[];
  workers: { worker_name: string; points: RatePoint[] }[];
}

export interface MinerBlockEarning {
  height: number;
  hash_hex: string;
  timestamp: number;
  status: BlockStatus;
  settled: boolean;
  reward_grains: number;
  fee_grains: number;
  distributable_grains: number;
  miner_weight: number;
  total_weight: number;
  share_pct: number;
  credit_grains: number;
}

export interface MinerPayoutEntry {
  id: number;
  txid_hex: string;
  timestamp: number;
  amount_grains: number;
}

export interface MinerEarnings {
  address: string;
  fee_bps: number;
  blocks: MinerBlockEarning[];
  payouts: MinerPayoutEntry[];
}

export interface HistorySample {
  timestamp: number;
  pool_hps: number;
  network_hps: number;
  workers: number;
  miners: number;
}

export type HistoryRange = '24h' | '7d' | '30d' | '90d' | '365d';

async function getJson<T>(path: string): Promise<T> {
  const res = await fetch(path, { headers: { accept: 'application/json' } });
  if (!res.ok) throw new Error(`${path} returned ${res.status}`);
  return (await res.json()) as T;
}

export const fetchMinerHistory = (address: string, range: HistoryRange, points: number) =>
  getJson<MinerHistory>(
    `/api/v1/miner/${encodeURIComponent(address.trim())}/history?range=${range}&points=${points}`,
  );
export const fetchMinerEarnings = (address: string) =>
  getJson<MinerEarnings>(`/api/v1/miner/${encodeURIComponent(address.trim())}/earnings`);
export const fetchHistory = (range: HistoryRange, points: number) =>
  getJson<HistorySample[]>(`/api/v1/history?range=${range}&points=${points}`);
export const fetchStats = () => getJson<PoolStats>('/api/v1/stats');
export const fetchBlocks = () => getJson<PoolBlock[]>('/api/v1/blocks');
export const fetchPayouts = () => getJson<PoolPayout[]>('/api/v1/payouts');
export const fetchMiner = (address: string) =>
  getJson<MinerLookup>(`/api/v1/miner/${encodeURIComponent(address.trim())}`);
