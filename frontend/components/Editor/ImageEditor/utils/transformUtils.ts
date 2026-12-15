import type { CropNormalizedRect } from '../CanvasArea/overlays/CropOverlay';

/**
 * Computes the minimum uniform scale factor required so that an image of
 * dimensions (width x height) rotated by `angleDeg` still completely covers
 * its unrotated bounding frame with no empty corner gaps.
 */
export function computeStraightenScale(angleDeg: number, width: number, height: number): number {
  const rad = (Math.abs(angleDeg) * Math.PI) / 180;
  if (rad === 0 || width <= 0 || height <= 0) return 1;
  // Cover the w×h frame with the rotated image: the rotated bounding box is
  // (w·cos + h·sin) × (w·sin + h·cos), so the worst axis decides the scale.
  const ratio = Math.max(width / height, height / width);
  return Math.cos(rad) + ratio * Math.sin(rad);
}

/// Normalises any angle to 0/90/180/270.
export function normalizeRotation(rotation: number): number {
  return ((Math.round(rotation) % 360) + 360) % 360;
}

export const ROTATION_ANIMATION_MS = 260;
export const ROTATION_ANIMATION_TRANSITION = `transform ${ROTATION_ANIMATION_MS}ms cubic-bezier(0.22, 1, 0.36, 1)`;

/// Shortest signed angular delta in [-180, 180) from `fromDeg` to `toDeg`.
export function shortestRotationDelta(fromDeg: number, toDeg: number): number {
  return ((toDeg - fromDeg + 540) % 360) - 180;
}

export function prefersReducedMotion(): boolean {
  return (
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  );
}

/// True when width and height swap under this rotation.
export function isQuarterTurn(rotation: number): boolean {
  const r = normalizeRotation(rotation);
  return r === 90 || r === 270;
}

/// The image's on-screen size once rotation is applied.
export function rotatedDimensions(
  width: number,
  height: number,
  rotation: number,
): { width: number; height: number } {
  return isQuarterTurn(rotation) ? { width: height, height: width } : { width, height };
}

/**
 * Rotates a normalized rect together with the image, so a selection keeps
 * covering the same content after a quarter turn.
 */
export function rotateNormalizedRect(
  rect: CropNormalizedRect,
  degree: number,
): CropNormalizedRect {
  const { x, y, width: w, height: h } = rect;
  let next: CropNormalizedRect;
  switch (normalizeRotation(degree)) {
    case 90:
      next = { x: 1 - y - h, y: x, width: h, height: w };
      break;
    case 180:
      next = { x: 1 - x - w, y: 1 - y - h, width: w, height: h };
      break;
    case 270:
      next = { x: y, y: 1 - x - w, width: h, height: w };
      break;
    default:
      return rect;
  }
  const clamp = (v: number) => Math.min(1, Math.max(0, v));
  return {
    x: clamp(next.x),
    y: clamp(next.y),
    width: clamp(next.width),
    height: clamp(next.height),
  };
}

// Lightweight pub/sub so StraightenRuler can drive LivePreviewCanvas at 60/120fps
// without triggering EditingMode React re-renders on every pointermove frame.
type StraightenPreviewListener = (angleDeg: number | null) => void;
const straightenPreviewListeners = new Set<StraightenPreviewListener>();

export function emitStraightenPreview(angleDeg: number | null): void {
  straightenPreviewListeners.forEach((fn) => fn(angleDeg));
}

export function subscribeStraightenPreview(fn: StraightenPreviewListener): () => void {
  straightenPreviewListeners.add(fn);
  return () => {
    straightenPreviewListeners.delete(fn);
  };
}

export function buildLivePreviewTransform(opts: {
  totalRotation?: number;
  straightenAngle?: number;
  flipH?: boolean;
  flipV?: boolean;
  rectWidth: number;
  rectHeight: number;
  perspective?: number;
  verticalPerspective?: number;
}): string | undefined {
  const totalRotation = opts.totalRotation || 0;
  const straightenAngle = opts.straightenAngle || 0;
  const angle = totalRotation + straightenAngle;
  const rad = (Math.abs(straightenAngle) * Math.PI) / 180;
  let straightenScale = 1;
  if (rad !== 0 && opts.rectWidth > 0 && opts.rectHeight > 0) {
    const ratio = Math.max(opts.rectWidth / opts.rectHeight, opts.rectHeight / opts.rectWidth);
    straightenScale = Math.cos(rad) + ratio * Math.sin(rad);
  }
  const sx = (opts.flipH ? -1 : 1) * straightenScale;
  const sy = (opts.flipV ? -1 : 1) * straightenScale;

  const parts: string[] = [];
  if (angle !== 0) parts.push(`rotate(${angle}deg)`);
  if (sx !== 1 || sy !== 1) parts.push(`scale(${sx}, ${sy})`);
  const pX = opts.perspective || 0;
  const pY = opts.verticalPerspective || 0;
  if (pX !== 0 || pY !== 0) {
    parts.push(`perspective(1000px) rotateY(${pX * 0.3}deg) rotateX(${pY * 0.3}deg)`);
  }
  return parts.length > 0 ? parts.join(' ') : undefined;
}

/**
 * Estimates a small auto-straighten correction angle (in degrees, clamped to [-15, 15])
 * by building a Sobel gradient orientation histogram on a 256px downscaled thumbnail
 * and finding the dominant near-horizontal / near-vertical structural tilt.
 */
export async function detectAutoStraightenAngle(imageSrc: string): Promise<number> {
  if (!imageSrc) return 0;
  return new Promise((resolve) => {
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => {
      try {
        const natW = img.naturalWidth;
        const natH = img.naturalHeight;
        if (natW <= 0 || natH <= 0) {
          resolve(0);
          return;
        }
        const maxDim = 256;
        const scale = Math.min(1, maxDim / Math.max(natW, natH));
        const w = Math.max(16, Math.round(natW * scale));
        const h = Math.max(16, Math.round(natH * scale));
        const canvas = document.createElement('canvas');
        canvas.width = w;
        canvas.height = h;
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        if (!ctx) {
          resolve(0);
          return;
        }
        ctx.drawImage(img, 0, 0, w, h);
        const { data } = ctx.getImageData(0, 0, w, h);

        // Luminance buffer
        const lum = new Float32Array(w * h);
        for (let i = 0; i < w * h; i++) {
          const idx = i * 4;
          lum[i] = 0.299 * data[idx] + 0.587 * data[idx + 1] + 0.114 * data[idx + 2];
        }

        // Histogram over [-15.0°, +15.0°] in 0.5° bins (61 bins)
        const minDeg = -15;
        const step = 0.5;
        const numBins = 61;
        const bins = new Float32Array(numBins);

        for (let y = 1; y < h - 1; y++) {
          for (let x = 1; x < w - 1; x++) {
            const i = y * w + x;
            const gx =
              -lum[i - w - 1] + lum[i - w + 1] -
              2 * lum[i - 1] + 2 * lum[i + 1] -
              lum[i + w - 1] + lum[i + w + 1];
            const gy =
              -lum[i - w - 1] - 2 * lum[i - w] - lum[i - w + 1] +
              lum[i + w - 1] + 2 * lum[i + w] + lum[i + w + 1];

            const mag = Math.hypot(gx, gy);
            if (mag < 25) continue;

            // Angle of the edge tangent relative to nearest cardinal axis (0° or 90°)
            let deg = (Math.atan2(gy, gx) * 180) / Math.PI;
            // Fold into [-45, 45]
            deg = ((deg + 45) % 90 + 90) % 90 - 45;
            if (deg < minDeg || deg > -minDeg) continue;

            const bin = Math.round((deg - minDeg) / step);
            if (bin >= 0 && bin < numBins) {
              bins[bin] += mag;
            }
          }
        }

        let bestBin = Math.floor(numBins / 2);
        let bestScore = -1;
        for (let b = 0; b < numBins; b++) {
          // Smooth 3-bin window
          const score =
            bins[b] +
            (b > 0 ? bins[b - 1] * 0.5 : 0) +
            (b < numBins - 1 ? bins[b + 1] * 0.5 : 0);
          if (score > bestScore) {
            bestScore = score;
            bestBin = b;
          }
        }

        const detectedTilt = minDeg + bestBin * step;
        // Correction is the negative of the detected tilt
        const correction = Math.round(-detectedTilt * 10) / 10;
        resolve(Math.abs(correction) < 0.3 ? 0 : correction);
      } catch {
        resolve(0);
      }
    };
    img.onerror = () => resolve(0);
    img.src = imageSrc;
  });
}

export interface TransformParams {
  cropRect?: CropNormalizedRect;
  totalRotation?: number;
  straightenAngle?: number;
  flipH?: boolean;
  flipV?: boolean;
}

/**
 * Renders `img` into a new offscreen canvas with `totalRotation` (0/90/180/270),
 * `straightenAngle` (with automatic corner-covering scale), `flipH`/`flipV`,
 * and normalized `cropRect` baked in.
 */
export function renderTransformedCanvas(
  img: HTMLImageElement,
  params: TransformParams,
): HTMLCanvasElement | null {
  const natW = img.naturalWidth;
  const natH = img.naturalHeight;
  if (natW <= 0 || natH <= 0) return null;

  const totalRotation = params.totalRotation || 0;
  const straightenAngle = params.straightenAngle || 0;
  const flipH = !!params.flipH;
  const flipV = !!params.flipV;

  const isQuarterTurn = Math.abs(totalRotation % 180) === 90;
  const frameW = isQuarterTurn ? natH : natW;
  const frameH = isQuarterTurn ? natW : natH;

  const crop = params.cropRect &&
    (params.cropRect.width < 0.985 || params.cropRect.height < 0.985 || params.cropRect.x > 0.015 || params.cropRect.y > 0.015)
    ? params.cropRect
    : { x: 0, y: 0, width: 1, height: 1 };

  const sx = Math.max(0, Math.round(crop.x * frameW));
  const sy = Math.max(0, Math.round(crop.y * frameH));
  const sw = Math.min(frameW - sx, Math.max(1, Math.round(crop.width * frameW)));
  const sh = Math.min(frameH - sy, Math.max(1, Math.round(crop.height * frameH)));

  const canvas = document.createElement('canvas');
  canvas.width = sw;
  canvas.height = sh;
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;

  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = 'high';

  const straightenScale = computeStraightenScale(straightenAngle, frameW, frameH);
  const totalRad = ((totalRotation + straightenAngle) * Math.PI) / 180;
  const scaleX = (flipH ? -1 : 1) * straightenScale;
  const scaleY = (flipV ? -1 : 1) * straightenScale;

  ctx.save();
  // Translate to the center of the full rotated frame, offset by the crop origin
  ctx.translate(frameW / 2 - sx, frameH / 2 - sy);
  ctx.rotate(totalRad);
  ctx.scale(scaleX, scaleY);
  ctx.drawImage(img, -natW / 2, -natH / 2, natW, natH);
  ctx.restore();

  return canvas;
}
