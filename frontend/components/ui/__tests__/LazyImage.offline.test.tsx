import { render, screen, fireEvent, act } from '@testing-library/react';
import { describe, it, expect, beforeEach, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  touchCachedMedia: vi.fn(),
  putMedia: vi.fn(),
}));

vi.mock('../../../services/offlineMediaCache', () => ({
  touchCachedMedia: mocks.touchCachedMedia,
  putMedia: mocks.putMedia,
}));

import { LazyImage } from '../LazyImage';

describe('LazyImage offline fallback', () => {
  beforeEach(() => {
    mocks.touchCachedMedia.mockReset().mockResolvedValue(null);
    mocks.putMedia.mockReset().mockResolvedValue(undefined);
    vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:cached-image');
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    // jsdom has no IntersectionObserver: report the image as visible at once.
    class ImmediateIntersectionObserver {
      private callback: IntersectionObserverCallback;
      constructor(callback: IntersectionObserverCallback) {
        this.callback = callback;
      }
      observe() {
        this.callback([{ isIntersecting: true } as IntersectionObserverEntry], this as never);
      }
      disconnect() {}
    }
    vi.stubGlobal('IntersectionObserver', ImmediateIntersectionObserver);
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: false }));
  });

  it('shows the load-error state when the network fails and nothing is cached', async () => {
    render(<LazyImage src="/api/v1/photos/1/thumbnail" alt="photo" className="w-full" />);
    const img = await screen.findByRole('img');
    await act(async () => {
      fireEvent.error(img);
    });
    expect(await screen.findByText(/load error/i)).toBeTruthy();
  });

  it('falls back to the cached blob when the network fails offline', async () => {
    const blob = new Blob(['cached'], { type: 'image/jpeg' });
    mocks.touchCachedMedia.mockResolvedValue(blob);

    render(<LazyImage src="/api/v1/photos/2/thumbnail" alt="photo" className="w-full" />);
    const img = await screen.findByRole('img');
    await act(async () => {
      fireEvent.error(img);
    });

    expect(mocks.touchCachedMedia).toHaveBeenCalledWith(expect.stringContaining('/api/v1/photos/2/thumbnail'));
    expect(URL.createObjectURL).toHaveBeenCalledWith(blob);
    expect(await screen.findByRole('img')).toHaveProperty('src', 'blob:cached-image');
  });
});
