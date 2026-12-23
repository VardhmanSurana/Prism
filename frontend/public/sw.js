const CACHE_NAME = 'prism-cache-v1';
const CORE_SHELL_ASSETS = [
  '/',
  '/index.html',
  '/manifest.json',
  '/favicon.svg',
  '/prism-logo.svg',
  '/prism-logo.png',
];

const STATIC_ASSET_EXTENSIONS = ['.js', '.css', '.svg', '.png', '.woff2'];

// Set by the page via postMessage when a remote relay connection is active.
// Kept in service-worker memory only: never persisted to CacheStorage.
let relayConfig = null;

self.addEventListener('message', (event) => {
  const data = event.data;
  if (!data || typeof data !== 'object') return;
  if (data.type === 'PRISM_RELAY_CONFIG') {
    relayConfig = data.config || null;
  } else if (data.type === 'PRISM_RELAY_DISCONNECT') {
    relayConfig = null;
  }
});

const enc = new TextEncoder();
const dec = new TextDecoder();

function bytesToB64(bytes) {
  let binary = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(binary);
}

function b64ToBytes(b64) {
  const binary = atob(b64);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) out[i] = binary.charCodeAt(i);
  return out;
}

function toHex(bytes) {
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

async function sha256(input) {
  return new Uint8Array(await crypto.subtle.digest('SHA-256', input));
}

async function relayRequest(request, config) {
  const url = new URL(request.url);
  const id = crypto.randomUUID();
  const aad = (seq) => `prism-relay-v2|${config.device}|${id}|${seq}`;
  const keyBytes = await sha256(enc.encode(`prism-relay-e2e-v1:${config.secret}`));
  const key = await crypto.subtle.importKey('raw', keyBytes, 'AES-GCM', false, ['encrypt', 'decrypt']);
  const clientAuth = toHex(await sha256(enc.encode(`prism-relay-auth-v1:${config.secret}`)));

  const headers = {};
  request.headers.forEach((value, name) => {
    const lower = name.toLowerCase();
    if (!['host', 'content-length', 'connection', 'transfer-encoding'].includes(lower)) {
      headers[name] = value;
    }
  });
  const body = request.method === 'GET' || request.method === 'HEAD'
    ? new Uint8Array(0)
    : new Uint8Array(await request.arrayBuffer());
  const envelope = {
    method: request.method,
    path: `${url.pathname}${url.search}`,
    headers,
    body: bytesToB64(body),
  };
  const nonce = crypto.getRandomValues(new Uint8Array(12));
  const sealedCipher = await crypto.subtle.encrypt(
    { name: 'AES-GCM', iv: nonce, additionalData: enc.encode(aad(0)) },
    key,
    enc.encode(JSON.stringify(envelope))
  );
  const sealed = new Uint8Array(12 + sealedCipher.byteLength);
  sealed.set(nonce, 0);
  sealed.set(new Uint8Array(sealedCipher), 12);

  const base = config.url.replace(/\/+$/, '');
  const response = await fetch(`${base}/relay/${encodeURIComponent(config.device)}`, {
    method: 'POST',
    headers: {
      'content-type': 'application/octet-stream',
      'x-prism-relay-token': config.token,
      'x-prism-relay-auth': clientAuth,
    },
    body: sealed,
  });
  if (!response.ok || !response.body) return new Response(null, { status: response.status });

  const reader = response.body.getReader();
  let buf = new Uint8Array(0);
  const readFrame = async () => {
    while (buf.length < 4) {
      const { done, value } = await reader.read();
      if (done) return null;
      buf = concat(buf, value);
    }
    const len = new DataView(buf.buffer, buf.byteOffset, 4).getUint32(0);
    while (buf.length < 4 + len) {
      const { done, value } = await reader.read();
      if (done) throw new Error('Truncated relay response');
      buf = concat(buf, value);
    }
    const frame = buf.subarray(4, 4 + len);
    buf = buf.subarray(4 + len);
    return frame;
  };
  const open = async (frame, seq) => {
    const plain = await crypto.subtle.decrypt(
      { name: 'AES-GCM', iv: frame.subarray(0, 12), additionalData: enc.encode(aad(seq)) },
      key,
      frame.subarray(12)
    );
    return new Uint8Array(plain);
  };
  const first = await readFrame();
  if (!first) return new Response(null, { status: 502 });
  const start = JSON.parse(dec.decode(await open(first, 0)));
  const outHeaders = new Headers();
  for (const [name, value] of Object.entries(start.headers || {})) {
    if (!['content-length', 'transfer-encoding', 'connection'].includes(name.toLowerCase())) {
      try { outHeaders.set(name, value); } catch { /* ignore */ }
    }
  }
  let seq = 1;
  const stream = new ReadableStream({
    async pull(controller) {
      try {
        const frame = await readFrame();
        if (!frame) { controller.close(); return; }
        controller.enqueue(await open(frame, seq));
        seq += 1;
      } catch (e) {
        controller.error(e);
      }
    },
    cancel() { reader.releaseLock(); },
  });
  return new Response(stream, { status: start.status, headers: outHeaders });
}

function concat(a, b) {
  const out = new Uint8Array(a.length + b.length);
  out.set(a, 0);
  out.set(b, a.length);
  return out;
}

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches
      .open(CACHE_NAME)
      .then((cache) => cache.addAll(CORE_SHELL_ASSETS))
      .catch(() => {})
      .then(() => self.skipWaiting())
  );
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(
          keys
            .filter((key) => key !== CACHE_NAME)
            .map((key) => caches.delete(key))
        )
      )
      .then(() => self.clients.claim())
  );
});

function isStaticAsset(pathname) {
  return STATIC_ASSET_EXTENSIONS.some((ext) => pathname.endsWith(ext));
}

self.addEventListener('fetch', (event) => {
  const { request } = event;
  const url = new URL(request.url);

  // Remote relay: intercept subresource requests (thumbnails, video streams,
  // media files) aimed at the paired home server and stream them over the
  // same encrypted framing as the API client.
  if (relayConfig && url.origin === relayConfig.homeOrigin && request.method === 'GET') {
    event.respondWith(relayRequest(request, relayConfig));
    return;
  }

  // Bypass non-GET requests
  if (request.method !== 'GET') {
    return;
  }

  // Never intercept requests injected by browser extensions or other
  // origins (chrome-extension://, moz-extension://, …) — Cache.put only
  // accepts same-origin http(s) requests and throws otherwise.
  if (url.origin !== self.location.origin) {
    return;
  }

  // Bypass live API endpoints
  if (url.pathname.startsWith('/api/')) {
    return;
  }

  // Cache-first (stale-while-revalidate background update) for thumbnails
  if (url.pathname.includes('/thumbnails/')) {
    event.respondWith(
      caches.open(CACHE_NAME).then((cache) =>
        cache.match(request).then((cachedResponse) => {
          const networkFetch = fetch(request)
            .then((networkResponse) => {
              if (networkResponse && networkResponse.ok) {
                cache.put(request, networkResponse.clone());
              }
              return networkResponse;
            })
            .catch(() => cachedResponse);

          return cachedResponse || networkFetch;
        })
      )
    );
    return;
  }

  // Network-first with cache fallback for navigation and static assets
  if (request.mode === 'navigate' || isStaticAsset(url.pathname)) {
    event.respondWith(
      fetch(request)
        .then((networkResponse) => {
          if (networkResponse && networkResponse.ok) {
            const responseClone = networkResponse.clone();
            caches.open(CACHE_NAME).then((cache) => {
              cache.put(request, responseClone);
            });
          }
          return networkResponse;
        })
        .catch(() =>
          caches.match(request).then((cachedResponse) => {
            if (cachedResponse) {
              return cachedResponse;
            }
            if (request.mode === 'navigate') {
              return caches.match('/index.html');
            }
            return Response.error();
          })
        )
    );
  }
});
