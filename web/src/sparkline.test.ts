import { expect, test } from 'bun:test';
import { sparklinePath } from './sparkline';

test('needs two points to draw a line', () => {
  expect(sparklinePath([], 100, 20)).toBe('');
  expect(sparklinePath([5], 100, 20)).toBe('');
});

test('scales the peak to the top and zero to the bottom', () => {
  expect(sparklinePath([0, 10], 100, 20, 2)).toBe('M2.0 18.0 L98.0 2.0');
});

test('an all zero series stays on the baseline', () => {
  expect(sparklinePath([0, 0, 0], 100, 20, 2)).toBe('M2.0 18.0 L50.0 18.0 L98.0 18.0');
});
