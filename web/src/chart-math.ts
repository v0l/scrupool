import type { HistorySample, HistoryRange, RatePoint } from './api';
import { formatHashrate } from './format';

export type Metric = 'hashrate' | 'share' | 'workers';

export interface ChartPoint {
  t: number;
  v: number;
  note: string;
}

export function metricValue(s: HistorySample, metric: Metric): number {
  if (metric === 'hashrate') return s.pool_hps;
  if (metric === 'workers') return s.workers;
  return s.network_hps > 0 ? (s.pool_hps / s.network_hps) * 100 : 0;
}

export function poolNote(s: HistorySample, metric: Metric): string {
  if (metric === 'share') return `${formatHashrate(s.pool_hps)} of ${formatHashrate(s.network_hps)}`;
  return `${s.workers} workers`;
}

export function toPoints(samples: HistorySample[], metric: Metric): ChartPoint[] {
  return samples.map((s) => ({
    t: s.timestamp,
    v: metricValue(s, metric),
    note: poolNote(s, metric),
  }));
}

const MAX_PAD_POINTS = 1000;

export const RANGE_SECS: Record<HistoryRange, number> = {
  '24h': 86400,
  '7d': 7 * 86400,
  '30d': 30 * 86400,
  '90d': 90 * 86400,
  '365d': 365 * 86400,
};

export function padToRange(points: ChartPoint[], rangeSecs: number): ChartPoint[] {
  if (points.length < 2) return points;
  const first = points[0]!.t;
  const last = points[points.length - 1]!.t;
  const start = last - rangeSecs;
  if (start >= first) return points;
  const gap = Math.max(medianGap(points), 1);
  const step = Math.max(gap, Math.ceil((first - start) / MAX_PAD_POINTS));
  const joinAt = first - gap;
  const pad: ChartPoint[] = [];
  for (let t = start; t < joinAt; t += step) pad.push({ t, v: 0, note: '' });
  pad.push({ t: joinAt, v: 0, note: '' });
  return [...pad, ...points];
}

export function ratePoints(points: RatePoint[]): ChartPoint[] {
  return points.map((p) => ({
    t: p.timestamp,
    v: p.hps,
    note: `${p.accepted} accepted, ${p.rejected} rejected`,
  }));
}

export function niceCeil(value: number): number {
  if (value <= 0) return 1;
  const exp = Math.floor(Math.log10(value));
  const base = 10 ** exp;
  const frac = value / base;
  const step = frac <= 1 ? 1 : frac <= 2 ? 2 : frac <= 2.5 ? 2.5 : frac <= 5 ? 5 : 10;
  return step * base;
}

export function yTicks(top: number, count = 4): number[] {
  return Array.from({ length: count + 1 }, (_, i) => (top * i) / count);
}

export function axisTop(max: number, metric: Metric): number {
  if (metric === 'workers') return Math.max(4, Math.ceil(max / 4) * 4);
  return niceCeil(max);
}

export function medianGap(points: ChartPoint[]): number {
  if (points.length < 2) return 0;
  const gaps: number[] = [];
  for (let i = 1; i < points.length; i++) gaps.push(points[i]!.t - points[i - 1]!.t);
  gaps.sort((a, b) => a - b);
  return gaps[Math.floor(gaps.length / 2)]!;
}

export function smoothWindowSecs(points: ChartPoint[]): number {
  if (points.length < 2) return 0;
  const span = points[points.length - 1]!.t - points[0]!.t;
  if (span <= 6 * 3600) return 0;
  if (span <= 36 * 3600) return 3600;
  if (span <= 10 * 86400) return 6 * 3600;
  return 24 * 3600;
}

export function smooth(points: ChartPoint[], windowSecs: number): ChartPoint[] {
  if (windowSecs <= 0 || points.length < 3) return points;
  const half = windowSecs / 2;
  const limit = medianGap(points) * 3;
  const out: ChartPoint[] = [];
  let lo = 0;
  let hi = 0;
  let sum = 0;
  for (let i = 0; i < points.length; i++) {
    const t = points[i]!.t;
    while (hi < points.length && points[hi]!.t <= t + half) {
      sum += points[hi]!.v;
      hi += 1;
    }
    while (points[lo]!.t < t - half) {
      sum -= points[lo]!.v;
      lo += 1;
    }
    const count = hi - lo;
    const prevGap = i > 0 ? t - points[i - 1]!.t : 0;
    const keep = limit > 0 && prevGap > limit;
    out.push({ ...points[i]!, v: keep ? points[i]!.v : sum / Math.max(1, count) });
  }
  return out;
}

export function splitSegments(points: ChartPoint[], gapFactor = 3): ChartPoint[][] {
  const limit = medianGap(points) * gapFactor;
  const segments: ChartPoint[][] = [];
  let current: ChartPoint[] = [];
  for (const p of points) {
    const prev = current[current.length - 1];
    if (prev && limit > 0 && p.t - prev.t > limit) {
      segments.push(current);
      current = [];
    }
    current.push(p);
  }
  if (current.length > 0) segments.push(current);
  return segments;
}

const STEPS = [3600, 7200, 10800, 21600, 43200, 86400, 172800, 604800, 1209600, 2592000, 5184000];

export function xTicks(t0: number, t1: number, maxTicks: number, tzOffsetSecs: number): { t: number; step: number }[] {
  const span = Math.max(1, t1 - t0);
  const step = STEPS.find((s) => span / s <= maxTicks) ?? STEPS[STEPS.length - 1]!;
  const first = Math.ceil((t0 + tzOffsetSecs) / step) * step - tzOffsetSecs;
  const out: { t: number; step: number }[] = [];
  for (let t = first; t <= t1; t += step) out.push({ t, step });
  return out;
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

export function tickLabel(t: number, step: number): string {
  const d = new Date(t * 1000);
  if (step < 86400) return `${String(d.getHours()).padStart(2, '0')}:00`;
  return `${MONTHS[d.getMonth()]} ${d.getDate()}`;
}

export function tooltipTime(t: number): string {
  const d = new Date(t * 1000);
  const hh = String(d.getHours()).padStart(2, '0');
  const mm = String(d.getMinutes()).padStart(2, '0');
  return `${MONTHS[d.getMonth()]} ${d.getDate()}, ${hh}:${mm}`;
}

export interface RangeSummary {
  average: number;
  peak: number;
  lowest: number;
  latest: number;
}

export function summarize(values: number[]): RangeSummary | null {
  if (values.length === 0) return null;
  const sum = values.reduce((a, b) => a + b, 0);
  return {
    average: sum / values.length,
    peak: Math.max(...values),
    lowest: Math.min(...values),
    latest: values[values.length - 1]!,
  };
}

export function nearestIndex(points: ChartPoint[], t: number): number {
  let lo = 0;
  let hi = points.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (points[mid]!.t < t) lo = mid + 1;
    else hi = mid;
  }
  if (lo > 0 && Math.abs(points[lo - 1]!.t - t) <= Math.abs(points[lo]!.t - t)) return lo - 1;
  return lo;
}
