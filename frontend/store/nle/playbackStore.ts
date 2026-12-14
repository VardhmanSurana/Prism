import type { StateCreator } from 'zustand';
import type { NLEStore } from './types';

export interface PlaybackSlice {
  isPlaying: boolean;
  playheadPosition: number;

  play: () => void;
  pause: () => void;
  seek: (time: number) => void;
}

/**
 * createPlaybackSlice - Creates the playback state slice.
 */
export const createPlaybackSlice: StateCreator<NLEStore, [], [], PlaybackSlice> = (set) => ({
  isPlaying: false,
  playheadPosition: 0,

  play: () => set({ isPlaying: true }),
  pause: () => set({ isPlaying: false }),
  seek: (time) => set({ playheadPosition: Number.isFinite(time) ? Math.max(0, time) : 0 }),
});
