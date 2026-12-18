import { describe, expect, test } from 'bun:test';
import {
  THEME_KEY,
  applyTheme,
  prepaintScript,
  readThemePref,
  resolveTheme,
  setThemePref,
  syncThemeColor,
  writeThemePref,
} from './theme';

const COLORS = { light: '#eef1ee', dark: '#0f141b' };

interface FakeStore {
  data: Map<string, string>;
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

function fakeStore(initial?: Record<string, string>): FakeStore {
  const data = new Map(Object.entries(initial ?? {}));
  return {
    data,
    getItem: (key) => data.get(key) ?? null,
    setItem: (key, value) => {
      data.set(key, value);
    },
    removeItem: (key) => {
      data.delete(key);
    },
  };
}

function fakeDoc(prefersDark: boolean): { doc: Document; dataset: Record<string, string | undefined>; meta: { content: string } } {
  const dataset: Record<string, string | undefined> = {};
  const meta = {
    content: '#old',
    setAttribute(name: string, value: string) {
      if (name === 'content') meta.content = value;
    },
  };
  const doc = {
    documentElement: { dataset },
    defaultView: {
      matchMedia: (query: string) => ({ matches: query.includes('dark') && prefersDark }),
    },
    querySelector: (selector: string) => (selector === 'meta[name="theme-color"]' ? meta : null),
  } as unknown as Document;
  return { doc, dataset, meta };
}

describe('theme', () => {
  test('missing stored value follows the system preference', () => {
    expect(readThemePref(fakeStore())).toBe('system');
    expect(resolveTheme('system', true)).toBe('dark');
    expect(resolveTheme('system', false)).toBe('light');
    const dark = fakeDoc(true);
    expect(applyTheme(dark.doc, 'system', true)).toBe('dark');
    expect(dark.dataset.theme).toBe('dark');
    const light = fakeDoc(false);
    expect(applyTheme(light.doc, 'system', false)).toBe('light');
    expect(light.dataset.theme).toBe('light');
  });

  test('stored choice wins over the system preference', () => {
    expect(readThemePref(fakeStore({ [THEME_KEY]: 'dark' }))).toBe('dark');
    expect(readThemePref(fakeStore({ [THEME_KEY]: 'light' }))).toBe('light');
    expect(resolveTheme('light', true)).toBe('light');
    expect(resolveTheme('dark', false)).toBe('dark');
    const { doc, dataset } = fakeDoc(true);
    expect(applyTheme(doc, 'light', true)).toBe('light');
    expect(dataset.theme).toBe('light');
  });

  test('invalid stored value is ignored', () => {
    expect(readThemePref(fakeStore({ [THEME_KEY]: 'sepia' }))).toBe('system');
    expect(readThemePref(fakeStore({ [THEME_KEY]: '' }))).toBe('system');
  });

  test('choosing a theme writes it, applies the attribute and updates theme-color', () => {
    const store = fakeStore();
    const { doc, dataset, meta } = fakeDoc(true);
    setThemePref('dark', doc, store, COLORS);
    expect(store.data.get(THEME_KEY)).toBe('dark');
    expect(dataset.theme).toBe('dark');
    expect(meta.content).toBe('#0f141b');
    setThemePref('light', doc, store, COLORS);
    expect(store.data.get(THEME_KEY)).toBe('light');
    expect(dataset.theme).toBe('light');
    expect(meta.content).toBe('#eef1ee');
    setThemePref('system', doc, store, COLORS);
    expect(store.data.has(THEME_KEY)).toBe(false);
    expect(dataset.theme).toBe('dark');
    expect(meta.content).toBe('#0f141b');
    writeThemePref('light', store);
    expect(store.data.get(THEME_KEY)).toBe('light');
  });

  test('theme-color follows the resolved theme', () => {
    const { doc, meta } = fakeDoc(true);
    syncThemeColor(doc, COLORS, 'system');
    expect(meta.content).toBe('#0f141b');
    syncThemeColor(doc, COLORS, 'light');
    expect(meta.content).toBe('#eef1ee');
  });

  test('storage failures fall back to the system preference', () => {
    const broken: FakeStore = {
      data: new Map(),
      getItem: () => {
        throw new Error('blocked');
      },
      setItem: () => {
        throw new Error('blocked');
      },
      removeItem: () => {
        throw new Error('blocked');
      },
    };
    expect(readThemePref(broken)).toBe('system');
    writeThemePref('dark', broken);
  });

  test('pre-paint script carries the key and both theme colours', () => {
    const script = prepaintScript(THEME_KEY, COLORS);
    expect(script).toContain(JSON.stringify(THEME_KEY));
    expect(script).toContain('"#0f141b"');
    expect(script).toContain('"#eef1ee"');
    expect(script).toContain('dataset.theme');
    expect(script).not.toContain('</script>');
    expect(() => new Function(script)).not.toThrow();
  });
});
