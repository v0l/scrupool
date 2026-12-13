import { defineConfig } from 'vite';
import preact from '@preact/preset-vite';

const POOL = process.env.POOL_URL ?? 'https://scruple.eu';

export default defineConfig({
  plugins: [preact()],
  server: {
    proxy: {
      '/api': { target: POOL, changeOrigin: true },
      '/healthz': { target: POOL, changeOrigin: true },
    },
  },
});
