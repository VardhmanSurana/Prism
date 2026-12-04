import { StateCreator } from 'zustand';
import { NLEStore } from './types';
import { Clip, Track, DEFAULT_EFFECTS, DEFAULT_TRANSFORM, VideoClipAnalysis } from '@/types/nle';
import { apiClient } from '@/services/apiClient';
import { pollProxyJob } from '@/services/videoProxy';
import { clipsOverlap, computeTimelineDuration } from './timelineMath';
import { nextClipId } from './helpers';

export interface ActionsSlice {
  addClipFromLibrary: (
    trackId: string,
    photo: { id: number | string; path: string; filename?: string; duration?: number; width?: number; height?: number; fps?: number }
  ) => Promise<void>;
  setClipProxyPath: (clipId: string, proxyPath: string) => void;
  setClipKeyer: (clipId: string, keyer: import('@/types/nle').ClipKeyer | null) => void;
  setClipKeyerEnabled: (clipId: string, enabled: boolean) => void;
  linkClips: (clipIdA: string, clipIdB: string) => void;
  unlinkClip: (clipId: string) => void;
  generateSubtitles: (trackId: string, sourcePath: string) => Promise<void>;
  getSelectedClip: () => Clip | null;
  getTimelineDuration: () => number;
}

/**
 * createActionsSlice - Creates actions slice.
 */
export const createActionsSlice: StateCreator<NLEStore, [], [], ActionsSlice> = (set, get) => ({
  addClipFromLibrary: async (trackId, photo) => {
    const state = get();
    const fps = photo.fps ?? state.projectFps;
    const duration = photo.duration ?? 5;

    let clipAnalysis: VideoClipAnalysis | null = null;
    try {
      clipAnalysis = await apiClient.post<VideoClipAnalysis>(`/api/v1/nle/clips/analyze`, { photo_id: photo.id, source_path: photo.path });
    } catch (e) {
      console.warn('Clip analysis fallback:', e);
    }

    const clipDuration = clipAnalysis?.duration ?? duration;
    const clipFps = clipAnalysis?.fps ?? fps;

    let currentTracks = [...state.tracks];

    // If no tracks exist, create a default Video 1 track
    if (currentTracks.length === 0) {
      const defaultTrack: Track = {
        id: `track_${Date.now()}`,
        type: 'video',
        name: 'Video 1',
        muted: false,
        solo: false,
        visible: true,
        locked: false,
        clips: [],
      };
      currentTracks.push(defaultTrack);
      trackId = defaultTrack.id;
    }

    // Ensure target track exists
    let targetTrack = currentTracks.find((t) => t.id === trackId);
    if (!targetTrack) {
      targetTrack = currentTracks[0];
      trackId = targetTrack.id;
    }

    let startFrame = 0;
    if (targetTrack.clips.length > 0) {
      /**
       * lastClip - Performs last clip.
       */
      const lastClip = targetTrack.clips.reduce((latest, c) =>
        (c.startFrame + c.durationFrames) > (latest.startFrame + latest.durationFrames) ? c : latest
      );
      startFrame = lastClip.startFrame + lastClip.durationFrames;
    }

    const clip: Clip = {
      id: nextClipId(),
      sourceId: clipAnalysis?.clip_id ?? photo.id,
      sourcePath: clipAnalysis?.source_path ?? photo.path,
      proxyPath: clipAnalysis?.proxy_path ?? undefined,
      sourceDuration: clipDuration,
      startFrame,
      durationFrames: Math.max(1, Math.round(clipDuration * clipFps)),
      inPoint: 0,
      outPoint: clipDuration,
      speed: 1.0,
      volume: 1.0,
      muted: false,
      fadeIn: 0,
      fadeOut: 0,
      effects: { ...DEFAULT_EFFECTS },
      transform: { ...DEFAULT_TRANSFORM },
      keyframes: {},
    };

    get().pushHistory();
    set((s) => {
      /**
       * updatedTracks - Performs updated tracks.
       */
      const updatedTracks = (s.tracks.length === 0 ? currentTracks : s.tracks).map((t) =>
        t.id === trackId ? { ...t, clips: [...t.clips, clip] } : t
      );
      return { tracks: updatedTracks, duration: computeTimelineDuration(updatedTracks, s.projectFps), isDirty: true };
    });

    // Incompatible source: analyze already started the H.264 encode. Attach
    // the proxy path when it settles so PreviewArea stops using the original.
    const proxyJobId = clipAnalysis?.job_id;
    if (!clip.proxyPath && proxyJobId) {
      pollProxyJob(proxyJobId, ({ proxyPath, error }) => {
        if (proxyPath) get().setClipProxyPath(clip.id, proxyPath);
        else console.warn('[NLE] Proxy encode failed:', error);
      });
    }
  },

  setClipProxyPath: (clipId: string, proxyPath: string) => {
    // In-memory only: proxies live in the OS temp dir and are not part of the
    // project document, so this must not mark the project dirty.
    set((s) => ({
      tracks: s.tracks.map((t) => ({
        ...t,
        clips: t.clips.map((c) => (c.id === clipId ? { ...c, proxyPath } : c)),
      })),
    }));
  },

  setClipKeyer: (clipId, keyer) => {
    set((s) => ({
      tracks: s.tracks.map((t) => ({
        ...t,
        clips: t.clips.map((c) => {
          if (c.id !== clipId) return c;
          if (!keyer) {
            const { keyer: _removed, ...rest } = c;
            return rest;
          }
          return { ...c, keyer };
        }),
      })),
      isDirty: true,
    }));
  },

  setClipKeyerEnabled: (clipId, enabled) => {
    set((s) => ({
      tracks: s.tracks.map((t) => ({
        ...t,
        clips: t.clips.map((c) =>
          c.id === clipId && c.keyer
            ? { ...c, keyer: { ...c.keyer, enabled } }
            : c
        ),
      })),
      isDirty: true,
    }));
  },

  linkClips: (clipIdA, clipIdB) => {
    const groupId = `link_${Date.now()}`;
    get().pushHistory();
    set((s) => ({
      tracks: s.tracks.map((t) => ({
        ...t,
        clips: t.clips.map((c) => {
          if (c.id === clipIdA || c.id === clipIdB) {
            return { ...c, linkedId: groupId } as Clip;
          }
          return c;
        }),
      })),
      isDirty: true,
    }));
  },

  unlinkClip: (clipId) => {
    get().pushHistory();
    set((s) => ({
      tracks: s.tracks.map((t) => ({
        ...t,
        clips: t.clips.map((c) => {
          if (c.id === clipId) {
            const { linkedId: _, ...rest } = c as Clip & { linkedId?: string };
            return rest as Clip;
          }
          return c;
        }),
      })),
      isDirty: true,
    }));
  },

  generateSubtitles: async (trackId, sourcePath) => {
    const state = get();
    const fps = state.projectFps;
    try {
      const data: any = await apiClient.post(`/api/v1/video/subtitles/generate`, { source_path: sourcePath });
      const segments: Array<{ start: number; end: number; text: string }> = data.subtitles ?? [];

      if (segments.length === 0) return;

      get().pushHistory();

      /**
       * subtitleClips - Performs subtitle clips.
       */
      const subtitleClips: Clip[] = segments.map((seg) => ({
        id: nextClipId(),
        sourceId: 0,
        sourcePath: '',
        sourceDuration: seg.end - seg.start,
        startFrame: Math.round(seg.start * fps),
        durationFrames: Math.round((seg.end - seg.start) * fps),
        inPoint: 0,
        outPoint: seg.end - seg.start,
        speed: 1.0,
        volume: 1.0,
        muted: false,
        fadeIn: 0,
        fadeOut: 0,
        effects: { ...DEFAULT_EFFECTS },
        transform: { ...DEFAULT_TRANSFORM },
        keyframes: {},
        text: {
          text: seg.text,
          fontSize: 24,
          fontFamily: 'sans-serif',
          fontColor: '#ffffff',
          x: 0,
          y: 0,
          start: seg.start,
          end: seg.end,
        },
      }));

      set((s) => {
        /**
         * tracks - Performs tracks.
         */
        const tracks = s.tracks.map((t) =>
          t.id === trackId ? { ...t, clips: [...t.clips, ...subtitleClips] } : t
        );
        return { tracks, duration: computeTimelineDuration(tracks, s.projectFps), isDirty: true };
      });
    } catch (e) {
      console.error('Failed to generate subtitles:', e);
    }
  },

  getSelectedClip: () => {
    const { tracks, selectedClipId } = get();
    if (!selectedClipId) return null;
    for (const track of tracks) {
      /**
       * clip - Performs clip.
       */
      const clip = track.clips.find((c) => c.id === selectedClipId);
      if (clip) return clip;
    }
    return null;
  },

  getTimelineDuration: () => {
    const s = get();
    return computeTimelineDuration(s.tracks, s.projectFps);
  },
});
