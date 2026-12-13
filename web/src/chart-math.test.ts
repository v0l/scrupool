import { describe, expect, test } from 'bun:test';
import type { HistorySample } from './api';
import {
  axisTop,
  nearestIndex,
  smooth,
  smoothWindowSecs,
  niceCeil,
  splitSegments,
  summarize,
  tickLabel,
  toPoints,
  xTicks,
  yTicks,
} from './chart-math';

const sample = (t: number, pool: number, network = 1000, workers = 1): HistorySample => ({
  timestamp: t,
  pool_hps: pool,
  network_hps: network,
  workers,
  miners: 1,
});

describe('chart math', () => {
  test('smoothWindowSecs scales with the span and leaves short views raw', () => {
    const span = (secs: number) => toPoints([sample(0, 1), sample(secs, 1)], 'hashrate');
    expect(smoothWindowSecs(span(3 * 3600))).toBe(0);
    expect(smoothWindowSecs(span(24 * 3600))).toBe(3600);
    expect(smoothWindowSecs(span(7 * 86400))).toBe(6 * 3600);
    expect(smoothWindowSecs(span(90 * 86400))).toBe(24 * 3600);
    expect(smoothWindowSecs([])).toBe(0);
  });

  test('smooth flattens noise but keeps the overall level', () => {
    const raw = toPoints(
      Array.from({ length: 48 }, (_, i) => sample(i * 300, i % 2 === 0 ? 100 : 300)),
      'hashrate',
    );
    const out = smooth(raw, 1800);
    expect(out).toHaveLength(raw.length);
    const mid = out.slice(10, 38).map((p) => p.v);
    expect(Math.max(...mid) - Math.min(...mid)).toBeLessThan(60);
    const mean = (a: number[]) => a.reduce((s, v) => s + v, 0) / a.length;
    expect(Math.abs(mean(out.map((p) => p.v)) - mean(raw.map((p) => p.v)))).toBeLessThan(15);
    expect(smooth(raw, 0)).toBe(raw);
  });

  test('smooth does not bridge an outage', () => {
    const raw = toPoints(
      [...Array.from({ length: 6 }, (_, i) => sample(i * 300, 1000)), ...Array.from({ length: 6 }, (_, i) => sample(200_000 + i * 300, 10))],
      'hashrate',
    );
    const out = smooth(raw, 3600);
    expect(out[0]!.v).toBe(1000);
    expect(out[6]!.v).toBe(10);
    expect(out[11]!.v).toBe(10);
  });

  test('niceCeil rounds up to a readable bound', () => {
    expect(niceCeil(0)).toBe(1);
    expect(niceCeil(164_000)).toBe(200_000);
    expect(niceCeil(1_912_753)).toBe(2_000_000);
    expect(niceCeil(7.3)).toBe(10);
    expect(niceCeil(2.4)).toBe(2.5);
  });

  test('yTicks splits the axis evenly from zero', () => {
    expect(yTicks(200_000)).toEqual([0, 50_000, 100_000, 150_000, 200_000]);
  });

  test('axisTop keeps worker counts on whole numbers', () => {
    expect(axisTop(31, 'workers')).toBe(32);
    expect(axisTop(0, 'workers')).toBe(4);
    expect(yTicks(axisTop(31, 'workers')).every(Number.isInteger)).toBe(true);
    expect(axisTop(164_000, 'hashrate')).toBe(200_000);
  });

  test('toPoints computes network share as a percentage', () => {
    const [p] = toPoints([sample(0, 73, 1000)], 'share');
    expect(p!.v).toBeCloseTo(7.3);
    expect(toPoints([sample(0, 5, 0)], 'share')[0]!.v).toBe(0);
    expect(toPoints([sample(0, 5, 100, 9)], 'workers')[0]!.v).toBe(9);
  });

  test('splitSegments breaks the line where the pool was offline', () => {
    const pts = toPoints([sample(0, 1), sample(300, 1), sample(600, 1), sample(90_000, 1), sample(90_300, 1)], 'hashrate');
    const segs = splitSegments(pts);
    expect(segs.length).toBe(2);
    expect(segs[0]!.length).toBe(3);
    expect(segs[1]!.length).toBe(2);
  });

  test('splitSegments keeps a steady series whole and handles empties', () => {
    const steady = toPoints(Array.from({ length: 20 }, (_, i) => sample(i * 300, 1)), 'hashrate');
    expect(splitSegments(steady).length).toBe(1);
    expect(splitSegments([])).toEqual([]);
  });

  test('xTicks picks a step that keeps the label count down', () => {
    const day = xTicks(0, 86_400, 6, 0);
    expect(day.length).toBeLessThanOrEqual(6);
    expect(day[0]!.step).toBeLessThan(86_400);
    const month = xTicks(0, 30 * 86_400, 6, 0);
    expect(month.length).toBeLessThanOrEqual(6);
    expect(month[0]!.step).toBeGreaterThanOrEqual(86_400);
    expect(xTicks(0, 0, 6, 0).length).toBeLessThanOrEqual(1);
  });

  test('tickLabel shows hours for short steps and dates for long ones', () => {
    const t = new Date(2026, 11, 10, 14, 0, 0).getTime() / 1000;
    expect(tickLabel(t, 3600)).toBe('14:00');
    expect(tickLabel(t, 86_400)).toBe('Dec 10');
  });

  test('summarize returns average, peak, lowest and latest', () => {
    expect(summarize([])).toBeNull();
    expect(summarize([10, 30, 20])).toEqual({ average: 20, peak: 30, lowest: 10, latest: 20 });
  });

  test('nearestIndex finds the closest sample', () => {
    const pts = toPoints([sample(0, 1), sample(300, 1), sample(600, 1)], 'hashrate');
    expect(nearestIndex(pts, 10)).toBe(0);
    expect(nearestIndex(pts, 160)).toBe(1);
    expect(nearestIndex(pts, 9999)).toBe(2);
  });
});
