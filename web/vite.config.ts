import { defineConfig } from 'vite';
import preact from '@preact/preset-vite';
import { themeHtmlPlugin } from './theme-html';

const POOL = process.env.POOL_URL ?? 'https://scruple.eu';

export default defineConfig({
  plugins: [preact(), themeHtmlPlugin({ light: '#eef1ee', dark: '#0f141b' })],
  server: {
    proxy: {
      '/api': { target: POOL, changeOrigin: true },
      '/healthz': { target: POOL, changeOrigin: true },
    },
  },
});
