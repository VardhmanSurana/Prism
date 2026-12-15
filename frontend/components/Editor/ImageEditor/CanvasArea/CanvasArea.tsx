/**
 * CanvasArea.tsx
 * Orchestrator: composes the extracted hooks (zoom, pan, compare, image loader,
 * cropper setup) and mounts the overlay sub-components over the cropper viewport.
 */
import React, { useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { ToolId } from '../Sidebar';
import { Adjustments } from '../filterEngine';
import type { InpaintCanvasHandle } from '@plugins/ai-vision';
import type { Annotation, DrawToolId } from '@plugins/retouch-metadata/AnnotationsPanel/types';
import { drawFilteredImageToCanvas } from '../canvasDrawing';
import type { CanvasAreaProps } from '../CanvasArea.types';

import { rotatedDimensions } from '../utils/transformUtils';
import { useCanvasZoom } from '../useCanvasZoom';
import { useCtrlPan } from '../useCtrlPan';
import { useCompareSlider } from '../useCompareSlider';
import { useImageLoader } from '../useImageLoader';
import {
  AnnotationsOverlay,
  BeforeImageLayer,
  CanvasFilters,
  CanvasSavingOverlay,
  CompareOverlay,
  CropOverlay,
  FaceBBoxOverlayHost,
  InpaintOverlay,
  LivePreviewCanvas,
  useImageRectSync,
  ZoomControlsHost,
  type ImageRect,
} from './index';

export const CanvasArea: React.FC<CanvasAreaProps> = (p) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const imgRef = useRef<HTMLImageElement>(null);
  const [canvasDrawKey, setCanvasDrawKey] = useState(0);
  const [hasDrawnCanvas, setHasDrawnCanvas] = useState(false);
  const [panOffset, setPanOffset] = useState<{ x: number; y: number }>({ x: 0, y: 0 });

  // Overlay container refs
  const liveCanvasContainerRef = useRef<HTMLDivElement | null>(null);
  const liveCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const beforeImageRef = useRef<HTMLImageElement | null>(null);
  const annotationsContainerRef = useRef<HTMLDivElement | null>(null);
  const inpaintContainerRef = useRef<HTMLDivElement | null>(null);
  const faceBBoxContainerRef = useRef<HTMLDivElement | null>(null);
  const beforeLabelRef = useRef<HTMLDivElement | null>(null);
  const afterLabelRef = useRef<HTMLDivElement | null>(null);
  const compareDividerRef = useRef<HTMLDivElement | null>(null);
  const latestComparePercentRef = useRef<number>(50);

  const handleCanvasRedrawRequest = useCallback(() => setCanvasDrawKey(k => k + 1), []);

  const { sourceImg, blendImg, backgroundMaskImg, customBackdropImg, portraitMasksRef } = useImageLoader({
    currentImageSrc: p.currentImageSrc,
    adjustments: p.adjustments,
  });

  const [zoomPercent, setZoomPercent] = useState(100);

  const { updateImageRect, imageRect, isDraggingSliderRef } = useImageRectSync({
    containerRef,
    sourceImg,
    zoomPercent,
    panOffset,
    totalRotation: p.totalRotation,
    cropperRef: p.cropperRef,
    currentImageSrc: p.currentImageSrc,
    overlays: {
      liveCanvasContainerRef, beforeImageRef, annotationsContainerRef,
      inpaintContainerRef, faceBBoxContainerRef,
      beforeLabelRef, afterLabelRef, compareDividerRef,
    },
    latestComparePercentRef,
    onCanvasRedrawRequest: handleCanvasRedrawRequest,
  });

  const { handleZoomIn, handleZoomOut, handleZoomReset, handleZoomToPercent } = useCanvasZoom({
    updateImageRect,
    onZoomChange: setZoomPercent,
  });

  const handlePan = useCallback((dx: number, dy: number) => {
    setPanOffset(prev => ({ x: prev.x + dx, y: prev.y + dy }));
  }, []);

  const { isCtrlPressed, isDragging } = useCtrlPan({
    containerRef,
    updateImageRect,
    onPan: handlePan,
  });

  const { comparePercent, handleComparePointerDown, handleComparePointerMove, handleComparePointerUp } = useCompareSlider({
    containerRef,
    latestImageRectRef: { current: imageRect } as React.MutableRefObject<ImageRect | null>,
  });

  useEffectLatestComparePercent(comparePercent, latestComparePercentRef);

  // Natural size after rotation: the frame swaps for quarter turns.
  const displayedImageSize = useMemo(
    () =>
      sourceImg
        ? rotatedDimensions(sourceImg.naturalWidth, sourceImg.naturalHeight, p.totalRotation ?? 0)
        : null,
    [sourceImg, p.totalRotation],
  );

  // Effective image rect (with fallback when cropper hasn't reported yet)
  const effectiveImageRect: ImageRect | null = useMemo(() => {
    if (imageRect && imageRect.width > 0 && imageRect.height > 0) return imageRect;
    if (displayedImageSize && displayedImageSize.width > 0 && displayedImageSize.height > 0 && containerRef.current) {
      const cw = containerRef.current.clientWidth || window.innerWidth;
      const ch = containerRef.current.clientHeight || window.innerHeight;
      if (cw > 0 && ch > 0) {
        const scale = Math.min((cw * 0.95) / displayedImageSize.width, (ch * 0.95) / displayedImageSize.height);
        const w = Math.round(displayedImageSize.width * scale);
        const h = Math.round(displayedImageSize.height * scale);
        return { left: Math.round((cw - w) / 2), top: Math.round((ch - h) / 2), width: w, height: h };
      }
    }
    return null;
  }, [imageRect, displayedImageSize]);

  useEffectRedrawCanvas({
    activeTool: p.activeTool, sourceImg, blendImg, backgroundMaskImg, customBackdropImg,
    adjustments: p.adjustments, curvesTable: p.curvesTable, isDraggingSliderRef,
    portraitMasksRef, layers: p.adjustments.layers ?? null, canvasDrawKey,
    imageRect, effectiveImageRect, liveCanvasRef, onDrawn: () => setHasDrawnCanvas(true),
  });

  useEffectResetHasDrawn(p.currentImageSrc, setHasDrawnCanvas);

  // Disable annotations live update when not active
  const isAnnotationsActive = p.activeTool === 'annotations';
  const annotationsHaveContent = (p.annotations?.length ?? 0) > 0;
  const showAnnotations =
    !!effectiveImageRect &&
    Number.isFinite(effectiveImageRect.width) && effectiveImageRect.width > 0 &&
    Number.isFinite(effectiveImageRect.height) && effectiveImageRect.height > 0 &&
    !p.isComparing &&
    (isAnnotationsActive || (annotationsHaveContent && p.activeTool !== 'transform'));

  const showFaceBBox =
    !!p.faces && p.faces.length > 0 &&
    !!effectiveImageRect &&
    !p.isComparing &&
    (p.activeTool === 'portrait' || p.activeTool === 'adjust');

  const effectiveFilter = (p.isComparing || p.activeTool === 'transform') ? 'none' : p.filterString;
  const isTransparentBg =
    p.adjustments.background?.enabled && p.adjustments.background?.backdrop === 'transparent';
  const vignetteOpacity = (p.isComparing || p.activeTool === 'transform') ? 0 : Math.min(0.9, Math.abs((p.adjustments.vignette || 0) / 100));
  const vignetteColor = (p.adjustments.vignette ?? 0) < 0 ? '0, 0, 0' : '255, 255, 255';
  const vignetteBlend = (p.adjustments.vignette ?? 0) < 0 ? 'multiply' : 'normal';

  return (
    <div className="flex-1 flex flex-col min-w-0 bg-[var(--bg-primary)] overflow-hidden">
      <div
        ref={containerRef}
        className={`flex-1 min-w-0 relative bg-[var(--bg-primary)] overflow-hidden ${
          isCtrlPressed ? (isDragging ? 'ctrl-grabbing-active' : 'ctrl-grab-active') : ''
        }`}
        style={{
          '--cropper-filter': effectiveFilter,
          '--vignette-opacity': vignetteOpacity,
          '--vignette-color': vignetteColor,
          '--vignette-blend-mode': vignetteBlend,
        } as React.CSSProperties}
      >
        <img
          ref={imgRef}
          src={p.currentImageSrc}
          alt=""
          style={{ display: 'none' }}
          crossOrigin="anonymous"
        />

        {p.isComparing && effectiveImageRect && (
          <BeforeImageLayer
            rect={effectiveImageRect}
            src={p.currentImageSrc}
            adjustments={p.adjustments}
            beforeImageRef={beforeImageRef}
          />
        )}

        {effectiveImageRect && sourceImg && (
          <LivePreviewCanvas
            rect={effectiveImageRect}
            sourceWidth={sourceImg.naturalWidth}
            sourceHeight={sourceImg.naturalHeight}
            adjustments={p.adjustments}
            hasDrawn={hasDrawnCanvas}
            comparePercent={p.isComparing ? comparePercent : null}
            canvasRef={liveCanvasRef}
            containerRef={liveCanvasContainerRef}
            totalRotation={p.totalRotation}
            straightenAngle={p.straightenAngle}
            flipH={p.flipH}
            flipV={p.flipV}
          />
        )}

        {p.activeTool === 'transform' && effectiveImageRect && p.cropRect && p.onCropChange && (
          <CropOverlay
            rect={effectiveImageRect}
            cropRect={p.cropRect}
            onCropChange={p.onCropChange}
            aspectRatio={p.aspectRatio}
            visible={true}
            naturalWidth={displayedImageSize?.width}
            naturalHeight={displayedImageSize?.height}
            totalRotation={p.totalRotation}
          />
        )}

        {showAnnotations && effectiveImageRect && (
          <AnnotationsOverlay
            rect={effectiveImageRect}
            containerRef={annotationsContainerRef}
            activeTool={p.activeTool as string}
            annotations={p.annotations ?? []}
            onAnnotationsChange={p.onAnnotationsChange ?? (() => {})}
            onStartGesture={p.onStartGesture}
            onEndGesture={p.onEndGesture}
            activeDrawTool={p.activeDrawTool ?? 'freehand'}
            setActiveDrawTool={p.setActiveDrawTool as ((t: DrawToolId) => void) | undefined}
            activeColor={p.activeColor ?? '#ef4444'}
            strokeWidth={p.strokeWidth ?? 4}
            eraserSize={p.eraserSize ?? 35}
            selectedAnnId={p.selectedAnnId ?? null}
            setSelectedAnnId={p.setSelectedAnnId as ((id: string | null) => void) | undefined}
            selectedAnnIds={p.selectedAnnIds}
            setSelectedAnnIds={p.setSelectedAnnIds}
            userChangedStyleRef={p.userChangedStyleRef ?? { current: false }}
            fontFamily={p.fontFamily}
            setFontFamily={p.setFontFamily}
            fontSize={p.fontSize}
            setFontSize={p.setFontSize}
            fontWeight={p.fontWeight}
            setWeight={p.setWeight}
            fontStyle={p.fontStyle}
            setStyle={p.setStyle}
            textDecoration={p.textDecoration}
            setDecoration={p.setDecoration}
            textAlign={p.textAlign}
            setTextAlign={p.setTextAlign}
            lineHeight={p.lineHeight}
            setLineHeight={p.setLineHeight}
            letterSpacing={p.letterSpacing}
            setLetterSpacing={p.setLetterSpacing}
            onUpdateTextProps={p.onUpdateTextProps}
            doodleText={p.doodleText}
            setDoodleText={p.setDoodleText}
            doodleFontSize={p.doodleFontSize}
            setDoodleFontSize={p.setDoodleFontSize}
            doodleFontFamily={p.doodleFontFamily}
            setDoodleFontFamily={p.setDoodleFontFamily}
            showDoodleGuide={p.showDoodleGuide}
            setShowDoodleGuide={p.setShowDoodleGuide}
            penSettings={p.penSettings}
          />
        )}

        {p.activeTool === 'inpaint' && effectiveImageRect && (
          <InpaintOverlay
            rect={effectiveImageRect}
            imageUrl={p.currentImageSrc}
            mode={p.inpaintMode ?? 'brush'}
            brushSize={p.brushSize ?? 50}
            brushHardness={p.brushHardness ?? 80}
            canvasRef={p.inpaintCanvasRef as React.Ref<InpaintCanvasHandle>}
            initialMask={p.inpaintMask}
            onMaskChange={p.onInpaintMaskChange ?? (() => {})}
            onStrokeComplete={p.onInpaintStrokeComplete}
            onInteractivePointsChange={p.onInteractivePointsChange}
            showMaskPreview={p.showMaskPreview ?? true}
            maskOpacity={p.maskOpacity ?? 60}
            containerRef={inpaintContainerRef}
          />
        )}

        {showFaceBBox && effectiveImageRect && (
          <FaceBBoxOverlayHost
            rect={effectiveImageRect}
            faces={p.faces!}
            naturalWidth={sourceImg?.naturalWidth || imgRef.current?.naturalWidth || effectiveImageRect.width}
            naturalHeight={sourceImg?.naturalHeight || imgRef.current?.naturalHeight || effectiveImageRect.height}
            selectedFaceIndex={p.selectedFaceIndex ?? null}
            onSelectFace={p.onSelectFace}
            showLandmarks={p.activeTool === 'portrait'}
            active={!isCtrlPressed}
            containerRef={faceBBoxContainerRef}
          />
        )}

        <CanvasSavingOverlay visible={p.isSaving} />

        {p.isComparing && effectiveImageRect && (
          <CompareOverlay
            rect={effectiveImageRect}
            comparePercent={comparePercent}
            beforeLabelRef={beforeLabelRef}
            afterLabelRef={afterLabelRef}
            compareDividerRef={compareDividerRef}
            onPointerDown={handleComparePointerDown}
            onPointerMove={handleComparePointerMove}
            onPointerUp={handleComparePointerUp}
          />
        )}

        <CanvasFilters adjustments={p.adjustments} curvesTable={p.curvesTable} />

        <ZoomControlsHost
          visible={!p.isSaving}
          zoomPercent={zoomPercent}
          onZoomIn={handleZoomIn}
          onZoomOut={handleZoomOut}
          onReset={handleZoomReset}
          onZoomTo={handleZoomToPercent}
        />
      </div>
    </div>
  );
};

function useEffectLatestComparePercent(value: number, ref: React.MutableRefObject<number>) {
  useLayoutEffect(() => {
    ref.current = value;
  }, [value, ref]);
}

function useEffectResetHasDrawn(src: string, setHasDrawn: (b: boolean) => void) {
  useLayoutEffect(() => {
    setHasDrawn(false);
  }, [src, setHasDrawn]);
}

interface UseEffectRedrawParams {
  activeTool: ToolId | null;
  sourceImg: HTMLImageElement | null;
  blendImg: HTMLImageElement | null;
  backgroundMaskImg: HTMLImageElement | null;
  customBackdropImg: HTMLImageElement | null;
  adjustments: Adjustments;
  curvesTable: { r: string; g: string; b: string };
  isDraggingSliderRef: React.MutableRefObject<boolean>;
  portraitMasksRef: React.MutableRefObject<unknown>;
  layers: unknown;
  canvasDrawKey: number;
  imageRect: ImageRect | null;
  effectiveImageRect: ImageRect | null;
  liveCanvasRef: React.RefObject<HTMLCanvasElement | null>;
  onDrawn: () => void;
}

function useEffectRedrawCanvas(p: UseEffectRedrawParams) {
  useLayoutEffect(() => {
    const canvas = p.liveCanvasRef.current;
    if (!canvas || !p.sourceImg) return;
    drawFilteredImageToCanvas(
      canvas,
      p.sourceImg,
      p.blendImg,
      p.adjustments,
      p.curvesTable,
      p.isDraggingSliderRef.current,
      (p.portraitMasksRef.current as any) ?? undefined,
      p.backgroundMaskImg,
      p.customBackdropImg,
      (p.layers as any) ?? null,
    );
    p.onDrawn();
  }, [
    p.sourceImg, p.blendImg, p.backgroundMaskImg, p.customBackdropImg,
    p.adjustments, p.curvesTable, p.activeTool, p.canvasDrawKey,
    p.imageRect, p.effectiveImageRect, p.liveCanvasRef, p.isDraggingSliderRef,
    p.portraitMasksRef, p.layers, p.onDrawn,
  ]);
}

// Re-export so consumers (e.g. EditingMode) keep using the same import path.
export type { CanvasAreaProps } from '../CanvasArea.types';
