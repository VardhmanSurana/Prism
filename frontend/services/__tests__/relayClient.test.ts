import { describe, it, expect, vi } from 'vitest';
import {
  clientAuthDigest,
  e2eAesKey,
  frameAad,
  openFrame,
  parseRelayPairingLink,
  relayFetch,
  type RelayClientConfig,
} from '../relayClient';

/**
 * Shared wire-format vectors. The Rust backend asserts the same numbers
 * (backend_rust/src/services/relay_client.rs) and the mobile client
 * asserts them too, so a change in one implementation cannot silently
 * break the others. Source: docs/relay-test-vectors.json.
 */
const SECRET = 'prism-relay-test-secret';
const DEVICE = 'prism';
const ID = '11111111-2222-4333-8444-555555555555';
const KEY_HEX = '2535a5ca4747bd8dfc87480fc123ccaacdfe8ffb6caee4f92fa7c183c1ce4e0a';
const CLIENT_AUTH = '0be9d7b80b6895d410b650fd6e09c74dde5003a10672fb4815c2edebe47d9bb9';
const SEALED_HEX =
  '000102030405060708090a0b20f5ec1a3371cc7018e6b53e49afe96dc0ae211bdebc823879447d477df5025c00a9cf' +
  '44b438990a7d1a7f765d628d7635f6478a212a7fb066207ecb732b6e049b549cbcf7e12fa971ba82877d341e2c1d248' +
  '13436121673b1212b0d37553fd3352be8e6e5cfc664cb02b51d6b5f7e80e845df0f';
const PLAINTEXT =
  '{"method":"GET","path":"/api/v1/photos?limit=1","headers":{"authorization":"Bearer test"},"body":""}';

function hexToBytes(hex: string): Uint8Array {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return out;
}

describe('relayClient wire format', () => {
  it('derives the same client_auth digest as the Rust backend', async () => {
    await expect(clientAuthDigest(SECRET)).resolves.toBe(CLIENT_AUTH);
  });

  it('derives the same E2E key as the Rust backend', async () => {
    const digest = await crypto.subtle.digest(
      'SHA-256',
      new TextEncoder().encode('prism-relay-e2e-v1:prism-relay-test-secret'),
    );
    const hex = Array.from(new Uint8Array(digest))
      .map((b) => b.toString(16).padStart(2, '0'))
      .join('');
    expect(hex).toBe(KEY_HEX);
  });

  it('binds each frame to its device, request id and sequence', () => {
    expect(frameAad(DEVICE, ID, 0)).toBe(`prism-relay-v2|prism|${ID}|0`);
    expect(frameAad(DEVICE, ID, 1)).toBe(`prism-relay-v2|prism|${ID}|1`);
  });

  it('decrypts a frame produced by the Rust backend', async () => {
    const key = await e2eAesKey(SECRET);
    const plain = await openFrame(key, frameAad(DEVICE, ID, 0), hexToBytes(SEALED_HEX));
    expect(new TextDecoder().decode(plain)).toBe(PLAINTEXT);
  });

  it('rejects a frame replayed under a different sequence', async () => {
    const key = await e2eAesKey(SECRET);
    await expect(openFrame(key, frameAad(DEVICE, ID, 1), hexToBytes(SEALED_HEX))).rejects.toThrow();
  });

  it('rejects a frame replayed under a different device id', async () => {
    const key = await e2eAesKey(SECRET);
    await expect(openFrame(key, frameAad('other', ID, 0), hexToBytes(SEALED_HEX))).rejects.toThrow();
  });

  it('rejects a frame sealed with the wrong secret', async () => {
    const key = await e2eAesKey('a-different-secret');
    await expect(openFrame(key, frameAad(DEVICE, ID, 0), hexToBytes(SEALED_HEX))).rejects.toThrow();
  });

  it('round-trips a request and streams the decrypted response', async () => {
    const config: RelayClientConfig = {
      url: 'https://relay.example.com',
      token: 'test-token',
      secret: SECRET,
      device: DEVICE,
    };
    // The request id is part of the AAD, so the fake relay has to know it.
    const requestId = '22222222-3333-4444-8555-666666666666';
    vi.spyOn(crypto, 'randomUUID').mockReturnValue(requestId);

    const calls: { url: string; init: RequestInit }[] = [];
    const fetchImpl = (async (url: string, init: RequestInit) => {
      calls.push({ url, init });
      // The relay answers with length-prefixed encrypted frames.
      const key = await e2eAesKey(SECRET);
      const start = new TextEncoder().encode(
        JSON.stringify({ status: 200, headers: { 'content-type': 'application/json' } }),
      );
      const body = new TextEncoder().encode('{"ok":true}');
      const sealedStart = await sealWith(key, frameAad(DEVICE, requestId, 0), start);
      const sealedBody = await sealWith(key, frameAad(DEVICE, requestId, 1), body);
      const stream = new Uint8Array(4 + sealedStart.length + 4 + sealedBody.length);
      const view = new DataView(stream.buffer);
      view.setUint32(0, sealedStart.length, false);
      stream.set(sealedStart, 4);
      view.setUint32(4 + sealedStart.length, sealedBody.length, false);
      stream.set(sealedBody, 8 + sealedStart.length);
      return new Response(stream, { status: 200 });
    }) as typeof fetch;

    const response = await relayFetch(
      'http://127.0.0.1:8269/api/v1/photos?limit=1',
      { headers: { authorization: 'Bearer test' } },
      config,
      fetchImpl,
    );
    expect(response.status).toBe(200);
    expect(response.headers.get('content-type')).toBe('application/json');
    expect(await response.text()).toBe('{"ok":true}');

    expect(calls).toHaveLength(1);
    expect(calls[0].url).toBe('https://relay.example.com/relay/prism');
    const headers = calls[0].init.headers as Record<string, string>;
    expect(headers['x-prism-relay-token']).toBe('test-token');
    expect(headers['x-prism-relay-auth']).toBe(CLIENT_AUTH);
    // The relay has to carry this id into the tunnel: it is part of the
    // AAD of every frame, so the home server's answer only decrypts if
    // the request id is the one the client chose.
    expect(headers['x-prism-relay-request-id']).toBe(requestId);

    // The request body is a sealed frame: the relay must not be able to
    // read the path or the session token out of it.
    const sealed = new Uint8Array(calls[0].init.body as ArrayBuffer);
    expect(sealed.length).toBeGreaterThan(12);
    expect(new TextDecoder().decode(sealed)).not.toContain('/api/v1/photos');
    expect(new TextDecoder().decode(sealed)).not.toContain('Bearer test');
  });
});

/** Encrypts one frame the way the home server does (nonce || ciphertext). */
async function sealWith(
  key: CryptoKey,
  aad: string,
  plaintext: Uint8Array,
): Promise<Uint8Array> {
  const nonce = crypto.getRandomValues(new Uint8Array(12));
  const ciphertext = await crypto.subtle.encrypt(
    {
      name: 'AES-GCM',
      iv: nonce as BufferSource,
      additionalData: new TextEncoder().encode(aad) as BufferSource,
    },
    key,
    plaintext as BufferSource,
  );
  const out = new Uint8Array(12 + ciphertext.byteLength);
  out.set(nonce, 0);
  out.set(new Uint8Array(ciphertext), 12);
  return out;
}

describe('relayClient pairing links', () => {
  it('parses a pairing link generated by the home server', () => {
    const config = parseRelayPairingLink(
      'prism-relay://connect?url=wss%3A%2F%2Frelay.example.com&token=tok&secret=sec&device=studio&home=http%3A%2F%2F127.0.0.1%3A8269',
    );
    expect(config).toEqual({
      url: 'wss://relay.example.com',
      token: 'tok',
      secret: 'sec',
      device: 'studio',
      homeOrigin: 'http://127.0.0.1:8269',
    });
  });

  it('refuses a link without a secret', () => {
    expect(() =>
      parseRelayPairingLink('prism-relay://connect?url=wss%3A%2F%2Fr.example.com&token=tok'),
    ).toThrow(/missing/i);
  });

  it('refuses a relay URL that is not ws:// or wss://', () => {
    expect(() =>
      parseRelayPairingLink(
        'prism-relay://connect?url=https%3A%2F%2Fr.example.com&token=tok&secret=sec',
      ),
    ).toThrow(/ws:\/\//i);
  });

  it('refuses a link that is not a Prism relay link', () => {
    expect(() => parseRelayPairingLink('https://example.com')).toThrow(/Prism relay/i);
  });
});
