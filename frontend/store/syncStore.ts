import { create } from 'zustand';

export interface SyncStatus {
  is_scanning: boolean;
  total_files: number;
  processed_files: number;
  progress: number;
}

/**
 * Shape returned by `/api/v1/utilities/diagnostics` under `sync_status`.
 * The backend reports worker counters, not the UI-facing scan fields.
 */
export interface RawSyncStatus {
  is_scanning?: boolean;
  total_files?: number;
  processed_files?: number;
  progress?: number;
  is_running?: boolean;
  is_processing?: boolean;
  queue_size?: number;
  processed_count?: number;
  failed_count?: number;
}

interface SyncState {
  syncStatus: SyncStatus;
  setSyncStatus: (status: SyncStatus) => void;
}

const DEFAULT_STATUS: SyncStatus = {
  is_scanning: false,
  total_files: 0,
  processed_files: 0,
  progress: 0,
};

/**
 * normalizeSyncStatus - Maps the diagnostics/SSE payload onto the UI-facing
 * `SyncStatus` shape. Accepts an already-normalized payload unchanged so the
 * SSE `status` event (which uses the UI shape) keeps working.
 */
export function normalizeSyncStatus(raw: RawSyncStatus | null | undefined): SyncStatus {
  if (!raw) return DEFAULT_STATUS;

  if (typeof raw.is_scanning === 'boolean') {
    return {
      is_scanning: raw.is_scanning,
      total_files: raw.total_files ?? 0,
      processed_files: raw.processed_files ?? 0,
      progress: typeof raw.progress === 'number' ? raw.progress : 0,
    };
  }

  const processed = raw.processed_count ?? 0;
  const queued = raw.queue_size ?? 0;
  const total = processed + queued;
  const isScanning = Boolean(raw.is_processing) || queued > 0;

  return {
    is_scanning: isScanning,
    total_files: total,
    processed_files: processed,
    progress: total > 0
      ? Math.min(100, Math.round((processed / total) * 100))
      : (isScanning ? 0 : 100),
  };
}

/**
 * useSyncStore - Hook managing sync store.
 */
export const useSyncStore = create<SyncState>((set) => ({
  syncStatus: DEFAULT_STATUS,
  setSyncStatus: (status) => set({ syncStatus: status }),
}));
