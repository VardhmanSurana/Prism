import { API_BASE } from '../constants';

export type BrowseResult = {
  paths: string[];
  resizeWidth?: number;
};

export type BrowseOptions = {
  title?: string;
  directoryOnly?: boolean;
  multiple?: boolean;
  allowedExtensions?: string[];
  resolve: (value: BrowseResult | null) => void;
};

let showBrowserCallback: ((options: BrowseOptions) => void) | null = null;

/**
 * registerBrowserCallback - Performs register browser callback.
 */
export const registerBrowserCallback = (callback: (options: BrowseOptions) => void) => {
  showBrowserCallback = callback;
};

/**
 * unregisterBrowserCallback - Performs unregister browser callback.
 */
export const unregisterBrowserCallback = () => {
  showBrowserCallback = null;
};

/**
 * openFileFolderBrowser - Performs open file folder browser.
 */
export async function openFileFolderBrowser(options: Omit<BrowseOptions, 'resolve'>): Promise<BrowseResult | null> {
  if (showBrowserCallback) {
    return new Promise<BrowseResult | null>((resolve) => {
      showBrowserCallback!({
        ...options,
        resolve,
      });
    });
  }
  
  console.warn('FileFolderBrowser dialog not mounted');
  return null;
}

// ─────────────────────────────────────────────────────────────────────────────
// Removable devices (USB sticks, SD cards, external drives)
// ─────────────────────────────────────────────────────────────────────────────

/** A mounted removable volume shown in the browser sidebar. */
export interface RemovableDevice {
  /** Stable identity for React keys — the mount path. */
  id: string;
  /** Volume label, e.g. `NewVolume`. */
  name: string;
  /** Absolute mount point used for navigation. */
  path: string;
  fstype: string | null;
  totalBytes: number;
  freeBytes: number;
}

/**
 * asString - Normalizes an unknown API field into a trimmed string.
 */
const asString = (value: unknown): string =>
  typeof value === 'string' ? value.trim() : '';

/**
 * asNumber - Normalizes an unknown API field into a finite non-negative number.
 */
const asNumber = (value: unknown): number =>
  typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : 0;

/**
 * removableDeviceUsedRatio - Returns the used fraction of a device as 0–1.
 */
export const removableDeviceUsedRatio = (device: RemovableDevice): number => {
  if (device.totalBytes <= 0) return 0;
  const used = (device.totalBytes - device.freeBytes) / device.totalBytes;
  return Math.min(1, Math.max(0, used));
};

/**
 * listRemovableDevices - Lists mounted removable volumes for the browser sidebar.
 * Resolves to an empty list when the backend is unreachable, so the section is hidden.
 */
export async function listRemovableDevices(): Promise<RemovableDevice[]> {
  try {
    const res = await fetch(`${API_BASE}/api/v1/utilities/removable-devices`);
    if (!res.ok) return [];

    const data: unknown = await res.json();
    const payload = (data ?? {}) as Record<string, unknown>;
    const entries: unknown[] = Array.isArray(data)
      ? data
      : Array.isArray(payload.devices)
        ? payload.devices
        : [];

    return entries
      .map((entry) => {
        const raw = (entry ?? {}) as Record<string, unknown>;
        return {
          id: asString(raw.id) || asString(raw.path),
          name: asString(raw.name) || 'Removable device',
          path: asString(raw.path),
          fstype: asString(raw.fstype) || null,
          totalBytes: asNumber(raw.total_bytes ?? raw.totalBytes),
          freeBytes: asNumber(raw.free_bytes ?? raw.freeBytes),
        };
      })
      .filter((device) => device.path.length > 0);
  } catch {
    return [];
  }
}
