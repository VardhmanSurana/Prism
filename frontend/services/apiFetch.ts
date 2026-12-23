/**
 * One install-time wrapper around `fetch` and `EventSource`.
 *
 * The SPA has ~237 raw `fetch` calls across 102 files; editing each of them for
 * credentials was the reason API-key auth was never switched on. This puts the
 * decision in one place instead: attach what the server asked for, on our own
 * URLs only, and tell the store when an answer means "go sign in".
 */
import { getApiBase } from '@/constants';
import {
  getSessionToken,
  mediaTokenParam,
  shouldAttachCredentials,
} from './authTokens';
import { loadRelayClientConfig, relayFetch } from './relayClient';

export type UnauthorizedListener = (reason: string) => void;

const INSTALLED = '__prismAuthInstalled';

/** A 401 here is an answer about the credentials, not a signal to sign out. */
const AUTH_PATHS = ['/api/v1/auth/login', '/api/v1/auth/setup', '/api/v1/auth/status', '/api/v1/auth/recover-admin'];

let unauthorizedListener: UnauthorizedListener | null = null;

/**
 * Called when our own API refused a credential. Loopback clients and auth
 * endpoints never reach it, so a plugin's 401 cannot sign anyone out.
 */
export const onUnauthorized = (listener: UnauthorizedListener): (() => void) => {
  unauthorizedListener = listener;
  return () => {
    if (unauthorizedListener === listener) unauthorizedListener = null;
  };
};

const originOf = (value: string): string | null => {
  try {
    const base = typeof window !== 'undefined' ? window.location?.href : 'http://localhost/';
    return new URL(value, base).origin;
  } catch {
    return null;
  }
};

/**
 * Third-party URLs — updater manifests, OSM tiles, `blob:`, `data:` — must pass
 * through untouched, or we leak the token to someone else's host.
 */
const isOwnServer = (url: string): boolean => {
  if (url.startsWith('blob:') || url.startsWith('data:') || url.startsWith('file:')) return false;
  const origin = originOf(url);
  if (!origin || origin === 'null') return false;
  if (origin === apiOrigin()) return true;
  // A relative path resolves to the page, which is the API in web mode and the
  // Vite dev server that proxies it in dev.
  const page = typeof window !== 'undefined' ? window.location?.origin : '';
  return !!page && origin === page;
};

const apiOrigin = (): string => {
  const configured = originOf(getApiBase());
  return configured && configured !== 'null' ? configured : '';
};

const withCredentials = (headers: Headers): void => {
  if (!shouldAttachCredentials()) return;
  const token = getSessionToken();
  if (token && !headers.has('Authorization')) {
    headers.set('Authorization', `Bearer ${token}`);
  }
  try {
    const apiKey = window.localStorage.getItem('prism_api_key');
    if (apiKey && !headers.has('X-API-Key')) headers.set('X-API-Key', apiKey);
  } catch {
    // No storage: no key, exactly as before.
  }
};

const appendMediaParam = (url: string): string => {
  const param = mediaTokenParam();
  if (!param || !isOwnServer(url) || url.includes('auth_token=')) return url;
  const separator = url.includes('?') ? '&' : '?';
  return `${url}${separator}${param}`;
};

const reportUnauthorized = async (response: Response, url: string): Promise<void> => {
  if (response.status !== 401 || !unauthorizedListener) return;
  let path = url;
  try {
    path = new URL(url, window.location.href).pathname;
  } catch {
    // Not a URL this environment can parse; the raw string still starts with the path.
  }
  if (AUTH_PATHS.some((prefix) => path.startsWith(prefix))) return;
  // `x-prism-auth-reason` is the header the gate sets; the body mirrors it for
  // callers that cannot read headers.
  const headerReason = response.headers.get('x-prism-auth-reason') || '';
  let reason = headerReason || 'session_missing';
  if (!headerReason) {
    const body = await response.clone().json().catch(() => null);
    reason = (body && typeof body.reason === 'string' && body.reason) || reason;
  }
  unauthorizedListener(reason);
};

type FetchSignature = typeof fetch;

/**
 * Replace `window.fetch` and `window.EventSource` with credential-aware
 * versions. Called once from `index.tsx` before React mounts, so tests that
 * stub `fetch` themselves keep seeing the function they installed.
 */
export const installAuthFetch = (): void => {
  if (typeof window === 'undefined') return;
  const scope = window as unknown as Record<string, unknown>;
  if (scope[INSTALLED]) return;
  scope[INSTALLED] = true;

  const nativeFetch: FetchSignature = window.fetch.bind(window);
  const record = (response: Response, url: string): Response => {
    void reportUnauthorized(response, url);
    return response;
  };
  window.fetch = (async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const url = typeof input === 'string' || input instanceof URL ? String(input) : input.url;
    if (!isOwnServer(url)) return nativeFetch(input as RequestInfo, init);

    // Never retry, never redirect, never throw: the caller owns the flow.
    const relay = loadRelayClientConfig();
    if (relay) {
      const headers = new Headers(input instanceof Request ? input.headers : init?.headers);
      withCredentials(headers);
      const options: RequestInit = {
        ...(input instanceof Request ? { method: input.method } : init),
        headers,
        body: input instanceof Request ? await input.clone().arrayBuffer() : init?.body,
      };
      return record(await relayFetch(url, options, relay, nativeFetch), url);
    }
    if (input instanceof Request) {
      const headers = new Headers(input.headers);
      withCredentials(headers);
      return record(await nativeFetch(new Request(input, { headers }), init), url);
    }
    const headers = new Headers(init?.headers);
    withCredentials(headers);
    return record(await nativeFetch(input as RequestInfo, { ...init, headers }), url);
  }) as FetchSignature;

  const NativeEventSource = window.EventSource;
  if (typeof NativeEventSource === 'function') {
    const patched = function (this: EventSource, url: string | URL, init?: EventSourceInit) {
      return new NativeEventSource(appendMediaParam(String(url)), init) as EventSource;
    } as unknown as typeof EventSource;
    patched.prototype = NativeEventSource.prototype;
    Object.setPrototypeOf(patched, NativeEventSource);
    window.EventSource = patched;
  }
};
