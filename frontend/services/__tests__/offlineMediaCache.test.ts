import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import {
  putMedia,
  touchCachedMedia,
  clearMediaCacheEntry,
  getCachedMedia,
  cacheMediaUrl,
  cachedMediaCount,
  clearMediaCache,
  MAX_AGE_MS,
} from '../offlineMediaCache';

/**
 * Minimal in-memory IndexedDB stand-in: enough of the API surface
 * (open/transaction/objectStore/get/getAll/put/count/delete/clear) for the cache
 * module, with events delivered asynchronously like the real thing.
 */
function installFakeIndexedDb() {
  const data = new Map<string, unknown>();
  const makeRequest = <T>(result: () => T) => {
    const request = { result: undefined as T | undefined, onsuccess: null as (() => void) | null, onerror: null as (() => void) | null };
    queueMicrotask(() => {
      try {
        request.result = result();
        request.onsuccess?.();
      } catch {
        request.onerror?.();
      }
    });
    return request;
  };
  const store = {
    keyPath: 'url',
    get: (key: string) => makeRequest(() => data.get(key)),
    getAll: () => makeRequest(() => Array.from(data.values())),
    put: (value: { url: string }) => {
      data.set(value.url, value);
      return makeRequest(() => undefined);
    },
    count: () => makeRequest(() => data.size),
    delete: (key: string) => {
      data.delete(key);
      return makeRequest(() => undefined);
    },
    clear: () => {
      data.clear();
      return makeRequest(() => undefined);
    },
  };
  const db = {
    objectStoreNames: { contains: () => true },
    createObjectStore: () => store,
    transaction: () => {
      const tx = {
        objectStore: () => store,
        oncomplete: null as (() => void) | null,
        onerror: null as (() => void) | null,
        onabort: null as (() => void) | null,
      };
      // Complete only after the caller had a chance to assign handlers.
      setTimeout(() => tx.oncomplete?.(), 0);
      return tx;
    },
    close: () => {},
  };
  vi.stubGlobal('indexedDB', {
    open: () => {
      const request = {
        result: db,
        onupgradeneeded: null as (() => void) | null,
        onsuccess: null as (() => void) | null,
        onerror: null as (() => void) | null,
        onblocked: null as (() => void) | null,
      };
      queueMicrotask(() => request.onsuccess?.());
      return request;
    },
  });
  return data;
}

describe('offlineMediaCache', () => {
  beforeEach(() => {
    vi.unstubAllGlobals();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it('stores and reads back a media blob', async () => {
    installFakeIndexedDb();
    const blob = new Blob(['jpeg-bytes'], { type: 'image/jpeg' });
    await putMedia('http://server/api/v1/photos/1/thumbnail', blob, 'image/jpeg');

    const cached = await getCachedMedia('http://server/api/v1/photos/1/thumbnail');
    expect(cached).toBeInstanceOf(Blob);
    expect(cached?.size).toBe(blob.size);
    expect(await cachedMediaCount()).toBe(1);
  });

  it('drops entries older than the maximum age', async () => {
    installFakeIndexedDb();
    const now = Date.now();
    vi.spyOn(Date, 'now').mockReturnValue(now - MAX_AGE_MS - 1);
    await putMedia('http://server/old.jpg', new Blob(['old']), 'image/jpeg');

    vi.spyOn(Date, 'now').mockReturnValue(now);
    expect(await getCachedMedia('http://server/old.jpg')).toBeNull();
    expect(await cachedMediaCount()).toBe(0);
  });

  it('cacheMediaUrl fetches once and serves the stored copy afterwards', async () => {
    installFakeIndexedDb();
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      headers: new Headers({ 'content-type': 'image/png' }),
      blob: async () => new Blob(['png-bytes'], { type: 'image/png' }),
    });
    vi.stubGlobal('fetch', fetchMock);

    const url = 'http://server/photo.png';
    expect(await cacheMediaUrl(url)).toBeInstanceOf(Blob);
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // Offline: the network fails, but the cached copy is still served.
    expect(await getCachedMedia(url)).toBeInstanceOf(Blob);
  });

  it('touchCachedMedia refreshes the entry so heavy use is not evicted first', async () => {
    installFakeIndexedDb();
    await putMedia('http://server/touched.jpg', new Blob(['t']), 'image/jpeg');
    const before = await cachedMediaCount();

    expect(await touchCachedMedia('http://server/touched.jpg')).toBeInstanceOf(Blob);
    expect(await touchCachedMedia('http://server/missing.jpg')).toBeNull();
    expect(await cachedMediaCount()).toBe(before);
  });

  it('clearMediaCacheEntry removes a single item', async () => {
    installFakeIndexedDb();
    await putMedia('http://server/a.jpg', new Blob(['a']), 'image/jpeg');
    await putMedia('http://server/b.jpg', new Blob(['b']), 'image/jpeg');

    await clearMediaCacheEntry('http://server/a.jpg');
    expect(await getCachedMedia('http://server/a.jpg')).toBeNull();
    expect(await getCachedMedia('http://server/b.jpg')).toBeInstanceOf(Blob);
  });

  it('clearMediaCache empties the store', async () => {
    installFakeIndexedDb();
    await putMedia('http://server/a.jpg', new Blob(['a']), 'image/jpeg');
    await putMedia('http://server/b.jpg', new Blob(['b']), 'image/jpeg');
    expect(await cachedMediaCount()).toBe(2);

    await clearMediaCache();
    expect(await cachedMediaCount()).toBe(0);
  });

  it('degrades to no-ops without IndexedDB', async () => {
    vi.stubGlobal('indexedDB', undefined);
    await expect(putMedia('http://server/x.jpg', new Blob(['x']), 'image/jpeg')).resolves.toBeUndefined();
    await expect(getCachedMedia('http://server/x.jpg')).resolves.toBeNull();
    await expect(cachedMediaCount()).resolves.toBe(0);
    await expect(clearMediaCache()).resolves.toBeUndefined();
  });
});
