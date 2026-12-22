import type { PoolStats } from './api';

export const DECENTRALISATION_WARNING_SHARE_PCT = 33;
export const POOLS_DIRECTORY_URL = 'https://pools.scruple.money';

export interface DecentralisationWarning {
  text: string;
  linkText: string;
  url: string;
}

export function decentralisationWarning(
  s: Pick<PoolStats, 'pool_network_share_pct' | 'pool_hashrate_hps' | 'network_hashrate_hps'>,
): DecentralisationWarning | null {
  const share = s.pool_network_share_pct;
  if (!Number.isFinite(share) || s.network_hashrate_hps <= 0 || s.pool_hashrate_hps <= 0) return null;
  if (!(share > DECENTRALISATION_WARNING_SHARE_PCT)) return null;
  return {
    text: `This pool holds ${share.toFixed(1)}% of the network hashrate. Mining on a smaller pool keeps Scruple decentralised.`,
    linkText: 'Choose another pool',
    url: POOLS_DIRECTORY_URL,
  };
}
