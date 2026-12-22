import { useState } from 'preact/hooks';
import {
  fetchBlocks,
  fetchHistory,
  fetchPayouts,
  fetchStats,
  type HistoryRange,
  type LeaderboardEntry,
  type PoolBlock,
  type PoolPayout,
  type PoolStats,
} from './api';
import { HistoryChart, formatMetric } from './chart';
import { sortLeaderboard, type SortKey } from './leaderboard';
import { sparklinePath } from './sparkline';
import { decentralisationWarning } from './decentralisation';

const SPARK_W = 120;
const SPARK_H = 28;
import { RANGE_SECS, metricValue, padToRange, summarize, toPoints, type Metric } from './chart-math';
import {
  formatBps,
  formatCount,
  formatDuration,
  formatHashrate,
  splitHashrate,
  formatXsl,
  formatXslShort,
  shortHash,
  timeAgo,
} from './format';
import { usePoll } from './hooks';

export function Stat({ label, value, sub }: { label: string; value: string; sub?: string }) {
  return (
    <div class="stat">
      <div class="stat-label">{label}</div>
      <div class="stat-value">{value}</div>
      {sub ? <div class="stat-sub">{sub}</div> : null}
    </div>
  );
}

const RANGES: { id: HistoryRange; label: string }[] = [
  { id: '24h', label: '24h' },
  { id: '7d', label: '7d' },
  { id: '30d', label: '30d' },
  { id: '90d', label: '90d' },
  { id: '365d', label: '1y' },
];

const RANGE_NAMES: Record<HistoryRange, string> = {
  '24h': '24 hours',
  '7d': '7 days',
  '30d': '30 days',
  '90d': '90 days',
  '365d': 'year',
};

const METRICS: { id: Metric; label: string }[] = [
  { id: 'hashrate', label: 'Hashrate' },
  { id: 'share', label: 'Share of network' },
  { id: 'workers', label: 'Workers' },
];

function Segmented<T extends string>({
  label,
  options,
  value,
  onChange,
}: {
  label: string;
  options: { id: T; label: string }[];
  value: T;
  onChange: (v: T) => void;
}) {
  return (
    <div class="segmented" role="group" aria-label={label}>
      {options.map((o) => (
        <button key={o.id} type="button" aria-pressed={value === o.id} onClick={() => onChange(o.id)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

function Hero({ s }: { s: PoolStats }) {
  const [range, setRange] = useState<HistoryRange>('7d');
  const [metric, setMetric] = useState<Metric>('hashrate');
  const history = usePoll(() => fetchHistory(range, 400), 60_000, [range]);
  const samples = history.data ?? [];
  const summary = summarize(samples.map((p) => metricValue(p, metric)));
  const span = samples.length > 1 ? samples[samples.length - 1]!.timestamp - samples[0]!.timestamp : 0;
  const rangeLabel = RANGE_NAMES[range];

  return (
    <section class="hero">
      <div class="hero-head">
        <div>
          <p class="hero-kicker">Pool hashrate right now</p>
          <p class="hero-figure">
            {splitHashrate(s.pool_hashrate_hps).value}
            <span class="unit">{splitHashrate(s.pool_hashrate_hps).unit}</span>
          </p>
          <p class="hero-note">
            {s.pool_network_share_pct.toFixed(1)}% of the network, from {s.active_workers} workers across {s.unique_miners_connected} miners
          </p>
        </div>
        <div class="controls">
          <Segmented label="Metric" options={METRICS} value={metric} onChange={setMetric} />
          <Segmented label="Time range" options={RANGES} value={range} onChange={setRange} />
        </div>
      </div>

      {history.error && !history.data ? (
        <div class="error">History unavailable: {history.error}</div>
      ) : (
        <div class={history.loading ? 'chart-wrap busy' : 'chart-wrap'}>
          <HistoryChart points={padToRange(toPoints(samples, metric), RANGE_SECS[range])} metric={metric} />
        </div>
      )}

      {summary ? (
        <dl class="summary">
          <div>
            <dt>Average</dt>
            <dd>{formatMetric(summary.average, metric)}</dd>
          </div>
          <div>
            <dt>Peak</dt>
            <dd>{formatMetric(summary.peak, metric)}</dd>
          </div>
          <div>
            <dt>Lowest</dt>
            <dd>{formatMetric(summary.lowest, metric)}</dd>
          </div>
          <div>
            <dt>Covering</dt>
            <dd>{span > 0 ? formatDuration(span) : 'n/a'}</dd>
          </div>
        </dl>
      ) : (
        <p class="summary-empty">No samples in the last {rangeLabel.toLowerCase()} yet.</p>
      )}
    </section>
  );
}

function DecentralisationNotice({ s }: { s: PoolStats }) {
  const warning = decentralisationWarning(s);
  if (!warning) return null;
  return (
    <p class="notice" role="status">
      {warning.text} <a href={warning.url}>{warning.linkText}</a>
    </p>
  );
}

function Ledger({ s }: { s: PoolStats }) {
  const eta = s.expected_block_eta_secs > 0 ? formatDuration(s.expected_block_eta_secs) : 'unknown';
  const rows: [string, string, string?][] = [
    ['Network hashrate', formatHashrate(s.network_hashrate_hps)],
    ['Chain height', s.height.toLocaleString('en'), `last block ${timeAgo(s.last_block_timestamp)}`],
    ['Round effort', `${s.current_effort_pct.toFixed(0)}%`, `next block expected in about ${eta}`],
    ['Blocks found', `${s.blocks_found}`, `${s.blocks_confirmed} confirmed`],
    ['Total paid out', `${formatXslShort(s.total_paid_grains)} XSL`],
    ['Pool fee', formatBps(s.fee_bps), `minimum payout ${formatXsl(s.min_payout_grains)} XSL`],
    ['Block reward', `${formatXsl(s.block_reward_grains)} XSL`, `matures after ${s.coinbase_maturity} blocks`],
  ];
  return (
    <section class="ledger" aria-label="Pool and network figures">
      {rows.map(([label, value, note]) => (
        <div class="ledger-row" key={label}>
          <dt>{label}</dt>
          <dd>
            {value}
            {note ? <span>{note}</span> : null}
          </dd>
        </div>
      ))}
    </section>
  );
}

function Blocks({ blocks }: { blocks: PoolBlock[] }) {
  if (blocks.length === 0) return <div class="empty">No blocks found yet.</div>;
  return (
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>Height</th>
            <th>Status</th>
            <th class="num">Reward</th>
            <th class="num hide-narrow">Effort</th>
            <th>Found</th>
            <th class="hide-narrow">Hash</th>
          </tr>
        </thead>
        <tbody>
          {blocks.slice(0, 15).map((b) => (
            <tr key={`${b.height}-${b.hash_hex}`}>
              <td>{b.height.toLocaleString('en')}</td>
              <td>
                <span class={`badge ${b.status}`}>{b.status}</span>
              </td>
              <td class="num">{formatXsl(b.reward_grains)}</td>
              <td class="num hide-narrow">{b.effort_pct.toFixed(0)}%</td>
              <td>{timeAgo(b.timestamp)}</td>
              <td class="mono hide-narrow">
                <a href={`https://explorer.scruple.money/block/${b.hash_hex}`} target="_blank" rel="noopener noreferrer">
                  {shortHash(b.hash_hex, 6)}
                </a>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Payouts({ payouts }: { payouts: PoolPayout[] }) {
  if (payouts.length === 0) return <div class="empty">No payouts sent yet.</div>;
  return (
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>Sent</th>
            <th class="num">Total</th>
            <th class="num">Miners</th>
            <th class="hide-narrow">Txid</th>
          </tr>
        </thead>
        <tbody>
          {payouts.slice(0, 10).map((p) => (
            <tr key={p.id}>
              <td>{timeAgo(p.timestamp)}</td>
              <td class="num">{formatXsl(p.total_grains)}</td>
              <td class="num">{p.recipient_count}</td>
              <td class="mono hide-narrow">
                <a href={`https://explorer.scruple.money/tx/${p.txid_hex}`} target="_blank" rel="noopener noreferrer">
                  {shortHash(p.txid_hex, 6)}
                </a>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Sparkline({ values }: { values: number[] }) {
  const d = sparklinePath(values, SPARK_W, SPARK_H);
  return (
    <svg class="spark" width={SPARK_W} height={SPARK_H} viewBox={`0 0 ${SPARK_W} ${SPARK_H}`} role="img" aria-label="Hashrate over 7 days">
      {d ? <path d={d} fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" /> : null}
    </svg>
  );
}

const LEADER_COLUMNS: { key: SortKey; label: string; value: (e: LeaderboardEntry) => string }[] = [
  { key: 'blocks_found', label: 'Blocks', value: (e) => formatCount(e.blocks_found) },
  { key: 'workers', label: 'Workers', value: (e) => `${e.workers}` },
  { key: 'hashrate_hps', label: 'Hashrate', value: (e) => formatHashrate(e.hashrate_hps) },
  { key: 'peak_hashrate_hps', label: 'Peak', value: (e) => formatHashrate(e.peak_hashrate_hps) },
  { key: 'best_difficulty', label: 'Best share', value: (e) => formatCount(e.best_difficulty) },
  { key: 'paid_grains', label: 'Paid out', value: (e) => `${formatXsl(e.paid_grains)} XSL` },
];

function Leaderboard({ s }: { s: PoolStats }) {
  const [sortKey, setSortKey] = useState<SortKey>('blocks_found');
  if (s.leaderboard.length === 0) return <div class="empty">No miners yet.</div>;
  const rows = sortLeaderboard(s.leaderboard, sortKey);
  return (
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>#</th>
            <th>Miner</th>
            <th class="hide-narrow">7d hashrate</th>
            {LEADER_COLUMNS.map((c) => (
              <th key={c.key} class="num" aria-sort={sortKey === c.key ? 'descending' : 'none'}>
                <button type="button" class={sortKey === c.key ? 'sort active' : 'sort'} onClick={() => setSortKey(c.key)}>
                  {c.label}
                  {sortKey === c.key ? ' \u2193' : ''}
                </button>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((e, i) => (
            <tr key={e.id}>
              <td>{i + 1}</td>
              <td class="mono">{e.id}</td>
              <td class="hide-narrow">
                <Sparkline values={e.hashrate_7d} />
              </td>
              {LEADER_COLUMNS.map((c) => (
                <td key={c.key} class="num">
                  {c.value(e)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function Dashboard() {
  const stats = usePoll(fetchStats, 10_000);
  const blocks = usePoll(fetchBlocks, 30_000);
  const payouts = usePoll(fetchPayouts, 30_000);
  const [tab, setTab] = useState<'blocks' | 'payouts' | 'leaderboard'>('blocks');

  if (stats.loading && !stats.data) return <div class="empty">Loading pool stats…</div>;
  if (!stats.data) return <div class="error">The pool API is unreachable: {stats.error}</div>;
  const s = stats.data;

  return (
    <>
      {stats.error ? <div class="error">Showing the last figures received. Refresh failed: {stats.error}</div> : null}
      <Hero s={s} />
      <DecentralisationNotice s={s} />
      <Ledger s={s} />
      <section class="records">
        <div class="tabs" role="tablist">
          {(
            [
              ['blocks', 'Blocks'],
              ['payouts', 'Payouts'],
              ['leaderboard', 'Leaderboard'],
            ] as const
          ).map(([id, label]) => (
            <button key={id} role="tab" aria-selected={tab === id} class={tab === id ? 'tab active' : 'tab'} onClick={() => setTab(id)}>
              {label}
            </button>
          ))}
        </div>
        {tab === 'blocks' ? <Blocks blocks={blocks.data ?? []} /> : null}
        {tab === 'payouts' ? <Payouts payouts={payouts.data ?? []} /> : null}
        {tab === 'leaderboard' ? <Leaderboard s={s} /> : null}
      </section>
    </>
  );
}
