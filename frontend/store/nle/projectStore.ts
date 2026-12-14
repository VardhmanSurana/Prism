import type { StateCreator } from 'zustand';
import type { NLEStore } from './types';
import {
  DEFAULT_EFFECTS,
  DEFAULT_TRANSFORM,
  type AudioClip,
  type Bookmark,
  type ClipAudioEQ,
  type ClipEffects,
  type ClipKeyer,
  type ClipTransform,
  type LinearProjectState,
  type NLEProject,
  type OverlayItem,
  type ProjectAsset,
  type SpineClip,
  type StickerId,
  type Transition,
} from '@/types/nle';
import { apiClient } from '@/services/apiClient';
import { inferMediaType, nextAudioId, nextClipId, nextOverlayId } from './helpers';
import { computeLinearDuration, repackSpine } from './timelineMath';

export interface ProjectSlice {
  projectId: number | null;
  projectName: string;
  projectWidth: number;
  projectHeight: number;
  projectFps: number;
  isDirty: boolean;
  isSaving: boolean;
  lastSavedAt: number | null;
  projectAssets: ProjectAsset[];

  loadProject: (project: NLEProject) => void;
  saveProject: () => Promise<void>;
  createProject: (photoId: number, photoPath: string, name?: string) => Promise<number>;
  toProjectJson: () => LinearProjectState;
  addProjectAsset: (asset: ProjectAsset) => void;
  removeProjectAsset: (assetId: number | string) => void;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
  return value as Record<string, unknown>;
}

function normalizeSpineClip(raw: Record<string, unknown>, fps: number): SpineClip {
  const sourcePath = String(raw.sourcePath ?? raw.path ?? '');
  const explicitType =
    typeof raw.mediaType === 'string'
      ? raw.mediaType
      : typeof raw.type === 'string'
        ? raw.type
        : undefined;
  const mediaType: 'video' | 'image' =
    explicitType === 'image' || inferMediaType(sourcePath, explicitType) === 'image'
      ? 'image'
      : 'video';

  const hasHighlightTiming =
    typeof raw.duration === 'number' && typeof raw.durationFrames !== 'number';
  const rawSpeed = typeof raw.speed === 'number' ? raw.speed : 1;
  const inPoint = hasHighlightTiming
    ? Number(raw.sourceStart ?? raw.inPoint ?? 0)
    : Number(raw.inPoint ?? 0);
  const durationFrames = hasHighlightTiming
    ? Math.max(1, Math.round(Number(raw.duration) * fps))
    : Math.max(1, Math.round(Number(raw.durationFrames ?? fps * 5)));
  const outPoint = hasHighlightTiming
    ? Number(raw.outPoint ?? inPoint + Number(raw.duration))
    : typeof raw.outPoint === 'number'
      ? raw.outPoint
      : inPoint + (durationFrames / fps) * (rawSpeed === 0 ? 1 : rawSpeed);
  const sourceDuration = Number(
    raw.sourceDuration ??
      (hasHighlightTiming ? raw.duration : Math.max(outPoint, durationFrames / fps)),
  ) || 5;
  const startFrame =
    typeof raw.startFrame === 'number'
      ? Math.max(0, Math.round(raw.startFrame))
      : Math.max(0, Math.round(Number(raw.startTime ?? 0) * fps));

  const rawEffects = asRecord(raw.effects) as Partial<ClipEffects> | null;
  const rawTransform = asRecord(raw.transform) as Partial<ClipTransform> | null;

  const clip: SpineClip = {
    id: String(raw.id ?? nextClipId()),
    mediaType,
    sourceId: (raw.sourceId ?? raw.photoId ?? 0) as number | string,
    sourcePath,
    sourceDuration,
    startFrame,
    durationFrames,
    inPoint,
    outPoint,
    speed: rawSpeed,
    fitMode: raw.fitMode === 'fill' ? 'fill' : 'fit',
    volume: typeof raw.volume === 'number' ? raw.volume : 1,
    muted: Boolean(raw.muted),
    fadeIn: typeof raw.fadeIn === 'number' ? raw.fadeIn : 0,
    fadeOut: typeof raw.fadeOut === 'number' ? raw.fadeOut : 0,
    effects: { ...DEFAULT_EFFECTS, ...(rawEffects ?? {}) },
    transform: {
      ...DEFAULT_TRANSFORM,
      ...(rawTransform ?? {}),
      ...(typeof raw.opacity === 'number' && !rawTransform ? { opacity: raw.opacity } : {}),
    },
  };

  if (typeof raw.proxyPath === 'string' && raw.proxyPath.length > 0) {
    clip.proxyPath = raw.proxyPath;
  }
  if (asRecord(raw.eq)) {
    clip.eq = raw.eq as unknown as ClipAudioEQ;
  }
  if (asRecord(raw.transition)) {
    clip.transition = raw.transition as unknown as Transition;
  }
  if (asRecord(raw.keyer)) {
    clip.keyer = raw.keyer as unknown as ClipKeyer;
  }

  return clip;
}

function normalizeOverlayItem(raw: Record<string, unknown>, fps: number): OverlayItem {
  const isV2Overlay = raw.kind === 'text' || raw.kind === 'sticker';
  const textObj = asRecord(raw.text);
  const transformObj = asRecord(raw.transform);

  const startFrame =
    typeof raw.startFrame === 'number'
      ? Math.max(0, Math.round(raw.startFrame))
      : Math.max(0, Math.round(Number(raw.startTime ?? 0) * fps));
  const durationFrames =
    typeof raw.durationFrames === 'number'
      ? Math.max(1, Math.round(raw.durationFrames))
      : Math.max(1, Math.round(Number(raw.duration ?? 5) * fps));

  if (isV2Overlay) {
    const item: OverlayItem = {
      id: String(raw.id ?? nextOverlayId()),
      kind: raw.kind as 'text' | 'sticker',
      startFrame,
      durationFrames,
      text: typeof raw.text === 'string' ? raw.text : '',
      fontSize: typeof raw.fontSize === 'number' ? raw.fontSize : 36,
      fontFamily: typeof raw.fontFamily === 'string' ? raw.fontFamily : 'Arial',
      fontColor: typeof raw.fontColor === 'string' ? raw.fontColor : '#ffffff',
      x: typeof raw.x === 'number' ? raw.x : 0,
      y: typeof raw.y === 'number' ? raw.y : 0,
      scale: typeof raw.scale === 'number' ? raw.scale : 1,
      rotation: typeof raw.rotation === 'number' ? raw.rotation : 0,
      opacity: typeof raw.opacity === 'number' ? raw.opacity : 1,
    };
    if (typeof raw.stickerId === 'string') {
      item.stickerId = raw.stickerId as StickerId;
    }
    if (typeof raw.backgroundColor === 'string') {
      item.backgroundColor = raw.backgroundColor;
    }
    return item;
  }

  const item: OverlayItem = {
    id: String(raw.id ?? nextOverlayId()),
    kind: typeof raw.stickerId === 'string' ? 'sticker' : 'text',
    startFrame,
    durationFrames,
    text:
      typeof textObj?.text === 'string'
        ? textObj.text
        : typeof raw.text === 'string'
          ? raw.text
          : '',
    fontSize: typeof textObj?.fontSize === 'number' ? textObj.fontSize : 36,
    fontFamily: typeof textObj?.fontFamily === 'string' ? textObj.fontFamily : 'Arial',
    fontColor: typeof textObj?.fontColor === 'string' ? textObj.fontColor : '#ffffff',
    x:
      typeof textObj?.x === 'number'
        ? textObj.x
        : typeof transformObj?.x === 'number'
          ? transformObj.x
          : 0,
    y:
      typeof textObj?.y === 'number'
        ? textObj.y
        : typeof transformObj?.y === 'number'
          ? transformObj.y
          : 0,
    scale: typeof transformObj?.scaleX === 'number' ? transformObj.scaleX : 1,
    rotation: typeof transformObj?.rotation === 'number' ? transformObj.rotation : 0,
    opacity:
      typeof transformObj?.opacity === 'number'
        ? transformObj.opacity
        : typeof raw.opacity === 'number'
          ? raw.opacity
          : 1,
  };

  if (typeof raw.stickerId === 'string') {
    item.stickerId = raw.stickerId as StickerId;
  }
  if (typeof textObj?.backgroundColor === 'string') {
    item.backgroundColor = textObj.backgroundColor;
  }
  return item;
}

function normalizeAudioClip(raw: Record<string, unknown>, fps: number): AudioClip {
  const sourcePath = String(raw.sourcePath ?? raw.path ?? '');
  const startFrame =
    typeof raw.startFrame === 'number'
      ? Math.max(0, Math.round(raw.startFrame))
      : Math.max(0, Math.round(Number(raw.startTime ?? 0) * fps));
  const durationFrames =
    typeof raw.durationFrames === 'number'
      ? Math.max(1, Math.round(raw.durationFrames))
      : Math.max(1, Math.round(Number(raw.duration ?? 5) * fps));
  const inPoint = typeof raw.inPoint === 'number' ? raw.inPoint : 0;
  const outPoint =
    typeof raw.outPoint === 'number' ? raw.outPoint : inPoint + durationFrames / fps;
  const sourceDuration =
    typeof raw.sourceDuration === 'number'
      ? raw.sourceDuration
      : Math.max(outPoint, durationFrames / fps);

  const clip: AudioClip = {
    id: String(raw.id ?? nextAudioId()),
    sourceId: (raw.sourceId ?? raw.photoId ?? 0) as number | string,
    sourcePath,
    sourceDuration,
    startFrame,
    durationFrames,
    inPoint,
    outPoint,
    volume: typeof raw.volume === 'number' ? raw.volume : 1,
    muted: Boolean(raw.muted),
    fadeIn: typeof raw.fadeIn === 'number' ? raw.fadeIn : 0,
    fadeOut: typeof raw.fadeOut === 'number' ? raw.fadeOut : 0,
  };

  if (typeof raw.proxyPath === 'string' && raw.proxyPath.length > 0) {
    clip.proxyPath = raw.proxyPath;
  }
  if (typeof raw.filename === 'string') {
    clip.filename = raw.filename;
  } else if (typeof raw.name === 'string') {
    clip.filename = raw.name;
  }
  if (asRecord(raw.eq)) {
    clip.eq = raw.eq as unknown as ClipAudioEQ;
  }

  return clip;
}

/**
 * migrateProjectJson - Normalizes `v2` (`schemaVersion === 2`), legacy `v1` (`tracks[]`),
 * or Explore highlight payloads (`clips[]`) into a gapless `LinearProjectState`.
 */
export function migrateProjectJson(
  rawJson: unknown,
  fps?: number,
  resolution?: { w: number; h: number },
): LinearProjectState {
  let parsed: unknown = rawJson;
  if (typeof rawJson === 'string') {
    try {
      parsed = JSON.parse(rawJson);
    } catch {
      parsed = null;
    }
  }

  const obj = asRecord(parsed);
  const effectiveFps =
    typeof fps === 'number' && fps > 0
      ? fps
      : typeof obj?.fps === 'number' && obj.fps > 0
        ? obj.fps
        : 30;

  const zoomLevel =
    typeof obj?.zoomLevel === 'number'
      ? Math.max(10, Math.min(500, obj.zoomLevel))
      : 100;
  const scrollOffset =
    typeof obj?.scrollOffset === 'number' ? Math.max(0, obj.scrollOffset) : 0;
  const playheadPosition =
    typeof obj?.playheadPosition === 'number' ? Math.max(0, obj.playheadPosition) : 0;
  const bookmarks: Bookmark[] = Array.isArray(obj?.bookmarks)
    ? (obj.bookmarks as Bookmark[])
    : [];
  const projectAssets: ProjectAsset[] = Array.isArray(obj?.projectAssets)
    ? (obj.projectAssets as ProjectAsset[])
    : [];
  const resolvedRes =
    asRecord(obj?.resolution) &&
    typeof (obj?.resolution as { w?: unknown }).w === 'number' &&
    typeof (obj?.resolution as { h?: unknown }).h === 'number'
      ? (obj!.resolution as { w: number; h: number })
      : resolution;

  if (!obj) {
    return {
      schemaVersion: 2,
      spine: [],
      overlays: [],
      audio: [],
      bookmarks: [],
      duration: 0,
      playheadPosition: 0,
      zoomLevel: 100,
      scrollOffset: 0,
      fps: effectiveFps,
      ...(resolvedRes ? { resolution: resolvedRes } : {}),
      projectAssets: [],
    };
  }

  // Case 1: v2 LinearProjectState (or v2 highlight payload with spine[])
  if (obj.schemaVersion === 2 || (Array.isArray(obj.spine) && !Array.isArray(obj.tracks))) {
    const rawSpine = Array.isArray(obj.spine)
      ? obj.spine
          .map(asRecord)
          .filter((c): c is Record<string, unknown> => c !== null)
          .map((c) => normalizeSpineClip(c, effectiveFps))
      : [];
    const spine = repackSpine(rawSpine, effectiveFps);
    const overlays = Array.isArray(obj.overlays)
      ? obj.overlays
          .map(asRecord)
          .filter((o): o is Record<string, unknown> => o !== null)
          .map((o) => normalizeOverlayItem(o, effectiveFps))
      : [];
    const audio = Array.isArray(obj.audio)
      ? obj.audio
          .map(asRecord)
          .filter((a): a is Record<string, unknown> => a !== null)
          .map((a) => normalizeAudioClip(a, effectiveFps))
      : [];

    return {
      schemaVersion: 2,
      spine,
      overlays,
      audio,
      bookmarks,
      duration: computeLinearDuration(spine, overlays, audio, effectiveFps),
      playheadPosition,
      zoomLevel,
      scrollOffset,
      fps: effectiveFps,
      ...(resolvedRes ? { resolution: resolvedRes } : {}),
      projectAssets,
    };
  }

  // Case 2: v1 track-based timeline (including legacy Explore highlight tracks)
  if (Array.isArray(obj.tracks)) {
    const spineCandidates: SpineClip[] = [];
    const overlays: OverlayItem[] = [];
    const audio: AudioClip[] = [];

    for (const rawTrack of obj.tracks) {
      const track = asRecord(rawTrack);
      if (!track || !Array.isArray(track.clips)) continue;
      const trackType = typeof track.type === 'string' ? track.type : 'video';

      for (const rawClip of track.clips) {
        const clip = asRecord(rawClip);
        if (!clip) continue;
        const sourcePath = String(clip.sourcePath ?? clip.path ?? '');

        if (trackType === 'text' || sourcePath === '') {
          overlays.push(normalizeOverlayItem(clip, effectiveFps));
        } else if (trackType === 'audio') {
          audio.push(normalizeAudioClip(clip, effectiveFps));
        } else {
          spineCandidates.push(normalizeSpineClip(clip, effectiveFps));
        }
      }
    }

    spineCandidates.sort((a, b) => a.startFrame - b.startFrame);
    overlays.sort((a, b) => a.startFrame - b.startFrame);
    audio.sort((a, b) => a.startFrame - b.startFrame);

    const spine = repackSpine(spineCandidates, effectiveFps);
    return {
      schemaVersion: 2,
      spine,
      overlays,
      audio,
      bookmarks,
      duration: computeLinearDuration(spine, overlays, audio, effectiveFps),
      playheadPosition,
      zoomLevel,
      scrollOffset,
      fps: effectiveFps,
      ...(resolvedRes ? { resolution: resolvedRes } : {}),
      projectAssets,
    };
  }

  // Case 3: Explore highlight format with top-level `clips[]`
  if (Array.isArray(obj.clips)) {
    const spineCandidates = obj.clips
      .map(asRecord)
      .filter((c): c is Record<string, unknown> => c !== null)
      .map((c) => normalizeSpineClip(c, effectiveFps))
      .sort((a, b) => a.startFrame - b.startFrame);

    const spine = repackSpine(spineCandidates, effectiveFps);
    return {
      schemaVersion: 2,
      spine,
      overlays: [],
      audio: [],
      bookmarks,
      duration: computeLinearDuration(spine, [], [], effectiveFps),
      playheadPosition,
      zoomLevel,
      scrollOffset,
      fps: effectiveFps,
      ...(resolvedRes ? { resolution: resolvedRes } : {}),
      projectAssets,
    };
  }

  return {
    schemaVersion: 2,
    spine: [],
    overlays: [],
    audio: [],
    bookmarks,
    duration: 0,
    playheadPosition,
    zoomLevel,
    scrollOffset,
    fps: effectiveFps,
    ...(resolvedRes ? { resolution: resolvedRes } : {}),
    projectAssets,
  };
}

/**
 * createProjectSlice - Creates the project persistence and asset management slice.
 */
export const createProjectSlice: StateCreator<NLEStore, [], [], ProjectSlice> = (set, get) => ({
  projectId: null,
  projectName: 'Untitled Edit',
  projectWidth: 1920,
  projectHeight: 1080,
  projectFps: 30,
  isDirty: false,
  isSaving: false,
  lastSavedAt: null,
  projectAssets: [],

  loadProject: (project) => {
    const fps = project.fps > 0 ? project.fps : 30;
    const migrated = migrateProjectJson(project.project_json, fps, {
      w: project.width || 1920,
      h: project.height || 1080,
    });
    set({
      projectId: project.id,
      projectName: project.name,
      projectWidth: project.width || migrated.resolution?.w || 1920,
      projectHeight: project.height || migrated.resolution?.h || 1080,
      projectFps: fps,
      spine: migrated.spine,
      overlays: migrated.overlays,
      audio: migrated.audio,
      bookmarks: migrated.bookmarks,
      duration: migrated.duration,
      playheadPosition: 0,
      zoomLevel: migrated.zoomLevel,
      scrollOffset: migrated.scrollOffset,
      isDirty: false,
      isPlaying: false,
      selectedItem: null,
      projectAssets: migrated.projectAssets ?? [],
      _past: [],
      _future: [],
    });
  },

  saveProject: async () => {
    const state = get();
    if (!state.projectId) return;
    set({ isSaving: true });
    try {
      const body = {
        name: state.projectName,
        width: state.projectWidth,
        height: state.projectHeight,
        fps: state.projectFps,
        project_json: JSON.stringify(state.toProjectJson()),
      };
      await apiClient.put(`/api/v1/nle/projects/${state.projectId}`, body);
      set({ isDirty: false, lastSavedAt: Date.now() });
    } catch (e) {
      console.error('Failed to save project:', e);
    } finally {
      set({ isSaving: false });
    }
  },

  createProject: async (photoId, _photoPath, name) => {
    const state = get();
    const initialState: LinearProjectState = {
      schemaVersion: 2,
      spine: [],
      overlays: [],
      audio: [],
      bookmarks: [],
      duration: 0,
      playheadPosition: 0,
      zoomLevel: 100,
      scrollOffset: 0,
      fps: state.projectFps,
      resolution: { w: state.projectWidth, h: state.projectHeight },
      projectAssets: [],
    };
    const body = {
      name: name ?? 'Untitled Edit',
      width: state.projectWidth,
      height: state.projectHeight,
      fps: state.projectFps,
      cover_photo_id: photoId,
      project_json: JSON.stringify(initialState),
    };
    const data = await apiClient.post<NLEProject>('/api/v1/nle/projects', body);
    set({
      projectId: data.id,
      projectName: body.name,
      spine: [],
      overlays: [],
      audio: [],
      bookmarks: [],
      duration: 0,
      playheadPosition: 0,
      isDirty: false,
      selectedItem: null,
      _past: [],
      _future: [],
    });
    return data.id;
  },

  toProjectJson: () => {
    const s = get();
    return {
      schemaVersion: 2,
      spine: s.spine,
      overlays: s.overlays,
      audio: s.audio,
      bookmarks: s.bookmarks,
      duration: computeLinearDuration(s.spine, s.overlays, s.audio, s.projectFps),
      playheadPosition: s.playheadPosition,
      zoomLevel: s.zoomLevel,
      scrollOffset: s.scrollOffset,
      fps: s.projectFps,
      resolution: { w: s.projectWidth, h: s.projectHeight },
      projectAssets: s.projectAssets,
    };
  },

  addProjectAsset: (asset) =>
    set((s) => {
      if (s.projectAssets.some((a) => a.id === asset.id && a.type === asset.type)) {
        return s;
      }
      return { projectAssets: [...s.projectAssets, asset] };
    }),

  removeProjectAsset: (assetId) =>
    set((s) => ({
      projectAssets: s.projectAssets.filter((a) => a.id !== assetId && a.path !== assetId),
    })),
});
