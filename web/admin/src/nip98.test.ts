import { describe, expect, test } from 'bun:test';
import { HTTP_AUTH_KIND, authEventTemplate, authorizationHeader, base64OfText, needsPayload, sha256Hex } from './nip98';

describe('nip98', () => {
  test('a read request carries the url and method only', () => {
    const e = authEventTemplate('https://pool.example/admin/api/v1/health', 'GET', 1700000000);
    expect(e.kind).toBe(HTTP_AUTH_KIND);
    expect(e.content).toBe('');
    expect(e.tags).toEqual([
      ['u', 'https://pool.example/admin/api/v1/health'],
      ['method', 'GET'],
    ]);
  });

  test('a write request adds the body hash', async () => {
    const hash = await sha256Hex('{"confirm":true}');
    expect(hash).toHaveLength(64);
    const e = authEventTemplate('https://pool.example/x', 'POST', 1, hash);
    expect(e.tags[2]).toEqual(['payload', hash]);
    expect(await sha256Hex('')).toBe('e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855');
  });

  test('only writes need a payload tag', () => {
    expect(needsPayload('GET')).toBe(false);
    expect(needsPayload('POST')).toBe(true);
  });

  test('the header is Nostr plus base64 of the event json', () => {
    const event = { ...authEventTemplate('https://a/b', 'GET', 5), id: 'i', pubkey: 'p', sig: 's' };
    const header = authorizationHeader(event);
    expect(header.startsWith('Nostr ')).toBe(true);
    expect(JSON.parse(atob(header.slice(6)))).toEqual(event);
  });

  test('base64 handles non ascii text', () => {
    expect(atob(base64OfText('é'))).toBe('Ã©');
  });
});
