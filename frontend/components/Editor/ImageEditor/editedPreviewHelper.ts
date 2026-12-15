/**
 * editedPreviewHelper.ts
 * Generates an image preview URL containing all active edits (live canvas
 * adjustments, healing strokes, and vector annotations) for transform & crop operations,
 * and remaps annotations when an image is cropped.
 */

import type { Annotation } from '@plugins/retouch-metadata/AnnotationsPanel/types';
import { applyAnnotations } from './exportPipeline/stages/annotationsStages';

export async function getEditedPreviewUrl(
  liveCanvas: HTMLCanvasElement | null,
  healingCanvas: HTMLCanvasElement | null,
  annotations?: Annotation[],
): Promise<string | null> {
  if (!liveCanvas || liveCanvas.width <= 0 || liveCanvas.height <= 0) return null;

  const hasHealing = !!healingCanvas && healingCanvas.width > 0 && healingCanvas.height > 0;
  const hasAnnotations = !!annotations && annotations.some(a => a.visible !== false);

  if (!hasHealing && !hasAnnotations) {
    try {
      return liveCanvas.toDataURL('image/jpeg', 0.95);
    } catch {
      return null;
    }
  }

  try {
    const tempCanvas = document.createElement('canvas');
    tempCanvas.width = liveCanvas.width;
    tempCanvas.height = liveCanvas.height;
    const ctx = tempCanvas.getContext('2d');
    if (!ctx) return liveCanvas.toDataURL('image/jpeg', 0.95);

    ctx.drawImage(liveCanvas, 0, 0);

    if (hasHealing) {
      ctx.drawImage(healingCanvas, 0, 0, tempCanvas.width, tempCanvas.height);
    }

    if (hasAnnotations) {
      await applyAnnotations(tempCanvas, annotations);
    }

    return tempCanvas.toDataURL('image/jpeg', 0.95);
  } catch (err) {
    console.warn('[getEditedPreviewUrl] Failed to composite preview:', err);
    try {
      return liveCanvas.toDataURL('image/jpeg', 0.95);
    } catch {
      return null;
    }
  }
}

/**
 * Rotates annotation geometry from the unrotated image space into the
 * displayed (rotated) frame, keeping 0..1000 normalized units. Crop remapping
 * must happen in the frame the user selected, not in the original image.
 */
export function rotateAnnotationToFrame(ann: Annotation, rotation: number): Annotation {
  const r = ((Math.round(rotation) % 360) + 360) % 360;
  if (r === 0) return ann;

  const map = (x: number, y: number) => {
    const nx = x / 1000;
    const ny = y / 1000;
    let rx: number;
    let ry: number;
    switch (r) {
      case 90:
        rx = 1 - ny;
        ry = nx;
        break;
      case 180:
        rx = 1 - nx;
        ry = 1 - ny;
        break;
      case 270:
        rx = ny;
        ry = 1 - nx;
        break;
      default:
        rx = nx;
        ry = ny;
    }
    return { x: rx * 1000, y: ry * 1000 };
  };

  const next: Annotation = { ...ann };
  if (ann.points && ann.points.length > 0) {
    next.points = ann.points.map(pt => map(pt.x, pt.y));
  }
  if (ann.bounds) {
    const corners = [
      map(ann.bounds.x, ann.bounds.y),
      map(ann.bounds.x + ann.bounds.w, ann.bounds.y),
      map(ann.bounds.x, ann.bounds.y + ann.bounds.h),
      map(ann.bounds.x + ann.bounds.w, ann.bounds.y + ann.bounds.h),
    ];
    const xs = corners.map(c => c.x);
    const ys = corners.map(c => c.y);
    const minX = Math.min(...xs);
    const minY = Math.min(...ys);
    next.bounds = {
      x: minX,
      y: minY,
      w: Math.max(...xs) - minX,
      h: Math.max(...ys) - minY,
    };
  }
  return next;
}

/**
 * Remap annotation points and bounds from the original image coordinate space
 * (0..1000 percentage units) to match newly cropped image bounds.
 */
export function remapAnnotationToCrop(
  ann: Annotation,
  cropX: number,
  cropY: number,
  cropW: number,
  cropH: number,
  natW: number,
  natH: number,
): Annotation {
  if (cropW <= 0 || cropH <= 0 || natW <= 0 || natH <= 0) return ann;

  const newAnn = { ...ann };

  if (newAnn.points && newAnn.points.length > 0) {
    newAnn.points = newAnn.points.map(pt => {
      const pxX = (pt.x / 1000) * natW;
      const pxY = (pt.y / 1000) * natH;
      const newX = ((pxX - cropX) / cropW) * 1000;
      const newY = ((pxY - cropY) / cropH) * 1000;
      return {
        x: Math.round(newX * 10) / 10,
        y: Math.round(newY * 10) / 10,
      };
    });
  }

  if (newAnn.bounds) {
    const pxX = (newAnn.bounds.x / 1000) * natW;
    const pxY = (newAnn.bounds.y / 1000) * natH;
    const pxW = (newAnn.bounds.w / 1000) * natW;
    const pxH = (newAnn.bounds.h / 1000) * natH;

    const newX = ((pxX - cropX) / cropW) * 1000;
    const newY = ((pxY - cropY) / cropH) * 1000;
    const newW = (pxW / cropW) * 1000;
    const newH = (pxH / cropH) * 1000;

    newAnn.bounds = {
      x: Math.round(newX * 10) / 10,
      y: Math.round(newY * 10) / 10,
      w: Math.round(newW * 10) / 10,
      h: Math.round(newH * 10) / 10,
    };
  }

  return newAnn;
}
