/**
 * LivePreviewCanvas.tsx
 * The high-quality canvas overlay that draws the filtered preview every tick.
 */
import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Adjustments } from '../../filterEngine';
import { ImageRect, overlayStyle } from '../imageRect';
import {
  buildLivePreviewTransform,
  isQuarterTurn,
  prefersReducedMotion,
  ROTATION_ANIMATION_MS,
  ROTATION_ANIMATION_TRANSITION,
  shortestRotationDelta,
  subscribeStraightenPreview,
} from '../../utils/transformUtils';

export interface LivePreviewCanvasProps {
  rect: ImageRect;
  sourceWidth: number;
  sourceHeight: number;
  adjustments: Adjustments;
  hasDrawn: boolean;
  comparePercent: number | null;
  canvasRef: React.MutableRefObject<HTMLCanvasElement | null>;
  containerRef?: React.MutableRefObject<HTMLDivElement | null>;
  totalRotation?: number;
  straightenAngle?: number;
  flipH?: boolean;
  flipV?: boolean;
}

export const LivePreviewCanvas: React.FC<LivePreviewCanvasProps> = (p) => {
  const latestPreviewDegRef = useRef<number | null>(null);
  const nextTotal = p.totalRotation ?? 0;
  const [unwrappedRotation, setUnwrappedRotation] = useState(nextTotal);
  const [isAnimatingRotation, setIsAnimatingRotation] = useState(false);
  const prevTotalRef = useRef(nextTotal);
  const animTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useLayoutEffect(() => {
    if (prevTotalRef.current === nextTotal) return;
    const prev = prevTotalRef.current;
    prevTotalRef.current = nextTotal;

    if (!p.hasDrawn) {
      setUnwrappedRotation(nextTotal);
      setIsAnimatingRotation(false);
      return;
    }

    const delta = shortestRotationDelta(prev, nextTotal);
    setUnwrappedRotation((r) => r + delta);

    if (!prefersReducedMotion()) {
      setIsAnimatingRotation(true);
      if (animTimerRef.current) clearTimeout(animTimerRef.current);
      animTimerRef.current = setTimeout(() => {
        setIsAnimatingRotation(false);
      }, ROTATION_ANIMATION_MS);
    }
  }, [nextTotal, p.hasDrawn]);

  useEffect(() => () => {
    if (animTimerRef.current) clearTimeout(animTimerRef.current);
  }, []);

  // Once React commits the new straightenAngle prop, clear the override ref
  useEffect(() => {
    latestPreviewDegRef.current = null;
  }, [p.straightenAngle]);

  const effectiveStraighten = latestPreviewDegRef.current ?? p.straightenAngle;

  const transform = buildLivePreviewTransform({
    totalRotation: unwrappedRotation,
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
        totalRotation: unwrappedRotation,
        straightenAngle: previewDeg ?? p.straightenAngle,
        flipH: p.flipH,
        flipV: p.flipV,
        rectWidth: p.rect.width,
        rectHeight: p.rect.height,
        perspective: p.adjustments.perspective,
        verticalPerspective: p.adjustments.verticalPerspective,
      });
      el.style.transition = '';
      el.style.transform = next || '';
    });
  }, [
    p.canvasRef,
    unwrappedRotation,
    p.straightenAngle,
    p.flipH,
    p.flipV,
    p.rect.width,
    p.rect.height,
    p.adjustments.perspective,
    p.adjustments.verticalPerspective,
  ]);

  // The canvas bitmap is the unrotated image, so for a quarter turn its CSS box
  // must be the container's dimensions swapped: rotating that box by 90° covers
  // the frame exactly, with no letterbox and no clipping.
  const quarterTurn = isQuarterTurn(p.totalRotation ?? 0);
  const canvasBox: React.CSSProperties = quarterTurn
    ? {
        position: 'absolute',
        left: (p.rect.width - p.rect.height) / 2,
        top: (p.rect.height - p.rect.width) / 2,
        width: p.rect.height,
        height: p.rect.width,
      }
    : { width: '100%', height: '100%' };

  return (
    <div
      ref={p.containerRef}
      className={`absolute pointer-events-none z-10 ${
        isAnimatingRotation && p.comparePercent === null ? 'overflow-visible' : 'overflow-hidden'
      }`}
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
        className={`block will-change-transform ${
          p.adjustments.background?.enabled && p.adjustments.background?.backdrop === 'transparent'
            ? 'transparency-checkerboard'
            : ''
        }`}
        style={{
          ...canvasBox,
          transform,
          transformOrigin: 'center center',
          transition: isAnimatingRotation ? ROTATION_ANIMATION_TRANSITION : undefined,
        }}
      />
    </div>
  );
};
