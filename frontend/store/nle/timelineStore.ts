import type { StateCreator } from 'zustand';
import type { NLEStore } from './types';
import {
  DEFAULT_AUDIO_EQ,
  type AudioClip,
  type ClipAudioEQ,
  type ClipEffects,
  type ClipTransform,
  type MediaFitMode,
  type OverlayItem,
  type SpineClip,
  type Transition,
} from '@/types/nle';
import {
  clampSpineSpeed,
  computeLinearDuration,
  MIN_CLIP_SPAN_SEC,
  repackSpine,
  snapFrame,
} from './timelineMath';
import { nextAudioId, nextClipId } from './helpers';

export interface TimelineSlice {
  spine: SpineClip[];
  overlays: OverlayItem[];
  audio: AudioClip[];
  duration: number;

  // Spine actions
  addSpineClip: (clip: SpineClip, insertIndex?: number) => void;
  removeSpineClip: (clipId: string) => void;
  reorderSpineClip: (clipId: string, targetIndex: number) => void;
  splitSpineClip: (clipId: string, atTime: number) => void;
  trimSpineClip: (clipId: string, side: 'in' | 'out', newInOrOutSeconds: number) => void;
  setSpineClipSpeed: (clipId: string, speed: number) => void;
  setSpineClipFitMode: (clipId: string, fitMode: MediaFitMode) => void;
  addFreezeFrame: (clipId: string, atTime: number) => void;
  setSpineClipVolume: (clipId: string, volume: number) => void;
  setSpineClipMuted: (clipId: string, muted: boolean) => void;
  setSpineClipFadeIn: (clipId: string, duration: number) => void;
  setSpineClipFadeOut: (clipId: string, duration: number) => void;
  setSpineClipEQ: (clipId: string, eq: Partial<ClipAudioEQ>) => void;
  setSpineClipEffects: (clipId: string, effects: Partial<ClipEffects>) => void;
  setSpineClipTransform: (clipId: string, transform: Partial<ClipTransform>) => void;
  setSpineClipTransition: (clipId: string, transition: Transition | undefined) => void;

  // Overlay lane actions
  addOverlayItem: (item: OverlayItem) => void;
  updateOverlayItem: (id: string, patch: Partial<OverlayItem>) => void;
  moveOverlayItem: (id: string, newStartFrame: number) => void;
  trimOverlayItem: (id: string, side: 'in' | 'out', newFrame: number) => void;
  removeOverlayItem: (id: string) => void;

  // Audio lane actions
  addAudioClip: (clip: AudioClip) => void;
  moveAudioClip: (id: string, newStartFrame: number) => void;
  trimAudioClip: (
    id: string,
    side: 'in' | 'out',
    newStartFrame: number,
    newDurationFrames: number,
    newInPoint: number,
    newOutPoint: number,
  ) => void;
  removeAudioClip: (id: string) => void;
  setAudioClipVolume: (id: string, volume: number) => void;
  setAudioClipMuted: (id: string, muted: boolean) => void;
  setAudioClipFadeIn: (id: string, duration: number) => void;
  setAudioClipFadeOut: (id: string, duration: number) => void;
  setAudioClipEQ: (id: string, eq: Partial<ClipAudioEQ>) => void;

  detachAudio: (spineClipId: string) => void;
}

/**
 * createTimelineSlice - Creates the 3-lane linear timeline slice (`spine`, `overlays`, `audio`).
 */
export const createTimelineSlice: StateCreator<NLEStore, [], [], TimelineSlice> = (set, get) => {
  const mapSpineClip = (
    clipId: string,
    updater: (clip: SpineClip) => SpineClip,
    shouldRepack = false,
  ) => {
    set((s) => {
      let found = false;
      const mapped = s.spine.map((c) => {
        if (c.id !== clipId) return c;
        found = true;
        return updater(c);
      });
      if (!found) return {};
      const spine = shouldRepack ? repackSpine(mapped, s.projectFps) : mapped;
      return {
        spine,
        ...(shouldRepack
          ? { duration: computeLinearDuration(spine, s.overlays, s.audio, s.projectFps) }
          : {}),
        isDirty: true,
      };
    });
  };

  const mapAudioClip = (clipId: string, updater: (clip: AudioClip) => AudioClip) => {
    set((s) => {
      let found = false;
      const audio = s.audio.map((c) => {
        if (c.id !== clipId) return c;
        found = true;
        return updater(c);
      });
      if (!found) return {};
      return { audio, isDirty: true };
    });
  };

  return {
    spine: [],
    overlays: [],
    audio: [],
    duration: 0,

    // ---- Spine actions ----
    addSpineClip: (clip, insertIndex) => {
      get().pushHistory();
      set((s) => {
        const nextRaw = [...s.spine];
        if (typeof insertIndex === 'number' && Number.isFinite(insertIndex)) {
          const clampedIdx = Math.max(0, Math.min(nextRaw.length, Math.round(insertIndex)));
          nextRaw.splice(clampedIdx, 0, clip);
        } else {
          nextRaw.push(clip);
        }
        const spine = repackSpine(nextRaw, s.projectFps);
        return {
          spine,
          duration: computeLinearDuration(spine, s.overlays, s.audio, s.projectFps),
          isDirty: true,
        };
      });
    },

    removeSpineClip: (clipId) => {
      if (!get().spine.some((c) => c.id === clipId)) return;
      get().pushHistory();
      set((s) => {
        const filtered = s.spine.filter((c) => c.id !== clipId);
        const spine = repackSpine(filtered, s.projectFps);
        const clearSelection =
          s.selectedItem?.lane === 'spine' && s.selectedItem.id === clipId;
        return {
          spine,
          duration: computeLinearDuration(spine, s.overlays, s.audio, s.projectFps),
          isDirty: true,
          selectedItem: clearSelection ? null : s.selectedItem,
        };
      });
    },

    reorderSpineClip: (clipId, targetIndex) => {
      const current = get().spine;
      const sourceIdx = current.findIndex((c) => c.id === clipId);
      if (sourceIdx === -1) return;
      const clampedTarget = Math.max(0, Math.min(current.length - 1, Math.round(targetIndex)));
      if (clampedTarget === sourceIdx) return;

      get().pushHistory();
      set((s) => {
        const idx = s.spine.findIndex((c) => c.id === clipId);
        if (idx === -1) return {};
        const nextRaw = [...s.spine];
        const [moved] = nextRaw.splice(idx, 1);
        const dest = Math.max(0, Math.min(nextRaw.length, Math.round(targetIndex)));
        nextRaw.splice(dest, 0, moved);
        const spine = repackSpine(nextRaw, s.projectFps);
        return {
          spine,
          duration: computeLinearDuration(spine, s.overlays, s.audio, s.projectFps),
          isDirty: true,
        };
      });
    },

    splitSpineClip: (clipId, atTime) => {
      const s = get();
      const fps = s.projectFps > 0 ? s.projectFps : 30;
      const idx = s.spine.findIndex((c) => c.id === clipId);
      if (idx === -1) return;

      const clip = s.spine[idx];
      const splitFrame = Math.round(atTime * fps);
      const splitRelativeFrame = splitFrame - clip.startFrame;
      if (splitRelativeFrame <= 0 || splitRelativeFrame >= clip.durationFrames) return;

      get().pushHistory();

      let clip1: SpineClip;
      let clip2: SpineClip;

      if (clip.speed === 0) {
        clip1 = {
          ...clip,
          durationFrames: splitRelativeFrame,
          transition: undefined,
        };
        clip2 = {
          ...clip,
          id: nextClipId(),
          durationFrames: clip.durationFrames - splitRelativeFrame,
          transition: clip.transition,
        };
      } else {
        const effectiveSpeed = clampSpineSpeed(clip.speed);
        const splitSourceOffset = (splitRelativeFrame / fps) * effectiveSpeed;
        const splitSourcePoint = Math.min(clip.outPoint, clip.inPoint + splitSourceOffset);

        clip1 = {
          ...clip,
          outPoint: splitSourcePoint,
          transition: undefined,
        };
        clip2 = {
          ...clip,
          id: nextClipId(),
          inPoint: splitSourcePoint,
          outPoint: clip.outPoint,
          transition: clip.transition,
        };
      }

      const nextRaw = [...s.spine];
      nextRaw.splice(idx, 1, clip1, clip2);
      const spine = repackSpine(nextRaw, fps);
      set({
        spine,
        duration: computeLinearDuration(spine, s.overlays, s.audio, fps),
        isDirty: true,
      });
    },

    trimSpineClip: (clipId, side, newInOrOutSeconds) => {
      set((s) => {
        const fps = s.projectFps > 0 ? s.projectFps : 30;
        const clip = s.spine.find((c) => c.id === clipId);
        if (!clip || clip.speed === 0) return {};

        const minSpan = Math.min(MIN_CLIP_SPAN_SEC, Math.max(0.05, clip.sourceDuration));
        let nextIn = clip.inPoint;
        let nextOut = clip.outPoint;

        if (side === 'in') {
          const maxIn = Math.max(0, clip.outPoint - minSpan);
          nextIn = Math.max(0, Math.min(maxIn, newInOrOutSeconds));
        } else {
          const minOut = Math.min(clip.sourceDuration, clip.inPoint + minSpan);
          nextOut = Math.max(minOut, Math.min(clip.sourceDuration, newInOrOutSeconds));
        }

        const nextRaw = s.spine.map((c) =>
          c.id === clipId ? { ...c, inPoint: nextIn, outPoint: nextOut } : c,
        );
        const spine = repackSpine(nextRaw, fps);
        return {
          spine,
          duration: computeLinearDuration(spine, s.overlays, s.audio, fps),
          isDirty: true,
        };
      });
    },

    setSpineClipSpeed: (clipId, speed) => {
      const clamped = Math.max(0.25, Math.min(4.0, speed));
      mapSpineClip(clipId, (c) => ({ ...c, speed: clamped }), true);
    },

    setSpineClipFitMode: (clipId, fitMode) => {
      mapSpineClip(clipId, (c) => ({ ...c, fitMode }));
    },

    addFreezeFrame: (clipId, atTime) => {
      const s = get();
      const fps = s.projectFps > 0 ? s.projectFps : 30;
      const idx = s.spine.findIndex((c) => c.id === clipId);
      if (idx === -1) return;

      const clip = s.spine[idx];
      const splitFrame = Math.round(atTime * fps);
      const splitRelativeFrame = splitFrame - clip.startFrame;
      if (splitRelativeFrame <= 0 || splitRelativeFrame >= clip.durationFrames) return;

      get().pushHistory();

      const effectiveSpeed = clampSpineSpeed(clip.speed);
      const splitSourceOffset =
        effectiveSpeed === 0 ? 0 : (splitRelativeFrame / fps) * effectiveSpeed;
      const splitAt =
        effectiveSpeed === 0
          ? clip.inPoint
          : Math.min(clip.outPoint, clip.inPoint + splitSourceOffset);
      const freezeDurationFrames = Math.max(1, Math.round(2 * fps));

      const clip1: SpineClip =
        effectiveSpeed === 0
          ? {
              ...clip,
              durationFrames: splitRelativeFrame,
              transition: undefined,
            }
          : {
              ...clip,
              outPoint: splitAt,
              transition: undefined,
            };

      const freezeClip: SpineClip = {
        id: nextClipId(),
        mediaType: clip.mediaType,
        sourceId: clip.sourceId,
        sourcePath: clip.sourcePath,
        ...(clip.proxyPath ? { proxyPath: clip.proxyPath } : {}),
        sourceDuration: clip.sourceDuration,
        startFrame: 0,
        durationFrames: freezeDurationFrames,
        inPoint: splitAt,
        outPoint: splitAt,
        speed: 0,
        fitMode: clip.fitMode,
        volume: clip.volume,
        muted: true,
        fadeIn: 0,
        fadeOut: 0,
        effects: { ...clip.effects },
        transform: { ...clip.transform },
        ...(clip.keyer ? { keyer: { ...clip.keyer } } : {}),
      };

      const clip2: SpineClip =
        effectiveSpeed === 0
          ? {
              ...clip,
              id: nextClipId(),
              durationFrames: clip.durationFrames - splitRelativeFrame,
              transition: clip.transition,
            }
          : {
              ...clip,
              id: nextClipId(),
              inPoint: splitAt,
              outPoint: clip.outPoint,
              transition: clip.transition,
            };

      const nextRaw = [...s.spine];
      nextRaw.splice(idx, 1, clip1, freezeClip, clip2);
      const spine = repackSpine(nextRaw, fps);
      set({
        spine,
        duration: computeLinearDuration(spine, s.overlays, s.audio, fps),
        isDirty: true,
      });
    },

    setSpineClipVolume: (clipId, volume) => {
      mapSpineClip(clipId, (c) => ({ ...c, volume: Math.max(0, volume) }));
    },

    setSpineClipMuted: (clipId, muted) => {
      mapSpineClip(clipId, (c) => ({ ...c, muted }));
    },

    setSpineClipFadeIn: (clipId, fadeIn) => {
      mapSpineClip(clipId, (c) => ({ ...c, fadeIn: Math.max(0, fadeIn) }));
    },

    setSpineClipFadeOut: (clipId, fadeOut) => {
      mapSpineClip(clipId, (c) => ({ ...c, fadeOut: Math.max(0, fadeOut) }));
    },

    setSpineClipEQ: (clipId, eq) => {
      mapSpineClip(clipId, (c) => ({
        ...c,
        eq: { ...DEFAULT_AUDIO_EQ, ...c.eq, ...eq },
      }));
    },

    setSpineClipEffects: (clipId, effects) => {
      mapSpineClip(clipId, (c) => ({
        ...c,
        effects: { ...c.effects, ...effects },
      }));
    },

    setSpineClipTransform: (clipId, transform) => {
      mapSpineClip(clipId, (c) => ({
        ...c,
        transform: { ...c.transform, ...transform },
      }));
    },

    setSpineClipTransition: (clipId, transition) => {
      mapSpineClip(
        clipId,
        (c) => {
          if (!transition) {
            const { transition: _removed, ...rest } = c;
            return rest;
          }
          return { ...c, transition };
        },
        true,
      );
    },

    // ---- Overlay lane actions ----
    addOverlayItem: (item) => {
      get().pushHistory();
      set((s) => {
        const normalized: OverlayItem = {
          ...item,
          startFrame: Math.max(0, Math.round(item.startFrame)),
          durationFrames: Math.max(1, Math.round(item.durationFrames)),
        };
        const overlays = [...s.overlays, normalized];
        return {
          overlays,
          duration: computeLinearDuration(s.spine, overlays, s.audio, s.projectFps),
          isDirty: true,
        };
      });
    },

    updateOverlayItem: (id, patch) => {
      set((s) => {
        let found = false;
        const overlays = s.overlays.map((item) => {
          if (item.id !== id) return item;
          found = true;
          const next = { ...item, ...patch };
          next.startFrame = Math.max(0, Math.round(next.startFrame));
          next.durationFrames = Math.max(1, Math.round(next.durationFrames));
          return next;
        });
        if (!found) return {};
        return {
          overlays,
          duration: computeLinearDuration(s.spine, overlays, s.audio, s.projectFps),
          isDirty: true,
        };
      });
    },

    moveOverlayItem: (id, newStartFrame) => {
      set((s) => {
        if (!s.overlays.some((o) => o.id === id)) return {};
        const snapped = snapFrame(
          newStartFrame,
          s.spine,
          s.overlays,
          id,
          s.playheadPosition,
          s.projectFps,
          s.snapEnabled,
        );
        const overlays = s.overlays.map((item) =>
          item.id === id ? { ...item, startFrame: snapped } : item,
        );
        return {
          overlays,
          duration: computeLinearDuration(s.spine, overlays, s.audio, s.projectFps),
          isDirty: true,
        };
      });
    },

    trimOverlayItem: (id, side, newFrame) => {
      set((s) => {
        let found = false;
        const overlays = s.overlays.map((item) => {
          if (item.id !== id) return item;
          found = true;
          const endFrame = item.startFrame + item.durationFrames;
          if (side === 'in') {
            const nextStart = Math.max(0, Math.min(endFrame - 1, Math.round(newFrame)));
            return {
              ...item,
              startFrame: nextStart,
              durationFrames: Math.max(1, endFrame - nextStart),
            };
          }
          const nextEnd = Math.max(item.startFrame + 1, Math.round(newFrame));
          return {
            ...item,
            durationFrames: Math.max(1, nextEnd - item.startFrame),
          };
        });
        if (!found) return {};
        return {
          overlays,
          duration: computeLinearDuration(s.spine, overlays, s.audio, s.projectFps),
          isDirty: true,
        };
      });
    },

    removeOverlayItem: (id) => {
      if (!get().overlays.some((o) => o.id === id)) return;
      get().pushHistory();
      set((s) => {
        const overlays = s.overlays.filter((item) => item.id !== id);
        const clearSelection =
          s.selectedItem?.lane === 'overlays' && s.selectedItem.id === id;
        return {
          overlays,
          duration: computeLinearDuration(s.spine, overlays, s.audio, s.projectFps),
          isDirty: true,
          selectedItem: clearSelection ? null : s.selectedItem,
        };
      });
    },

    // ---- Audio lane actions ----
    addAudioClip: (clip) => {
      get().pushHistory();
      set((s) => {
        const normalized: AudioClip = {
          ...clip,
          startFrame: Math.max(0, Math.round(clip.startFrame)),
          durationFrames: Math.max(1, Math.round(clip.durationFrames)),
        };
        const audio = [...s.audio, normalized];
        return {
          audio,
          duration: computeLinearDuration(s.spine, s.overlays, audio, s.projectFps),
          isDirty: true,
        };
      });
    },

    moveAudioClip: (id, newStartFrame) => {
      set((s) => {
        if (!s.audio.some((a) => a.id === id)) return {};
        const snapped = snapFrame(
          newStartFrame,
          s.spine,
          s.audio,
          id,
          s.playheadPosition,
          s.projectFps,
          s.snapEnabled,
        );
        const audio = s.audio.map((c) =>
          c.id === id ? { ...c, startFrame: snapped } : c,
        );
        return {
          audio,
          duration: computeLinearDuration(s.spine, s.overlays, audio, s.projectFps),
          isDirty: true,
        };
      });
    },

    trimAudioClip: (id, _side, newStartFrame, newDurationFrames, newInPoint, newOutPoint) => {
      set((s) => {
        const fps = s.projectFps > 0 ? s.projectFps : 30;
        const target = s.audio.find((c) => c.id === id);
        if (!target) return {};

        const minSpan = Math.min(MIN_CLIP_SPAN_SEC, Math.max(0.05, target.sourceDuration));
        const inPoint = Math.max(0, Math.min(target.sourceDuration - minSpan, newInPoint));
        const outPoint = Math.max(
          inPoint + minSpan,
          Math.min(target.sourceDuration, newOutPoint),
        );
        const startFrame = Math.max(0, Math.round(newStartFrame));
        const durationFrames =
          inPoint !== newInPoint || outPoint !== newOutPoint
            ? Math.max(1, Math.round((outPoint - inPoint) * fps))
            : Math.max(1, Math.round(newDurationFrames));

        const audio = s.audio.map((c) =>
          c.id === id
            ? {
                ...c,
                startFrame,
                durationFrames,
                inPoint,
                outPoint,
              }
            : c,
        );
        return {
          audio,
          duration: computeLinearDuration(s.spine, s.overlays, audio, fps),
          isDirty: true,
        };
      });
    },

    removeAudioClip: (id) => {
      if (!get().audio.some((a) => a.id === id)) return;
      get().pushHistory();
      set((s) => {
        const audio = s.audio.filter((c) => c.id !== id);
        const clearSelection =
          s.selectedItem?.lane === 'audio' && s.selectedItem.id === id;
        return {
          audio,
          duration: computeLinearDuration(s.spine, s.overlays, audio, s.projectFps),
          isDirty: true,
          selectedItem: clearSelection ? null : s.selectedItem,
        };
      });
    },

    setAudioClipVolume: (id, volume) => {
      mapAudioClip(id, (c) => ({ ...c, volume: Math.max(0, volume) }));
    },

    setAudioClipMuted: (id, muted) => {
      mapAudioClip(id, (c) => ({ ...c, muted }));
    },

    setAudioClipFadeIn: (id, fadeIn) => {
      mapAudioClip(id, (c) => ({ ...c, fadeIn: Math.max(0, fadeIn) }));
    },

    setAudioClipFadeOut: (id, fadeOut) => {
      mapAudioClip(id, (c) => ({ ...c, fadeOut: Math.max(0, fadeOut) }));
    },

    setAudioClipEQ: (id, eq) => {
      mapAudioClip(id, (c) => ({
        ...c,
        eq: { ...DEFAULT_AUDIO_EQ, ...c.eq, ...eq },
      }));
    },

    // ---- Detach audio ----
    detachAudio: (spineClipId) => {
      const s = get();
      const sourceClip = s.spine.find((c) => c.id === spineClipId);
      if (!sourceClip) return;

      get().pushHistory();

      const detachedAudio: AudioClip = {
        id: nextAudioId(),
        sourceId: sourceClip.sourceId,
        sourcePath: sourceClip.sourcePath,
        ...(sourceClip.proxyPath ? { proxyPath: sourceClip.proxyPath } : {}),
        filename: sourceClip.sourcePath.split('/').pop() || 'Detached Audio',
        sourceDuration: sourceClip.sourceDuration,
        startFrame: sourceClip.startFrame,
        durationFrames: sourceClip.durationFrames,
        inPoint: sourceClip.inPoint,
        outPoint: sourceClip.outPoint,
        volume: sourceClip.volume || 1.0,
        muted: false,
        fadeIn: sourceClip.fadeIn,
        fadeOut: sourceClip.fadeOut,
        ...(sourceClip.eq ? { eq: { ...sourceClip.eq } } : {}),
      };

      set((curr) => {
        const spine = curr.spine.map((c) =>
          c.id === spineClipId ? { ...c, muted: true } : c,
        );
        const audio = [...curr.audio, detachedAudio].sort(
          (a, b) => a.startFrame - b.startFrame,
        );
        return {
          spine,
          audio,
          duration: computeLinearDuration(spine, curr.overlays, audio, curr.projectFps),
          isDirty: true,
        };
      });
    },
  };
};
