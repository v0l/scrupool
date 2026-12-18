import type { Theme } from './theme';

export const THEME_COLORS: Record<'public' | 'admin', Record<Theme, string>> = {
  public: { light: '#eef1ee', dark: '#0f141b' },
  admin: { light: '#f2f4f7', dark: '#121a24' },
};
