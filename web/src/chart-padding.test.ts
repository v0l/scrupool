import { expect, test } from 'bun:test';
import { padToRange, type ChartPoint } from './chart-math';

const pt = (t: number, v: number): ChartPoint => ({ t, v, note: '' });

test('fills the start of the range with zeros', () => {
  const points = [pt(1000, 5), pt(1300, 6), pt(1600, 7)];
  const out = padToRange(points, 1600);
  expect(out[0]!.t).toBe(0);
  expect(out.slice(0, -3).every((p) => p.v === 0)).toBe(true);
  expect(out.slice(-3)).toEqual(points);
  expect(out.map((p) => p.t)).toEqual([...out.map((p) => p.t)].sort((a, b) => a - b));
});

test('leaves a series that already covers the range alone', () => {
  const points = [pt(0, 5), pt(300, 6), pt(600, 7)];
  expect(padToRange(points, 600)).toEqual(points);
});

test('does nothing with fewer than two points', () => {
  expect(padToRange([], 3600)).toEqual([]);
  expect(padToRange([pt(10, 1)], 3600)).toEqual([pt(10, 1)]);
});

test('caps the number of padded points', () => {
  const out = padToRange([pt(1_000_000, 1), pt(1_000_300, 1)], 365 * 86400);
  expect(out.length).toBeLessThanOrEqual(1005);
});
