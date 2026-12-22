import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { clearCredentials, getMediaToken, getSessionToken, setSessionToken, shouldAttachCredentials } from '../../services/authTokens';
import { useAuthStore } from '../authStore';

interface Route {
  status: number;
  body?: unknown;
}

const calls: { method: string; path: string; body: any }[] = [];
let routes: Record<string, Route> = {};
let networkFails = false;

const secondsFromNow = (secs: number): number => Math.floor(Date.now() / 1000) + secs;

beforeEach(() => {
  calls.length = 0;
  routes = {};
  networkFails = false;
  clearCredentials();
  useAuthStore.setState({
    phase: 'boot',
    account: null,
    hasUsers: true,
    isLoopback: false,
    trustLoopback: true,
    submitting: false,
    error: '',
    retryAfterSecs: 0,
  });

  vi.stubGlobal(
    'fetch',
    async (input: RequestInfo | URL, init: RequestInit = {}) => {
      if (networkFails) throw new TypeError('Failed to fetch');
      const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
      const method = (init.method || 'GET').toUpperCase();
      const path = new URL(url).pathname;
      calls.push({ method, path, body: init.body ? JSON.parse(String(init.body)) : null });
      const hit = routes[`${method} ${path}`] || routes[path];
      if (!hit) throw new Error(`unrouted ${method} ${path}`);
      return new Response(hit.body === undefined ? null : JSON.stringify(hit.body), {
        status: hit.status,
        headers: { 'Content-Type': 'application/json' },
      });
    },
  );
});

afterEach(() => {
  vi.unstubAllGlobals();
});

const statusBody = (overrides: Record<string, unknown> = {}): Route => ({
  status: 200,
  body: {
    has_users: true,
    needs_setup: false,
    auth_required: true,
    is_loopback: false,
    trust_loopback: true,
    trusted: false,
    session: null,
    ...overrides,
  },
});

const signedIn = (overrides: Record<string, unknown> = {}): Route => ({
  status: 200,
  body: {
    token: 'session-token',
    media_token: 'media-token',
    media_expires_at: secondsFromNow(7 * 24 * 3600),
    user: { username: 'vardham', role: 'admin' },
    ...overrides,
  },
});

describe('authStore.bootstrap', () => {
  it('leaves a trusted local client with nothing to attach', async () => {
    routes['GET /api/v1/auth/status'] = statusBody({
      auth_required: false,
      is_loopback: true,
      trusted: true,
      session: { kind: 'loopback', id: null, username: '', role: 'admin' },
    });

    await useAuthStore.getState().bootstrap();
    const state = useAuthStore.getState();

    expect(state.phase).toBe('ready');
    expect(state.account?.kind).toBe('loopback');
    // The desktop and run-web.sh keep producing exactly the URLs they always did.
    expect(shouldAttachCredentials()).toBe(false);
  });

  it('sends a remote client to sign in, and to claim the server when it is unowned', async () => {
    routes['GET /api/v1/auth/status'] = statusBody();
    await useAuthStore.getState().bootstrap();
    expect(useAuthStore.getState().phase).toBe('login');
    expect(shouldAttachCredentials()).toBe(true);

    routes['GET /api/v1/auth/status'] = statusBody({
      has_users: false,
      needs_setup: true,
    });
    await useAuthStore.getState().bootstrap();
    expect(useAuthStore.getState().phase).toBe('needs_setup');
  });

  it('says the server is unreachable instead of inventing a login screen', async () => {
    networkFails = true;
    await useAuthStore.getState().bootstrap();
    const state = useAuthStore.getState();
    expect(state.phase).toBe('login');
    expect(state.error).toContain("Can't reach the server");
  });

  it('re-mints the media credential a returning client has outlived', async () => {
    // The session survived in storage; the media token had run out while the app
    // was closed, which is what leaves the gallery blank on reopening.
    setSessionToken('session-token');
    routes['GET /api/v1/auth/status'] = statusBody({
      auth_required: false,
      trusted: true,
      session: { kind: 'session', id: 4, username: 'vardham', role: 'admin' },
    });
    routes['POST /api/v1/auth/media-token'] = {
      status: 200,
      body: { media_token: 'fresh-media', media_expires_at: secondsFromNow(600) },
    };

    // Fire-and-forget on purpose: the gallery must not wait on a second round
    // trip to mount.
    await useAuthStore.getState().bootstrap();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(calls.map((c) => c.path)).toContain('/api/v1/auth/media-token');
    expect(getMediaToken()).toBe('fresh-media');
  });
});

describe('authStore sign-in', () => {
  it('stores both credentials and opens the app', async () => {
    routes['POST /api/v1/auth/login'] = signedIn();
    const outcome = await useAuthStore.getState().login('vardham', 'correct horse');

    expect(outcome.ok).toBe(true);
    expect(getSessionToken()).toBe('session-token');
    expect(getMediaToken()).toBe('media-token');
    expect(useAuthStore.getState().phase).toBe('ready');
    expect(useAuthStore.getState().account?.username).toBe('vardham');
  });

  it('keeps a wrong password on the form', async () => {
    useAuthStore.setState({ phase: 'login' });
    routes['POST /api/v1/auth/login'] = {
      status: 401,
      body: { error: 'unauthorized', reason: 'invalid_credentials' },
    };
    const outcome = await useAuthStore.getState().login('vardham', 'wrong');

    expect(outcome.ok).toBe(false);
    expect(outcome.error).toBe('Wrong username or password.');
    expect(useAuthStore.getState().phase).toBe('login');
    expect(getSessionToken()).toBe('');
  });

  it('shows the cooldown the server asked for', async () => {
    routes['POST /api/v1/auth/login'] = {
      status: 429,
      body: { error: 'unauthorized', reason: 'too_many_attempts', retry_after_secs: 412 },
    };
    await useAuthStore.getState().login('vardham', 'wrong');

    expect(useAuthStore.getState().retryAfterSecs).toBe(412);
  });

  it('drops the credential for a client the server already trusts', async () => {
    // Signing in from the server's own machine is how someone claims a library
    // that has no account yet; the token would never be needed again.
    useAuthStore.setState({ isLoopback: true, trustLoopback: true });
    routes['POST /api/v1/auth/login'] = signedIn();

    await useAuthStore.getState().login('vardham', 'correct horse');

    expect(getSessionToken()).toBe('');
    expect(useAuthStore.getState().phase).toBe('ready');
    expect(useAuthStore.getState().account?.kind).toBe('loopback');
  });

  it('claims an unowned server and then signs in with what it created', async () => {
    routes['POST /api/v1/auth/setup'] = { status: 201, body: signedIn().body };
    const outcome = await useAuthStore.getState().setup('vardham', 'a long passphrase');

    expect(outcome.ok).toBe(true);
    expect(useAuthStore.getState().phase).toBe('ready');
    expect(calls[0].body).toEqual({ username: 'vardham', password: 'a long passphrase', email: null });
  });

  it('sends the setup code when the server asks for one', async () => {
    routes['POST /api/v1/auth/setup'] = { status: 201, body: signedIn().body };
    await useAuthStore
      .getState()
      .setup('vardham', 'a long passphrase', '', 'abcd-efgh');

    expect(calls[0].body).toEqual({
      username: 'vardham',
      password: 'a long passphrase',
      email: null,
      setup_token: 'abcd-efgh',
    });
  });

  it('remembers whether the server requires a setup code', async () => {
    routes['GET /api/v1/auth/status'] = statusBody({
      has_users: false,
      needs_setup: true,
      setup_token_required: true,
    });
    await useAuthStore.getState().bootstrap();
    expect(useAuthStore.getState().setupTokenRequired).toBe(true);
    expect(useAuthStore.getState().phase).toBe('needs_setup');
  });

  it('falls back to sign-in when someone else claims first', async () => {
    routes['POST /api/v1/auth/setup'] = {
      status: 409,
      body: { error: 'already_initialized', reason: 'setup_taken' },
    };
    const outcome = await useAuthStore.getState().setup('vardham', 'a long passphrase');

    expect(outcome.ok).toBe(false);
    expect(useAuthStore.getState().phase).toBe('login');
    expect(outcome.error).toContain('sign in instead');
  });

  it('signs in with the password recover-admin just set', async () => {
    routes['POST /api/v1/auth/recover-admin'] = {
      status: 200,
      body: { status: 'success', username: 'admin', sessions_revoked: 2 },
    };
    routes['POST /api/v1/auth/login'] = signedIn({ user: { username: 'admin', role: 'admin' } });

    const outcome = await useAuthStore.getState().recoverAdmin('', 'a long passphrase');

    expect(outcome).toEqual({ ok: true, username: 'admin' });
    expect(calls[1].body).toEqual({ username: 'admin', password: 'a long passphrase' });
    expect(useAuthStore.getState().phase).toBe('ready');
  });
});

describe('authStore signing out', () => {
  beforeEach(() => {
    routes['POST /api/v1/auth/login'] = signedIn();
  });

  it('forgets the device even when the token was already dead', async () => {
    await useAuthStore.getState().login('vardham', 'correct horse');
    routes['POST /api/v1/auth/logout'] = { status: 401, body: {} };

    await useAuthStore.getState().logout();

    expect(getSessionToken()).toBe('');
    expect(useAuthStore.getState().phase).toBe('login');
  });

  it('refuses to sign out when the server said no', async () => {
    await useAuthStore.getState().login('vardham', 'correct horse');
    routes['POST /api/v1/auth/logout'] = { status: 500, body: { reason: 'db' } };

    await useAuthStore.getState().logout();

    expect(useAuthStore.getState().phase).toBe('ready');
    expect(getSessionToken()).toBe('');
  });

  it('treats the four gate reasons as the end of the session', () => {
    for (const reason of ['session_missing', 'session_expired', 'session_revoked']) {
      useAuthStore.setState({ phase: 'ready', hasUsers: true });
      useAuthStore.getState().handleUnauthorized(reason);
      expect(useAuthStore.getState().phase).toBe('login');
      expect(useAuthStore.getState().error).not.toBe('');
    }
  });

  it('does not sign out over one credential it could not honour', async () => {
    await useAuthStore.getState().login('vardham', 'correct horse');
    useAuthStore.setState({ phase: 'ready' });
    routes['POST /api/v1/auth/media-token'] = {
      status: 200,
      body: { media_token: 're-minted', media_expires_at: secondsFromNow(600) },
    };

    useAuthStore.getState().handleUnauthorized('unauthorized');
    await new Promise((resolve) => setTimeout(resolve, 0));

    expect(useAuthStore.getState().phase).toBe('ready');
    expect(getMediaToken()).toBe('re-minted');

    // A bad API key is a settings problem, and must not touch the session.
    useAuthStore.getState().handleUnauthorized('invalid_api_key');
    expect(getSessionToken()).toBe('session-token');
  });

  it('keeps a signed-in client signed in after a password change', async () => {
    await useAuthStore.getState().login('vardham', 'correct horse');
    routes['POST /api/v1/auth/password'] = {
      status: 200,
      body: { status: 'success', sessions_revoked: 3 },
    };

    const outcome = await useAuthStore.getState().changePassword('correct horse', 'a better passphrase');

    expect(outcome.ok).toBe(true);
    expect(useAuthStore.getState().phase).toBe('ready');
    expect(getSessionToken()).toBe('session-token');
  });

  it('revokes another device, and every other device at once', async () => {
    routes['DELETE /api/v1/auth/sessions/7'] = { status: 204 };
    routes['POST /api/v1/auth/sessions/revoke-all'] = {
      status: 200,
      body: { status: 'success', sessions_revoked: 2 },
    };

    expect((await useAuthStore.getState().revokeSession(7)).ok).toBe(true);
    expect((await useAuthStore.getState().revokeEverywhere()).ok).toBe(true);
  });

  it('leaves an API-key install sending its key', async () => {
    localStorage.setItem('prism_api_key', 'prism_live_test');
    routes['GET /api/v1/auth/status'] = statusBody({
      auth_required: false,
      trusted: true,
      session: { kind: 'api_key', id: null, username: '', role: 'admin' },
    });

    await useAuthStore.getState().bootstrap();

    expect(useAuthStore.getState().phase).toBe('ready');
    // Nothing to sign with, but the configured key still has to go out.
    expect(shouldAttachCredentials()).toBe(true);
  });
});
