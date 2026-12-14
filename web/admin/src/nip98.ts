export const HTTP_AUTH_KIND = 27235;

export interface UnsignedEvent {
  kind: number;
  created_at: number;
  tags: string[][];
  content: string;
}

export interface SignedEvent extends UnsignedEvent {
  id: string;
  pubkey: string;
  sig: string;
}

export interface Nip07Signer {
  getPublicKey(): Promise<string>;
  signEvent(event: UnsignedEvent): Promise<SignedEvent>;
}

const NSEC_KEY = 'scrupool-admin-nsec';

export function storedNsec(): string | null {
  try {
    return sessionStorage.getItem(NSEC_KEY);
  } catch {
    return null;
  }
}

export function storeNsec(nsec: string): void {
  try {
    sessionStorage.setItem(NSEC_KEY, nsec.trim());
  } catch {
    // storage blocked: the key lives only for this page load
  }
}

export function clearNsec(): void {
  try {
    sessionStorage.removeItem(NSEC_KEY);
  } catch {
    // nothing stored
  }
}

const BECH32 = 'qpzry9x8gf2tvdw0s3jn54khce6mua7l';

function bech32DecodeNoCheck(text: string): { hrp: string; data: number[] } | null {
  const lower = text.trim().toLowerCase();
  const cut = lower.lastIndexOf('1');
  if (cut < 1) return null;
  const hrp = lower.slice(0, cut);
  const data: number[] = [];
  for (const ch of lower.slice(cut + 1)) {
    const idx = BECH32.indexOf(ch);
    if (idx === -1) return null;
    data.push(idx);
  }
  return { hrp, data };
}

export function nsecToHex(nsec: string): string | null {
  const decoded = bech32DecodeNoCheck(nsec);
  if (!decoded || decoded.hrp !== 'nsec' || decoded.data.length !== 58) return null;
  const bytes: number[] = [];
  let acc = 0;
  let bits = 0;
  for (const value of decoded.data.slice(0, 52)) {
    acc = (acc << 5) | value;
    bits += 5;
    if (bits >= 8) {
      bits -= 8;
      bytes.push((acc >> bits) & 0xff);
    }
  }
  if (bits > 4 || bytes.length !== 32) return null;
  return bytes.map((b) => b.toString(16).padStart(2, '0')).join('');
}

const P = 0xfffffffffffffffffffffffffffffffffffffffffffffffffffffffefffffc2fn;
const G: [bigint, bigint] = [
  0x79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798n,
  0x483ada7726a3c4655da4fbfc0e1108a8fd17b448a68554199c47d08ffb10d4b8n,
];

function mod(a: bigint): bigint {
  return ((a % P) + P) % P;
}

function pow(base: bigint, exp: bigint): bigint {
  let result = 1n;
  let b = mod(base);
  let e = exp;
  while (e > 0n) {
    if (e & 1n) result = mod(result * b);
    b = mod(b * b);
    e >>= 1n;
  }
  return result;
}

function inv(a: bigint): bigint {
  return pow(a, P - 2n);
}

function pointAdd(a: readonly [bigint, bigint], b: readonly [bigint, bigint]): [bigint, bigint] {
  if (a[0] === b[0] && mod(a[1] + b[1]) === 0n) return [0n, 0n];
  const s =
    a[0] === b[0] && a[1] === b[1]
      ? mod(3n * a[0] * a[0] * inv(mod(2n * a[1])))
      : mod((b[1] - a[1]) * inv(mod(b[0] - a[0])));
  const x = mod(s * s - a[0] - b[0]);
  const y = mod(s * (a[0] - x) - a[1]);
  return [x, y];
}

function pointMul(k: bigint, point: readonly [bigint, bigint]): [bigint, bigint] {
  let result: [bigint, bigint] | null = null;
  let addend: [bigint, bigint] = [point[0], point[1]];
  let n = k;
  while (n > 0n) {
    if (n & 1n) result = result === null ? addend : pointAdd(result, addend);
    addend = pointAdd(addend, addend);
    n >>= 1n;
  }
  return result ?? [0n, 0n];
}

function bytesToBig(bytes: Uint8Array): bigint {
  let value = 0n;
  for (const b of bytes) value = (value << 8n) | BigInt(b);
  return value;
}

function bigToBytes32(value: bigint): Uint8Array {
  const out = new Uint8Array(32);
  let v = value;
  for (let i = 31; i >= 0; i--) {
    out[i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return out;
}

export function secretKeyPublicHex(secret: Uint8Array): string {
  const [x] = pointMul(bytesToBig(secret), G);
  return Array.from(bigToBytes32(x), (b) => b.toString(16).padStart(2, '0')).join('');
}

const N = 0xfffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141n;

async function sha256Bytes(data: Uint8Array): Promise<Uint8Array> {
  const copy = new Uint8Array(data);
  return new Uint8Array(await crypto.subtle.digest('SHA-256', copy));
}

async function taggedHash(tag: string, data: Uint8Array): Promise<Uint8Array> {
  const tagBytes = new TextEncoder().encode(tag);
  const tagHash = await sha256Bytes(tagBytes);
  const input = new Uint8Array(tagHash.length * 2 + data.length);
  input.set(tagHash, 0);
  input.set(tagHash, tagHash.length);
  input.set(data, tagHash.length * 2);
  return sha256Bytes(input);
}

function xorBytes(a: Uint8Array, b: Uint8Array): Uint8Array {
  const out = new Uint8Array(a.length);
  for (let i = 0; i < a.length; i++) out[i] = (a[i] ?? 0) ^ (b[i] ?? 0);
  return out;
}

export async function schnorrSign(message: Uint8Array, secret: Uint8Array, aux?: Uint8Array): Promise<Uint8Array> {
  const dPrime = bytesToBig(secret);
  if (dPrime === 0n || dPrime >= N) throw new Error('secret key out of range');
  const [px, py] = pointMul(dPrime, G);
  const d = py % 2n === 0n ? dPrime : N - dPrime;
  const pxBytes = bigToBytes32(px);
  const auxHash = await taggedHash('BIP0340/aux', aux ?? new Uint8Array(32));
  const tBytes = xorBytes(bigToBytes32(d), auxHash);
  const nonceInput = new Uint8Array(96);
  nonceInput.set(tBytes, 0);
  nonceInput.set(pxBytes, 32);
  nonceInput.set(message, 64);
  const rand = await taggedHash('BIP0340/nonce', nonceInput);
  let kPrime = bytesToBig(rand) % N;
  if (kPrime === 0n) throw new Error('nonce is zero');
  const [kx, ky] = pointMul(kPrime, G);
  const k = ky % 2n === 0n ? kPrime : N - kPrime;
  const kxBytes = bigToBytes32(kx);
  const challengeInput = new Uint8Array(96);
  challengeInput.set(kxBytes, 0);
  challengeInput.set(pxBytes, 32);
  challengeInput.set(message, 64);
  const e = bytesToBig(await taggedHash('BIP0340/challenge', challengeInput)) % N;
  const s = (k + e * d) % N;
  const out = new Uint8Array(64);
  out.set(kxBytes, 0);
  out.set(bigToBytes32(s), 32);
  return out;
}

export async function sha256Hex(text: string): Promise<string> {
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, '0')).join('');
}

export function authEventTemplate(url: string, method: string, createdAt: number, payloadHex?: string): UnsignedEvent {
  const tags = [
    ['u', url],
    ['method', method],
  ];
  if (payloadHex !== undefined) tags.push(['payload', payloadHex]);
  return { kind: HTTP_AUTH_KIND, created_at: createdAt, tags, content: '' };
}

export function base64OfText(text: string): string {
  let binary = '';
  for (const byte of new TextEncoder().encode(text)) binary += String.fromCharCode(byte);
  return btoa(binary);
}

export function authorizationHeader(event: SignedEvent): string {
  return `Nostr ${base64OfText(JSON.stringify(event))}`;
}

export function needsPayload(method: string): boolean {
  return method !== 'GET' && method !== 'HEAD';
}