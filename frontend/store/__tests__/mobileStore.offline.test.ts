import { describe, it, expect, beforeEach, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  clearMediaCache: vi.fn(),
  cachedMediaCount: vi.fn(),
}));

vi.mock('../../services/offlineMediaCache', () => ({
  clearMediaCache: mocks.clearMediaCache,
  cachedMediaCount: mocks.cachedMediaCount,
}));

import { useMobileStore } from '../mobileStore';

describe('mobileStore offline cache switch', () => {
  beforeEach(() => {
    localStorage.clear();
    mocks.clearMediaCache.mockReset().mockResolvedValue(undefined);
    mocks.cachedMediaCount.mockReset().mockResolvedValue(0);
    useMobileStore.setState({ offlineCacheEnabled: true, cachedPhotoCount: 0 });
  });

  it('keeps the cache when offline caching stays enabled', () => {
    useMobileStore.getState().setOfflineCacheEnabled(true);
    expect(mocks.clearMediaCache).not.toHaveBeenCalled();
  });

  it('clears the stored media and the count when offline caching is disabled', async () => {
    useMobileStore.setState({ cachedPhotoCount: 7 });

    useMobileStore.getState().setOfflineCacheEnabled(false);

    expect(useMobileStore.getState().offlineCacheEnabled).toBe(false);
    await vi.waitFor(() => expect(mocks.clearMediaCache).toHaveBeenCalledTimes(1));
    await vi.waitFor(() => expect(useMobileStore.getState().cachedPhotoCount).toBe(0));
  });

  it('refreshCachedPhotoCount mirrors the number of cached items', async () => {
    mocks.cachedMediaCount.mockResolvedValue(3);
    await useMobileStore.getState().refreshCachedPhotoCount();
    expect(useMobileStore.getState().cachedPhotoCount).toBe(3);
  });
});
