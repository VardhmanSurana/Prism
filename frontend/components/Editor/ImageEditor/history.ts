/**
 * history.ts
 * Types and utilities for tracking edit history undo/redo stack and non-destructive timeline.
 */

import { Adjustments } from './filterEngine';
import type { Annotation } from '@plugins/retouch-metadata/AnnotationsPanel/types';

export type HistoryActionType = string;

export interface HistoryEntry {
  id: string;
  type: HistoryActionType;
  description: string;
  value?: any;
  imageSrc: string;
  adjustments: Adjustments;
  customVariables?: Record<string, any>;
  rotation: number;
  flipH: boolean;
  flipV: boolean;
  straightenAngle: number;
  annotations?: Annotation[];
  hidden?: boolean;
  isSnapshot?: boolean;
  toolId?: string;
  propertyKey?: string;
}

export const MAX_IMAGE_HISTORY_ENTRIES = 30;

/**
 * serializeHistory - Converts the in-memory stack into the JSON shape stored by
 * `PUT /api/v1/photos/:id/history`.
 *
 * `imageSrc` is dropped on purpose: it is either a `blob:` URL that dies with
 * the session or a URL that the client can rebuild from the photo id. Keeping
 * it would store dead references and change the payload on every open.
 */
export function serializeHistory(history: HistoryEntry[], currentIndex: number): StoredHistoryPayload {
  return {
    history: history.map(({ imageSrc: _imageSrc, ...entry }) => entry),
    current_index: Math.max(0, Math.min(currentIndex, history.length - 1)),
  };
}

export interface StoredHistoryPayload {
  history: Array<Omit<HistoryEntry, 'imageSrc'>>;
  current_index: number;
}

/**
 * deserializeHistory - Rebuilds a usable stack from a stored payload.
 *
 * Every entry gets the caller's live `imageSrc` and safe defaults, so a payload
 * written by an older build (or a peer) can never crash the editor. Returns
 * `null` when there is nothing usable to restore.
 */
export function deserializeHistory(
  payload: unknown,
  imageSrc: string
): { history: HistoryEntry[]; currentIndex: number } | null {
  if (!payload || typeof payload !== 'object') return null;
  const record = payload as { history?: unknown; current_index?: unknown };
  if (!Array.isArray(record.history) || record.history.length === 0) return null;

  const history = record.history
    .filter((entry): entry is Record<string, any> => !!entry && typeof entry === 'object')
    .map((entry, index) => ({
      ...entry,
      id: typeof entry.id === 'string' && entry.id ? entry.id : `restored-${index}`,
      type: typeof entry.type === 'string' ? entry.type : 'restored',
      description: typeof entry.description === 'string' ? entry.description : '',
      imageSrc,
      adjustments:
        entry.adjustments && typeof entry.adjustments === 'object' ? entry.adjustments : {},
      rotation: Number(entry.rotation) || 0,
      flipH: entry.flipH === true,
      flipV: entry.flipV === true,
      straightenAngle: Number(entry.straightenAngle) || 0,
      annotations: Array.isArray(entry.annotations) ? entry.annotations : [],
    })) as HistoryEntry[];

  if (history.length === 0) return null;

  const rawIndex = Number(record.current_index);
  const currentIndex = Number.isFinite(rawIndex)
    ? Math.min(Math.max(0, Math.round(rawIndex)), history.length - 1)
    : history.length - 1;
  return { history, currentIndex };
}

export function appendBoundedHistory(
  history: HistoryEntry[],
  currentHistoryIndex: number,
  entry: HistoryEntry,
  maxEntries = MAX_IMAGE_HISTORY_ENTRIES
): { history: HistoryEntry[]; currentHistoryIndex: number; evicted: HistoryEntry[] } {
  const retained = history.slice(0, currentHistoryIndex + 1);
  const discardedRedo = history.slice(currentHistoryIndex + 1);
  const next = [...retained, entry];
  const overflow = Math.max(0, next.length - maxEntries);
  return {
    history: next.slice(overflow),
    currentHistoryIndex: next.length - 1 - overflow,
    evicted: [...discardedRedo, ...next.slice(0, overflow)],
  };
}

/**
 * createHistoryEntry - Performs create history entry.
 */
export function createHistoryEntry(
  type: HistoryActionType,
  description: string,
  imageSrc: string,
  adjustments: Adjustments,
  rotation: number,
  flipH: boolean,
  flipV: boolean,
  straightenAngle: number,
  value?: any,
  annotations?: Annotation[],
  options?: {
    customVariables?: Record<string, any>;
    hidden?: boolean;
    isSnapshot?: boolean;
    toolId?: string;
    propertyKey?: string;
  }
): HistoryEntry {
  return {
    id: `${Date.now()}-${Math.random().toString(36).substr(2, 9)}`,
    type,
    description,
    value,
    imageSrc,
    adjustments: { ...adjustments },
    customVariables: options?.customVariables ? { ...options.customVariables } : {},
    rotation,
    flipH,
    flipV,
    straightenAngle,
    annotations: annotations ? [...annotations] : [],
    hidden: options?.hidden ?? false,
    isSnapshot: options?.isSnapshot ?? false,
    toolId: options?.toolId,
    propertyKey: options?.propertyKey,
  };
}
