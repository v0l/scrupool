import { describe, expect, test } from 'bun:test';
import { decentralisationWarning, POOLS_DIRECTORY_URL } from './decentralisation';

const stats = (share: number, pool = 1000, net = 2000) => ({
  pool_network_share_pct: share,
  pool_hashrate_hps: pool,
  network_hashrate_hps: net,
});

describe('decentralisation warning', () => {
  test('silent at exactly 33 and at 0', () => {
    expect(decentralisationWarning(stats(33))).toBeNull();
    expect(decentralisationWarning(stats(0))).toBeNull();
  });

  test('silent when the network or pool hashrate is unknown', () => {
    expect(decentralisationWarning(stats(60, 1000, 0))).toBeNull();
    expect(decentralisationWarning(stats(60, 0, 2000))).toBeNull();
    expect(decentralisationWarning(stats(Number.NaN))).toBeNull();
  });

  test('shown at 33.1 and 60 with one decimal and the link', () => {
    const low = decentralisationWarning(stats(33.1));
    expect(low?.text).toContain('33.1%');
    expect(low?.url).toBe(POOLS_DIRECTORY_URL);
    const high = decentralisationWarning(stats(60));
    expect(high?.text).toContain('60.0%');
    expect(POOLS_DIRECTORY_URL).toBe('https://pools.scruple.money');
  });
});
