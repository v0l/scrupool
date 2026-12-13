import type { MinerBlockEarning, MinerPayoutEntry } from './api';

export interface EarningsTotals {
  credited: number;
  pendingMaturity: number;
  paid: number;
  unpaid: number;
}

export function earningsTotals(blocks: MinerBlockEarning[], payouts: MinerPayoutEntry[]): EarningsTotals {
  const credited = blocks.filter((b) => b.settled).reduce((s, b) => s + b.credit_grains, 0);
  const pendingMaturity = blocks.filter((b) => !b.settled).reduce((s, b) => s + b.credit_grains, 0);
  const paid = payouts.reduce((s, p) => s + p.amount_grains, 0);
  return { credited, pendingMaturity, paid, unpaid: Math.max(0, credited - paid) };
}

export function formatSharePct(pct: number): string {
  if (pct <= 0) return '0%';
  return pct < 0.01 ? '<0.01%' : `${pct.toFixed(2)}%`;
}

export function creditFormula(b: MinerBlockEarning): string {
  return `${b.distributable_grains} x ${b.miner_weight} / ${b.total_weight}`;
}
