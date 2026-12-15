/**
 * Offline media cache for the mobile client.
 *
 * Every media URL that loaded once is kept as a Blob in IndexedDB, so a photo
 * or thumbnail that was seen while connected still renders when the server is
 * unreachable (airplane mode, out of Wi-Fi range). Entries expire after
 * {@link MAX_AGE_MS} and the cache is capped at {@link MAX_ENTRIES} items
 * (least recently used evicted first), because phone storage is the scarce
 * resource, not bandwidth.
 *
 * Every operation degrades to a no-op when IndexedDB is unavailable (private
 * windows, older WebViews): the app then simply behaves as it did before.
 */

const DB_NAME = 'prism-offline-cache';
const DB_VERSION = 1;
const STORE = 'media';

export const MAX_ENTRIES = 200;
export const MAX_AGE_MS = 7 * 24 * 60 * 60 * 1000;

interface CachedMedia {
  url: string;
  blob: Blob;
  contentType: string;
  cachedAt: number;
}

const openDb = (): Promise<IDBDatabase | null> =>
  new Promise((resolve) => {
    if (typeof indexedDB === 'undefined') {
      resolve(null);
      return;
    }
    try {
      const request = indexedDB.open(DB_NAME, DB_VERSION);
      request.onupgradeneeded = () => {
        const db = request.result;
        if (!db.objectStoreNames.contains(STORE)) db.createObjectStore(STORE, { keyPath: 'url' });
      };
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => resolve(null);
      request.onblocked = () => resolve(null);
    } catch {
      resolve(null);
    }
  });

const requestResult = <T>(request: IDBRequest<T>): Promise<T | null> =>
  new Promise((resolve) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => resolve(null);
  });

const withStore = async <T>(
  mode: IDBTransactionMode,
  work: (store: IDBObjectStore) => Promise<T>
): Promise<T | null> => {
  const db = await openDb();
  if (!db) return null;
  try {
    const tx = db.transaction(STORE, mode);
    const result = await work(tx.objectStore(STORE));
    await new Promise<void>((resolve) => {
      tx.oncomplete = () => resolve();
      tx.onerror = () => resolve();
      tx.onabort = () => resolve();
    });
    return result;
  } catch {
    return null;
  } finally {
    db.close();
  }
};

const allEntries = (store: IDBObjectStore): Promise<CachedMedia[]> =>
  requestResult(store.getAll() as IDBRequest<CachedMedia[]>).then((rows) => rows ?? []);

const entryByUrl = (store: IDBObjectStore, url: string): Promise<CachedMedia | null> =>
  requestResult(store.get(url) as IDBRequest<CachedMedia | undefined>).then((entry) => entry ?? null);


/** Drop expired entries, then the least recently cached ones above the cap. */
const prune = async (store: IDBObjectStore, incoming = 1): Promise<void> => {
  const now = Date.now();
  const entries = await allEntries(store);
  const expired = entries.filter((entry) => now - entry.cachedAt > MAX_AGE_MS);
  for (const entry of expired) store.delete(entry.url);
  const fresh = entries
    .filter((entry) => now - entry.cachedAt <= MAX_AGE_MS)
    .sort((a, b) => a.cachedAt - b.cachedAt);
  const excess = fresh.length + incoming - MAX_ENTRIES;
  for (let i = 0; i < excess; i++) store.delete(fresh[i].url);
};

/** Store a media response for later offline use. */
export async function putMedia(url: string, blob: Blob, contentType: string): Promise<void> {
  await withStore('readwrite', async (store) => {
    await prune(store, 1);
    store.put({ url, blob, contentType, cachedAt: Date.now() } satisfies CachedMedia);
  });
}

/** Fetch and cache a media URL; resolves to the Blob, or null if it failed. */
export async function cacheMediaUrl(url: string): Promise<Blob | null> {
  try {
    const response = await fetch(url);
    if (!response.ok) return null;
    const blob = await response.blob();
    await putMedia(url, blob, response.headers.get('content-type') || blob.type);
    return blob;
  } catch {
    return null;
  }
}

/** The cached Blob for a URL, if it is still fresh. */
export async function getCachedMedia(url: string): Promise<Blob | null> {
  const entry = await withStore('readonly', (store) => entryByUrl(store, url));
  if (!entry) return null;
  if (Date.now() - entry.cachedAt > MAX_AGE_MS) {
    await withStore('readwrite', async (store) => {
      store.delete(url);
    });
    return null;
  }
  return entry.blob;
}

/** Like {@link getCachedMedia}, but stores the entry again so the LRU cap keeps it. */
export async function touchCachedMedia(url: string): Promise<Blob | null> {
  const entry = await withStore('readwrite', async (store) => {
    const found = await entryByUrl(store, url);
    if (found) store.put({ ...found, cachedAt: Date.now() } satisfies CachedMedia);
    return found;
  });
  if (!entry) return null;
  if (Date.now() - entry.cachedAt > MAX_AGE_MS) {
    await clearMediaCacheEntry(url);
    return null;
  }
  return entry.blob;
}

/** Remove a single cached item. */
export async function clearMediaCacheEntry(url: string): Promise<void> {
  await withStore('readwrite', async (store) => {
    store.delete(url);
  });
}

/** Number of cached items (drives `cachedPhotoCount` in the mobile store). */
export async function cachedMediaCount(): Promise<number> {
  const count = await withStore('readonly', (store) =>
    requestResult(store.count() as IDBRequest<number>)
  );
  return count ?? 0;
}

/** Remove everything (used when the user disables the cache or clears data). */
export async function clearMediaCache(): Promise<void> {
  await withStore('readwrite', async (store) => {
    store.clear();
  });
}
