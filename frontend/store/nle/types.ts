import type {
  AudioClip,
  Bookmark,
  ClipAudioEQ,
  ClipEffects,
  ClipKeyer,
  ClipTransform,
  KeyerBackground,
  LinearProjectState,
  MediaFitMode,
  NLEProject,
  OverlayItem,
  ProjectAsset,
  SelectedItem,
  SpineClip,
  Transition,
} from '@/types/nle';

export * from '@/types/nle';

export type ClipboardItem =
  | { lane: 'spine'; clip: SpineClip }
  | { lane: 'overlays'; item: OverlayItem }
  | { lane: 'audio'; clip: AudioClip };

export interface HistorySnapshot {
  spine: SpineClip[];
  overlays: OverlayItem[];
  audio: AudioClip[];
}

export interface MediaLibraryInput {
  id: number | string;
  path: string;
  filename?: string;
  duration?: number;
  width?: number;
  height?: number;
  fps?: number;
  type?: 'video' | 'image' | 'audio' | string;
}

export interface NLEStore {
  // Project
  projectId: number | null;
  projectName: string;
  projectWidth: number;
  projectHeight: number;
  projectFps: number;
  isDirty: boolean;
  isSaving: boolean;
  lastSavedAt: number | null;
  projectAssets: ProjectAsset[];

  // Linear Lanes
  spine: SpineClip[];
  overlays: OverlayItem[];
  audio: AudioClip[];
  duration: number;

  // Playback
  isPlaying: boolean;
  playheadPosition: number;

  // Selection & UI
  selectedItem: SelectedItem | null;
  zoomLevel: number;
  scrollOffset: number;
  isExportDialogOpen: boolean;
  snapEnabled: boolean;
  bookmarks: Bookmark[];
  clipboardItem: ClipboardItem | null;

  // History
  _past: HistorySnapshot[];
  _future: HistorySnapshot[];

  // ---- Actions ----
  // Project
  loadProject: (project: NLEProject) => void;
  saveProject: () => Promise<void>;
  createProject: (photoId: number, photoPath: string, name?: string) => Promise<number>;
  toProjectJson: () => LinearProjectState;
  addProjectAsset: (asset: ProjectAsset) => void;
  removeProjectAsset: (assetId: number | string) => void;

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

  // Detach audio
  detachAudio: (spineClipId: string) => void;

  // Playback
  play: () => void;
  pause: () => void;
  seek: (time: number) => void;

  // UI & Bookmarks
  setExportDialogOpen: (open: boolean) => void;
  setZoomLevel: (level: number) => void;
  setScrollOffset: (offset: number) => void;
  toggleSnap: () => void;
  setClipboardItem: (item: ClipboardItem | null) => void;
  addBookmark: (label?: string, color?: string) => void;
  removeBookmark: (bookmarkId: string) => void;
  updateBookmark: (bookmarkId: string, updates: Partial<Bookmark>) => void;

  // Library, Keyer, Subtitles, Selection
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

  // Undo / Redo
  pushHistory: () => void;
  undo: () => void;
  redo: () => void;
  canUndo: () => boolean;
  canRedo: () => boolean;
}
