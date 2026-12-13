import { describe, expect, test } from 'bun:test';
import {
  HEAD_MARKER,
  PAGES,
  canonicalUrl,
  escapeHtml,
  injectHead,
  pageFor,
  renderHead,
  robotsTxt,
  sitemapXml,
} from './seo';

const SITE = 'https://scruple.eu';

describe('seo', () => {
  test('pageFor maps paths and falls back to the home page', () => {
    expect(pageFor('/').path).toBe('/');
    expect(pageFor('/connect').path).toBe('/connect');
    expect(pageFor('/connect/').path).toBe('/connect');
    expect(pageFor('/miner/xsl1pabc').path).toBe('/miner');
    expect(pageFor('/nowhere').path).toBe('/');
  });

  test('canonicalUrl is absolute and tidy', () => {
    expect(canonicalUrl('https://scruple.eu/', PAGES[0]!)).toBe('https://scruple.eu/');
    expect(canonicalUrl(SITE, pageFor('/connect'))).toBe('https://scruple.eu/connect');
  });

  test('head carries title, description, canonical, open graph and twitter tags', () => {
    const head = renderHead(pageFor('/'), SITE, 'scruple.eu');
    expect(head).toContain('<title>Scruple (XSL) mining pool | scruple.eu</title>');
    expect(head).toContain('name="description"');
    expect(head).toContain('<link rel="canonical" href="https://scruple.eu/" />');
    expect(head).toContain('property="og:title"');
    expect(head).toContain('property="og:image" content="https://scruple.eu/og.png"');
    expect(head).toContain('property="og:image:width" content="1200"');
    expect(head).toContain('name="twitter:card" content="summary_large_image"');
    expect(head).toContain('application/ld+json');
  });

  test('only the home page gets structured data', () => {
    expect(renderHead(pageFor('/connect'), SITE, 'scruple.eu')).not.toContain('ld+json');
  });

  test('the miner lookup page is noindex and the others are indexable', () => {
    expect(renderHead(pageFor('/miner'), SITE, 'scruple.eu')).toContain('noindex, follow');
    expect(renderHead(pageFor('/'), SITE, 'scruple.eu')).toContain('index, follow');
  });

  test('site names are escaped so they cannot break out of attributes', () => {
    const head = renderHead(pageFor('/'), SITE, 'a"><script>x</script>');
    expect(head).not.toContain('<script>x');
    expect(escapeHtml(`<&>"'`)).toBe('&lt;&amp;&gt;&quot;&#39;');
  });

  test('injectHead replaces the marker and refuses a template without one', () => {
    const out = injectHead(`<head>${HEAD_MARKER}</head>`, pageFor('/'), SITE, 'scruple.eu');
    expect(out).not.toContain(HEAD_MARKER);
    expect(out).toContain('<title>');
    expect(() => injectHead('<head></head>', pageFor('/'), SITE, 'x')).toThrow();
  });

  test('robots blocks the api and miner pages and points at the sitemap', () => {
    const robots = robotsTxt(SITE);
    expect(robots).toContain('Disallow: /api/');
    expect(robots).toContain('Disallow: /miner');
    expect(robots).toContain('Sitemap: https://scruple.eu/sitemap.xml');
  });

  test('sitemap lists indexable pages only', () => {
    const xml = sitemapXml(SITE);
    expect(xml).toContain('<loc>https://scruple.eu/</loc>');
    expect(xml).toContain('<loc>https://scruple.eu/connect</loc>');
    expect(xml).not.toContain('/miner');
  });
});
