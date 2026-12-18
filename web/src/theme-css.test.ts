import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const STYLESHEETS = ['src/style.css', 'admin/src/style.css'];
const COLOR_LITERAL = /#[0-9a-fA-F]{3,8}\b|\brgba?\(|\bhsla?\(/;

function splitRoot(css: string): { root: string; rest: string } {
  const start = css.indexOf(':root');
  if (start < 0) throw new Error('stylesheet has no :root block');
  const open = css.indexOf('{', start);
  let depth = 0;
  let end = open;
  for (let i = open; i < css.length; i++) {
    if (css[i] === '{') depth++;
    else if (css[i] === '}') {
      depth--;
      if (depth === 0) {
        end = i;
        break;
      }
    }
  }
  return { root: css.slice(open + 1, end), rest: css.slice(end + 1) };
}

function declarations(block: string): Map<string, string> {
  const map = new Map<string, string>();
  for (const part of block.split(';')) {
    const colon = part.indexOf(':');
    if (colon < 0) continue;
    const name = part.slice(0, colon).trim();
    if (name.startsWith('--')) map.set(name, part.slice(colon + 1).trim());
  }
  return map;
}

function splitTopLevel(value: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let current = '';
  for (const ch of value) {
    if (ch === '(') depth++;
    if (ch === ')') depth--;
    if (ch === ',' && depth === 0) {
      parts.push(current.trim());
      current = '';
      continue;
    }
    current += ch;
  }
  parts.push(current.trim());
  return parts;
}

describe('stylesheet palettes', () => {
  for (const file of STYLESHEETS) {
    const css = readFileSync(join(import.meta.dir, '..', file), 'utf8');
    const { root, rest } = splitRoot(css);
    const vars = declarations(root);

    test(`${file} uses no hard coded colour outside the palette`, () => {
      const offenders = rest
        .split('\n')
        .filter((line) => COLOR_LITERAL.test(line))
        .map((line) => line.trim());
      expect(offenders).toEqual([]);
    });

    test(`${file} declares a light and dark value for every palette variable`, () => {
      const palette = [...vars].filter(([name]) => name !== '--serif' && name !== '--sans');
      expect(palette.length).toBeGreaterThan(10);
      for (const [name, value] of palette) {
        if (value.startsWith('var(')) {
          const target = value.slice(4, -1).trim();
          expect(vars.has(target)).toBe(true);
          continue;
        }
        expect(value.startsWith('light-dark(')).toBe(true);
        const parts = splitTopLevel(value.slice('light-dark('.length, -1));
        expect(`${name}:${parts.length}`).toBe(`${name}:2`);
        for (const part of parts) expect(part.length).toBeGreaterThan(0);
      }
    });

    test(`${file} only uses palette variables that it declares`, () => {
      const used = new Set([...css.matchAll(/var\((--[a-z0-9-]+)\)/g)].map((m) => m[1]!));
      for (const name of used) expect(vars.has(name)).toBe(true);
    });
  }
});
