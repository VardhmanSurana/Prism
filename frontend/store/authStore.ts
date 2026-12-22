import { create } from 'zustand';
import { getApiBase } from '../constants';
import {
  clearCredentials,
  getSessionToken,
  mediaTokenNeedsRefresh,
  setCredentialsRequired,
  setMediaToken,
  setSessionToken,
  shouldAttachCredentials,
} from '../services/authTokens';

export type AuthPhase = 'boot' | 'checking' | 'needs_setup' | 'login' | 'ready';

export interface AuthAccount {
  username: string;
  role: string;
  /** How the server identified this client: loopback, session, media, api_key. */
  kind: string;
  sessionId: number | null;
}

export interface AuthOutcome {
  ok: boolean;
  error?: string;
  /** Set by `recoverAdmin`, which finds the admin account itself. */
  username?: string;
}

interface AuthStatusBody {
  has_users?: boolean;
  needs_setup?: boolean;
  auth_required?: boolean;
  is_loopback?: boolean;
  trust_loopback?: boolean;
  trusted?: boolean;
  /** Remote callers must present the first-run setup code to claim. */
  setup_token_required?: boolean;
  session?: {
    kind?: string;
    id?: number | null;
    username?: string;
    role?: string;
  } | null;
}

interface AuthTokensBody {
  token?: string;
  media_token?: string;
  media_expires_at?: number;
  user?: { username?: string; role?: string };
}

interface AuthState {
  phase: AuthPhase;
  account: AuthAccount | null;
  hasUsers: boolean;
  isLoopback: boolean;
  trustLoopback: boolean;
  setupTokenRequired: boolean;
  submitting: boolean;
  error: string;
  retryAfterSecs: number;

  bootstrap: () => Promise<void>;
  login: (username: string, password: string) => Promise<AuthOutcome>;
  setup: (username: string, password: string, email?: string, setupToken?: string) => Promise<AuthOutcome>;
  recoverAdmin: (username: string, password: string) => Promise<AuthOutcome>;
  logout: () => Promise<void>;
  changePassword: (currentPassword: string, newPassword: string) => Promise<AuthOutcome>;
  revokeSession: (sessionId: number) => Promise<AuthOutcome>;
  revokeEverywhere: () => Promise<AuthOutcome>;
  refreshMediaToken: (force?: boolean) => Promise<void>;
  handleUnauthorized: (reason: string) => void;
  /** Opens the claim screen for a client the server already trusts. */
  showSetup: () => void;
  clearError: () => void;
}

const AUTH_BASE = '/api/v1/auth';

/** Reasons that mean "this credential is gone", and nothing else does. */
const SIGN_OUT_REASONS = new Set(['session_missing', 'session_expired', 'session_revoked']);

const REASONS: Record<string, string> = {
  invalid_credentials: 'Wrong username or password.',
  setup_taken: 'This server already has an account — sign in instead.',
  setup_token_required: 'Enter the setup code shown on the server (or in setup-code.txt next to the database).',
  username_taken: 'That username is already claimed — sign in instead.',
  password_too_short: 'Use at least 8 characters.',
  username_invalid: 'Usernames are up to 64 characters, with no @ or control characters.',
  too_many_attempts: 'Too many attempts. Wait for the timer, then try again.',
  loopback_only: 'This can only be done on the machine running the Prism server.',
  no_users_use_setup: 'This server has no account yet — create one first.',
  session_required: 'This action needs a signed-in account, not a local or key-based one.',
  read_only_credential: 'A media credential cannot manage accounts or sessions.',
  not_yours: 'That session belongs to a different account.',
  cannot_delete_self: 'You cannot delete the account you are signed in with.',
  unauthorized: 'Please sign in again.',
};

const reasonOf = (body: unknown): string => {
  if (body && typeof body === 'object' && typeof (body as { reason?: unknown }).reason === 'string') {
    return (body as { reason: string }).reason;
  }
  return '';
};

interface CallResult {
  status: number;
  body: Record<string, unknown> | null;
}

/**
 * Plain `fetch`, not `apiClient`: the answer is a status code plus a reason we
 * branch on, and `ApiError` would throw most of it away. The install-time
 * wrapper in `services/apiFetch.ts` still adds the credential headers.
 */
async function callAuth(path: string, init?: RequestInit): Promise<CallResult | null> {
  try {
    const res = await fetch(`${getApiBase()}${AUTH_BASE}${path}`, {
      ...init,
      headers: { 'Content-Type': 'application/json', ...(init?.headers as HeadersInit | undefined) },
    });
    const text = res.status === 204 ? '' : await res.text().catch(() => '');
    return { status: res.status, body: text ? (JSON.parse(text) as Record<string, unknown>) : null };
  } catch {
    return null;
  }
}

const failureMessage = (result: CallResult | null): string => {
  if (!result) return `Can't reach the server at ${getApiBase()}.`;
  const reason = reasonOf(result.body);
  if (REASONS[reason]) return REASONS[reason];
  if (result.status === 403) return 'You do not have permission to do that.';
  if (result.status >= 500) return 'The server could not complete the request.';
  return 'Something went wrong. Try again.';
};

/**
 * `/auth/status` answers "no credential needed" only for a caller the server
 * already trusts. A key in storage is its own reason to keep sending headers,
 * because the wrapper that reads it is the only place API keys are attached.
 */
const credentialsApplyFor = (status: AuthStatusBody): boolean => {
  const kind = status.session?.kind;
  let hasApiKey = false;
  try {
    hasApiKey = !!window.localStorage.getItem('prism_api_key');
  } catch {
    hasApiKey = false;
  }
  return !status.trusted || kind === 'session' || kind === 'media' || hasApiKey;
};

let bootstrapInFlight: Promise<void> | null = null;

export const useAuthStore = create<AuthState>((set, get) => ({
  phase: 'boot',
  account: null,
  hasUsers: true,
  isLoopback: false,
  trustLoopback: true,
  setupTokenRequired: false,
  submitting: false,
  error: '',
  retryAfterSecs: 0,

  bootstrap: () => {
    if (bootstrapInFlight) return bootstrapInFlight;
    const run = async (): Promise<void> => {
      set({ phase: 'checking', error: '' });
      const result = await callAuth('/status');
      if (!result || result.status !== 200) {
        setCredentialsRequired(false);
        set({
          phase: 'login',
          account: null,
          error: failureMessage(result),
        });
        return;
      }
      const status = result.body as AuthStatusBody;
      const hasUsers = !!status.has_users;
      setCredentialsRequired(credentialsApplyFor(status));
      const account: AuthAccount | null = status.trusted && status.session
        ? {
            username: status.session.username || (status.is_loopback ? 'Local machine' : ''),
            role: status.session.role || (status.is_loopback ? 'admin' : ''),
            kind: status.session.kind || (status.is_loopback ? 'loopback' : ''),
            sessionId: status.session.id ?? null,
          }
        : status.trusted && status.is_loopback
          ? {
              username: 'Local machine',
              role: 'admin',
              kind: 'loopback',
              sessionId: null,
            }
          : null;

      set({
        hasUsers,
        isLoopback: !!status.is_loopback,
        trustLoopback: !!status.trust_loopback,
        setupTokenRequired: !!status.setup_token_required,
        account,
        phase: status.trusted ? 'ready' : hasUsers ? 'login' : 'needs_setup',
      });

      // A signed-in client that comes back after days away usually still has a
      // live session and an expired media token; the gallery needs the latter.
      if (account?.kind === 'session') void get().refreshMediaToken();
    };
    bootstrapInFlight = run().finally(() => {
      bootstrapInFlight = null;
    });
    return bootstrapInFlight;
  },

  login: async (username, password) => {
    set({ submitting: true, error: '', retryAfterSecs: 0 });
    const result = await callAuth('/login', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
    });
    set({ submitting: false });
    if (!result) {
      const error = failureMessage(null);
      set({ error });
      return { ok: false, error };
    }
    if (result.status === 429) {
      const retryAfterSecs = Number(result.body?.retry_after_secs) || 60;
      set({ retryAfterSecs, error: REASONS.too_many_attempts });
      return { ok: false, error: REASONS.too_many_attempts };
    }
    if (result.status !== 200 && result.status !== 201) {
      const error = failureMessage(result);
      set({ error });
      return { ok: false, error };
    }

    applySignIn(result.body as AuthTokensBody, set, get);
    const account = get().account;
    return { ok: true, username: account?.username };
  },

  setup: async (username, password, email, setupToken) => {
    set({ submitting: true, error: '', retryAfterSecs: 0 });
    const payload: Record<string, unknown> = { username, password, email: email || null };
    const code = setupToken?.trim();
    if (code) payload.setup_token = code;
    const result = await callAuth('/setup', {
      method: 'POST',
      body: JSON.stringify(payload),
    });
    set({ submitting: false });
    if (!result || (result.status !== 200 && result.status !== 201)) {
      if (reasonOf(result?.body) === 'setup_taken') set({ hasUsers: true, phase: 'login' });
      const error = failureMessage(result);
      set({ error });
      return { ok: false, error };
    }
    applySignIn(result.body as AuthTokensBody, set, get);
    return { ok: true };
  },

  recoverAdmin: async (username, password) => {
    set({ submitting: true, error: '', retryAfterSecs: 0 });
    const result = await callAuth('/recover-admin', {
      method: 'POST',
      body: JSON.stringify({ username: username.trim() ? username.trim() : null, new_password: password }),
    });
    set({ submitting: false });
    if (!result || result.status !== 200) {
      const error = failureMessage(result);
      set({ error });
      return { ok: false, error };
    }
    // The endpoint sets the password but issues no credential — the reset still
    // has to be proved with a sign-in, which is also what makes it usable.
    const recovered = typeof result.body?.username === 'string' ? result.body.username : username;
    const attempt = await get().login(recovered, password);
    return attempt.ok ? { ok: true, username: recovered } : attempt;
  },

  logout: async () => {
    const result = await callAuth('/logout', { method: 'POST' });
    // Signing out with an already-expired token must not look like a failure, so
    // the local state is cleared whatever the server answered.
    clearCredentials();
    const signedOut = !result || result.status === 204 || result.status === 401;
    set({
      phase: signedOut ? (get().hasUsers ? 'login' : 'needs_setup') : 'ready',
      account: signedOut ? null : get().account,
      error: signedOut ? '' : failureMessage(result),
      retryAfterSecs: 0,
    });
  },

  changePassword: async (currentPassword, newPassword) => {
    set({ submitting: true, error: '' });
    const result = await callAuth('/password', {
      method: 'POST',
      body: JSON.stringify({ current_password: currentPassword, new_password: newPassword }),
    });
    set({ submitting: false });
    if (!result || result.status !== 200) return { ok: false, error: failureMessage(result) };
    // The server keeps this session alive on purpose, so nothing here changes.
    return { ok: true };
  },

  revokeSession: async (sessionId) => {
    const result = await callAuth(`/sessions/${sessionId}`, { method: 'DELETE' });
    if (!result || (result.status !== 204 && result.status !== 200)) {
      return { ok: false, error: failureMessage(result) };
    }
    return { ok: true };
  },

  revokeEverywhere: async () => {
    const result = await callAuth('/sessions/revoke-all', { method: 'POST' });
    if (!result || result.status !== 200) return { ok: false, error: failureMessage(result) };
    return { ok: true };
  },

  refreshMediaToken: async (force = false) => {
    if (!shouldAttachCredentials() || !getSessionToken()) return;
    if (!force && !mediaTokenNeedsRefresh()) return;
    const result = await callAuth('/media-token', { method: 'POST' });
    if (!result || result.status !== 200) return;
    const body = result.body as { media_token?: string; media_expires_at?: number };
    if (body.media_token) setMediaToken(body.media_token, body.media_expires_at || 0);
  },

  handleUnauthorized: (reason) => {
    // A wrong API key is a settings problem, not a sign-out: the account behind
    // it may be perfectly signed in.
    if (reason === 'invalid_api_key') return;

    if (reason === 'unauthorized') {
      // The gate says this for a media credential it could not honour. With a
      // live session a fresh token is the whole fix, and signing the user out
      // over one broken <img> would be far worse than the broken image.
      if (getSessionToken()) {
        void get().refreshMediaToken(true);
        return;
      }
    } else if (!SIGN_OUT_REASONS.has(reason)) {
      return;
    }

    clearCredentials();
    set({
      phase: get().hasUsers ? 'login' : 'needs_setup',
      account: null,
      error: REASONS[reason] || REASONS.unauthorized,
      retryAfterSecs: 0,
    });
  },

  showSetup: () => set({ phase: 'needs_setup', error: '', retryAfterSecs: 0 }),

  clearError: () => set({ error: '', retryAfterSecs: 0 }),
}));

type SetPartial = (partial: Partial<AuthState>) => void;
type GetState = () => AuthState;

/**
 * A successful sign-in. On the machine that runs the server, with loopback
 * trust still on, the credentials are thrown away: that client is already
 * answered by its socket address, and keeping a session token would add headers
 * and `?auth_token=` to traffic that has never carried them.
 */
function applySignIn(body: AuthTokensBody, set: SetPartial, get: GetState): void {
  if (get().isLoopback && get().trustLoopback) {
    set({
      phase: 'ready',
      hasUsers: true,
      setupTokenRequired: false,
      error: '',
      retryAfterSecs: 0,
      account: {
        username: body?.user?.username || '',
        role: body?.user?.role || 'admin',
        kind: 'loopback',
        sessionId: null,
      },
    });
    return;
  }

  if (body?.token) setSessionToken(body.token);
  setCredentialsRequired(true);
  if (body?.media_token) setMediaToken(body.media_token, body.media_expires_at || 0);
  set({
    phase: 'ready',
    hasUsers: true,
    setupTokenRequired: false,
    error: '',
    retryAfterSecs: 0,
    account: {
      username: body?.user?.username || '',
      role: body?.user?.role || 'user',
      kind: 'session',
      sessionId: null,
    },
  });
}
