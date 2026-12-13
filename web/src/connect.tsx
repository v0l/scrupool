import { useState } from 'preact/hooks';
import { fetchStats } from './api';
import { formatBps, formatXsl, looksLikeAddress, miningCommand, poolWsUrl } from './format';
import { usePoll } from './hooks';
import { Link } from './link';

function CopyBlock({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      setCopied(false);
    }
  };
  return (
    <div class="copy">
      <code>{text}</code>
      <button type="button" onClick={() => void copy()}>
        {copied ? 'Copied' : 'Copy'}
      </button>
    </div>
  );
}

export function Connect() {
  const stats = usePoll(fetchStats, 60_000);
  const [address, setAddress] = useState('');
  const [threads, setThreads] = useState(4);
  const ws = poolWsUrl(window.location);
  const addr = address.trim();
  const invalid = addr !== '' && !looksLikeAddress(addr);
  const s = stats.data;

  return (
    <>
      <section class="card">
        <h2>Connect your miner</h2>
        <p class="lead">
          Mine Scruple (XSL) with a PPLNS payout. Your payout address is your login: there is no account or password.
        </p>
        <ol class="steps">
          <li>
            <h3>Pool endpoint</h3>
            <CopyBlock text={ws} />
          </li>
          <li>
            <h3>Your payout address</h3>
            <label class="field">
              <span>XSL address</span>
              <input
                type="text"
                inputMode="text"
                autocomplete="off"
                autocapitalize="off"
                spellcheck={false}
                placeholder="xsl1p…"
                value={address}
                onInput={(e) => setAddress((e.target as HTMLInputElement).value)}
                aria-invalid={invalid}
              />
            </label>
            {invalid ? <div class="error small">That does not look like a Scruple address.</div> : null}
          </li>
          <li>
            <h3>Command line</h3>
            <label class="field narrow">
              <span>Threads</span>
              <input
                type="number"
                min={1}
                max={256}
                value={threads}
                onInput={(e) => setThreads(Math.max(1, Math.min(256, Number((e.target as HTMLInputElement).value) || 1)))}
              />
            </label>
            <CopyBlock text={miningCommand(ws, addr, threads)} />
            <p class="hint">
              <code>--full-mem</code> uses about 2 GB of RAM for faster hashing. Drop it on small machines to use light mode (about 256 MB).
            </p>
          </li>
          <li>
            <h3>Scruple GUI</h3>
            <p>
              Switch the Overview miner toggle to <strong>Pool Mining</strong>, click <strong>+ Add Pool</strong> and paste the endpoint above.
            </p>
          </li>
        </ol>
      </section>
      <section class="card">
        <h2>Pool terms</h2>
        {s ? (
          <dl class="terms">
            <dt>Payout scheme</dt>
            <dd>PPLNS, paid in batches</dd>
            <dt>Pool fee</dt>
            <dd>{formatBps(s.fee_bps)}</dd>
            <dt>Minimum payout</dt>
            <dd>{formatXsl(s.min_payout_grains)} XSL</dd>
            <dt>Rewards mature after</dt>
            <dd>{s.coinbase_maturity} blocks</dd>
            <dt>Network</dt>
            <dd>{s.network}</dd>
          </dl>
        ) : (
          <div class="empty">Loading terms…</div>
        )}
        <p class="hint">
          After you connect, look your address up on the <Link href="/miner">Miner</Link> page to see workers, hashrate and balances.
        </p>
      </section>
    </>
  );
}
