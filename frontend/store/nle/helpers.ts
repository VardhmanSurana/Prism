import type {
  AudioClip,
  OverlayItem,
  SelectedItem,
  SpineClip,
} from '@/types/nle';

let _idCounter = 0;

/**
 * nextClipId - Generates a unique clip identifier.
 */
export function nextClipId(): string {
  return `clip_${Date.now()}_${++_idCounter}`;
}

/**
 * nextOverlayId - Generates a unique overlay identifier.
 */
export function nextOverlayId(): string {
  return `overlay_${Date.now()}_${++_idCounter}`;
}

/**
 * nextAudioId - Generates a unique audio clip identifier.
 */
export function nextAudioId(): string {
  return `audio_${Date.now()}_${++_idCounter}`;
}

/**
 * nextBookmarkId - Generates a unique bookmark identifier.
 */
export function nextBookmarkId(): string {
  return `bm_${Date.now()}_${++_idCounter}`;
}

export const MAX_HISTORY = 30;

const IMAGE_EXTENSIONS = new Set([
  'jpg',
  'jpeg',
  'png',
  'webp',
  'gif',
  'bmp',
  'tiff',
  'tif',
  'heic',
  'heif',
  'avif',
  'raw',
  'cr2',
  'nef',
  'arw',
  'dng',
  'svg',
]);

const AUDIO_EXTENSIONS = new Set([
  'mp3',
  'wav',
  'flac',
  'aac',
  'ogg',
  'oga',
  'm4a',
  'wma',
  'aiff',
  'aif',
  'opus',
  'alac',
]);

/**
 * inferMediaType - Infers `'image' | 'audio' | 'video'` from a path/filename and optional explicit type.
 */
export function inferMediaType(
  pathOrFilename: string,
  explicitType?: string,
): 'video' | 'image' | 'audio' {
  const clean = pathOrFilename.split('?')[0].split('#')[0];
  const lastDot = clean.lastIndexOf('.');
  const ext = lastDot !== -1 ? clean.slice(lastDot + 1).toLowerCase() : '';

  if (AUDIO_EXTENSIONS.has(ext)) return 'audio';
  if (IMAGE_EXTENSIONS.has(ext)) return 'image';

  if (explicitType === 'audio') return 'audio';
  if (explicitType === 'image' || explicitType === 'photo') return 'image';
  if (explicitType === 'video') return 'video';

  return 'video';
}

/**
 * findSpineClip - Finds a SpineClip by id, returning the existing reference for selector stability.
 */
export function findSpineClip(
  spine: SpineClip[],
  id: string | null | undefined,
): SpineClip | null {
  if (!id) return null;
  return spine.find((c) => c.id === id) ?? null;
}

/**
 * findOverlayItem - Finds an OverlayItem by id, returning the existing reference for selector stability.
 */
export function findOverlayItem(
  overlays: OverlayItem[],
  id: string | null | undefined,
): OverlayItem | null {
  if (!id) return null;
  return overlays.find((item) => item.id === id) ?? null;
}

/**
 * findAudioClip - Finds an AudioClip by id, returning the existing reference for selector stability.
 */
export function findAudioClip(
  audio: AudioClip[],
  id: string | null | undefined,
): AudioClip | null {
  if (!id) return null;
  return audio.find((c) => c.id === id) ?? null;
}

/**
 * findSelectedItem - Resolves a SelectedItem across the three linear lanes without copying.
 */
export function findSelectedItem(
  lanes: { spine: SpineClip[]; overlays: OverlayItem[]; audio: AudioClip[] },
  selectedItem: SelectedItem | null | undefined,
): SpineClip | OverlayItem | AudioClip | null {
  if (!selectedItem) return null;
  switch (selectedItem.lane) {
    case 'spine':
      return findSpineClip(lanes.spine, selectedItem.id);
    case 'overlays':
      return findOverlayItem(lanes.overlays, selectedItem.id);
    case 'audio':
      return findAudioClip(lanes.audio, selectedItem.id);
  }
}
