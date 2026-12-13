import type { LeaderboardEntry } from './api';

export type SortKey = 'blocks_found' | 'hashrate_hps' | 'workers' | 'peak_hashrate_hps' | 'best_difficulty' | 'paid_grains';

export function sortLeaderboard(rows: LeaderboardEntry[], key: SortKey): LeaderboardEntry[] {
  const order: SortKey[] = [key, 'blocks_found', 'hashrate_hps', 'workers', 'peak_hashrate_hps', 'best_difficulty', 'paid_grains'];
  return [...rows].sort((a, b) => {
    for (const k of order) {
      if (a[k] !== b[k]) return b[k] - a[k];
    }
    return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
  });
}
