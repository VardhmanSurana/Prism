import type { StateCreator } from 'zustand';
import type { HistorySnapshot, NLEStore } from './types';
import { findSelectedItem, MAX_HISTORY } from './helpers';
import { computeLinearDuration } from './timelineMath';

export interface HistorySlice {
  _past: HistorySnapshot[];
  _future: HistorySnapshot[];

  pushHistory: () => void;
  undo: () => void;
  redo: () => void;
  canUndo: () => boolean;
  canRedo: () => boolean;
}

function cloneSnapshot(snapshot: HistorySnapshot): HistorySnapshot {
  return JSON.parse(JSON.stringify(snapshot)) as HistorySnapshot;
}

/**
 * createHistorySlice - Creates the linear undo/redo history slice (`_past`/`_future` stacks).
 */
export const createHistorySlice: StateCreator<NLEStore, [], [], HistorySlice> = (set, get) => {
  const stepHistory = (direction: 'undo' | 'redo') => {
    const s = get();
    const source = direction === 'undo' ? s._past : s._future;
    if (source.length === 0) return;

    const target = cloneSnapshot(source[source.length - 1]);
    const current = cloneSnapshot({
      spine: s.spine,
      overlays: s.overlays,
      audio: s.audio,
    });
    const nextSource = source.slice(0, -1);
    const dest = direction === 'undo' ? s._future : s._past;
    const nextDest = [...dest, current].slice(-MAX_HISTORY);

    const nextSelected =
      s.selectedItem && findSelectedItem(target, s.selectedItem) ? s.selectedItem : null;

    set({
      _past: direction === 'undo' ? nextSource : nextDest,
      _future: direction === 'undo' ? nextDest : nextSource,
      spine: target.spine,
      overlays: target.overlays,
      audio: target.audio,
      duration: computeLinearDuration(target.spine, target.overlays, target.audio, s.projectFps),
      isDirty: true,
      selectedItem: nextSelected,
    });
  };

  return {
    _past: [],
    _future: [],

    pushHistory: () => {
      const s = get();
      const snapshot = cloneSnapshot({
        spine: s.spine,
        overlays: s.overlays,
        audio: s.audio,
      });
      const nextPast = [...s._past, snapshot].slice(-MAX_HISTORY);
      set({
        _past: nextPast,
        _future: [],
      });
    },

    undo: () => stepHistory('undo'),

    redo: () => stepHistory('redo'),

    canUndo: () => get()._past.length > 0,

    canRedo: () => get()._future.length > 0,
  };
};
