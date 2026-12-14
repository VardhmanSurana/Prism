/**
 * Linear preview helpers: pure playhead resolution for the 3-lane model
 * (spine / overlays / audio) plus 2D overlay-canvas drawing.
 *
 * Source-time math mirrors the FFmpeg export (backend_rust video_export):
 * spine sourceTime = inPoint + relativeTime * speed (speed 0 = freeze frame
 * at inPoint); keyed foreground/matte streams are pre-trimmed to the clip
 * in-point, so their media time excludes inPoint.
 */
import type { AudioClip, OverlayItem, SpineClip, StickerId, TransitionType } from '@/types/nle';

export function frameAtTime(playheadSec: number, fps: number): number {
  const safeFps = Number.isFinite(fps) && fps > 0 ? fps : 30;
  return Math.max(0, Math.round(playheadSec * safeFps));
}

/**
 * getActiveSpineClip - The single spine clip under the playhead, or null
 * past the end of the (gapless) spine. No previous-clip fallback: past the
 * end the preview is black.
 */
export function getActiveSpineClip(
  spine: SpineClip[],
  playheadSec: number,
  fps: number,
): SpineClip | null {
  const frame = frameAtTime(playheadSec, fps);
  return (
    spine.find((c) => frame >= c.startFrame && frame < c.startFrame + c.durationFrames) ?? null
  );
}

export interface ActiveTransition {
  /** Outgoing spine clip (owns `transition`). */
  clip: SpineClip;
  /** Incoming spine clip. */
  nextClip: SpineClip;
  type: TransitionType;
  /** 0..1 within the transition window. */
  progress: number;
  durationSec: number;
}

/**
 * getTransitionAtPlayhead - Seam transition active at the playhead, if any.
 * The window is the last `transition.duration` seconds of the outgoing clip.
 */
export function getTransitionAtPlayhead(
  spine: SpineClip[],
  playheadSec: number,
  fps: number,
): ActiveTransition | null {
  const frame = frameAtTime(playheadSec, fps);
  const safeFps = Number.isFinite(fps) && fps > 0 ? fps : 30;
  for (let i = 0; i < spine.length - 1; i++) {
    const clip = spine[i];
    const transition = clip.transition;
    if (!transition || transition.duration <= 0) continue;
    const durationFrames = Math.round(transition.duration * safeFps);
    if (durationFrames <= 0) continue;
    const endFrame = clip.startFrame + clip.durationFrames;
    const startFrame = endFrame - durationFrames;
    if (frame >= startFrame && frame < endFrame) {
      const progress = Math.min(1, Math.max(0, (frame - startFrame) / durationFrames));
      return {
        clip,
        nextClip: spine[i + 1],
        type: transition.type,
        progress,
        durationSec: transition.duration,
      };
    }
  }
  return null;
}

export function getActiveOverlays(
  overlays: OverlayItem[],
  playheadSec: number,
  fps: number,
): OverlayItem[] {
  const frame = frameAtTime(playheadSec, fps);
  return overlays.filter((o) => frame >= o.startFrame && frame < o.startFrame + o.durationFrames);
}

export function getActiveAudioClips(
  audio: AudioClip[],
  playheadSec: number,
  fps: number,
): AudioClip[] {
  const frame = frameAtTime(playheadSec, fps);
  return audio.filter((c) => frame >= c.startFrame && frame < c.startFrame + c.durationFrames);
}

/** clipMediaPath - Playback path for a spine clip (keyed plate wins). */
export function clipMediaPath(clip: SpineClip): string {
  return clip.keyer?.enabled && clip.keyer.foregroundPath
    ? clip.keyer.foregroundPath
    : clip.proxyPath || clip.sourcePath;
}

/**
 * spineSourceTime - Source seconds for a spine clip at the playhead.
 * Freeze frames (speed 0) stay at inPoint.
 */
export function spineSourceTime(clip: SpineClip, playheadSec: number, fps: number): number {
  const safeFps = Number.isFinite(fps) && fps > 0 ? fps : 30;
  if (clip.speed === 0) return clip.inPoint;
  const relative = Math.max(0, playheadSec - clip.startFrame / safeFps);
  return clip.inPoint + relative * clip.speed;
}

/** mediaTimeForSpineClip - Element currentTime (keyed streams exclude inPoint). */
export function mediaTimeForSpineClip(clip: SpineClip, playheadSec: number, fps: number): number {
  const sourceTime = spineSourceTime(clip, playheadSec, fps);
  return clip.keyer?.enabled ? Math.max(0, sourceTime - clip.inPoint) : Math.max(0, sourceTime);
}

/** audioSourceTime - Source seconds for an audio-lane clip at the playhead. */
export function audioSourceTime(clip: AudioClip, playheadSec: number, fps: number): number {
  const safeFps = Number.isFinite(fps) && fps > 0 ? fps : 30;
  const relative = Math.max(0, playheadSec - clip.startFrame / safeFps);
  return clip.inPoint + relative;
}

/**
 * stickerSizePx - Matches backend render_sticker_png sizing at project res.
 */
export function stickerSizePx(item: OverlayItem): number {
  const base = item.fontSize > 16 ? item.fontSize * 1.35 : 140;
  return Math.min(800, Math.max(24, base * (item.scale || 1)));
}

/**
 * traceStickerShape - Traces a sticker shape centered on (0,0) with the
 * given diameter, in the current canvas path. Mirrors the backend's
 * point_in_sticker shapes so preview and export agree.
 */
export function traceStickerShape(
  ctx: CanvasRenderingContext2D,
  stickerId: StickerId | string | undefined,
  diameter: number,
): void {
  const r = diameter / 2;
  ctx.beginPath();
  switch (stickerId) {
    case 'square': {
      const rad = r * 0.18;
      ctx.roundRect(-r, -r, diameter, diameter, rad);
      break;
    }
    case 'triangle':
      ctx.moveTo(0, -r);
      ctx.lineTo(r * 0.95, r * 0.8);
      ctx.lineTo(-r * 0.95, r * 0.8);
      ctx.closePath();
      break;
    case 'diamond':
      ctx.moveTo(0, -r);
      ctx.lineTo(r, 0);
      ctx.lineTo(0, r);
      ctx.lineTo(-r, 0);
      ctx.closePath();
      break;
    case 'heart':
      ctx.moveTo(0, r * 0.85);
      ctx.bezierCurveTo(-r * 1.15, r * 0.1, -r * 0.7, -r, 0, -r * 0.35);
      ctx.bezierCurveTo(r * 0.7, -r, r * 1.15, r * 0.1, 0, r * 0.85);
      ctx.closePath();
      break;
    case 'arrow':
      ctx.moveTo(-r, -r * 0.3);
      ctx.lineTo(-r * 0.1, -r * 0.3);
      ctx.lineTo(-r * 0.1, -r);
      ctx.lineTo(r, 0);
      ctx.lineTo(-r * 0.1, r);
      ctx.lineTo(-r * 0.1, r * 0.3);
      ctx.lineTo(-r, r * 0.3);
      ctx.closePath();
      break;
    case 'star':
    case 'sparkle':
    case 'badge': {
      const points = stickerId === 'star' ? 5 : stickerId === 'sparkle' ? 4 : 12;
      const innerRatio = stickerId === 'star' ? 0.45 : stickerId === 'sparkle' ? 0.18 : 0.82;
      for (let i = 0; i < points * 2; i++) {
        const rad = i % 2 === 0 ? r : r * innerRatio;
        const angle = (i * Math.PI) / points - Math.PI / 2;
        const x = Math.cos(angle) * rad;
        const y = Math.sin(angle) * rad;
        if (i === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      }
      ctx.closePath();
      break;
    }
    case 'circle':
    default:
      ctx.arc(0, 0, r, 0, Math.PI * 2);
      break;
  }
}

/**
 * drawOverlayItem - Renders one overlay onto a project-resolution 2D canvas.
 * Position is pixels-from-center (matching the export's drawtext offset);
 * text is centered horizontally, vertically centered on its anchor.
 */
export function drawOverlayItem(
  ctx: CanvasRenderingContext2D,
  item: OverlayItem,
  canvasWidth: number,
  canvasHeight: number,
): void {
  const scale = item.scale || 1;
  const cx = canvasWidth / 2 + (item.x || 0);
  const cy = canvasHeight / 2 + (item.y || 0);

  ctx.save();
  ctx.translate(cx, cy);
  if (item.rotation) ctx.rotate((item.rotation * Math.PI) / 180);
  ctx.globalAlpha = Math.min(1, Math.max(0, item.opacity ?? 1));

  if (item.kind === 'sticker' || item.stickerId) {
    const size = stickerSizePx(item);
    traceStickerShape(ctx, item.stickerId ?? 'star', size);
    ctx.fillStyle = item.fontColor || '#e5a93c';
    ctx.fill();
  } else if (item.text) {
    const fontSize = Math.max(1, (item.fontSize || 36) * scale);
    ctx.font = `${fontSize}px ${item.fontFamily || 'Arial'}, sans-serif`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    if (item.backgroundColor) {
      const metrics = ctx.measureText(item.text);
      const padX = fontSize * 0.45;
      const padY = fontSize * 0.3;
      const w = metrics.width + padX * 2;
      const h = fontSize + padY * 2;
      ctx.fillStyle = item.backgroundColor;
      ctx.beginPath();
      ctx.roundRect(-w / 2, -h / 2, w, h, Math.min(12, h / 3));
      ctx.fill();
    }
    ctx.fillStyle = item.fontColor || '#ffffff';
    ctx.fillText(item.text, 0, 0);
  }
  ctx.restore();
}
