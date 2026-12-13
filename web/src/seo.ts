export interface PageMeta {
  path: string;
  title: string;
  description: string;
  index: boolean;
}

export const SITE_URL_PLACEHOLDER = 'https://__SITE_URL__.invalid';
export const SITE_NAME_PLACEHOLDER = '__SITE_NAME__';

export const PAGES: PageMeta[] = [
  {
    path: '/',
    title: 'Scruple (XSL) mining pool',
    description:
      'Live hashrate, long range history, found blocks and payouts for the scruple.eu Scruple (XSL) PPLNS mining pool.',
    index: true,
  },
  {
    path: '/connect',
    title: 'Connect your miner',
    description:
      'Point scruple mine or the Scruple GUI at the pool in a minute. Your payout address is your login, no account needed.',
    index: true,
  },
  {
    path: '/miner',
    title: 'Miner lookup',
    description: 'Look up workers, hashrate, balances and your share of the next block by payout address.',
    index: false,
  },
];

export function escapeHtml(value: string): string {
  return value
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

export function pageFor(pathname: string): PageMeta {
  const clean = pathname.replace(/\/+$/, '') || '/';
  return PAGES.find((p) => clean === p.path || (p.path !== '/' && clean.startsWith(`${p.path}/`))) ?? PAGES[0]!;
}

export function pageTitle(page: PageMeta, siteName: string): string {
  return page.path === '/' ? `${page.title} | ${siteName}` : `${page.title} | ${siteName}`;
}

export function canonicalUrl(siteUrl: string, page: PageMeta): string {
  const base = siteUrl.replace(/\/+$/, '');
  return page.path === '/' ? `${base}/` : `${base}${page.path}`;
}

export function renderHead(page: PageMeta, siteUrl: string, siteName: string): string {
  const title = escapeHtml(pageTitle(page, siteName));
  const description = escapeHtml(page.description);
  const url = escapeHtml(canonicalUrl(siteUrl, page));
  const image = escapeHtml(`${siteUrl.replace(/\/+$/, '')}/og.png`);
  const site = escapeHtml(siteName);
  const jsonLd = JSON.stringify({
    '@context': 'https://schema.org',
    '@type': 'WebSite',
    name: siteName,
    url: `${siteUrl.replace(/\/+$/, '')}/`,
    description: PAGES[0]!.description,
  }).replace(/</g, '\\u003c');

  const lines = [
    `<title>${title}</title>`,
    `<meta name="description" content="${description}" />`,
    `<meta name="robots" content="${page.index ? 'index, follow' : 'noindex, follow'}" />`,
    `<link rel="canonical" href="${url}" />`,
    `<meta property="og:type" content="website" />`,
    `<meta property="og:site_name" content="${site}" />`,
    `<meta property="og:title" content="${title}" />`,
    `<meta property="og:description" content="${description}" />`,
    `<meta property="og:url" content="${url}" />`,
    `<meta property="og:image" content="${image}" />`,
    `<meta property="og:image:width" content="1200" />`,
    `<meta property="og:image:height" content="630" />`,
    `<meta property="og:image:alt" content="${site}: Scruple mining pool" />`,
    `<meta name="twitter:card" content="summary_large_image" />`,
    `<meta name="twitter:title" content="${title}" />`,
    `<meta name="twitter:description" content="${description}" />`,
    `<meta name="twitter:image" content="${image}" />`,
  ];
  if (page.path === '/') lines.push(`<script type="application/ld+json">${jsonLd}</script>`);
  return lines.join('\n    ');
}

export const HEAD_MARKER = '<!--seo-head-->';

export function injectHead(template: string, page: PageMeta, siteUrl: string, siteName: string): string {
  if (!template.includes(HEAD_MARKER)) throw new Error('index.html is missing the seo-head marker');
  return template.replace(HEAD_MARKER, renderHead(page, siteUrl, siteName));
}

export function robotsTxt(siteUrl: string): string {
  const base = siteUrl.replace(/\/+$/, '');
  return `User-agent: *\nAllow: /\nDisallow: /api/\nDisallow: /ws\nDisallow: /miner\n\nSitemap: ${base}/sitemap.xml\n`;
}

export function sitemapXml(siteUrl: string): string {
  const urls = PAGES.filter((p) => p.index)
    .map((p) => `  <url><loc>${escapeHtml(canonicalUrl(siteUrl, p))}</loc></url>`)
    .join('\n');
  return `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls}\n</urlset>\n`;
}
