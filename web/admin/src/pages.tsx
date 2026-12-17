import { formatCount, formatDuration, formatHashrate, formatXsl } from '../../src/format';
import type { BlocksState, LedgerState, Miners, Overview, WalletState } from './api';
import { formatBytes, formatMicros, formatPercent, formatSolvency, nodeHealth, shortKey, solvencyHealth, templateHealth, utcStamp } from './format';
import { useAdminData } from './hooks';
import { ErrorNote, Meter, Table, Vital } from './parts';

export function OverviewPage({ auto }: { auto: number | null }) {
  const o = useAdminData<Overview>('/admin/api/v1/overview', auto);
  const wallet = useAdminData<WalletState>('/admin/api/v1/wallet', auto === null ? null : auto * 4);
  const d = o.data;
  const now = d?.health.now_unix ?? 0;
  return (
    <section class="stack">
      <ErrorNote error={o.error} />
      {d ? (
        <>
          {d.payouts_paused ? (
            <div class="note warn" role="status">
              <strong>Payouts are paused.</strong> Open Controls to resume them.
            </div>
          ) : null}
          <div class="vitals">
            <Vital
              label="Node"
              value={d.health.node.last_poll_error ? 'Unreachable' : `Height ${d.health.node.chain_height}`}
              detail={d.health.node.last_poll_error ?? `${d.health.node.connected_peers} peers, last poll ${d.health.node.last_poll_millis} ms`}
              state={nodeHealth({ pollError: d.health.node.last_poll_error, secondsSinceOk: now - d.health.node.last_poll_ok_unix, peers: d.health.node.connected_peers })}
            />
            <Vital
              label="Template"
              value={d.health.node.template ? `${d.health.node.template.age_secs}s old` : 'None'}
              detail={d.health.node.template ? `Height ${d.health.node.template.height}, tip ${shortKey(d.health.node.template.tip_hash_hex)}` : 'No job has been published'}
              state={templateHealth(d.health.node.template?.age_secs ?? null)}
            />
            <Vital
              label="Wallet solvency"
              value={wallet.data ? formatSolvency(wallet.data.solvency_grains) : 'Loading'}
              detail={wallet.data?.error ?? (wallet.data ? `${formatXsl(wallet.data.spendable_grains ?? 0)} spendable, ${formatXsl(wallet.data.owed_grains)} owed` : undefined)}
              state={wallet.data ? solvencyHealth(wallet.data.solvency_grains) : undefined}
            />
            <Vital label="Workers" value={formatCount(d.health.node.connected_workers)} detail={`${d.shares.metrics.worker_registrations} connections since start`} />
          </div>

          <div class="panel">
            <h2>Shares</h2>
            <div class="vitals tight">
              <Vital label="Accepted, last minute" value={d.shares.accepted_last_minute} />
              <Vital label="Rejected since start" value={d.shares.metrics.rejected} detail={`${formatPercent(d.shares.metrics.stale_rate)} stale`} state={d.shares.metrics.stale_rate > 0.1 ? 'warn' : 'ok'} />
              <Vital label="Verify queue" value={d.shares.verify_queue_depth} detail={`${d.shares.verifier_engines_created} light caches built, ${d.shares.verifier_engines} verifications at once`} state={d.shares.verify_queue_depth > d.shares.verifier_engines * 2 ? 'warn' : 'ok'} />
              <Vital
                label="Verify latency p50, p95"
                value={formatMicros(d.shares.metrics.verify_latency.p50_micros)}
                detail={`p95 ${formatMicros(d.shares.metrics.verify_latency.p95_micros)}, p99 ${formatMicros(d.shares.metrics.verify_latency.p99_micros)}`}
              />
            </div>
            <Table
              head={['Reject reason', 'Count']}
              rows={d.shares.metrics.rejects_by_reason.filter((r) => r.count > 0).map((r) => [r.reason.replace(/_/g, ' '), r.count])}
              empty="No share has been rejected since the pool started."
            />
            <Table
              head={['Disconnect reason', 'Count']}
              rows={d.shares.metrics.disconnects_by_reason.filter((r) => r.count > 0).map((r) => [r.reason.replace(/_/g, ' '), r.count])}
              empty="No worker has disconnected since the pool started."
            />
            <Table
              head={['Read error kind', 'Count']}
              rows={(d.shares.metrics.read_errors_by_kind ?? []).filter((r) => r.count > 0).map((r) => [r.reason.replace(/_/g, ' '), r.count])}
              empty="No websocket read error since the pool started."
            />
            <Table
              head={['Address', 'Connections', 'Read errors', 'First', 'Last']}
              rows={(d.shares.churn?.top ?? []).map((r) => [
                r.over_limit ? `${r.address} (over limit)` : r.address,
                r.connections,
                r.read_errors,
                utcStamp(r.first_unix),
                utcStamp(r.last_unix),
              ])}
              empty="No connections in the current churn window."
            />
          </div>

          <div class="panel">
            <h2>Process</h2>
            <div class="vitals tight">
              <Vital label="Version" value={d.health.process.version} detail={d.health.network} />
              <Vital label="Uptime" value={formatDuration(d.health.process.uptime_secs)} />
              <Vital label="Memory" value={formatBytes(d.health.process.rss_bytes)} />
              <Vital label="Ledger file" value={formatBytes(d.health.process.db_bytes)} />
            </div>
          </div>
        </>
      ) : (
        <Meter loading={o.loading} />
      )}
    </section>
  );
}

export function MinersPage({ auto }: { auto: number | null }) {
  const m = useAdminData<Miners>('/admin/api/v1/miners', auto);
  const d = m.data;
  return (
    <section class="stack">
      <ErrorNote error={m.error} />
      {d ? (
        <>
          <div class="panel">
            <h2>
              Connected workers <span class="count">{d.connected_workers}</span>
            </h2>
            <p class="muted">{d.connected_miners} miners</p>
            <Table
              head={['Address', 'Worker', 'Hashrate', 'Difficulty', 'Last share', 'Connected']}
              rows={d.workers.map((w) => [
                <code class="addr">{shortKey(w.address)}</code>,
                w.worker_name,
                formatHashrate(w.reported_hps),
                w.share_difficulty,
                `${formatDuration(w.last_share_age_secs)} ago`,
                formatDuration(w.connected_secs),
              ])}
              empty="No worker is connected."
            />
          </div>
          <div class="panel">
            <h2>
              Accounts by balance <span class="count">{d.accounts_total}</span>
            </h2>
            <Table
              head={['Address', 'Owed', 'Paid', 'Accepted', 'Rejected', 'Last seen']}
              rows={d.top_accounts.map((a) => [<code class="addr">{shortKey(a.address)}</code>, formatXsl(a.pending_grains), formatXsl(a.paid_grains), a.accepted_shares, a.rejected_shares, utcStamp(a.last_seen)])}
              empty="No miner has submitted a share."
            />
          </div>
        </>
      ) : (
        <Meter loading={m.loading} />
      )}
    </section>
  );
}

export function MoneyPage({ auto }: { auto: number | null }) {
  const ledger = useAdminData<LedgerState>('/admin/api/v1/ledger', auto);
  const wallet = useAdminData<WalletState>('/admin/api/v1/wallet', auto);
  const blocks = useAdminData<BlocksState>('/admin/api/v1/blocks', auto);
  const l = ledger.data;
  const w = wallet.data;
  const b = blocks.data;
  return (
    <section class="stack">
      <ErrorNote error={ledger.error} />
      {w ? (
        <div class="panel">
          <h2>Wallet</h2>
          {w.error ? <div class="note warn">Wallet balance unavailable: {w.error}</div> : null}
          <div class="vitals tight">
            <Vital label="Spendable" value={w.spendable_grains === null ? 'unknown' : `${formatXsl(w.spendable_grains)} XSL`} />
            <Vital label="Immature" value={w.immature_grains === null ? 'unknown' : `${formatXsl(w.immature_grains)} XSL`} />
            <Vital label="Owed to miners" value={`${formatXsl(w.owed_grains)} XSL`} />
            <Vital label="Solvency" value={formatSolvency(w.solvency_grains)} state={solvencyHealth(w.solvency_grains)} />
          </div>
        </div>
      ) : null}
      {l ? (
        <div class="panel">
          <h2>Ledger</h2>
          <div class="vitals tight">
            <Vital label="Payable now" value={`${formatXsl(l.owed_payable_grains)} XSL`} detail={`Minimum payout ${formatXsl(l.min_payout_grains)} XSL`} />
            <Vital label="Below minimum" value={`${formatXsl(l.owed_below_minimum_grains)} XSL`} detail={`${l.accounts_owed} accounts owed`} />
            <Vital label="Paid out" value={`${formatXsl(l.paid_grains_total)} XSL`} detail={`${l.payouts_total} payouts`} />
            <Vital label="Fees charged" value={`${formatXsl(l.fees_charged_grains_total)} XSL`} detail={`${l.fee_bps / 100}% to ${l.fee_address ? shortKey(l.fee_address) : 'no fee address'}`} />
            <Vital label="Last payout" value={utcStamp(l.last_payout_unix)} detail={`Checked every ${l.payout_interval_secs}s`} />
            <Vital label="Payout cooldown" value={l.payout_cooldown_secs > 0 ? `${l.payout_cooldown_secs}s` : 'off'} detail={l.next_payout_unix > 0 ? `Earliest next payout ${utcStamp(l.next_payout_unix)}` : 'No cooldown pending'} />
            <Vital label="In flight" value={l.in_flight_payouts} detail="Payouts waiting to be confirmed" state={l.in_flight_payouts > 0 ? 'warn' : 'ok'} />
          </div>
        </div>
      ) : (
        <Meter loading={ledger.loading} />
      )}
      {b ? (
        <div class="panel">
          <h2>Blocks</h2>
          <div class="vitals tight">
            <Vital label="Found" value={b.found} />
            <Vital label="Waiting to mature" value={b.immature} detail={l ? `${formatXsl(l.immature_reward_grains)} XSL` : undefined} />
            <Vital label="Confirmed" value={b.confirmed} />
            <Vital label="Orphaned" value={b.orphaned} state={b.orphaned > 0 ? 'warn' : 'ok'} />
          </div>
        </div>
      ) : null}
    </section>
  );
}
