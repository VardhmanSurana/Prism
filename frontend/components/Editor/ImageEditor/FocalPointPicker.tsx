import React, { useState, useRef, useCallback } from 'react';
import { motion } from 'motion/react';
import { Crosshair, RotateCcw } from 'lucide-react';

export interface FocalPoint {
  /** Normalized horizontal coordinate in [0, 100]. */
  x: number;
  /** Normalized vertical coordinate in [0, 100]. */
  y: number;
}

interface CropPreset {
  label: string;
  ratio: number;
  aspectClass: string;
}

const CROP_PRESETS: CropPreset[] = [
  { label: '16:9', ratio: 16 / 9, aspectClass: 'aspect-video' },
  { label: '4:3', ratio: 4 / 3, aspectClass: 'aspect-[4/3]' },
  { label: '1:1', ratio: 1, aspectClass: 'aspect-square' },
  { label: '4:5', ratio: 4 / 5, aspectClass: 'aspect-[4/5]' },
  { label: '9:16', ratio: 9 / 16, aspectClass: 'aspect-[9/16]' },
];

interface FocalPointPickerProps {
  imageSrc?: string;
  currentRatio?: number;
  onSelectCrop?: (ratio: number, focalNormalized: { x: number; y: number }) => void;
}

/**
 * Compute normalized crop box [0..100]% for a hovered aspect ratio centered on `focal`,
 * assuming a square/image-relative preview overlay when image aspect is unknown or measured.
 */
function computeOverlayBox(
  imgAspect: number,
  targetRatio: number,
  focal: FocalPoint,
): { left: number; top: number; width: number; height: number } {
  let width = 100;
  let height = 100;
  if (imgAspect > targetRatio) {
    width = (targetRatio / imgAspect) * 100;
  } else if (imgAspect < targetRatio) {
    height = (imgAspect / targetRatio) * 100;
  }
  const left = Math.max(0, Math.min(100 - width, focal.x - width / 2));
  const top = Math.max(0, Math.min(100 - height, focal.y - height / 2));
  return { left, top, width, height };
}

/**
 * FocalPointPicker - Interactive focal-point selector with live multi-aspect crop
 * previews and hover cutout visualization (inspired by Kokonut UI MD-03).
 */
export const FocalPointPicker: React.FC<FocalPointPickerProps> = ({
  imageSrc,
  currentRatio,
  onSelectCrop,
}) => {
  const [focal, setFocal] = useState<FocalPoint>({ x: 50, y: 50 });
  const [isDragging, setIsDragging] = useState(false);
  const [hoveredRatio, setHoveredRatio] = useState<number | null>(null);
  const [imgAspect, setImgAspect] = useState<number>(1.5);
  const containerRef = useRef<HTMLDivElement>(null);

  const updateFromPointer = useCallback(
    (clientX: number, clientY: number) => {
      const el = containerRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const x = Math.max(0, Math.min(100, ((clientX - rect.left) / rect.width) * 100));
      const y = Math.max(0, Math.min(100, ((clientY - rect.top) / rect.height) * 100));
      const next = { x: Math.round(x * 10) / 10, y: Math.round(y * 10) / 10 };
      setFocal(next);
      if (currentRatio && !isNaN(currentRatio) && currentRatio > 0 && onSelectCrop) {
        onSelectCrop(currentRatio, { x: next.x / 100, y: next.y / 100 });
      }
    },
    [currentRatio, onSelectCrop],
  );

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    setIsDragging(true);
    updateFromPointer(e.clientX, e.clientY);
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!isDragging) return;
    updateFromPointer(e.clientX, e.clientY);
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!isDragging) return;
    setIsDragging(false);
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      // Ignore if pointer capture was already released.
    }
  };

  const handleReset = () => {
    const center = { x: 50, y: 50 };
    setFocal(center);
    if (currentRatio && !isNaN(currentRatio) && currentRatio > 0 && onSelectCrop) {
      onSelectCrop(currentRatio, { x: 0.5, y: 0.5 });
    }
  };

  if (!imageSrc) {
    return null;
  }

  const overlayBox =
    hoveredRatio !== null ? computeOverlayBox(imgAspect, hoveredRatio, focal) : null;

  return (
    <div className="space-y-3">
      <div className="flex items-center justify-between">
        <div className="flex items-center gap-1.5">
          <Crosshair size={12} className="text-[#e5a93c]" />
          <p className="text-[10px] font-bold uppercase tracking-[0.2em] text-white/30">
            Focal Point
          </p>
        </div>
        <div className="flex items-center gap-2">
          <span className="font-mono text-[10px] text-white/50">
            {Math.round(focal.x)}%, {Math.round(focal.y)}%
          </span>
          {(focal.x !== 50 || focal.y !== 50) && (
            <button
              type="button"
              onClick={handleReset}
              title="Reset focal point to center"
              className="text-white/40 hover:text-white/80 transition-colors cursor-pointer"
            >
              <RotateCcw size={11} />
            </button>
          )}
        </div>
      </div>

      {/* Interactive focal point canvas */}
      <div
        ref={containerRef}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerUp}
        className="relative w-full overflow-hidden rounded-xl border border-white/10 bg-black/40 cursor-crosshair select-none touch-none"
      >
        <img
          src={imageSrc}
          alt="Focal point subject selector"
          draggable={false}
          onLoad={(e) => {
            const img = e.currentTarget;
            if (img.naturalWidth > 0 && img.naturalHeight > 0) {
              setImgAspect(img.naturalWidth / img.naturalHeight);
            }
          }}
          className="block w-full h-auto max-h-48 object-contain pointer-events-none"
        />

        {/* Rule-of-thirds subtle guide */}
        <div className="pointer-events-none absolute inset-0 grid grid-cols-3 grid-rows-3 opacity-20">
          <div className="border-r border-b border-white/30" />
          <div className="border-r border-b border-white/30" />
          <div className="border-b border-white/30" />
          <div className="border-r border-b border-white/30" />
          <div className="border-r border-b border-white/30" />
          <div className="border-b border-white/30" />
          <div className="border-r border-white/30" />
          <div className="border-r border-white/30" />
          <div />
        </div>

        {/* Hover crop cutout preview overlay */}
        {overlayBox && (
          <div className="pointer-events-none absolute inset-0">
            <div
              className="absolute border-2 border-[#e5a93c] bg-[#e5a93c]/10 shadow-[0_0_0_9999px_rgba(0,0,0,0.55)] transition-all duration-150"
              style={{
                left: `${overlayBox.left}%`,
                top: `${overlayBox.top}%`,
                width: `${overlayBox.width}%`,
                height: `${overlayBox.height}%`,
              }}
            />
          </div>
        )}

        {/* Animated focal reticle */}
        <motion.div
          animate={{
            left: `${focal.x}%`,
            top: `${focal.y}%`,
            scale: isDragging ? 1.2 : 1,
          }}
          transition={{ type: 'spring', stiffness: 450, damping: 32 }}
          className="pointer-events-none absolute -translate-x-1/2 -translate-y-1/2"
        >
          <div className="relative flex h-6 w-6 items-center justify-center rounded-full border-2 border-[#e5a93c] bg-black/40 shadow-[0_0_12px_rgba(0,0,0,0.8)]">
            <div className="h-1.5 w-1.5 rounded-full bg-[#e5a93c]" />
          </div>
        </motion.div>
      </div>

      {/* Live dynamic crop previews */}
      <div className="space-y-1.5">
        <p className="text-[10px] text-white/35">
          Hover to preview crop · Click to apply
        </p>
        <div className="grid grid-cols-3 gap-2">
          {CROP_PRESETS.map((preset) => {
            const isActive =
              currentRatio !== undefined &&
              !isNaN(currentRatio) &&
              Math.abs(currentRatio - preset.ratio) < 0.01;

            return (
              <button
                key={preset.label}
                type="button"
                onMouseEnter={() => setHoveredRatio(preset.ratio)}
                onMouseLeave={() => setHoveredRatio(null)}
                onClick={() =>
                  onSelectCrop?.(preset.ratio, { x: focal.x / 100, y: focal.y / 100 })
                }
                className={`group flex flex-col items-center gap-1 rounded-lg border p-1.5 transition-all cursor-pointer ${
                  isActive
                    ? 'border-[#e5a93c] bg-[#e5a93c]/10'
                    : 'border-white/10 bg-white/[0.02] hover:border-white/25 hover:bg-white/[0.05]'
                }`}
              >
                <div className="flex h-10 w-full items-center justify-center overflow-hidden rounded bg-black/40">
                  <div className={`relative h-full max-h-10 max-w-full overflow-hidden rounded-sm ${preset.aspectClass}`}>
                    <img
                      src={imageSrc}
                      alt={`${preset.label} crop preview`}
                      draggable={false}
                      className="h-full w-full object-cover transition-transform duration-150 group-hover:scale-105"
                      style={{ objectPosition: `${focal.x}% ${focal.y}%` }}
                    />
                  </div>
                </div>
                <span
                  className={`font-mono text-[10px] font-semibold ${
                    isActive ? 'text-[#e5a93c]' : 'text-white/60 group-hover:text-white'
                  }`}
                >
                  {preset.label}
                </span>
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );
};
