import { describe, expect, test } from 'bun:test';
import type { MinerBlockEarning, MinerPayoutEntry } from './api';
import { creditFormula, earningsTotals, formatSharePct } from './earnings';

const block = (over: Partial<MinerBlockEarning>): MinerBlockEarning => ({
  height: 1,
  hash_hex: 'aa',
  timestamp: 0,
  status: 'confirmed',
  settled: true,
  reward_grains: 100,
  fee_grains: 1,
  distributable_grains: 99,
  miner_weight: 1,
  total_weight: 3,
  share_pct: 33.3,
  credit_grains: 33,
  ...over,
});

const payout = (amount: number): MinerPayoutEntry => ({ id: 1, txid_hex: 'tx', timestamp: 0, amount_grains: amount });

describe('earnings totals', () => {
  test('settled credits and immature credits are kept apart', () => {
    const t = earningsTotals([block({ credit_grains: 30 }), block({ settled: false, status: 'immature', credit_grains: 20 })], []);
    expect(t.credited).toBe(30);
    expect(t.pendingMaturity).toBe(20);
  });

  test('unpaid is credited minus paid and never negative', () => {
    expect(earningsTotals([block({ credit_grains: 30 })], [payout(10)]).unpaid).toBe(20);
    expect(earningsTotals([block({ credit_grains: 30 })], [payout(40)]).unpaid).toBe(0);
  });
});

describe('share formatting', () => {
  test('small shares do not round to zero', () => {
    expect(formatSharePct(0)).toBe('0%');
    expect(formatSharePct(0.004)).toBe('<0.01%');
    expect(formatSharePct(14.616)).toBe('14.62%');
  });

  test('formula shows the three numbers the credit comes from', () => {
    expect(creditFormula(block({}))).toBe('99 x 1 / 3');
  });
});
