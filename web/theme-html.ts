import type { Plugin } from 'vite';
import { THEME_KEY, prepaintScript, type Theme } from './src/theme';

export function themeHtmlPlugin(colors: Record<Theme, string>): Plugin {
  return {
    name: 'theme-prepaint',
    transformIndexHtml: {
      order: 'pre',
      handler() {
        return [
          {
            tag: 'script',
            children: prepaintScript(THEME_KEY, colors),
            injectTo: 'head',
          },
        ];
      },
    },
  };
}
