export function formatMicros(micros: number): string {
  if (micros <= 0) return 'none yet';
  if (micros < 1000) return `${micros} µs`;
  if (micros < 1_000_000) return `${(micros / 1000).toFixed(micros < 10_000 ? 1 : 0)} ms`;
  return `${(micros / 1_000_000).toFixed(1)} s`;
}

export function formatBytes(bytes: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let v = bytes;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  return `${v.toFixed(i === 0 || v >= 100 ? 0 : 1)} ${units[i]}`;
}

export function formatSolvency(grains: number | null): string {
  if (grains === null) return 'unknown';
  const sign = grains < 0 ? '-' : '';
  return `${sign}${(Math.abs(grains) / 100_000_000).toLocaleString('en', { minimumFractionDigits: 2, maximumFractionDigits: 8 })} XSL`;
}

export function formatPercent(ratio: number): string {
  return `${(ratio * 100).toFixed(ratio > 0 && ratio < 0.001 ? 2 : 1)}%`;
}

export function shortKey(key: string): string {
  return key.length <= 20 ? key : `${key.slice(0, 10)}…${key.slice(-6)}`;
}

export function utcStamp(unixSecs: number): string {
  if (!unixSecs) return 'never';
  return new Date(unixSecs * 1000).toISOString().replace('T', ' ').slice(0, 19);
}

export type Health = 'ok' | 'warn' | 'bad';

export function nodeHealth(args: { pollError: string | null; secondsSinceOk: number; peers: number }): Health {
  if (args.pollError !== null || args.secondsSinceOk > 120) return 'bad';
  if (args.peers === 0) return 'warn';
  return 'ok';
}

export function templateHealth(ageSecs: number | null): Health {
  if (ageSecs === null) return 'bad';
  return ageSecs > 90 ? 'warn' : 'ok';
}

export function solvencyHealth(grains: number | null): Health {
  if (grains === null) return 'warn';
  return grains < 0 ? 'bad' : 'ok';
}
