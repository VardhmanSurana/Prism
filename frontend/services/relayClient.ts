/**
 * Encrypted WAN relay client for Prism's v2 protocol.
 *
 * A remote browser (or the desktop shell away from home) posts an
 * AES-256-GCM-encrypted request envelope to `POST /relay/<device>` and reads a
 * length-prefixed stream of encrypted response frames. The relay sees only
 * routing headers and opaque bytes: never the path, session token, or media.
 *
 * The two secrets are:
 *  - `token`: shared with the relay, sent in `x-prism-relay-token`.
 *  - `secret`: shared only with the home server, never sent to the relay.
 *    `client_auth = hex(SHA256("prism-relay-auth-v1:" + secret))` is sent in
 *    `x-prism-relay-auth`; the E2E key is `SHA256("prism-relay-e2e-v1:" + secret)`.
 *
 * Every frame's AAD is `prism-relay-v2|<device>|<request-id>|<seq>`, matching
 * `backend_rust/src/services/relay_client.rs` and `relay/src/main.rs`.
 */

export interface RelayClientConfig {
  /** e.g. `wss://relay.example.com` */
  url: string;
  /** Shared with the relay. */
  token: string;
  /** End-to-end secret shared with the home server; never sent to the relay. */
  secret: string;
  /** Device id registered by the home server (default `prism`). */
  device: string;
  /** Origin of the paired home server, used by the service worker. */
  homeOrigin?: string;
}

interface RequestEnvelope {
  method: string;
  path: string;
  headers: Record<string, string>;
  body: string; // base64 of raw request bytes
}

interface ResponseStartEnvelope {
  status: number;
  headers: Record<string, string>;
}

const CONFIG_KEY = 'prism_relay_client_config';
const SECRET_KEY = 'prism_relay_client_secret';
const AUTH_PREFIX = 'prism-relay-auth-v1:';
const E2E_PREFIX = 'prism-relay-e2e-v1:';
const NONCE_LEN = 12;

const encoder = new TextEncoder();
const decoder = new TextDecoder();

function toHex(bytes: Uint8Array): string {
  let out = '';
  for (const b of bytes) out += b.toString(16).padStart(2, '0');
  return out;
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

function base64ToBytes(b64: string): Uint8Array {
  const binary = atob(b64);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) out[i] = binary.charCodeAt(i);
  return out;
}

async function sha256(input: Uint8Array): Promise<Uint8Array> {
  const digest = await crypto.subtle.digest('SHA-256', input as BufferSource);
  return new Uint8Array(digest);
}

export async function clientAuthDigest(secret: string): Promise<string> {
  return toHex(await sha256(encoder.encode(AUTH_PREFIX + secret)));
}

export async function e2eAesKey(secret: string): Promise<CryptoKey> {
  const bytes = await sha256(encoder.encode(E2E_PREFIX + secret));
  return crypto.subtle.importKey('raw', bytes as BufferSource, 'AES-GCM', false, [
    'encrypt',
    'decrypt',
  ]);
}

export function frameAad(device: string, id: string, seq: number): string {
  return `prism-relay-v2|${device}|${id}|${seq}`;
}

export async function sealFrame(
  key: CryptoKey,
  aad: string,
  plaintext: Uint8Array,
): Promise<Uint8Array> {
  const nonce = crypto.getRandomValues(new Uint8Array(NONCE_LEN));
  const ciphertext = await crypto.subtle.encrypt(
    { name: 'AES-GCM', iv: nonce as BufferSource, additionalData: encoder.encode(aad) as BufferSource },
    key,
    plaintext as BufferSource,
  );
  const out = new Uint8Array(NONCE_LEN + ciphertext.byteLength);
  out.set(nonce, 0);
  out.set(new Uint8Array(ciphertext), NONCE_LEN);
  return out;
}

export async function openFrame(
  key: CryptoKey,
  aad: string,
  sealed: Uint8Array,
): Promise<Uint8Array> {
  if (sealed.length < NONCE_LEN + 16) throw new Error('Relay frame too short');
  const plaintext = await crypto.subtle.decrypt(
    {
      name: 'AES-GCM',
      iv: sealed.subarray(0, NONCE_LEN) as BufferSource,
      additionalData: encoder.encode(aad) as BufferSource,
    },
    key,
    sealed.subarray(NONCE_LEN) as BufferSource,
  );
  return new Uint8Array(plaintext);
}

function uuid(): string {
  if (typeof crypto.randomUUID === 'function') return crypto.randomUUID();
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = toHex(bytes);
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

/** Read `[u32 BE length][opaque frame]` records from a streaming response. */
async function* readFrames(body: ReadableStream<Uint8Array>): AsyncGenerator<Uint8Array> {
  const reader = body.getReader();
  let buffer = new Uint8Array(0);
  const append = (chunk: Uint8Array) => {
    const merged = new Uint8Array(buffer.length + chunk.length);
    merged.set(buffer, 0);
    merged.set(chunk, buffer.length);
    buffer = merged;
  };
  try {
    while (true) {
      while (buffer.length < 4) {
        const { done, value } = await reader.read();
        if (done) return;
        if (value) append(value);
      }
      const len = new DataView(buffer.buffer, buffer.byteOffset, 4).getUint32(0);
      if (len > 4 * 1024 * 1024) throw new Error('Relay response frame too large');
      while (buffer.length < 4 + len) {
        const { done, value } = await reader.read();
        if (done) throw new Error('Truncated relay response frame');
        if (value) append(value);
      }
      yield buffer.subarray(4, 4 + len);
      buffer = buffer.subarray(4 + len);
    }
  } finally {
    reader.releaseLock();
  }
}

/**
 * Perform one encrypted request through the relay and return a normal
 * `Response` whose body streams decrypted bytes.
 */
export async function relayFetch(
  url: string,
  init: RequestInit | undefined,
  config: RelayClientConfig,
  fetchImpl: typeof fetch = fetch,
): Promise<Response> {
  const target = new URL(url, 'http://localhost/');
  const method = (init?.method || 'GET').toUpperCase();
  const bodyBytes =
    init?.body == null
      ? new Uint8Array(0)
      : typeof init.body === 'string'
        ? encoder.encode(init.body)
        : init.body instanceof Uint8Array
          ? init.body
          : init.body instanceof ArrayBuffer
            ? new Uint8Array(init.body)
            : encoder.encode(String(init.body));

  const requestHeaders: Record<string, string> = {};
  if (init?.headers) {
    new Headers(init.headers).forEach((value, name) => {
      const lower = name.toLowerCase();
      if (!['host', 'content-length', 'connection', 'transfer-encoding'].includes(lower)) {
        requestHeaders[name] = value;
      }
    });
  }
  const envelope: RequestEnvelope = {
    method,
    path: `${target.pathname}${target.search}`,
    headers: requestHeaders,
    body: bytesToBase64(bodyBytes),
  };

  const id = uuid();
  const key = await e2eAesKey(config.secret);
  const clientAuth = await clientAuthDigest(config.secret);
  const sealed = await sealFrame(
    key,
    frameAad(config.device, id, 0),
    encoder.encode(JSON.stringify(envelope)),
  );
  const base = config.url.replace(/\/+$/, '');
  const endpoint = `${base}/relay/${encodeURIComponent(config.device)}`;
  const raw = await fetchImpl(endpoint, {
    method: 'POST',
    headers: {
      'content-type': 'application/octet-stream',
      'x-prism-relay-token': config.token,
      'x-prism-relay-auth': clientAuth,
      // The request id is bound into every frame's AAD, so the relay has
      // to carry it into the tunnel for the home server's answer to be
      // decryptable on this side.
      'x-prism-relay-request-id': id,
    },
    body: sealed as unknown as BodyInit,
  });
  if (!raw.ok || !raw.body) {
    return new Response(null, {
      status: raw.status,
      statusText: raw.status === 401 ? 'Client is not paired with this device' : 'Relay unavailable',
    });
  }

  const frames = readFrames(raw.body);
  const first = await frames.next();
  if (first.done) return new Response(null, { status: 502, statusText: 'Empty relay response' });
  const start: ResponseStartEnvelope = JSON.parse(
    decoder.decode(await openFrame(key, frameAad(config.device, id, 0), first.value)),
  );
  const responseHeaders = new Headers();
  for (const [name, value] of Object.entries(start.headers || {})) {
    const lower = name.toLowerCase();
    if (!['content-length', 'transfer-encoding', 'connection'].includes(lower)) {
      try {
        responseHeaders.set(name, value);
      } catch {
        // Ignore invalid header names from the peer.
      }
    }
  }

  let seq = 1;
  const stream = new ReadableStream<Uint8Array>({
    async pull(controller) {
      const next = await frames.next();
      if (next.done) {
        controller.close();
        return;
      }
      try {
        controller.enqueue(await openFrame(key, frameAad(config.device, id, seq), next.value));
        seq += 1;
      } catch (e) {
        controller.error(e);
      }
    },
    async cancel() {
      await frames.return?.(undefined);
    },
  });
  return new Response(stream, { status: start.status, headers: responseHeaders });
}

// --- Configuration storage -------------------------------------------------
// The relay token is stored with the connection profile; the E2E secret goes
// into sessionStorage so it is not left on disk in a shared browser profile.

export function loadRelayClientConfig(): RelayClientConfig | null {
  try {
    const raw = localStorage.getItem(CONFIG_KEY);
    const secret = sessionStorage.getItem(SECRET_KEY);
    if (!raw || !secret) return null;
    const parsed = JSON.parse(raw) as Partial<RelayClientConfig>;
    if (!parsed.url || !parsed.token || !secret) return null;
    return {
      url: parsed.url,
      token: parsed.token,
      secret,
      device: parsed.device || 'prism',
      homeOrigin: parsed.homeOrigin,
    };
  } catch {
    return null;
  }
}

export function saveRelayClientConfig(config: RelayClientConfig): void {
  localStorage.setItem(
    CONFIG_KEY,
    JSON.stringify({
      url: config.url.replace(/\/+$/, ''),
      token: config.token,
      device: config.device || 'prism',
      homeOrigin: config.homeOrigin,
    }),
  );
  sessionStorage.setItem(SECRET_KEY, config.secret);
}

export function clearRelayClientConfig(): void {
  localStorage.removeItem(CONFIG_KEY);
  sessionStorage.removeItem(SECRET_KEY);
}

/** Parse a `prism-relay://connect?...` pairing URI generated by the home server. */
export function parseRelayPairingLink(link: string): RelayClientConfig {
  const trimmed = link.trim();
  if (!trimmed.startsWith('prism-relay://')) {
    throw new Error('Not a Prism relay pairing link');
  }
  const url = new URL(trimmed.replace('prism-relay://', 'https://relay.local/'));
  if (url.pathname !== '/connect') throw new Error('Unknown relay pairing link');
  const get = (name: string) => decodeURIComponent(url.searchParams.get(name) || '');
  const relayUrl = get('url');
  const token = get('token');
  const secret = get('secret');
  if (!relayUrl || !token || !secret) {
    throw new Error('Pairing link is missing the relay URL, token or secret');
  }
  if (!/^wss?:\/\//i.test(relayUrl)) throw new Error('Relay URL must start with ws:// or wss://');
  return {
    url: relayUrl,
    token,
    secret,
    device: get('device') || 'prism',
    homeOrigin: get('home') || undefined,
  };
}

/** Probes the relay and verifies the E2E secret reaches the paired server. */
export async function testRelayClient(config: RelayClientConfig): Promise<{ ok: boolean; message: string }> {
  try {
    const response = await relayFetch(`${config.homeOrigin || 'http://localhost'}/health`, {}, config);
    if (response.ok) return { ok: true, message: 'Encrypted relay connection verified.' };
    if (response.status === 401) {
      return { ok: false, message: 'Relay token or E2E secret does not match the paired server.' };
    }
    return { ok: false, message: `Relay returned HTTP ${response.status}.` };
  } catch (e) {
    return { ok: false, message: `Could not reach relay: ${e instanceof Error ? e.message : String(e)}` };
  }
}
