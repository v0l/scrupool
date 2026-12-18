import { render } from 'preact';
import { useState } from 'preact/hooks';
import '@fontsource-variable/fraunces/full.css';
import '@fontsource-variable/hanken-grotesk';
import { AuditPage, ControlsPage } from './actions';
import { hasLocalKey, signIn, signOut, type WhoAmI } from './api';
import { shortKey } from './format';
import { useAdminData, useHashRoute, useNip07Ready } from './hooks';
import { MinersPage, MoneyPage, OverviewPage } from './pages';
import { ThemeToggle } from '../../src/theme-toggle';
import { THEME_COLORS } from '../../src/theme-colors';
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
        <button class="ghost signout" onClick={() => signOut()}>Sign out</button>
      </span>
    );
  }
  if (who.error?.status === 403) return <span class="identity bad">Not an admin</span>;
  if (who.error) return <span class="identity bad">Not signed in</span>;
  return <span class="identity">Waiting for signer</span>;
}

function SignIn({ onSignedIn }: { onSignedIn: () => void }) {
  const [nsec, setNsec] = useState('');
  const [error, setError] = useState<string | null>(null);
  const submit = (e: Event) => {
    e.preventDefault();
    const value = nsec.trim();
    if (!value.startsWith('nsec1')) {
      setError('Paste the nsec that starts with nsec1.');
      return;
    }
    signIn(value);
    setNsec('');
    setError(null);
    onSignedIn();
  };
  return (
    <section class="stack">
      <div class="panel signin">
        <h2>Sign in</h2>
        <p class="muted">
          The operator key signs every request. Paste the nsec here, or use a NIP-07 extension if you have one.
          The key stays in this browser tab only and is never sent to the pool.
        </p>
        <form class="inline-form" onSubmit={submit}>
          <label class="field">
            <span>Operator nsec</span>
            <input
              type="password"
              value={nsec}
              onInput={(e) => setNsec((e.target as HTMLInputElement).value)}
              placeholder="nsec1..."
              autoComplete="off"
              spellcheck={false}
            />
          </label>
          <button class="primary" type="submit">Sign in</button>
        </form>
        {error ? <div class="note bad">{error}</div> : null}
      </div>
    </section>
  );
}

function App() {
  const route = useHashRoute('overview');
  const [live, setLive] = useState(true);
  const extensionReady = useNip07Ready();
  const [signedIn, setSignedIn] = useState(() => hasLocalKey());
  const auto = live ? REFRESH_MS : null;
  const page = PAGES.find((p) => p.id === route)?.id ?? 'overview';
  const showSignIn = !signedIn && !extensionReady;

  return (
    <div class="shell">
      <header class="top">
        <div class="brand">
          <span class="mark">℈</span>
          <span>Pool operator</span>
        </div>
        <Identity />
        <ThemeToggle colors={THEME_COLORS.admin} />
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
        {showSignIn ? (
          <SignIn onSignedIn={() => setSignedIn(true)} />
        ) : (
          <>
            {page === 'overview' ? <OverviewPage auto={auto} /> : null}
            {page === 'miners' ? <MinersPage auto={auto} /> : null}
            {page === 'money' ? <MoneyPage auto={auto} /> : null}
            {page === 'controls' ? <ControlsPage auto={auto} /> : null}
            {page === 'audit' ? <AuditPage auto={auto} /> : null}
          </>
        )}
      </main>
    </div>
  );
}

render(<App />, document.getElementById('app')!);
