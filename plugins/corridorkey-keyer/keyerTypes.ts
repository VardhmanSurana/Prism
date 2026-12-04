/**
 * Types shared between the CorridorKey plugin panel and the NLE store.
 * These mirror the backend DTOs in `backend_rust/src/services/corridorkey.rs`.
 */
import type { ClipKeyer, KeyerScreenColor } from '@/types/nle';

export type { ClipKeyer, KeyerScreenColor } from '@/types/nle';

export interface KeyerRuntime {
  platformSupported: boolean;
  installed: boolean;
  uvAvailable: boolean;
  engineDir?: string;
  torchBackend?: string;
  detail?: string;
}

export type KeyerJobStatus = 'queued' | 'processing' | 'ready' | 'error' | 'cancelled';

export interface KeyerJob {
  id: string;
  kind: 'install' | 'key';
  status: KeyerJobStatus;
  stage: string;
  /** 0-100. */
  progress: number;
  error?: string;
  keyer?: ClipKeyer;
  runtime?: KeyerRuntime;
}

export interface KeyerRequest {
  sourcePath: string;
  inPoint: number;
  outPoint: number;
  fps: number;
  screenColor: KeyerScreenColor;
  despill: number;
  despeckle: boolean;
  despeckleSize: number;
  refinerScale: number;
}
