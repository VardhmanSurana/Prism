import type { AudioClip, OverlayItem, SpineClip } from '@/types/nle';

export const MIN_SPINE_SPEED = 0.25;
export const MAX_SPINE_SPEED = 4.0;
export const MIN_CLIP_SPAN_SEC = 0.2;
const SNAP_THRESHOLD_FRAMES = 5;

/**
 * clipsOverlap - Returns true when two frame ranges `[startFrame, startFrame + durationFrames)` overlap.
 */
export const clipsOverlap = (
  a: { startFrame: number; durationFrames: number },
  b: { startFrame: number; durationFrames: number },
): boolean =>
  a.startFrame < b.startFrame + b.durationFrames &&
  b.startFrame < a.startFrame + a.durationFrames;

/**
 * clampSpineSpeed - Preserves 0 for freeze frames; otherwise clamps speed into [0.25, 4.0].
 */
export function clampSpineSpeed(speed: number): number {
  if (speed === 0) return 0;
  if (!Number.isFinite(speed)) return 1;
  return Math.max(MIN_SPINE_SPEED, Math.min(MAX_SPINE_SPEED, speed));
}

/**
 * repackSpine - Recomputes magnetic, gapless `startFrame`, normalized `speed`,
 * `durationFrames`, and clamped `transition.duration` across the video spine.
 */
export function repackSpine(spine: SpineClip[], fps = 30): SpineClip[] {
  const safeFps = Number.isFinite(fps) && fps > 0 ? fps : 30;
  let cursor = 0;

  const normalized = spine.map((clip) => {
    const speed = clampSpineSpeed(clip.speed);
    const sourceSpan = Math.max(0, clip.outPoint - clip.inPoint);
    const durationFrames =
      speed === 0
        ? Math.max(1, Math.round(clip.durationFrames))
        : Math.max(1, Math.round((sourceSpan / speed) * safeFps));

    const startFrame = cursor;
    cursor += durationFrames;

    return {
      ...clip,
      speed,
      startFrame,
      durationFrames,
    };
  });

  return normalized.map((clip, i) => {
    if (!clip.transition || i >= normalized.length - 1) return clip;
    const clipDurSec = clip.durationFrames / safeFps;
    const nextDurSec = normalized[i + 1].durationFrames / safeFps;
    const maxTransitionSec = 0.45 * Math.min(clipDurSec, nextDurSec);
    const rawDuration = Number.isFinite(clip.transition.duration)
      ? clip.transition.duration
      : 0;
    const clampedDuration = Math.max(0, Math.min(rawDuration, maxTransitionSec));
    if (clampedDuration === clip.transition.duration) return clip;
    return {
      ...clip,
      transition: {
        ...clip.transition,
        duration: clampedDuration,
      },
    };
  });
}

/**
 * computeLinearDuration - Computes total timeline duration in seconds across spine, overlays, and audio.
 */
export function computeLinearDuration(
  spine: SpineClip[],
  overlays: OverlayItem[],
  audio: AudioClip[],
  fps = 30,
): number {
  const safeFps = Number.isFinite(fps) && fps > 0 ? fps : 30;
  let maxEndFrame = 0;

  for (const clip of spine) {
    maxEndFrame = Math.max(maxEndFrame, clip.startFrame + clip.durationFrames);
  }
  for (const item of overlays) {
    maxEndFrame = Math.max(maxEndFrame, item.startFrame + item.durationFrames);
  }
  for (const clip of audio) {
    maxEndFrame = Math.max(maxEndFrame, clip.startFrame + clip.durationFrames);
  }

  return maxEndFrame / safeFps;
}

/**
 * snapFrame - Snaps a candidate start frame to timeline edges (0, playhead, spine edges, lane siblings).
 */
export function snapFrame(
  targetFrame: number,
  spine: SpineClip[],
  laneItems: Array<{ id: string; startFrame: number; durationFrames: number }>,
  excludeId: string,
  playheadPosition: number,
  fps: number,
  snapEnabled: boolean,
): number {
  const clamped = Math.max(0, Math.round(targetFrame));
  if (!snapEnabled) return clamped;

  const safeFps = Number.isFinite(fps) && fps > 0 ? fps : 30;
  const snapPoints: number[] = [0, Math.round(playheadPosition * safeFps)];

  for (const clip of spine) {
    snapPoints.push(clip.startFrame, clip.startFrame + clip.durationFrames);
  }
  for (const item of laneItems) {
    if (item.id === excludeId) continue;
    snapPoints.push(item.startFrame, item.startFrame + item.durationFrames);
  }

  let bestFrame = clamped;
  let bestDist = SNAP_THRESHOLD_FRAMES + 1;
  for (const pt of snapPoints) {
    const dist = Math.abs(clamped - pt);
    if (dist < bestDist) {
      bestDist = dist;
      bestFrame = pt;
    }
  }

  return Math.max(0, bestFrame);
}
