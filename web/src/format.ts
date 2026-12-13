const GRAINS_PER_XSL = 100_000_000;

export function formatXsl(grains: number): string {
  const xsl = grains / GRAINS_PER_XSL;
  return xsl.toLocaleString('en', { minimumFractionDigits: 2, maximumFractionDigits: 8 });
}

export function formatXslShort(grains: number): string {
  return (grains / GRAINS_PER_XSL).toLocaleString('en', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
}

export function formatHashrate(hps: number): string {
  const units = ['H/s', 'kH/s', 'MH/s', 'GH/s', 'TH/s'];
  let v = hps;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i += 1;
  }
  const digits = v >= 100 || i === 0 ? 0 : v >= 10 ? 1 : 2;
  return `${v.toFixed(digits)} ${units[i]}`;
}

export function splitHashrate(hps: number): { value: string; unit: string } {
  const [value = '0', unit = 'H/s'] = formatHashrate(hps).split(' ');
  return { value, unit };
}

export function formatCount(n: number): string {
  const units = ['', 'K', 'M', 'G', 'T', 'P'];
  let v = n;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i += 1;
  }
  const digits = v >= 100 || i === 0 ? 0 : v >= 10 ? 1 : 2;
  return `${v.toFixed(digits)}${units[i]}`;
}

export function formatDuration(totalSecs: number): string {
  const s = Math.max(0, Math.floor(totalSecs));
  const d = Math.floor(s / 86400);
  const h = Math.floor((s % 86400) / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  if (m > 0) return `${m}m`;
  return `${s}s`;
}

export function timeAgo(unixSecs: number, nowSecs = Math.floor(Date.now() / 1000)): string {
  if (!unixSecs) return 'never';
  return `${formatDuration(nowSecs - unixSecs)} ago`;
}

export function formatBps(bps: number): string {
  return `${(bps / 100).toFixed(bps % 100 === 0 ? 0 : 2)}%`;
}

export function shortHash(hex: string, keep = 8): string {
  return hex.length <= keep * 2 + 1 ? hex : `${hex.slice(0, keep)}…${hex.slice(-keep)}`;
}

export function looksLikeAddress(raw: string): boolean {
  const v = raw.trim();
  if (/^xsl1:[0-9a-fA-F]{64}$/.test(v)) return true;
  return /^(xsl|dxsl|txsl)1[a-z0-9]{20,100}$/.test(v);
}

export function poolWsUrl(loc: { protocol: string; host: string }): string {
  const scheme = loc.protocol === 'https:' ? 'wss' : 'ws';
  return `${scheme}://${loc.host}/ws`;
}

export function miningCommand(wsUrl: string, address: string, threads: number): string {
  const to = address.trim() === '' ? 'xsl1...' : address.trim();
  return `scruple mine --pool ${wsUrl} --to ${to} --threads ${threads} --full-mem`;
}
