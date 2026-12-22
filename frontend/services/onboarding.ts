import { getApiBase } from '@/constants';

export const ONBOARDING_STORAGE_KEY = 'prism_onboarding_completed';

export interface OnboardingStatus {
  completed: boolean;
  storage_mode?: string | null;
  ai_profile?: string | null;
  preset?: string | null;
  thumb_quality?: string | null;
}

/** Read the wizard's completion flag from the server (shared across browsers). */
export async function fetchOnboardingStatus(): Promise<OnboardingStatus> {
  const res = await fetch(`${getApiBase()}/api/v1/settings/onboarding`);
  if (!res.ok) throw new Error(`Request failed (${res.status})`);
  return (await res.json()) as OnboardingStatus;
}

export function readLocalOnboardingCompleted(): boolean {
  if (typeof window === 'undefined' || typeof window.localStorage === 'undefined') return false;
  try {
    return !!window.localStorage.getItem(ONBOARDING_STORAGE_KEY);
  } catch {
    return false;
  }
}

export function markOnboardingCompleted(): void {
  if (typeof window === 'undefined' || typeof window.localStorage === 'undefined') return;
  try {
    window.localStorage.setItem(ONBOARDING_STORAGE_KEY, 'true');
  } catch {
    // Storage unavailable (private mode): the server flag still remembers.
  }
}

/**
 * Show the first-run wizard only when neither the server nor this browser has
 * recorded completion. The server flag lets a second browser or device skip it;
 * the localStorage flag keeps offline/older servers from showing it again.
 */
export async function shouldShowOnboarding(
  fetchStatus: () => Promise<OnboardingStatus> = fetchOnboardingStatus
): Promise<boolean> {
  const localDone = readLocalOnboardingCompleted();
  let serverDone = false;
  try {
    const status = await fetchStatus();
    serverDone = status.completed === true;
  } catch {
    // Unreachable or pre-onboarding-status server: fall back to the local flag.
  }
  if (serverDone) markOnboardingCompleted();
  return !localDone && !serverDone;
}
