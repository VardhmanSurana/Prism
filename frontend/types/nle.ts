/**
 * Linear Video Editor types for Prism (daily-user single-layer architecture).
 *
 * Three fixed lanes:
 * - `spine`: magnetic, gapless sequence of video, photo, and freeze-frame clips
 * - `overlays`: dedicated text and vector sticker lane rendered above the video spine
 * - `audio`: dedicated music / voiceover / detached audio lane
 */

export interface ProjectAsset {
  id: number | string;
  path: string;
  filename?: string;
  duration?: number;
  width?: number;
  height?: number;
  fps?: number;
  type: 'video' | 'image' | 'audio';
  thumbnailUrl?: string;
}

export type MediaFitMode = 'fit' | 'fill';

export type KeyerScreenColor = 'auto' | 'green' | 'blue';

export type KeyerBackgroundType = 'black' | 'color' | 'blur' | 'image';

export interface KeyerBackground {
  type: KeyerBackgroundType;
  color?: string;
  imagePath?: string;
}

/** Result of a neural keying pass, persisted with the project document. */
export interface ClipKeyer {
  enabled: boolean;
  /** Grayscale H.264 matte streamed by the backend keyer cache. */
  mattePath: string;
  /** Despilled foreground plate with the source audio muxed back in. */
  foregroundPath?: string;
  hasAudio: boolean;
  screenColor: KeyerScreenColor;
  despill: number;
  despeckle: boolean;
  generatedAt: string;
  /** Content hash of source + range + settings, used for cache reuse. */
  sourceHash: string;
  /** Backdrop composited behind the keyed foreground in single-layer mode. */
  background?: KeyerBackground;
}

export interface ClipAudioEQ {
  lowGain: number;   // -12 to +12 dB (Bass, 320Hz)
  midGain: number;   // -12 to +12 dB (Voice / Mid, 1kHz)
  highGain: number;  // -12 to +12 dB (Treble, 3.2kHz)
  ducking: boolean;  // auto-duck background audio when spine clip speech plays
}

export const DEFAULT_AUDIO_EQ: ClipAudioEQ = {
  lowGain: 0,
  midGain: 0,
  highGain: 0,
  ducking: false,
};

export type TransitionType =
  | 'crossfade'
  | 'dissolve'
  | 'dip-to-black'
  | 'dip-to-white'
  | 'wipe-left'
  | 'wipe-right'
  | 'slide-left'
  | 'slide-right'
  | 'zoom-in';

export interface Transition {
  type: TransitionType;
  duration: number; // in seconds
}

export interface ClipEffects {
  brightness: number;
  contrast: number;
  saturation: number;
  temperature: number;
  highlights: number;
  shadows: number;
  sharpness: number;
  vignette: number;
  noiseReduction: number;
}

export interface ClipTransform {
  x: number;       // position offset (pixels from center)
  y: number;
  scaleX: number;  // scale factor (1.0 = 100%)
  scaleY: number;
  rotation: number; // degrees
  opacity: number;  // 0-1
}

export const DEFAULT_EFFECTS: ClipEffects = {
  brightness: 0,
  contrast: 0,
  saturation: 0,
  temperature: 0,
  highlights: 0,
  shadows: 0,
  sharpness: 0,
  vignette: 0,
  noiseReduction: 0,
};

export const DEFAULT_TRANSFORM: ClipTransform = {
  x: 0,
  y: 0,
  scaleX: 1,
  scaleY: 1,
  rotation: 0,
  opacity: 1,
};

/**
 * isDefaultEffects - Returns true when all visual adjustments are at zero.
 */
export function isDefaultEffects(e: ClipEffects): boolean {
  return Object.values(e).every((v) => v === 0);
}

/**
 * isDefaultTransform - Returns true when transform is at identity.
 */
export function isDefaultTransform(t: ClipTransform): boolean {
  return (
    t.x === 0 &&
    t.y === 0 &&
    t.scaleX === 1 &&
    t.scaleY === 1 &&
    t.rotation === 0 &&
    t.opacity === 1
  );
}

export type StickerId =
  | 'circle'
  | 'square'
  | 'triangle'
  | 'star'
  | 'heart'
  | 'diamond'
  | 'arrow'
  | 'sparkle'
  | 'badge';

export interface SpineClip {
  id: string;
  mediaType: 'video' | 'image';
  sourceId: number | string;
  sourcePath: string;
  proxyPath?: string;
  sourceDuration: number;
  /** Magnetic timeline start in project frames (maintained by repackSpine). */
  startFrame: number;
  /** Timeline span in project frames. */
  durationFrames: number;
  /** Source trim start (seconds). */
  inPoint: number;
  /** Source trim end (seconds). */
  outPoint: number;
  /** 0 = freeze frame, otherwise 0.25..4.0. */
  speed: number;
  fitMode: MediaFitMode;
  volume: number;
  muted: boolean;
  fadeIn: number;
  fadeOut: number;
  effects: ClipEffects;
  transform: ClipTransform;
  eq?: ClipAudioEQ;
  /** Transition between this clip and the next spine clip. */
  transition?: Transition;
  /** Neural keying pass + single-layer backdrop. */
  keyer?: ClipKeyer;
}

export interface OverlayItem {
  id: string;
  kind: 'text' | 'sticker';
  startFrame: number;
  durationFrames: number;
  text: string;
  stickerId?: StickerId;
  fontSize: number;
  fontFamily: string;
  fontColor: string;
  backgroundColor?: string;
  x: number;
  y: number;
  scale: number;
  rotation: number;
  opacity: number;
}

export interface AudioClip {
  id: string;
  sourceId: number | string;
  sourcePath: string;
  proxyPath?: string;
  filename?: string;
  sourceDuration: number;
  startFrame: number;
  durationFrames: number;
  inPoint: number;
  outPoint: number;
  volume: number;
  muted: boolean;
  fadeIn: number;
  fadeOut: number;
  eq?: ClipAudioEQ;
}

export interface Bookmark {
  id: string;
  time: number;
  label: string;
  color: string;
}

export const BOOKMARK_COLORS = [
  '#3b82f6',
  '#ef4444',
  '#22c55e',
  '#eab308',
  '#a855f7',
  '#ec4899',
] as const;

export type SelectedItem =
  | { lane: 'spine'; id: string }
  | { lane: 'overlays'; id: string }
  | { lane: 'audio'; id: string };

export interface LinearProjectState {
  schemaVersion: 2;
  spine: SpineClip[];
  overlays: OverlayItem[];
  audio: AudioClip[];
  bookmarks: Bookmark[];
  duration: number;
  playheadPosition: number;
  zoomLevel: number;
  scrollOffset: number;
  fps?: number;
  resolution?: { w: number; h: number };
  projectAssets?: ProjectAsset[];
}

export interface NLEProject {
  id: number;
  uuid?: string;
  name: string;
  width: number;
  height: number;
  fps: number;
  status?: string | null;
  cover_photo_id?: number | null;
  project_json?: LinearProjectState | Record<string, unknown> | string;
  created_at: string;
  updated_at: string;
}

export interface VideoClipAnalysis {
  clip_id: number;
  photo_id?: number;
  source_path: string;
  proxy_path?: string;
  duration: number;
  width: number;
  height: number;
  fps?: number;
  codec?: string;
  has_audio: boolean;
  proxy_status: string;
  /** True when the browser can decode the source without a proxy. */
  browser_compatible?: boolean;
  /** Background encode id to poll when `proxy_path` is not ready yet. */
  job_id?: string | null;
}

export interface ExportJobStatusResponse {
  job_id: string;
  status: 'queued' | 'processing' | 'ready' | 'error' | 'cancelled' | 'not_found';
  stage?: string;
  progress?: number;
  error?: string;
  size?: number;
}
