import React, { useRef } from 'react';
import { act, render } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { LivePreviewCanvas } from '../CanvasArea/overlays/LivePreviewCanvas';
import { CropOverlay } from '../CanvasArea/overlays/CropOverlay';
import { useImageRectSync } from '../CanvasArea/useImageRectSync';
import type { Adjustments } from '../filterEngine';

function renderCanvas(totalRotation: number, rect = { left: 0, top: 0, width: 300, height: 400 }) {
  const canvasRef: React.MutableRefObject<HTMLCanvasElement | null> = { current: null };
  return render(
    <LivePreviewCanvas
      rect={rect}
      sourceWidth={400}
      sourceHeight={300}
      adjustments={{} as Adjustments}
      hasDrawn
      comparePercent={null}
      canvasRef={canvasRef}
      totalRotation={totalRotation}
    />,
  ).container.querySelector('canvas') as HTMLCanvasElement;
}

describe('LivePreviewCanvas', () => {
  it('swaps the canvas box on quarter turns so the rotated image fills the frame', () => {
    const canvas = renderCanvas(90);
    // 400×300 bitmap shown in a 300×400 frame: box is 400×300, rotated to fit.
    expect(canvas.style.width).toBe('400px');
    expect(canvas.style.height).toBe('300px');
    expect(canvas.style.transform).toContain('rotate(90deg)');
  });

  it('keeps the plain box for half turns', () => {
    const canvas = renderCanvas(180);
    expect(canvas.style.width).toBe('100%');
    expect(canvas.style.height).toBe('100%');
    expect(canvas.style.transform).toContain('rotate(180deg)');
  });

  it('syncs the outer container without overwriting the rotated canvas box', () => {
    const Harness: React.FC = () => {
      const containerRef = useRef<HTMLDivElement | null>(null);
      const liveCanvasContainerRef = useRef<HTMLDivElement | null>(null);
      const canvasRef = useRef<HTMLCanvasElement | null>(null);
      const beforeImageRef = useRef<HTMLImageElement | null>(null);
      const annotationsContainerRef = useRef<HTMLDivElement | null>(null);
      const inpaintContainerRef = useRef<HTMLDivElement | null>(null);
      const faceBBoxContainerRef = useRef<HTMLDivElement | null>(null);
      const beforeLabelRef = useRef<HTMLDivElement | null>(null);
      const afterLabelRef = useRef<HTMLDivElement | null>(null);
      const compareDividerRef = useRef<HTMLDivElement | null>(null);
      const latestComparePercentRef = useRef(50);

      const sourceImg = { naturalWidth: 400, naturalHeight: 300 } as HTMLImageElement;
      const { imageRect } = useImageRectSync({
        containerRef,
        sourceImg,
        zoomPercent: 100,
        panOffset: { x: 0, y: 0 },
        totalRotation: 90,
        currentImageSrc: 'test.jpg',
        overlays: {
          liveCanvasContainerRef,
          beforeImageRef,
          annotationsContainerRef,
          inpaintContainerRef,
          faceBBoxContainerRef,
          beforeLabelRef,
          afterLabelRef,
          compareDividerRef,
        },
        latestComparePercentRef,
        onCanvasRedrawRequest: () => {},
      });

      const rect = imageRect ?? { left: 200, top: 50, width: 300, height: 400 };
      return (
        <div ref={containerRef} style={{ width: 800, height: 600 }}>
          <LivePreviewCanvas
            rect={rect}
            sourceWidth={400}
            sourceHeight={300}
            adjustments={{} as Adjustments}
            hasDrawn
            comparePercent={null}
            canvasRef={canvasRef}
            containerRef={liveCanvasContainerRef}
            totalRotation={90}
          />
        </div>
      );
    };

    const { container } = render(<Harness />);
    const canvas = container.querySelector('canvas') as HTMLCanvasElement;
    // Canvas box must remain centered & swapped (-50px, 50px, 400x300),
    // not overwritten with the outer container's left/top/width/height.
    expect(canvas.style.left).toBe('-50px');
    expect(canvas.style.top).toBe('50px');
    expect(canvas.style.width).toBe('400px');
    expect(canvas.style.height).toBe('300px');
  });

  it('animates rotation along the shortest angular path and clears transition after completion', () => {
    vi.useFakeTimers();
    try {
      const canvasRef: React.MutableRefObject<HTMLCanvasElement | null> = { current: null };
      const rect = { left: 0, top: 0, width: 400, height: 300 };
      const { container, rerender } = render(
        <LivePreviewCanvas
          rect={rect}
          sourceWidth={400}
          sourceHeight={300}
          adjustments={{} as Adjustments}
          hasDrawn
          comparePercent={null}
          canvasRef={canvasRef}
          totalRotation={270}
        />,
      );

      const canvas = container.querySelector('canvas') as HTMLCanvasElement;
      expect(canvas.style.transform).toContain('rotate(270deg)');
      expect(canvas.style.transition).toBe('');

      // 270 -> 0 (+90°): should unwrap to 360deg rather than spinning backwards to 0deg.
      rerender(
        <LivePreviewCanvas
          rect={rect}
          sourceWidth={400}
          sourceHeight={300}
          adjustments={{} as Adjustments}
          hasDrawn
          comparePercent={null}
          canvasRef={canvasRef}
          totalRotation={0}
        />,
      );

      expect(canvas.style.transform).toContain('rotate(360deg)');
      expect(canvas.style.transition).toContain('transform');

      act(() => {
        vi.advanceTimersByTime(260);
      });
      expect(canvas.style.transition).toBe('');
    } finally {
      vi.useRealTimers();
    }
  });

  it('animates CropOverlay with the same rotation transition and clears it after completion', () => {
    vi.useFakeTimers();
    try {
      const rect = { left: 0, top: 0, width: 400, height: 300 };
      const cropRect = { x: 0.1, y: 0.1, width: 0.8, height: 0.8 };
      const { container, rerender } = render(
        <CropOverlay
          rect={rect}
          cropRect={cropRect}
          onCropChange={() => {}}
          visible
          totalRotation={0}
        />,
      );

      const overlay = container.firstElementChild as HTMLElement;
      expect(overlay.style.transition).toBe('');

      rerender(
        <CropOverlay
          rect={{ left: 0, top: 0, width: 300, height: 400 }}
          cropRect={cropRect}
          onCropChange={() => {}}
          visible
          totalRotation={90}
        />,
      );

      expect(overlay.style.transform).toBe('rotate(0deg)');
      expect(overlay.style.transition).toContain('transform 260ms');

      act(() => {
        vi.advanceTimersByTime(260);
      });
      expect(overlay.style.transition).toBe('');
      expect(overlay.style.transform).toBe('');
    } finally {
      vi.useRealTimers();
    }
  });
});
