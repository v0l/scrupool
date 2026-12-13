import { describe, expect, test } from 'bun:test';
import { formatBytes, formatMicros, formatPercent, formatSolvency, nodeHealth, shortKey, solvencyHealth, templateHealth, utcStamp } from './format';

describe('operator formatting', () => {
  test('latency picks a readable unit', () => {
    expect(formatMicros(0)).toBe('none yet');
    expect(formatMicros(512)).toBe('512 µs');
    expect(formatMicros(4096)).toBe('4.1 ms');
    expect(formatMicros(65536)).toBe('66 ms');
    expect(formatMicros(2_500_000)).toBe('2.5 s');
  });

  test('bytes and percent', () => {
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(5 * 1024 * 1024)).toBe('5.0 MB');
    expect(formatPercent(0.1234)).toBe('12.3%');
    expect(formatPercent(0)).toBe('0.0%');
  });

  test('solvency shows the sign and unknown', () => {
    expect(formatSolvency(null)).toBe('unknown');
    expect(formatSolvency(-150_000_000)).toBe('-1.50 XSL');
    expect(formatSolvency(100_000_000)).toBe('1.00 XSL');
  });

  test('keys and time', () => {
    expect(shortKey('abcdef')).toBe('abcdef');
    expect(shortKey('a'.repeat(64))).toBe(`${'a'.repeat(10)}…${'a'.repeat(6)}`);
    expect(utcStamp(0)).toBe('never');
    expect(utcStamp(86_400)).toBe('1970-01-02 00:00:00');
  });

  test('health rules', () => {
    expect(nodeHealth({ pollError: 'x', secondsSinceOk: 1, peers: 5 })).toBe('bad');
    expect(nodeHealth({ pollError: null, secondsSinceOk: 500, peers: 5 })).toBe('bad');
    expect(nodeHealth({ pollError: null, secondsSinceOk: 2, peers: 0 })).toBe('warn');
    expect(nodeHealth({ pollError: null, secondsSinceOk: 2, peers: 3 })).toBe('ok');
    expect(templateHealth(null)).toBe('bad');
    expect(templateHealth(120)).toBe('warn');
    expect(templateHealth(5)).toBe('ok');
    expect(solvencyHealth(null)).toBe('warn');
    expect(solvencyHealth(-1)).toBe('bad');
    expect(solvencyHealth(0)).toBe('ok');
  });
});
