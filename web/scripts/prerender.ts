import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { PAGES, SITE_NAME_PLACEHOLDER, SITE_URL_PLACEHOLDER, injectHead, robotsTxt, sitemapXml } from '../src/seo';

const dist = join(import.meta.dir, '..', 'dist');
const template = readFileSync(join(dist, 'index.html'), 'utf8');

for (const page of PAGES) {
  const html = injectHead(template, page, SITE_URL_PLACEHOLDER, SITE_NAME_PLACEHOLDER);
  const dir = page.path === '/' ? dist : join(dist, page.path);
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, 'index.html'), html);
}

writeFileSync(join(dist, 'robots.txt'), robotsTxt(SITE_URL_PLACEHOLDER));
writeFileSync(join(dist, 'sitemap.xml'), sitemapXml(SITE_URL_PLACEHOLDER));
console.log(`prerendered ${PAGES.length} pages with placeholders`);
