import { describe, it, expect, beforeEach } from 'vitest';
import { getApiBase } from '../../constants';
import {
  clearCredentials,
  setCredentialsRequired,
  setMediaToken,
  setSessionToken,
} from '../authTokens';

type Call = { input: RequestInfo | URL; init?: RequestInit };

const calls: Call[] = [];
let impl: (input: RequestInfo | URL, init?: RequestInit) => Promise<Response> = async () =>
  new Response('{}', { status: 200 });

class FakeEventSource {
  static lastUrl = '';
  static readonly CONNECTING = 0;
  constructor(url: string) {
    FakeEventSource.lastUrl = url;
  }
}

// Install once, the way `index.tsx` does: the wrapper binds whatever `fetch` is
// in place at that moment, so the recorder below is what it will call.
window.EventSource = FakeEventSource as unknown as typeof EventSource;
window.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
  calls.push({ input, init });
  return impl(input, init);
}) as typeof fetch;

const { installAuthFetch, onUnauthorized } = await import('../apiFetch');
installAuthFetch();

const seen = (): Call => calls[calls.length - 1];
const headersOf = (call: Call): Headers =>
  call.input instanceof Request
    ? call.input.headers
    : new Headers((call.init as RequestInit | undefined)?.headers);

const response = (status: number, body: unknown, headers: Record<string, string> = {}): void => {
  impl = async () =>
    new Response(JSON.stringify(body), {
      status,
      headers: { 'content-type': 'application/json', ...headers },
    });
};

/**
 * Reading a body is the one part of reporting that cannot be synchronous. The
 * `x-prism-auth-reason` header path needs no flush, which is why it is the
 * preferred one.
 */
const settled = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0));

describe('installAuthFetch', () => {
  beforeEach(() => {
    calls.length = 0;
    localStorage.clear();
    clearCredentials();
    response(200, { ok: true });
  });

  it('is invisible to a trusted local client', async () => {
    setSessionToken('never-sent');
    await window.fetch(`${getApiBase()}/api/v1/photos`);
    expect(headersOf(seen()).has('Authorization')).toBe(false);
  });

  it('puts the session token on our own API and nowhere else', async () => {
    setCredentialsRequired(true);
    setSessionToken('session-abc');

    await window.fetch(`${getApiBase()}/api/v1/photos`);
    expect(headersOf(seen()).get('Authorization')).toBe('Bearer session-abc');

    await window.fetch('https://updater.example.com/manifest.json');
    expect(headersOf(seen()).has('Authorization')).toBe(false);

    await window.fetch('https://tile.openstreetmap.org/3/4/5.png');
    expect(headersOf(seen()).has('Authorization')).toBe(false);

    await window.fetch('blob:http://localhost:3000/8c2f');
    expect(seen().input).toBe('blob:http://localhost:3000/8c2f');
  });

  it('carries a configured API key, and never overwrites what the caller set', async () => {
    localStorage.setItem('prism_api_key', 'prism_live_test');
    setCredentialsRequired(true);
    setSessionToken('session-abc');

    await window.fetch(`${getApiBase()}/api/v1/photos`, {
      headers: { Authorization: 'Bearer caller-owned' },
    });
    const headers = headersOf(seen());
    expect(headers.get('Authorization')).toBe('Bearer caller-owned');
    expect(headers.get('X-API-Key')).toBe('prism_live_test');
  });

  it('keeps method and body when handed a Request', async () => {
    setCredentialsRequired(true);
    setSessionToken('session-abc');

    await window.fetch(
      new Request(`${getApiBase()}/api/v1/photos/1/favorite`, { method: 'POST', body: '{}' }),
    );
    const request = seen().input as Request;
    expect(request.method).toBe('POST');
    expect(await request.text()).toBe('{}');
    expect(request.headers.get('Authorization')).toBe('Bearer session-abc');
  });

  it('signs an EventSource URL, because it cannot send headers', async () => {
    setCredentialsRequired(true);
    setMediaToken('media-xyz');

    const source = new EventSource(`${getApiBase()}/api/v1/settings/events`);
    expect(FakeEventSource.lastUrl).toBe(
      `${getApiBase()}/api/v1/settings/events?auth_token=media-xyz`,
    );
    expect(source).toBeInstanceOf(EventSource);

    // A rotated token is picked up by the next connection, not the last one.
    setMediaToken('media-new');
    new EventSource(`${getApiBase()}/api/v1/telemetry/stream`);
    expect(FakeEventSource.lastUrl).toContain('auth_token=media-new');
  });

  it('routes a refusal to the store, and only ours', async () => {
    const reasons: string[] = [];
    const stop = onUnauthorized((reason) => reasons.push(reason));
    setCredentialsRequired(true);

    // The header is what `<img>`-shaped callers can see, and reading it needs no
    // await, so the store is told before the caller's `await fetch()` resolves.
    response(
      401,
      { error: 'unauthorized', reason: 'ignored' },
      { 'x-prism-auth-reason': 'session_expired' },
    );
    await window.fetch(`${getApiBase()}/api/v1/photos`);
    expect(reasons).toEqual(['session_expired']);

    response(401, { error: 'unauthorized', reason: 'session_revoked' });
    await window.fetch(`${getApiBase()}/api/v1/albums`);
    await settled();
    expect(reasons).toEqual(['session_expired', 'session_revoked']);

    // A wrong password is an answer about the form, not a sign to log out.
    response(401, { error: 'unauthorized', reason: 'invalid_credentials' });
    await window.fetch(`${getApiBase()}/api/v1/auth/login`, { method: 'POST' });
    await settled();
    expect(reasons).toHaveLength(2);

    // Someone else's 401 is none of our business.
    await window.fetch('https://plugin.example.com/oauth');
    expect(reasons).toHaveLength(2);

    response(500, { error: 'boom' });
    await window.fetch(`${getApiBase()}/api/v1/photos`);
    expect(reasons).toHaveLength(2);

    stop();
    response(401, { error: 'unauthorized', reason: 'session_missing' });
    await window.fetch(`${getApiBase()}/api/v1/photos`);
    await settled();
    expect(reasons).toHaveLength(2);
  });

  it('passes the response through unchanged', async () => {
    setCredentialsRequired(true);
    setSessionToken('session-abc');
    response(201, { id: 12 });

    const res = await window.fetch(`${getApiBase()}/api/v1/albums`, { method: 'POST' });
    expect(res.status).toBe(201);
    expect(await res.json()).toEqual({ id: 12 });
  });
});
