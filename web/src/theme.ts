export type ThemePref = 'system' | 'light' | 'dark';
export type Theme = 'light' | 'dark';

export const THEME_KEY = 'scruple-theme';

export const THEME_OPTIONS: { value: ThemePref; label: string }[] = [
  { value: 'system', label: 'Auto' },
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' },
];

type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;
type ReadStore = Pick<Storage, 'getItem'>;

export function isThemePref(value: unknown): value is ThemePref {
  return value === 'system' || value === 'light' || value === 'dark';
}

export function readThemePref(store: ReadStore = localStorage): ThemePref {
  try {
    const raw = store.getItem(THEME_KEY);
    return raw === 'light' || raw === 'dark' ? raw : 'system';
  } catch {
    return 'system';
  }
}

export function writeThemePref(pref: ThemePref, store: Store = localStorage): void {
  try {
    if (pref === 'system') store.removeItem(THEME_KEY);
    else store.setItem(THEME_KEY, pref);
  } catch {
    return;
  }
}

export function resolveTheme(pref: ThemePref, prefersDark: boolean): Theme {
  if (pref === 'system') return prefersDark ? 'dark' : 'light';
  return pref;
}

export function systemPrefersDark(view: Window | null = typeof window === 'undefined' ? null : window): boolean {
  return view?.matchMedia?.('(prefers-color-scheme: dark)').matches ?? false;
}

export function applyTheme(doc: Document, pref: ThemePref, prefersDark: boolean = systemPrefersDark(doc.defaultView)): Theme {
  const theme = resolveTheme(pref, prefersDark);
  doc.documentElement.dataset.theme = theme;
  return theme;
}

export function syncThemeColor(doc: Document, colors: Record<Theme, string>, pref: ThemePref = readThemePref()): void {
  const meta = doc.querySelector('meta[name="theme-color"]');
  if (!meta) return;
  meta.setAttribute('content', colors[resolveTheme(pref, systemPrefersDark(doc.defaultView))]);
}

export function setThemePref(
  pref: ThemePref,
  doc: Document,
  store: Store = localStorage,
  colors?: Record<Theme, string>,
): Theme {
  writeThemePref(pref, store);
  const theme = applyTheme(doc, pref);
  if (colors) syncThemeColor(doc, colors, pref);
  return theme;
}

export function prepaintScript(key: string, colors: Record<Theme, string>): string {
  return (
    '(function(){' +
    'var d=window.matchMedia("(prefers-color-scheme: dark)").matches;' +
    `try{var p=localStorage.getItem(${JSON.stringify(key)});` +
    'if(p==="dark")d=true;else if(p==="light")d=false;}catch(e){}' +
    'var r=document.documentElement;' +
    'r.dataset.theme=d?"dark":"light";' +
    'var m=document.querySelector(\'meta[name="theme-color"]\');' +
    `if(m)m.content=d?${JSON.stringify(colors.dark)}:${JSON.stringify(colors.light)};` +
    '})();'
  );
}
