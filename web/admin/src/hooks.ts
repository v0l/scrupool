import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { AdminApiError, adminFetch } from './api';

export interface Loaded<T> {
  data: T | null;
  error: AdminApiError | null;
  loading: boolean;
  reload: () => void;
}

export function useAdminData<T>(path: string, autoMs: number | null): Loaded<T> {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<AdminApiError | null>(null);
  const [loading, setLoading] = useState(true);
  const alive = useRef(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const next = await adminFetch<T>(path);
      if (!alive.current) return;
      setData(next);
      setError(null);
    } catch (e) {
      if (alive.current) setError(e instanceof AdminApiError ? e : new AdminApiError(0, String(e)));
    } finally {
      if (alive.current) setLoading(false);
    }
  }, [path]);

  useEffect(() => {
    alive.current = true;
    void load();
    if (autoMs === null) return () => void (alive.current = false);
    const id = setInterval(() => void load(), autoMs);
    return () => {
      alive.current = false;
      clearInterval(id);
    };
  }, [load, autoMs]);

  return { data, error, loading, reload: () => void load() };
}

export function useHashRoute(fallback: string): string {
  const read = () => window.location.hash.replace(/^#\/?/, '') || fallback;
  const [route, setRoute] = useState(read);
  useEffect(() => {
    const onChange = () => setRoute(read());
    window.addEventListener('hashchange', onChange);
    return () => window.removeEventListener('hashchange', onChange);
  }, []);
  return route;
}

export function useNip07Ready(timeoutMs = 2500): boolean {
  const [ready, setReady] = useState(() => (window as unknown as { nostr?: unknown }).nostr !== undefined);
  useEffect(() => {
    if (ready) return;
    let cancelled = false;
    const started = Date.now();
    const poll = () => {
      if (cancelled) return;
      if ((window as unknown as { nostr?: unknown }).nostr !== undefined) {
        setReady(true);
        return;
      }
      if (Date.now() - started >= timeoutMs) return;
      setTimeout(poll, 100);
    };
    const id = setTimeout(poll, 100);
    return () => {
      cancelled = true;
      clearTimeout(id);
    };
  }, [ready, timeoutMs]);
  return ready;
}
