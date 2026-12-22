import { describe, it, expect, beforeEach } from 'vitest';
import {
  ONBOARDING_STORAGE_KEY,
  markOnboardingCompleted,
  readLocalOnboardingCompleted,
  shouldShowOnboarding,
} from '../onboarding';

describe('onboarding completion', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it('shows the wizard when neither the server nor the browser has completed it', async () => {
    await expect(shouldShowOnboarding(async () => ({ completed: false }))).resolves.toBe(true);
    expect(readLocalOnboardingCompleted()).toBe(false);
  });

  it('does not show the wizard when the server says it is complete', async () => {
    await expect(shouldShowOnboarding(async () => ({ completed: true }))).resolves.toBe(false);
    expect(readLocalOnboardingCompleted()).toBe(true);
  });

  it('does not show the wizard when only this browser remembers completion', async () => {
    markOnboardingCompleted();
    await expect(shouldShowOnboarding(async () => ({ completed: false }))).resolves.toBe(false);
  });

  it('falls back to the local flag when the server cannot be reached', async () => {
    await expect(
      shouldShowOnboarding(async () => {
        throw new Error('offline');
      })
    ).resolves.toBe(true);

    localStorage.setItem(ONBOARDING_STORAGE_KEY, 'true');
    await expect(
      shouldShowOnboarding(async () => {
        throw new Error('offline');
      })
    ).resolves.toBe(false);
  });
});
