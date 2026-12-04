/// <reference types="vite/client" />
import { withMediaToken } from './services/authTokens';

/**
 * Re-exported so a component building a server URL by hand can attach the media
 * credential from the same import it already uses for `API_BASE`.
 */
export { withMediaToken };

const DEFAULT_API_BASE = 'http://127.0.0.1:8269';

/**
 * getApiBase - Retrieves get api base.
 */
export const getApiBase = (): string => {
  if (typeof window !== 'undefined' && typeof window.localStorage !== 'undefined' && typeof window.localStorage.getItem === 'function') {
    try {
      const saved = localStorage.getItem('prism_server_url');
      if (saved && saved.trim().length > 0) {
        return saved.trim().replace(/\/+$/, '');
      }
    } catch {
      // Ignore localStorage access issues in tests/sandboxes
    }
  }
  if (typeof window !== 'undefined' && window.location && window.location.hostname) {
    const { hostname, protocol, port, origin } = window.location;
    if (
      hostname !== 'localhost' &&
      hostname !== '127.0.0.1' &&
      hostname !== '::1' &&
      hostname !== '[::1]' &&
      hostname !== ''
    ) {
      if (port === '8269') {
        return (origin || `${protocol || 'http:'}//${hostname}:8269`).replace(/\/+$/, '');
      }
      return `${protocol || 'http:'}//${hostname}:8269`;
    }
  }
  return (import.meta.env.VITE_API_BASE as string) || DEFAULT_API_BASE;
};

/**
 * setApiBase - Performs set api base.
 */
export const setApiBase = (url: string): void => {
  if (typeof window !== 'undefined' && typeof window.localStorage !== 'undefined' && typeof window.localStorage.setItem === 'function') {
    try {
      const cleaned = url.trim().replace(/\/+$/, '');
      localStorage.setItem('prism_server_url', cleaned);
    } catch {
      // Ignore localStorage write issues in tests/sandboxes
    }
  }
};

export const API_BASE: string = new Proxy(new String('') as any, {
  get(_target, prop) {
    const current = getApiBase();
    if (prop === Symbol.toPrimitive || prop === 'toString' || prop === 'valueOf') {
      return () => current;
    }
    const val = (current as any)[prop];
    if (typeof val === 'function') {
      return val.bind(current);
    }
    return val;
  },
});


/**
 * resolveUrl - Performs resolve url.
 */
export const resolveUrl = (url: string) => {
  if (!url) return '';
  const currentBase = getApiBase();
  if (url.startsWith('data:') || url.startsWith('blob:')) return url;
  if (url.startsWith('/sample_images/') || url.startsWith('sample_images/')) {
    return url.startsWith('/') ? url : `/${url}`;
  }
  if (url.startsWith('http://') || url.startsWith('https://')) {
    // An absolute URL may be someone else's host (map tiles, plugin assets), so
    // only one matching our own server gets the media credential.
    return url.startsWith(currentBase) ? withMediaToken(url) : url;
  }
  const [base, query] = url.split('?');
  let resolvedBase = base;

  if (base.startsWith('/thumbnails/') || base.startsWith('/uploads/') || base.startsWith('/crop_face/') || base.startsWith('/api/v1/')) {
    resolvedBase = `${currentBase}${base}`;
  } else if (base.startsWith('thumbnails/') || base.startsWith('uploads/') || base.startsWith('crop_face/') || base.startsWith('api/v1/')) {
    resolvedBase = `${currentBase}/${base}`;
  } else if (base.startsWith('upload_')) {
    resolvedBase = `${currentBase}/uploads/${base}`;
  } else if (base.startsWith('local://')) {
    const path = base.replace('local://', '');
    resolvedBase = `${currentBase}/local?path=${encodeURIComponent(path)}`;
  } else if (base.startsWith('transcode://')) {
    const path = base.replace('transcode://', '');
    resolvedBase = `${currentBase}/transcode?path=${encodeURIComponent(path)}`;
  } else if (base.startsWith('hls://')) {
    const path = base.replace('hls://', '');
    resolvedBase = `${currentBase}/hls/playlist?path=${encodeURIComponent(path)}`;
  } else if (base.startsWith('/') || base.match(/^[a-zA-Z]:\\/)) {
    resolvedBase = `${currentBase}/local?path=${encodeURIComponent(base)}`;
  }

  const resolved = query
    ? `${resolvedBase}${resolvedBase.includes('?') ? '&' : '?'}${query}`
    : resolvedBase;
  // Only URLs that are actually Prism's need the credential attached.
  return resolved.startsWith(currentBase) ? withMediaToken(resolved) : resolved;
};

/**
 * Resolve a Photo object's display URL.
 * Many explore-API endpoints return raw Photo rows where `url` is null.
 * This helper falls back to the thumbnail endpoint using uuid or id.
 * @param size - Optional thumbnail size (default 400, max 2048)
 */
export const photoSrc = (photo: { url?: string | null; uuid?: string; id?: string | number }, size?: number): string => {
  if (photo.url && photo.url.trim().length > 0) {
    const resolved = resolveUrl(photo.url);
    if (size && size > 400) {
      const separator = resolved.includes('?') ? '&' : '?';
      return `${resolved}${separator}size=${size}`;
    }
    return resolved;
  }
  const key = photo.uuid || photo.id;
  if (!key) return '';
  const sizeParam = size && size > 400 ? `?size=${size}` : '';
  return withMediaToken(`${getApiBase()}/api/v1/photos/${key}/thumbnail${sizeParam}`);
};
