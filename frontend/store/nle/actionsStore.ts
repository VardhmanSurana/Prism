import type { StateCreator } from 'zustand';
import type { MediaLibraryInput, NLEStore } from './types';
import {
  DEFAULT_EFFECTS,
  DEFAULT_TRANSFORM,
  type AudioClip,
  type ClipKeyer,
  type KeyerBackground,
  type OverlayItem,
  type SelectedItem,
  type SpineClip,
  type VideoClipAnalysis,
} from '@/types/nle';
import { apiClient } from '@/services/apiClient';
import { pollProxyJob } from '@/services/videoProxy';
import { computeLinearDuration, repackSpine } from './timelineMath';
import {
  findAudioClip,
  findOverlayItem,
  findSpineClip,
  inferMediaType,
  nextAudioId,
  nextClipId,
  nextOverlayId,
} from './helpers';

export interface ActionsSlice {
  addMediaFromLibrary: (photo: MediaLibraryInput, targetLane?: 'spine' | 'audio') => Promise<void>;
  setClipProxyPath: (clipId: string, proxyPath: string) => void;
  setClipKeyer: (clipId: string, keyer: ClipKeyer | null) => void;
  setClipKeyerEnabled: (clipId: string, enabled: boolean) => void;
  setClipKeyerBackground: (clipId: string, background: KeyerBackground | undefined) => void;
  generateSubtitles: (sourcePath: string, photoId?: number | string) => Promise<void>;
  selectItem: (item: SelectedItem | null) => void;
  getSelectedSpineClip: () => SpineClip | null;
  getSelectedOverlay: () => OverlayItem | null;
  getSelectedAudioClip: () => AudioClip | null;
  getTimelineDuration: () => number;
}

/**
 * createActionsSlice - Creates media import, keyer, subtitle, and selection actions.
 */
export const createActionsSlice: StateCreator<NLEStore, [], [], ActionsSlice> = (set, get) => ({
  addMediaFromLibrary: async (photo, targetLane) => {
    const initialFps = get().projectFps > 0 ? get().projectFps : 30;
    const mediaKind = inferMediaType(photo.path || photo.filename || '', photo.type);

    let clipAnalysis: VideoClipAnalysis | null = null;
    if (mediaKind !== 'image') {
      try {
        clipAnalysis = await apiClient.post<VideoClipAnalysis>('/api/v1/nle/clips/analyze', {
          photo_id: photo.id,
          source_path: photo.path,
        });
      } catch (e) {
        console.warn('Clip analysis fallback:', e);
      }
    }

    const rawDuration = clipAnalysis?.duration ?? photo.duration ?? 5;
    const clipDuration = rawDuration > 0 ? rawDuration : 5;
    const destLane: 'spine' | 'audio' =
      mediaKind === 'audio' ? 'audio' : (targetLane ?? 'spine');

    const latestFps = get().projectFps > 0 ? get().projectFps : initialFps;
    // Always compute timeline frames using projectFps, never the source file's native fps.
    const durationFrames = Math.max(1, Math.round(clipDuration * latestFps));
    const sourceId = clipAnalysis?.clip_id || photo.id;
    const sourcePath = clipAnalysis?.source_path ?? photo.path;
    const proxyPath = clipAnalysis?.proxy_path ?? undefined;
    const newId = destLane === 'audio' ? nextAudioId() : nextClipId();

    get().pushHistory();

    if (destLane === 'audio') {
      set((s) => {
        const startFrame = s.audio.reduce(
          (max, c) => Math.max(max, c.startFrame + c.durationFrames),
          0,
        );
        const audioClip: AudioClip = {
          id: newId,
          sourceId,
          sourcePath,
          ...(proxyPath ? { proxyPath } : {}),
          ...(photo.filename ? { filename: photo.filename } : {}),
          sourceDuration: clipDuration,
          startFrame,
          durationFrames,
          inPoint: 0,
          outPoint: clipDuration,
          volume: 1.0,
          muted: false,
          fadeIn: 0,
          fadeOut: 0,
        };
        const audio = [...s.audio, audioClip];
        return {
          audio,
          duration: computeLinearDuration(s.spine, s.overlays, audio, s.projectFps),
          isDirty: true,
        };
      });
    } else {
      set((s) => {
        const spineClip: SpineClip = {
          id: newId,
          mediaType: mediaKind === 'image' ? 'image' : 'video',
          sourceId,
          sourcePath,
          ...(proxyPath ? { proxyPath } : {}),
          sourceDuration: clipDuration,
          startFrame: 0,
          durationFrames,
          inPoint: 0,
          outPoint: clipDuration,
          speed: 1.0,
          fitMode: 'fit',
          volume: 1.0,
          muted: false,
          fadeIn: 0,
          fadeOut: 0,
          effects: { ...DEFAULT_EFFECTS },
          transform: { ...DEFAULT_TRANSFORM },
        };
        const spine = repackSpine([...s.spine, spineClip], s.projectFps);
        return {
          spine,
          duration: computeLinearDuration(spine, s.overlays, s.audio, s.projectFps),
          isDirty: true,
        };
      });
    }

    const proxyJobId = clipAnalysis?.job_id;
    if (!proxyPath && proxyJobId) {
      pollProxyJob(proxyJobId, ({ proxyPath: resolvedProxy, error }) => {
        if (resolvedProxy) get().setClipProxyPath(newId, resolvedProxy);
        else console.warn('[NLE] Proxy encode failed:', error);
      });
    }
  },

  setClipProxyPath: (clipId, proxyPath) => {
    // In-memory only: proxies live in the OS temp dir and are not persisted in project JSON.
    set((s) => ({
      spine: s.spine.map((c) => (c.id === clipId ? { ...c, proxyPath } : c)),
      audio: s.audio.map((c) => (c.id === clipId ? { ...c, proxyPath } : c)),
    }));
  },

  setClipKeyer: (clipId, keyer) => {
    set((s) => ({
      spine: s.spine.map((c) => {
        if (c.id !== clipId) return c;
        if (!keyer) {
          const { keyer: _removed, ...rest } = c;
          return rest;
        }
        return { ...c, keyer };
      }),
      isDirty: true,
    }));
  },

  setClipKeyerEnabled: (clipId, enabled) => {
    set((s) => ({
      spine: s.spine.map((c) =>
        c.id === clipId && c.keyer ? { ...c, keyer: { ...c.keyer, enabled } } : c,
      ),
      isDirty: true,
    }));
  },

  setClipKeyerBackground: (clipId, background) => {
    set((s) => ({
      spine: s.spine.map((c) => {
        if (c.id !== clipId || !c.keyer) return c;
        if (!background) {
          const { background: _removed, ...keyerRest } = c.keyer;
          return { ...c, keyer: keyerRest };
        }
        return { ...c, keyer: { ...c.keyer, background } };
      }),
      isDirty: true,
    }));
  },

  generateSubtitles: async (sourcePath, photoId) => {
    const fps = get().projectFps > 0 ? get().projectFps : 30;
    try {
      const data = await apiClient.post<{
        subtitles?: Array<{ start: number; end: number; text: string }>;
      }>('/api/v1/video/subtitles/generate', {
        source_path: sourcePath,
        ...(photoId !== undefined ? { photo_id: photoId } : {}),
      });
      const segments = data?.subtitles ?? [];
      if (segments.length === 0) return;

      get().pushHistory();

      const subtitleOverlays: OverlayItem[] = segments.map((seg) => ({
        id: nextOverlayId(),
        kind: 'text',
        startFrame: Math.max(0, Math.round(seg.start * fps)),
        durationFrames: Math.max(1, Math.round((seg.end - seg.start) * fps)),
        text: seg.text,
        fontSize: 24,
        fontFamily: 'sans-serif',
        fontColor: '#ffffff',
        x: 0,
        y: 0,
        scale: 1,
        rotation: 0,
        opacity: 1,
      }));

      set((s) => {
        const overlays = [...s.overlays, ...subtitleOverlays];
        return {
          overlays,
          duration: computeLinearDuration(s.spine, overlays, s.audio, s.projectFps),
          isDirty: true,
        };
      });
    } catch (e) {
      console.error('Failed to generate subtitles:', e);
    }
  },

  selectItem: (item) => set({ selectedItem: item }),

  getSelectedSpineClip: () => {
    const { spine, selectedItem } = get();
    if (!selectedItem || selectedItem.lane !== 'spine') return null;
    return findSpineClip(spine, selectedItem.id);
  },

  getSelectedOverlay: () => {
    const { overlays, selectedItem } = get();
    if (!selectedItem || selectedItem.lane !== 'overlays') return null;
    return findOverlayItem(overlays, selectedItem.id);
  },

  getSelectedAudioClip: () => {
    const { audio, selectedItem } = get();
    if (!selectedItem || selectedItem.lane !== 'audio') return null;
    return findAudioClip(audio, selectedItem.id);
  },

  getTimelineDuration: () => {
    const s = get();
    return computeLinearDuration(s.spine, s.overlays, s.audio, s.projectFps);
  },
});
