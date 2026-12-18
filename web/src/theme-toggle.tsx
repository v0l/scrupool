import { useEffect, useState } from 'preact/hooks';
import {
  THEME_OPTIONS,
  applyTheme,
  readThemePref,
  setThemePref,
  syncThemeColor,
  type Theme,
  type ThemePref,
} from './theme';
import './theme.css';

export function ThemeToggle({ colors }: { colors: Record<Theme, string> }) {
  const [pref, setPref] = useState<ThemePref>(() => readThemePref());

  useEffect(() => {
    applyTheme(document, readThemePref());
    syncThemeColor(document, colors);
    const query = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = () => {
      if (readThemePref() !== 'system') return;
      applyTheme(document, 'system');
      syncThemeColor(document, colors);
    };
    query.addEventListener('change', onChange);
    return () => query.removeEventListener('change', onChange);
  }, [colors]);

  return (
    <div class="theme-switch" role="group" aria-label="Theme">
      {THEME_OPTIONS.map((option) => (
        <button
          key={option.value}
          type="button"
          aria-pressed={pref === option.value}
          onClick={() => {
            setPref(option.value);
            setThemePref(option.value, document, undefined, colors);
          }}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}
