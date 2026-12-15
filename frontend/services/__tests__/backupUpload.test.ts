import { describe, it, expect, beforeEach, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  shouldAttachCredentials: vi.fn(() => true),
  getSessionToken: vi.fn(() => 'session-token'),
}));

vi.mock('../authTokens', () => ({
  shouldAttachCredentials: mocks.shouldAttachCredentials,
  getSessionToken: mocks.getSessionToken,
}));

import { uploadWithProgress, uploadFromPath } from '../backupUpload';

class FakeXhr {
  static instances: FakeXhr[] = [];
  open = vi.fn();
  setRequestHeader = vi.fn();
  send = vi.fn();
  status = 0;
  upload: { onprogress: ((event: { lengthComputable: boolean; loaded: number; total: number }) => void) | null } = { onprogress: null };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onabort: (() => void) | null = null;
  constructor() {
    FakeXhr.instances.push(this);
  }
}

describe('backupUpload', () => {
  beforeEach(() => {
    FakeXhr.instances = [];
    localStorage.clear();
    vi.stubGlobal('XMLHttpRequest', FakeXhr as unknown as typeof XMLHttpRequest);
    mocks.shouldAttachCredentials.mockReturnValue(true);
    mocks.getSessionToken.mockReturnValue('session-token');
  });

  it('sends the file as the raw body with the session and API key headers', async () => {
    localStorage.setItem('prism_api_key', 'key-123');
    const file = new File(['bytes'], 'a.jpg', { type: 'image/jpeg' });
    const promise = uploadWithProgress('http://server/api/v1/photos/upload', file, () => {});

    const xhr = FakeXhr.instances[0];
    expect(xhr.open).toHaveBeenCalledWith('POST', 'http://server/api/v1/photos/upload');
    expect(xhr.setRequestHeader).toHaveBeenCalledWith('Authorization', 'Bearer session-token');
    expect(xhr.setRequestHeader).toHaveBeenCalledWith('X-API-Key', 'key-123');
    expect(xhr.setRequestHeader).toHaveBeenCalledWith('Content-Type', 'image/jpeg');
    // The backend reads the raw bytes (axum Bytes extractor), not multipart.
    expect(xhr.send).toHaveBeenCalledWith(file);

    xhr.status = 201;
    xhr.onload?.();
    await expect(promise).resolves.toBe(201);
  });

  it('reports upload progress as a percentage', async () => {
    const onProgress = vi.fn();
    const promise = uploadWithProgress('http://server/upload', new File(['x'], 'x.jpg'), onProgress);
    const xhr = FakeXhr.instances[0];

    xhr.upload.onprogress?.({ lengthComputable: true, loaded: 25, total: 100 });
    xhr.upload.onprogress?.({ lengthComputable: false, loaded: 1, total: 0 });

    expect(onProgress).toHaveBeenCalledTimes(1);
    expect(onProgress).toHaveBeenCalledWith(25);
    xhr.status = 200;
    xhr.onload?.();
    await promise;
  });

  it('omits credentials when the server does not need them, and rejects on network errors', async () => {
    mocks.shouldAttachCredentials.mockReturnValue(false);
    const promise = uploadWithProgress('http://other/upload', new File(['x'], 'x.jpg'), () => {});
    const xhr = FakeXhr.instances[0];

    expect(xhr.setRequestHeader).not.toHaveBeenCalledWith('Authorization', expect.anything());
    xhr.onerror?.();
    await expect(promise).rejects.toThrow('Network error during upload');
  });

  it('uploadFromPath forwards headers and progress to the native upload plugin', async () => {
    const upload = vi.fn(async (_url, _path, onProgress?: (p: { progressTotal: number; total: number }) => void) => {
      onProgress?.({ progressTotal: 50, total: 100 });
    });
    vi.doMock('@tauri-apps/plugin-upload', () => ({ upload }));

    const onProgress = vi.fn();
    await uploadFromPath('http://server/upload', '/tmp/a.jpg', { 'X-Key': 'v' }, onProgress);

    expect(upload).toHaveBeenCalledWith(
      'http://server/upload',
      '/tmp/a.jpg',
      expect.any(Function),
      new Map([['X-Key', 'v']])
    );
    expect(onProgress).toHaveBeenCalledWith(50);
  });
});
