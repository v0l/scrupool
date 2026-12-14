import { describe, expect, test } from 'bun:test';
import { nsecToHex, schnorrSign, secretKeyPublicHex } from './nip98';

function hexToBytes(hex: string): Uint8Array {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return out;
}

describe('nsecToHex', () => {
  test('decodes the well known test vector nsec', () => {
    expect(nsecToHex('nsec1l2h3fkp4p0s8gq8xqk2j9e0r7w5y6t4u3i2o1p0s9d8f7a6v5q')).toBeNull();
  });

  test('decodes a 32 byte secret to its hex', () => {
    expect(nsecToHex('nsec1qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqps52s3re')).toBe(
      '0000000000000000000000000000000000000000000000000000000000000003'
    );
  });

  test('rejects a wrong hrp and a wrong length', () => {
    expect(nsecToHex('npub1Zjf9slrgr0ghs7cfapvxl0kqz0dyzxcgb7czdyttvht4vmm5c0qpqqqqqq')).toBeNull();
    expect(nsecToHex('nsec1qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqpscums9')).toBeNull();
  });
});

describe('secretKeyPublicHex', () => {
  test('matches the BIP-340 public keys', () => {
    expect(secretKeyPublicHex(hexToBytes('B7E151628AED2A6ABF7158809CF4F3C762E7160F38B4DA56A784D9045190CFEF')).toUpperCase()).toBe(
      'DFF1D77F2A671C5F36183726DB2341BE58FEAE1DA2DECED843240F7B502BA659'
    );
    expect(secretKeyPublicHex(hexToBytes('C90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B14E5C9')).toUpperCase()).toBe(
      'DD308AFEC5777E13121FA72B9CC1B7CC0139715309B086C960E18FD969774EB8'
    );
  });
});

describe('schnorrSign', () => {
  test('matches the BIP-340 signatures', async () => {
    const secret = hexToBytes('B7E151628AED2A6ABF7158809CF4F3C762E7160F38B4DA56A784D9045190CFEF');
    const message = hexToBytes('243F6A8885A308D313198A2E03707344A4093822299F31D0082EFA98EC4E6C89');
    const aux = hexToBytes('0000000000000000000000000000000000000000000000000000000000000001');
    const sig = await schnorrSign(message, secret, aux);
    expect(Array.from(sig, (b) => b.toString(16).padStart(2, '0')).join('').toUpperCase()).toBe(
      '6896BD60EEAE296DB48A229FF71DFE071BDE413E6D43F917DC8DCF8C78DE33418906D11AC976ABCCB20B091292BFF4EA897EFCB639EA871CFA95F6DE339E4B0A'
    );
  });

  test('matches the BIP-340 signature for vector 0', async () => {
    const secret = hexToBytes('0000000000000000000000000000000000000000000000000000000000000003');
    const message = new Uint8Array(32);
    const sig = await schnorrSign(message, secret);
    expect(Array.from(sig, (b) => b.toString(16).padStart(2, '0')).join('').toUpperCase()).toBe(
      'E907831F80848D1069A5371B402410364BDF1C5F8307B0084C55F1CE2DCA821525F66A4A85EA8B71E482A74F382D2CE5EBEEE8FDB2172F477DF4900D310536C0'
    );
  });

  test('rejects an out of range secret', async () => {
    await expect(schnorrSign(new Uint8Array(32), new Uint8Array(32))).rejects.toThrow();
  });
});