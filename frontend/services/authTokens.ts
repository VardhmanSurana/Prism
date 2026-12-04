/**
 * Credential state for the Prism server login.
 *
 * A leaf module on purpose: `constants.ts` reads the media token to build image
 * URLs, so nothing here may import a module that imports `constants.ts`.
 */

const SESSION_KEY = 'prism_auth_token';
const MEDIA_KEY = 'prism_auth_media_token';
const MEDIA_EXPIRY_KEY = 'prism_auth_media_expires_at';

let sessionToken = '';
let mediaToken = '';
let mediaExpiresAt = 0;
/**
 * Loopback clients are trusted by the server itself, so they send nothing and
 * keep the URLs they have always produced. Set from `/auth/status`.
 */
let credentialsRequired = false;

const listeners = new Set<() => void>();

const storage = (): Storage | null => {
  try {
    return typeof window !== 'undefined' ? window.localStorage : null;
  } catch {
    return null;
  }
};

const read = (key: string): string => {
  const value = storage()?.getItem(key);
  return typeof value === 'string' ? value : '';
};

const write = (key: string, value: string): void => {
  try {
    if (value) storage()?.setItem(key, value);
    else storage()?.removeItem(key);
  } catch {
    // Private mode, or a test sandbox without a working storage.
  }
};

const notify = (): void => {
  listeners.forEach((listener) => listener());
};

export const hydrateFromStorage = (): void => {
  sessionToken = read(SESSION_KEY);
  mediaToken = read(MEDIA_KEY);
  mediaExpiresAt = Number(read(MEDIA_EXPIRY_KEY)) || 0;
  notify();
};

export const setCredentialsRequired = (required: boolean): void => {
  credentialsRequired = required;
  notify();
};

export const shouldAttachCredentials = (): boolean => credentialsRequired;

export const setSessionToken = (token: string): void => {
  sessionToken = token || '';
  write(SESSION_KEY, sessionToken);
  notify();
};

export const getSessionToken = (): string => sessionToken;

/** `expiresAt` is unix seconds, and only used to decide when to re-mint. */
export const setMediaToken = (token: string, expiresAt = 0): void => {
  mediaToken = token || '';
  mediaExpiresAt = expiresAt;
  write(MEDIA_KEY, mediaToken);
  write(MEDIA_EXPIRY_KEY, mediaExpiresAt ? String(mediaExpiresAt) : '');
  notify();
};

export const getMediaToken = (): string => mediaToken;

export const getMediaTokenExpiry = (): number => mediaExpiresAt;

/** A token with more than this left is not worth re-minting. */
export const MEDIA_TOKEN_REFRESH_WINDOW_SECS = 2 * 24 * 60 * 60;

export const mediaTokenNeedsRefresh = (): boolean => {
  if (!mediaToken) return true;
  return mediaExpiresAt - Math.floor(Date.now() / 1000) < MEDIA_TOKEN_REFRESH_WINDOW_SECS;
};

/**
 * `?auth_token=…` / `&auth_token=…` for a URL that points at our own server.
 * Empty when this client is trusted without a credential.
 */
export const mediaTokenParam = (): string => {
  if (!credentialsRequired || !mediaToken) return '';
  return `auth_token=${mediaToken}`;
};

export const withMediaToken = (url: string): string => {
  const param = mediaTokenParam();
  if (!param || !url || url.includes('auth_token=')) return url;
  if (url.startsWith('data:') || url.startsWith('blob:')) return url;
  const separator = url.includes('?') ? '&' : '?';
  return `${url}${separator}${param}`;
};

export const clearCredentials = (): void => {
  sessionToken = '';
  mediaToken = '';
  mediaExpiresAt = 0;
  credentialsRequired = false;
  write(SESSION_KEY, '');
  write(MEDIA_KEY, '');
  write(MEDIA_EXPIRY_KEY, '');
  notify();
};

export const subscribeCredentials = (listener: () => void): (() => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};
