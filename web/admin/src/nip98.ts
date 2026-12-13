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
