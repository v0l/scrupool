import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { AdminApiError, adminFetch, adminFetchText, type AuditRow, type Controls, type Restriction } from './api';
import { utcStamp } from './format';
import { useAdminData } from './hooks';
import { ErrorNote, Meter } from './parts';

type Pending = { title: string; detail: ComponentChildren; path: string; body: object; verb: string } | null;

function Confirm({ pending, onDone, onCancel }: { pending: NonNullable<Pending>; onDone: () => void; onCancel: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      await adminFetch(pending.path, 'POST', { ...pending.body, confirm: true });
      onDone();
    } catch (e) {
      setError(e instanceof AdminApiError ? e.message : String(e));
      setBusy(false);
    }
  };
  return (
    <div class="scrim" role="dialog" aria-modal="true" aria-label={pending.title}>
      <div class="sheet">
        <h2>{pending.title}</h2>
        <div class="sheet-detail">{pending.detail}</div>
        <p class="hint">Your signer will ask you to sign this request. It is recorded in the audit trail with your key.</p>
        {error ? <p class="bad-text">{error}</p> : null}
        <div class="actions">
          <button class="ghost" onClick={onCancel} disabled={busy}>
            Cancel
          </button>
          <button class="primary" onClick={run} disabled={busy}>
            {busy ? 'Waiting for signature' : pending.verb}
          </button>
        </div>
      </div>
    </div>
  );
}

function Field({ label, children }: { label: string; children: ComponentChildren }) {
  return (
    <label class="field">
      <span>{label}</span>
      {children}
    </label>
  );
}

function RestrictionRow({ r, onLift }: { r: Restriction; onLift: () => void }) {
  return (
    <li class="restriction">
      <div>
        <strong>{r.kind === 'ban' ? 'Banned' : `Limited to ${r.max_workers} workers`}</strong>
        <code class="addr">{r.address}</code>
        <div class="muted">
          {r.reason}. Miner sees: {r.reject_text}. {r.expires_at ? `Until ${utcStamp(r.expires_at)} UTC` : 'No expiry'}
        </div>
      </div>
      <button class="ghost" onClick={onLift}>
        Lift
      </button>
    </li>
  );
}

export function ControlsPage({ auto }: { auto: number | null }) {
  const controls = useAdminData<Controls>('/admin/api/v1/controls', auto);
  const [pending, setPending] = useState<Pending>(null);
  const [reason, setReason] = useState('');
  const [fee, setFee] = useState('');
  const [minDiff, setMinDiff] = useState('');
  const [target, setTarget] = useState('');
  const [addr, setAddr] = useState('');
  const [kind, setKind] = useState<'ban' | 'limit'>('ban');
  const [why, setWhy] = useState('');
  const [text, setText] = useState('');
  const [days, setDays] = useState('');
  const [maxWorkers, setMaxWorkers] = useState('');

  const c = controls.data;
  const done = () => {
    setPending(null);
    controls.reload();
  };

  const settingsBody = () => {
    const body: Record<string, number> = {};
    if (fee.trim()) body.fee_bps = Number(fee);
    if (minDiff.trim()) body.min_share_diff = Number(minDiff);
    if (target.trim()) body.target_share_secs = Number(target);
    return body;
  };

  const restrictBody = () => {
    const body: Record<string, unknown> = { address: addr.trim(), kind, reason: why, reject_text: text };
    if (days.trim()) body.expires_at = Math.floor(Date.now() / 1000) + Math.round(Number(days) * 86400);
    if (kind === 'limit' && maxWorkers.trim()) body.max_workers = Number(maxWorkers);
    return body;
  };

  return (
    <section class="stack">
      <ErrorNote error={controls.error} />
      {c ? (
        <>
          <div class="panel">
            <h2>Payouts</h2>
            <p>
              {c.payouts_paused ? 'Payouts are paused. Miners keep earning, nothing is sent.' : 'Payouts are running on the normal schedule.'}
            </p>
            {c.payouts_paused ? (
              <button
                class="primary"
                onClick={() =>
                  setPending({ title: 'Resume payouts', detail: 'Settlement resumes on its next cycle.', path: '/admin/api/v1/payouts/resume', body: {}, verb: 'Resume payouts' })
                }
              >
                Resume payouts
              </button>
            ) : (
              <div class="inline-form">
                <Field label="Reason for pausing">
                  <input value={reason} onInput={(e) => setReason(e.currentTarget.value)} maxLength={200} placeholder="Checking the wallet balance" />
                </Field>
                <button
                  class="danger"
                  disabled={!reason.trim()}
                  onClick={() =>
                    setPending({ title: 'Pause payouts', detail: <>No payout transactions will be built until you resume. Reason: {reason}</>, path: '/admin/api/v1/payouts/pause', body: { reason }, verb: 'Pause payouts' })
                  }
                >
                  Pause payouts
                </button>
              </div>
            )}
            <div class="row-gap">
              <button
                class="ghost"
                disabled={c.payouts_paused}
                onClick={() =>
                  setPending({ title: 'Settle now', detail: 'Runs one settlement cycle immediately instead of waiting for the next tick.', path: '/admin/api/v1/payouts/settle', body: {}, verb: 'Run settlement' })
                }
              >
                Settle now
              </button>
            </div>
          </div>

          <div class="panel">
            <h2>Settings</h2>
            <p class="muted">Changes apply at once and survive a restart. Leave a field empty to keep it.</p>
            <div class="form-grid">
              <Field label={`Fee in basis points (now ${c.settings.fee_bps}, at most ${c.settings_bounds.fee_bps_max})`}>
                <input inputMode="numeric" value={fee} onInput={(e) => setFee(e.currentTarget.value)} />
              </Field>
              <Field label={`Lowest share difficulty (now ${c.settings.min_share_diff}, at most ${c.settings_bounds.min_share_diff_max})`}>
                <input inputMode="numeric" value={minDiff} onInput={(e) => setMinDiff(e.currentTarget.value)} />
              </Field>
              <Field label={`Seconds between shares (now ${c.settings.target_share_secs}, ${c.settings_bounds.target_share_secs_min} to ${c.settings_bounds.target_share_secs_max})`}>
                <input inputMode="numeric" value={target} onInput={(e) => setTarget(e.currentTarget.value)} />
              </Field>
            </div>
            <button
              class="primary"
              disabled={Object.keys(settingsBody()).length === 0}
              onClick={() =>
                setPending({
                  title: 'Change settings',
                  detail: <code>{JSON.stringify(settingsBody())}</code>,
                  path: '/admin/api/v1/settings',
                  body: settingsBody(),
                  verb: 'Apply settings',
                })
              }
            >
              Apply settings
            </button>
          </div>

          <div class="panel">
            <h2>Ban or limit a miner</h2>
            <div class="form-grid">
              <Field label="Payout address">
                <input value={addr} onInput={(e) => setAddr(e.currentTarget.value)} placeholder="xsl1..." spellcheck={false} />
              </Field>
              <Field label="Action">
                <select value={kind} onChange={(e) => setKind(e.currentTarget.value as 'ban' | 'limit')}>
                  <option value="ban">Ban</option>
                  <option value="limit">Limit workers</option>
                </select>
              </Field>
              {kind === 'limit' ? (
                <Field label="Most workers at once">
                  <input inputMode="numeric" value={maxWorkers} onInput={(e) => setMaxWorkers(e.currentTarget.value)} />
                </Field>
              ) : null}
              <Field label="Reason, for the audit trail">
                <input value={why} onInput={(e) => setWhy(e.currentTarget.value)} maxLength={200} />
              </Field>
              <Field label="Message the miner sees">
                <input value={text} onInput={(e) => setText(e.currentTarget.value)} maxLength={200} />
              </Field>
              <Field label="Days until it expires, empty for never">
                <input inputMode="decimal" value={days} onInput={(e) => setDays(e.currentTarget.value)} />
              </Field>
            </div>
            <button
              class="danger"
              disabled={!addr.trim() || !why.trim() || !text.trim()}
              onClick={() =>
                setPending({
                  title: kind === 'ban' ? 'Ban miner' : 'Limit miner',
                  detail: (
                    <>
                      <code class="addr">{addr.trim()}</code>
                      <br />
                      Miner sees: {text}
                    </>
                  ),
                  path: '/admin/api/v1/miners/restrict',
                  body: restrictBody(),
                  verb: kind === 'ban' ? 'Ban miner' : 'Limit miner',
                })
              }
            >
              {kind === 'ban' ? 'Ban miner' : 'Limit miner'}
            </button>
          </div>

          <div class="panel">
            <h2>Active restrictions</h2>
            {c.restrictions.length === 0 ? <p class="muted">No miner is banned or limited.</p> : null}
            <ul class="plain">
              {c.restrictions.map((r) => (
                <RestrictionRow
                  key={r.address}
                  r={r}
                  onLift={() =>
                    setPending({ title: 'Lift restriction', detail: <code class="addr">{r.address}</code>, path: '/admin/api/v1/miners/unrestrict', body: { address: r.address }, verb: 'Lift restriction' })
                  }
                />
              ))}
            </ul>
          </div>
        </>
      ) : (
        <Meter loading={controls.loading} />
      )}
      {pending ? <Confirm pending={pending} onDone={done} onCancel={() => setPending(null)} /> : null}
    </section>
  );
}

export function AuditPage({ auto }: { auto: number | null }) {
  const audit = useAdminData<AuditRow[]>('/admin/api/v1/audit?limit=200', auto);
  return (
    <section class="stack">
      <ErrorNote error={audit.error} />
      <div class="panel">
        <div class="panel-head">
          <h2>Audit trail</h2>
          <button class="ghost" onClick={() => void downloadJsonLines()}>
            Export JSON lines
          </button>
        </div>
        {audit.data && audit.data.length === 0 ? <p class="muted">Nothing has been changed yet.</p> : null}
        <ul class="plain audit">
          {audit.data?.map((row) => (
            <li key={row.seq}>
              <div class="audit-head">
                <strong>{row.action}</strong>
                <span class="muted">{utcStamp(row.at)} UTC</span>
              </div>
              <div class="muted">
                {row.target} by <code>{row.pubkey.slice(0, 12)}</code>, event <code>{row.event_id.slice(0, 12)}</code>
              </div>
              <div class="diff">
                <span class="before">{row.before || 'empty'}</span>
                <span class="after">{row.after || 'empty'}</span>
              </div>
            </li>
          ))}
        </ul>
      </div>
    </section>
  );
}

async function downloadJsonLines(): Promise<void> {
  const text = await adminFetchText('/admin/api/v1/audit.jsonl');
  const url = URL.createObjectURL(new Blob([text], { type: 'application/x-ndjson' }));
  const link = document.createElement('a');
  link.href = url;
  link.download = 'audit.jsonl';
  link.click();
  URL.revokeObjectURL(url);
}
