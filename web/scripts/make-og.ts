import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';

const root = join(import.meta.dir, '..');
const fonts = join(root, 'node_modules', '@fontsource-variable');
const fraunces = join(fonts, 'fraunces', 'files', 'fraunces-latin-full-normal.woff2');
const hanken = join(fonts, 'hanken-grotesk', 'files', 'hanken-grotesk-latin-wght-normal.woff2');

const html = readFileSync(join(import.meta.dir, 'og-template.html'), 'utf8')
  .replace('FRAUNCES', `file://${fraunces}`)
  .replace('HANKEN', `file://${hanken}`);

const tmp = join('/tmp', 'scruple-og.html');
writeFileSync(tmp, html);
mkdirSync(join(root, 'public'), { recursive: true });
const out = join(root, 'public', 'og.png');

const chrome = process.env.CHROME ?? 'google-chrome';
const proc = Bun.spawnSync([
  chrome,
  '--headless=new',
  '--no-sandbox',
  '--hide-scrollbars',
  '--allow-file-access-from-files',
  '--force-device-scale-factor=1',
  '--window-size=1200,630',
  '--virtual-time-budget=3000',
  `--screenshot=${out}`,
  `file://${tmp}`,
]);
if (proc.exitCode !== 0) {
  console.error(proc.stderr.toString());
  process.exit(1);
}
console.log(`wrote ${out}`);
