/**
 * Backup upload transport for the mobile client.
 *
 * Two paths, because they have different durability guarantees:
 *
 * - In the browser/WebView, {@link uploadWithProgress} uses XMLHttpRequest: it is
 *   the only web API that reports *upload* progress (fetch can only report the
 *   response). It attaches the session bearer token and API key, and only for
 *   our own server (see `shouldAttachCredentials`).
 * - Inside the Tauri shell, {@link uploadFromPath} goes through
 *   `@tauri-apps/plugin-upload`, which performs the request in native Rust, so an
 *   upload keeps running while the Android WebView is suspended or the app is in
 *   the background.
 */

import { getSessionToken, shouldAttachCredentials } from './authTokens';

/** Resolve an HTTP status for `POST file` to `url`, reporting 0-100 progress. */
export function uploadWithProgress(
  url: string,
  file: File,
  onProgress: (percent: number) => void
): Promise<number> {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open('POST', url);

    if (shouldAttachCredentials()) {
      const session = getSessionToken();
      if (session) xhr.setRequestHeader('Authorization', `Bearer ${session}`);
      const apiKey =
        typeof localStorage !== 'undefined' ? localStorage.getItem('prism_api_key') : null;
      if (apiKey) xhr.setRequestHeader('X-API-Key', apiKey);
    }
    if (file.type) xhr.setRequestHeader('Content-Type', file.type);

    xhr.upload.onprogress = (event) => {
      if (event.lengthComputable && event.total > 0) {
        onProgress(Math.round((event.loaded / event.total) * 100));
      }
    };
    xhr.onload = () => resolve(xhr.status);
    xhr.onerror = () => reject(new Error('Network error during upload'));
    xhr.onabort = () => reject(new Error('Upload aborted'));

    xhr.send(file);
  });
}

/**
 * Upload a file that already exists on disk through the native Tauri transport.
 * Throws when the plugin is unavailable (plain browser build) or the request
 * fails; the caller decides whether to fall back to {@link uploadWithProgress}.
 */
export async function uploadFromPath(
  url: string,
  filePath: string,
  headers: Record<string, string>,
  onProgress?: (percent: number) => void
): Promise<void> {
  const { upload } = await import('@tauri-apps/plugin-upload');
  await upload(
    url,
    filePath,
    onProgress
      ? ({ progressTotal, total }) => {
          if (total > 0) onProgress(Math.round((progressTotal / total) * 100));
        }
      : undefined,
    new Map(Object.entries(headers))
  );
}
