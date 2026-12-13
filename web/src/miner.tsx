import { useEffect, useState } from 'preact/hooks';
import { fetchMiner, fetchMinerEarnings, fetchMinerHistory, type HistoryRange, type MinerLookup } from './api';
import { earningsTotals, formatSharePct } from './earnings';
import { HistoryChart } from './chart';
import { RANGE_SECS, padToRange, summarize } from './chart-math';
import { formatBps, formatCount, formatDuration, formatHashrate, formatXsl, looksLikeAddress, shortHash, timeAgo } from './format';
import { Stat } from './dashboard';
import { navigate, usePoll } from './hooks';
import { Link } from './link';
import {
  ALL_WORKERS,
  MINER_RANGES,
  formatRejectRate,
  mergeWorkers,
  seriesFor,
  workerOptions,
} from './workers';

function MinerHistoryPanel({ address }: { address: string }) {
  const [range, setRange] = useState<HistoryRange>('7d');
  const [selection, setSelection] = useState(ALL_WORKERS);
  const history = usePoll(() => fetchMinerHistory(address, range, 200), 60_000, [address, range]);
  const options = workerOptions(history.data);
  const active = selection === ALL_WORKERS || options.includes(selection) ? selection : ALL_WORKERS;
  const points = history.data ? seriesFor(history.data, active) : [];
  const hasWork = points.some((p) => p.v > 0);
  const summary = summarize(points.map((p) => p.v));

  return (
    <section class="card">
      <div class="panel-head">
        <h2>Hashrate history</h2>
        <div class="controls-row">
          <label class="select">
            <span class="sr-only">Worker</span>
            <select value={active} onChange={(e) => setSelection((e.target as HTMLSelectElement).value)}>
              <option value={ALL_WORKERS}>All workers</option>
              {options.map((name) => (
                <option key={name} value={name}>
                  {name}
                </option>
              ))}
            </select>
          </label>
          <div class="segmented" role="group" aria-label="Time range">
            {MINER_RANGES.map((r) => (
              <button key={r} type="button" aria-pressed={range === r} onClick={() => setRange(r)}>
                {r}
              </button>
            ))}
          </div>
        </div>
      </div>
      {history.error && !history.data ? <div class="error">History unavailable: {history.error}</div> : null}
      {history.data && !hasWork ? (
        <div class="chart-empty">
          <p>No shares in this period yet.</p>
          <p>Hashrate is worked out from the shares each worker submits, so the chart fills in as it mines.</p>
        </div>
      ) : history.data ? (
        <div class={history.loading ? 'chart-wrap busy' : 'chart-wrap'}>
          <HistoryChart points={padToRange(points, RANGE_SECS[range])} metric="hashrate" />
        </div>
      ) : null}
      {summary && hasWork ? (
        <dl class="summary">
          <div>
            <dt>Average</dt>
            <dd>{formatHashrate(summary.average)}</dd>
          </div>
          <div>
            <dt>Peak</dt>
            <dd>{formatHashrate(summary.peak)}</dd>
          </div>
          <div>
            <dt>Latest</dt>
            <dd>{formatHashrate(summary.latest)}</dd>
          </div>
        </dl>
      ) : null}
    </section>
  );
}

function EarningsPanel({ address }: { address: string }) {
  const earnings = usePoll(() => fetchMinerEarnings(address), 60_000, [address]);
  const data = earnings.data;
  if (!data) {
    return earnings.error ? (
      <section class="card">
        <h2>Payouts and earnings</h2>
        <div class="error">Earnings unavailable: {earnings.error}</div>
      </section>
    ) : null;
  }
  const totals = earningsTotals(data.blocks, data.payouts);
  return (
    <>
      <section class="card">
        <h2>Payout history</h2>
        {data.payouts.length === 0 ? (
          <div class="empty">No payouts sent to this address yet. Payouts go out once a block matures and your balance is above the minimum.</div>
        ) : (
          <div class="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Sent</th>
                  <th class="num">Amount (XSL)</th>
                  <th class="hide-narrow">Txid</th>
                </tr>
              </thead>
              <tbody>
                {data.payouts.map((p) => (
                  <tr key={p.id}>
                    <td>{timeAgo(p.timestamp)}</td>
                    <td class="num">{formatXsl(p.amount_grains)}</td>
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
        )}
      </section>

      <section class="card">
        <h2>How each block was split</h2>
        <p class="hint">
          Your credit is (reward minus the {formatBps(data.fee_bps)} pool fee) x your share of the payout window.
          The window covers the most recent shares up to about twice the expected work for a block, so a new miner owns only
          the part of it they were present for.
        </p>
        {data.blocks.length === 0 ? (
          <div class="empty">None of the pool's blocks have included your shares yet.</div>
        ) : (
          <div class="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Block</th>
                  <th class="hide-narrow">Status</th>
                  <th class="num hide-narrow">Reward</th>
                  <th class="num hide-narrow">Fee</th>
                  <th class="num hide-narrow">Split</th>
                  <th class="num">Your share</th>
                  <th class="num">Credit</th>
                </tr>
              </thead>
              <tbody>
                {data.blocks.map((b) => (
                  <tr key={`${b.height}-${b.hash_hex}`}>
                    <td>
                      <a href={`https://explorer.scruple.money/block/${b.hash_hex}`} target="_blank" rel="noopener noreferrer">
                        {b.height.toLocaleString('en')}
                      </a>
                      <span class="sessions show-narrow"> {b.settled ? '' : 'pending'}</span>
                    </td>
                    <td class="hide-narrow">
                      <span class={`badge ${b.status}`}>{b.status}</span>
                    </td>
                    <td class="num hide-narrow">{formatXsl(b.reward_grains)}</td>
                    <td class="num hide-narrow">{formatXsl(b.fee_grains)}</td>
                    <td class="num hide-narrow">{formatXsl(b.distributable_grains)}</td>
                    <td class="num" title={`${b.miner_weight.toLocaleString('en')} of ${b.total_weight.toLocaleString('en')} work`}>
                      {formatSharePct(b.share_pct)}
                    </td>
                    <td class="num">{formatXsl(b.credit_grains)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        {data.blocks.length > 0 ? (
          <dl class="summary">
            <div>
              <dt>Settled credits</dt>
              <dd>{formatXsl(totals.credited)}</dd>
            </div>
            <div>
              <dt>Waiting to mature</dt>
              <dd>{formatXsl(totals.pendingMaturity)}</dd>
            </div>
            <div>
              <dt>Paid so far</dt>
              <dd>{formatXsl(totals.paid)}</dd>
            </div>
            <div>
              <dt>Unpaid balance</dt>
              <dd>{formatXsl(totals.unpaid)}</dd>
            </div>
          </dl>
        ) : null}
      </section>
    </>
  );
}

const STORAGE_KEY = 'scruple-pool-address';

function addressFromRoute(): string {
  const m = window.location.pathname.match(/^\/miner\/(.+?)\/?$/);
  return m ? decodeURIComponent(m[1]!) : '';
}

export function Miner() {
  const [input, setInput] = useState(() => addressFromRoute() || localStorage.getItem(STORAGE_KEY) || '');
  const [address, setAddress] = useState(() => addressFromRoute());
  const [result, setResult] = useState<MinerLookup | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!address) return;
    let cancelled = false;
    const load = async () => {
      setBusy(true);
      try {
        const r = await fetchMiner(address);
        if (!cancelled) {
          setResult(r);
          setError(null);
        }
      } catch (e) {
        if (!cancelled) setError(e instanceof Error ? e.message : String(e));
      } finally {
        if (!cancelled) setBusy(false);
      }
    };
    void load();
    const id = setInterval(() => void load(), 15_000);
    return () => {
      cancelled = true;
      clearInterval(id);
    };
  }, [address]);

  const submit = (e: Event) => {
    e.preventDefault();
    const v = input.trim();
    if (!looksLikeAddress(v)) {
      setError('That does not look like a Scruple address.');
      setResult(null);
      return;
    }
    localStorage.setItem(STORAGE_KEY, v);
    setError(null);
    setResult(null);
    setAddress(v);
    navigate(`/miner/${encodeURIComponent(v)}`, true);
  };

  const hashrate = result ? result.active_workers.reduce((sum, w) => sum + w.reported_hps, 0) : 0;
  const workers = result ? mergeWorkers(result.active_workers, result.worker_totals ?? []) : [];
  const rejectPct =
    result && result.account.accepted_shares + result.account.rejected_shares > 0
      ? (result.account.rejected_shares / (result.account.accepted_shares + result.account.rejected_shares)) * 100
      : 0;

  return (
    <>
      <section class="card">
        <h2>Miner lookup</h2>
        <form class="lookup" onSubmit={submit}>
          <label class="field grow">
            <span>Your payout address</span>
            <input
              type="text"
              autocomplete="off"
              autocapitalize="off"
              spellcheck={false}
              placeholder="xsl1p…"
              value={input}
              onInput={(e) => setInput((e.target as HTMLInputElement).value)}
            />
          </label>
          <button type="submit" class="primary" disabled={busy}>
            {busy ? 'Looking up…' : 'Look up'}
          </button>
        </form>
        <p class="hint">The full address is required. Worker stats are private to whoever knows it.</p>
        {error ? <div class="error">{error}</div> : null}
      </section>

      {result && !result.found ? (
        <section class="card">
          <div class="empty">
            No shares from this address yet. Start mining with the <Link href="/connect">connect steps</Link> and check again in a minute.
          </div>
        </section>
      ) : null}

      {result && result.found ? (
        <>
          <section class="stats">
            <Stat label="Hashrate (reported)" value={formatHashrate(hashrate)} sub={`${result.active_workers.length} active workers`} />
            <Stat label="Pending balance" value={`${formatXsl(result.account.pending_grains)} XSL`} />
            <Stat label="Total paid" value={`${formatXsl(result.account.paid_grains)} XSL`} />
            <Stat
              label="Next block share"
              value={`${result.estimated_pplns_share_pct.toFixed(2)}%`}
              sub={`about ${formatXsl(result.estimated_next_block_grains)} XSL`}
            />
            <Stat label="Accepted shares" value={result.account.accepted_shares.toLocaleString('en')} sub={`${rejectPct.toFixed(1)}% rejected`} />
            <Stat
              label="Best share"
              value={formatCount(result.account.best_difficulty)}
              sub={result.account.best_difficulty_agent || undefined}
            />
            <Stat label="Blocks found" value={`${result.account.blocks_found}`} />
            <Stat label="Last seen" value={timeAgo(result.account.last_seen)} />
          </section>

          <MinerHistoryPanel address={result.account.address} />

          <EarningsPanel address={result.account.address} />

          <section class="card">
            <h2>Workers</h2>
            {workers.length === 0 ? (
              <div class="empty">No workers have submitted shares yet.</div>
            ) : (
              <div class="table-wrap">
                <table>
                  <thead>
                    <tr>
                      <th>Worker</th>
                      <th class="num">Hashrate</th>
                      <th class="num">Accepted</th>
                      <th class="num">Rejected</th>
                      <th class="num hide-narrow">Reject rate</th>
                      <th class="num hide-narrow">Share diff</th>
                      <th class="num hide-narrow">Best</th>
                      <th class="hide-narrow">Client</th>
                      <th class="num hide-narrow">Status</th>
                    </tr>
                  </thead>
                  <tbody>
                    {workers.map((w) => (
                      <tr key={w.name} class={w.online ? undefined : 'offline'}>
                        <td>
                          {w.name}
                          {w.sessions > 1 ? <span class="sessions"> x{w.sessions}</span> : null}
                          {w.online ? null : <span class="sessions show-narrow"> offline</span>}
                        </td>
                        <td class="num">{w.online ? formatHashrate(w.hashrate) : '-'}</td>
                        <td class="num">{w.accepted.toLocaleString('en')}</td>
                        <td class={w.rejected > 0 ? 'num warn' : 'num'}>{w.rejected.toLocaleString('en')}</td>
                        <td class="num hide-narrow">{formatRejectRate(w.accepted, w.rejected)}</td>
                        <td class="num hide-narrow">{w.online ? formatCount(w.shareDifficulty) : '-'}</td>
                        <td class="num hide-narrow">{w.online ? formatCount(w.bestDifficulty) : '-'}</td>
                        <td class="hide-narrow">{w.agent || '-'}</td>
                        <td class="num hide-narrow">{w.online ? `online ${formatDuration(w.connectedSecs)}` : `last share ${timeAgo(w.lastShareAt)}`}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        </>
      ) : null}
    </>
  );
}
