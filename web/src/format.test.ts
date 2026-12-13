import { describe, expect, test } from 'bun:test';
import {
  formatBps,
  formatDuration,
  formatHashrate,
  formatXsl,
  formatXslShort,
  looksLikeAddress,
  miningCommand,
  poolWsUrl,
  shortHash,
  splitHashrate,
  timeAgo,
} from './format';

describe('format', () => {
  test('formatXsl converts grains', () => {
    expect(formatXsl(100_000_000)).toBe('1.00');
    expect(formatXsl(150_000_000)).toBe('1.50');
    expect(formatXsl(1)).toBe('0.00000001');
    expect(formatXsl(0)).toBe('0.00');
    expect(formatXslShort(3_790_402_100)).toBe('37.90');
  });

  test('formatHashrate scales units', () => {
    expect(formatHashrate(0)).toBe('0 H/s');
    expect(formatHashrate(999)).toBe('999 H/s');
    expect(formatHashrate(161_215)).toBe('161 kH/s');
    expect(formatHashrate(2_007_057)).toBe('2.01 MH/s');
  });

  test('splitHashrate separates the number from its unit', () => {
    expect(splitHashrate(108_000)).toEqual({ value: '108', unit: 'kH/s' });
    expect(splitHashrate(0)).toEqual({ value: '0', unit: 'H/s' });
  });

  test('formatDuration and timeAgo', () => {
    expect(formatDuration(45)).toBe('45s');
    expect(formatDuration(3700)).toBe('1h 1m');
    expect(formatDuration(110_132)).toBe('1d 6h');
    expect(timeAgo(0, 100)).toBe('never');
    expect(timeAgo(40, 100)).toBe('1m ago');
  });

  test('formatBps', () => {
    expect(formatBps(100)).toBe('1%');
    expect(formatBps(250)).toBe('2.50%');
    expect(formatBps(0)).toBe('0%');
  });

  test('shortHash keeps short values whole', () => {
    expect(shortHash('abcd')).toBe('abcd');
    expect(shortHash('a'.repeat(64))).toBe(`${'a'.repeat(8)}…${'a'.repeat(8)}`);
  });

  test('looksLikeAddress accepts bech32m and legacy, rejects junk', () => {
    expect(looksLikeAddress('xsl1pgpd4yaxrw59n46mqzqm4mautvp4mkdlsylaql42036lvjyzc3suq4qrh98')).toBe(true);
    expect(looksLikeAddress(`xsl1:${'ab'.repeat(32)}`)).toBe(true);
    expect(looksLikeAddress('xsl1')).toBe(false);
    expect(looksLikeAddress('bc1qxyz')).toBe(false);
    expect(looksLikeAddress('')).toBe(false);
  });

  test('poolWsUrl follows page scheme', () => {
    expect(poolWsUrl({ protocol: 'https:', host: 'scruple.eu' })).toBe('wss://scruple.eu/ws');
    expect(poolWsUrl({ protocol: 'http:', host: 'localhost:8334' })).toBe('ws://localhost:8334/ws');
  });

  test('miningCommand fills placeholders', () => {
    expect(miningCommand('wss://scruple.eu/ws', '', 4)).toBe(
      'scruple mine --pool wss://scruple.eu/ws --to xsl1... --threads 4 --full-mem',
    );
    expect(miningCommand('wss://scruple.eu/ws', ' xsl1pabc ', 8)).toContain('--to xsl1pabc --threads 8');
  });
});
