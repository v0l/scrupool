import { render } from 'preact';
import { useEffect } from 'preact/hooks';
import '@fontsource-variable/fraunces/full.css';
import '@fontsource-variable/hanken-grotesk';
import { fetchStats } from './api';
import { Connect } from './connect';
import { Dashboard } from './dashboard';
import { formatDuration } from './format';
import { usePathRoute, usePoll } from './hooks';
import { Link } from './link';
import { Miner } from './miner';
import { pageFor, pageTitle } from './seo';
import { ThemeToggle } from './theme-toggle';
import { THEME_COLORS } from './theme-colors';
import './style.css';

function App() {
  const route = usePathRoute();
  const stats = usePoll(fetchStats, 60_000);
  const meta = pageFor(route);
  const page = meta.path === '/miner' ? 'miner' : meta.path === '/connect' ? 'connect' : 'dashboard';
  const name = stats.data?.pool_name ?? 'Scruple Pool';

  useEffect(() => {
    document.title = pageTitle(meta, stats.data?.pool_name ?? window.location.hostname);
  }, [meta.path, stats.data?.pool_name]);

  return (
    <div class="shell">
      <header class="top">
        <Link class="brand" href="/">
          <span class="mark">℈</span>
          <span>{name}</span>
        </Link>
        <nav aria-label="Primary">
          <Link href="/" current={page === 'dashboard'}>
            Dashboard
          </Link>
          <Link href="/connect" current={page === 'connect'}>
            Connect
          </Link>
          <Link href="/miner" current={page === 'miner'}>
            Miner
          </Link>
        </nav>
        <ThemeToggle colors={THEME_COLORS.public} />
      </header>
      <main>
        {page === 'dashboard' ? <Dashboard /> : null}
        {page === 'connect' ? <Connect /> : null}
        {page === 'miner' ? <Miner /> : null}
      </main>
      <footer>
        {stats.data ? `${stats.data.network}, protocol ${stats.data.protocol}, pool up ${formatDuration(stats.data.uptime_secs)}` : 'scruple-pool-v1'}
      </footer>
    </div>
  );
}

render(<App />, document.getElementById('app')!);
