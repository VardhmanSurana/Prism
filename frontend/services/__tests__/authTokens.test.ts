import { describe, it, expect, beforeEach } from 'vitest';
import {
  clearCredentials,
  getMediaToken,
  getSessionToken,
  hydrateFromStorage,
  mediaTokenNeedsRefresh,
  mediaTokenParam,
  setCredentialsRequired,
  setMediaToken,
  setSessionToken,
  shouldAttachCredentials,
  subscribeCredentials,
  withMediaToken,
} from '../authTokens';
import { getApiBase, photoSrc, resolveUrl } from '../../constants';

describe('authTokens', () => {
  beforeEach(() => {
    localStorage.clear();
    clearCredentials();
  });

  it('sends nothing until the server says this client needs a credential', () => {
    expect(shouldAttachCredentials()).toBe(false);
    expect(mediaTokenParam()).toBe('');
    expect(withMediaToken('http://127.0.0.1:8269/thumbnails/1.jpg')).toBe(
      'http://127.0.0.1:8269/thumbnails/1.jpg',
    );

    setCredentialsRequired(true);
    setMediaToken('abc123');
    expect(withMediaToken('http://127.0.0.1:8269/thumbnails/1.jpg')).toBe(
      'http://127.0.0.1:8269/thumbnails/1.jpg?auth_token=abc123',
    );
    // An existing query gets `&`, and a URL that already carries a token is left alone.
    expect(withMediaToken('http://127.0.0.1:8269/a?size=800')).toBe(
      'http://127.0.0.1:8269/a?size=800&auth_token=abc123',
    );
    expect(withMediaToken('http://127.0.0.1:8269/a?auth_token=abc123')).toBe(
      'http://127.0.0.1:8269/a?auth_token=abc123',
    );
  });

  it('keeps opaque schemes and other hosts untouched', () => {
    setCredentialsRequired(true);
    setMediaToken('abc123');
    expect(withMediaToken('blob:http://localhost/xyz')).toBe('blob:http://localhost/xyz');
    expect(withMediaToken('data:image/png;base64,AAA')).toBe('data:image/png;base64,AAA');
  });

  it('mirrors credentials into localStorage and re-reads them', () => {
    setSessionToken('session-token');
    setMediaToken('media-token', 4_000_000_000);

    expect(localStorage.getItem('prism_auth_token')).toBe('session-token');
    expect(localStorage.getItem('prism_auth_media_token')).toBe('media-token');

    clearCredentials();
    expect(getSessionToken()).toBe('');
    expect(getMediaToken()).toBe('');
    expect(localStorage.getItem('prism_auth_token')).toBeNull();

    // A reload hands the stored credentials back to a fresh module.
    localStorage.setItem('prism_auth_token', 'session-token');
    localStorage.setItem('prism_auth_media_token', 'media-token');
    hydrateFromStorage();
    expect(getSessionToken()).toBe('session-token');
    expect(getMediaToken()).toBe('media-token');
  });

  it('wants a new media token when the old one is nearly spent', () => {
    const soon = Math.floor(Date.now() / 1000) + 60;
    const later = Math.floor(Date.now() / 1000) + 20 * 24 * 60 * 60;
    expect(mediaTokenNeedsRefresh()).toBe(true);
    setMediaToken('m', later);
    expect(mediaTokenNeedsRefresh()).toBe(false);
    setMediaToken('m', soon);
    expect(mediaTokenNeedsRefresh()).toBe(true);
  });

  it('notifies subscribers so the gallery can re-render new URLs', () => {
    let calls = 0;
    const unsubscribe = subscribeCredentials(() => {
      calls += 1;
    });
    setMediaToken('m', 0);
    expect(calls).toBe(1);
    unsubscribe();
    setMediaToken('m2', 0);
    expect(calls).toBe(1);
  });
});

describe('constants build credentialed media URLs', () => {
  beforeEach(() => {
    localStorage.clear();
    clearCredentials();
  });

  it('signs server paths through resolveUrl and photoSrc', () => {
    setCredentialsRequired(true);
    setMediaToken('tok');

    expect(resolveUrl('/thumbnails/3.jpg')).toBe(`${getApiBase()}/thumbnails/3.jpg?auth_token=tok`);
    expect(resolveUrl('local:///pictures/a.jpg')).toContain('auth_token=tok');
    expect(resolveUrl(`${getApiBase()}/api/v1/photos/9/thumbnail`)).toContain('auth_token=tok');
    expect(photoSrc({ uuid: 'u1' })).toBe(`${getApiBase()}/api/v1/photos/u1/thumbnail?auth_token=tok`);

    // Someone else's host never sees the token.
    expect(resolveUrl('https://tile.openstreetmap.org/3/4/5.png')).toBe(
      'https://tile.openstreetmap.org/3/4/5.png',
    );
  });

  it('leaves URLs exactly as they were for a trusted local client', () => {
    setMediaToken('tok');
    expect(resolveUrl('/thumbnails/3.jpg')).toBe(`${getApiBase()}/thumbnails/3.jpg`);
    expect(photoSrc({ uuid: 'u1' })).toBe(`${getApiBase()}/api/v1/photos/u1/thumbnail`);
  });
});
