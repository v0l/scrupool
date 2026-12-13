import { expect, test } from 'bun:test';
import { sortLeaderboard } from './leaderboard';

const rows = [
  { id: 'aaaaaaaa', blocks_found: 5, hashrate_hps: 10, best_difficulty: 100, hashrate_7d: [], peak_hashrate_hps: 0, paid_grains: 0, workers: 0 },
  { id: 'bbbbbbbb', blocks_found: 1, hashrate_hps: 900, best_difficulty: 50, hashrate_7d: [], peak_hashrate_hps: 0, paid_grains: 0, workers: 0 },
  { id: 'cccccccc', blocks_found: 1, hashrate_hps: 20, best_difficulty: 999, hashrate_7d: [], peak_hashrate_hps: 0, paid_grains: 0, workers: 0 },
];

test('sorts by the chosen column, highest first', () => {
  expect(sortLeaderboard(rows, 'blocks_found').map((r) => r.id)).toEqual(['aaaaaaaa', 'bbbbbbbb', 'cccccccc']);
  expect(sortLeaderboard(rows, 'hashrate_hps').map((r) => r.id)).toEqual(['bbbbbbbb', 'cccccccc', 'aaaaaaaa']);
  expect(sortLeaderboard(rows, 'best_difficulty').map((r) => r.id)).toEqual(['cccccccc', 'aaaaaaaa', 'bbbbbbbb']);
});

test('does not mutate its input', () => {
  const copy = [...rows];
  sortLeaderboard(rows, 'hashrate_hps');
  expect(rows).toEqual(copy);
});
