/**
 * LivePreviewCanvas.tsx
 * The high-quality canvas overlay that draws the filtered preview every tick.
 */
import React, { useEffect, useRef } from 'react';
import { Adjustments } from '../../filterEngine';
import { ImageRect, overlayStyle } from '../imageRect';
import { buildLivePreviewTransform, subscribeStraightenPreview } from '../../utils/transformUtils';

export interface LivePreviewCanvasProps {
  rect: ImageRect;
  sourceWidth: number;
  sourceHeight: number;
  adjustments: Adjustments;
  hasDrawn: boolean;
  comparePercent: number | null;
  canvasRef: React.MutableRefObject<HTMLCanvasElement | null>;
  totalRotation?: number;
  straightenAngle?: number;
  flipH?: boolean;
  flipV?: boolean;
}

export const LivePreviewCanvas: React.FC<LivePreviewCanvasProps> = (p) => {
  const latestPreviewDegRef = useRef<number | null>(null);

  // Once React commits the new straightenAngle prop, clear the override ref
  useEffect(() => {
    latestPreviewDegRef.current = null;
  }, [p.straightenAngle]);

  const effectiveStraighten = latestPreviewDegRef.current ?? p.straightenAngle;

  const transform = buildLivePreviewTransform({
    totalRotation: p.totalRotation,
    straightenAngle: effectiveStraighten,
    flipH: p.flipH,
    flipV: p.flipV,
    rectWidth: p.rect.width,
    rectHeight: p.rect.height,
    perspective: p.adjustments.perspective,
    verticalPerspective: p.adjustments.verticalPerspective,
  });

  // Fast-path DOM transform updates during StraightenRuler drag/inertia (0 React re-renders)
  useEffect(() => {
    return subscribeStraightenPreview((previewDeg) => {
      latestPreviewDegRef.current = previewDeg;
      const el = p.canvasRef.current;
      if (!el) return;
      const next = buildLivePreviewTransform({
        totalRotation: p.totalRotation,
        straightenAngle: previewDeg ?? p.straightenAngle,
        flipH: p.flipH,
        flipV: p.flipV,
        rectWidth: p.rect.width,
        rectHeight: p.rect.height,
        perspective: p.adjustments.perspective,
        verticalPerspective: p.adjustments.verticalPerspective,
      });
      el.style.transform = next || '';
    });
  }, [
    p.canvasRef,
    p.totalRotation,
    p.straightenAngle,
    p.flipH,
    p.flipV,
    p.rect.width,
    p.rect.height,
    p.adjustments.perspective,
    p.adjustments.verticalPerspective,
  ]);

  return (
    <div
      className="absolute pointer-events-none z-10 overflow-hidden"
      style={overlayStyle(p.rect, {
        opacity: p.hasDrawn ? 1 : 0,
        clipPath: p.comparePercent !== null
          ? `polygon(${p.comparePercent}% 0, 100% 0, 100% 100%, ${p.comparePercent}% 100%)`
          : undefined,
      })}
    >
      <canvas
        ref={p.canvasRef}
        width={p.sourceWidth || 1}
        height={p.sourceHeight || 1}
        className={`w-full h-full block will-change-transform ${
          p.adjustments.background?.enabled && p.adjustments.background?.backdrop === 'transparent'
            ? 'transparency-checkerboard'
            : ''
        }`}
        style={{
          transform,
          transformOrigin: 'center center',
        }}
      />
    </div>
  );
};
