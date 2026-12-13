import { render } from 'preact';
import { useState } from 'preact/hooks';
import '@fontsource-variable/fraunces/full.css';
import '@fontsource-variable/hanken-grotesk';
import { AuditPage, ControlsPage } from './actions';
import { signer, type WhoAmI } from './api';
import { shortKey } from './format';
import { useAdminData, useHashRoute } from './hooks';
import { MinersPage, MoneyPage, OverviewPage } from './pages';
import { ErrorNote } from './parts';
import './style.css';

const PAGES = [
  { id: 'overview', label: 'Overview' },
  { id: 'miners', label: 'Miners' },
  { id: 'money', label: 'Money' },
  { id: 'controls', label: 'Controls' },
  { id: 'audit', label: 'Audit' },
] as const;

const REFRESH_MS = 10_000;

function Identity() {
  const who = useAdminData<WhoAmI>('/admin/api/v1/whoami', null);
  if (who.data) {
    return (
      <span class="identity ok" title={who.data.npub}>
        Signed in as {shortKey(who.data.npub)}
      </span>
    );
  }
  if (who.error?.status === 403) return <span class="identity bad">Not an admin</span>;
  if (who.error) return <span class="identity bad">Not signed in</span>;
  return <span class="identity">Waiting for signer</span>;
}

function App() {
  const route = useHashRoute('overview');
  const [live, setLive] = useState(true);
  const auto = live ? REFRESH_MS : null;
  const missingSigner = signer() === null;
  const page = PAGES.find((p) => p.id === route)?.id ?? 'overview';

  return (
    <div class="shell">
      <header class="top">
        <div class="brand">
          <span class="mark">℈</span>
          <span>Pool operator</span>
        </div>
        <Identity />
        <label class="live">
          <input type="checkbox" checked={live} onChange={(e) => setLive(e.currentTarget.checked)} />
          <span>Refresh every 10 seconds</span>
        </label>
      </header>
      <nav aria-label="Operator pages">
        {PAGES.map((p) => (
          <a key={p.id} href={`#/${p.id}`} aria-current={p.id === page ? 'page' : undefined}>
            {p.label}
          </a>
        ))}
      </nav>
      <main>
        {missingSigner ? (
          <ErrorNote error={{ status: 0, message: 'No Nostr signer found. Install a NIP-07 browser extension, add its key to the pool admin list, and reload this page.', name: 'AdminApiError' }} />
        ) : null}
        {page === 'overview' ? <OverviewPage auto={auto} /> : null}
        {page === 'miners' ? <MinersPage auto={auto} /> : null}
        {page === 'money' ? <MoneyPage auto={auto} /> : null}
        {page === 'controls' ? <ControlsPage auto={auto} /> : null}
        {page === 'audit' ? <AuditPage auto={auto} /> : null}
      </main>
    </div>
  );
}

render(<App />, document.getElementById('app')!);
