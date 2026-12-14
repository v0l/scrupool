import { defineConfig } from 'vite';
import preact from '@preact/preset-vite';

const POOL = process.env.ADMIN_URL ?? 'http://127.0.0.1:8335';

export default defineConfig({
  root: 'admin',
  base: '/admin/',
  plugins: [preact()],
  build: { outDir: '../dist-admin', emptyOutDir: true },
  server: { proxy: { '/admin/api': { target: POOL, changeOrigin: false } } },
});
