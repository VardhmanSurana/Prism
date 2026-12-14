/**
 * StraightenRuler.tsx
 * Tactile horizontal ruler dial for photo straightening, adapted from Kokonut UI's
 * PhotoStraighten component and styled in the monochrome black/white/gray palette.
 * Drives LivePreviewCanvas directly via MotionValue + DOM fast-path during drag/inertia
 * and commits React state only when settled, eliminating per-frame re-render lag.
 */
import React, { type KeyboardEvent, type PointerEvent, useEffect, useRef, useState } from 'react';
import { RotateCcw, Wand2 } from 'lucide-react';
import {
  type AnimationPlaybackControls,
  animate,
  motion,
  useMotionValue,
  useMotionValueEvent,
  useReducedMotion,
  useTransform,
} from 'motion/react';
import { detectAutoStraightenAngle, emitStraightenPreview } from './utils/transformUtils';

const MAX = 45;
const PX = 9;
const THROW = 0.18;
const SNAP = 0.6;
const SETTLE = { type: 'spring', duration: 0.45, bounce: 0.1 } as const;
const TICKS = Array.from({ length: MAX * 2 + 1 }, (_, i) => i - MAX);

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

function rubber(a: number) {
  if (Math.abs(a) <= MAX) return a;
  const over = Math.abs(a) - MAX;
  return Math.sign(a) * (MAX + 3 * (1 - Math.exp(-over / 6)));
}

function formatAngle(a: number) {
  const v = Math.round(a * 10) / 10;
  if (v === 0) return '0°';
  return `${v > 0 ? '+' : '−'}${Math.abs(v).toFixed(1)}°`;
}

const RulerTicks = React.memo(() => (
  <>
    {TICKS.map((deg) => {
      const major = deg % 5 === 0;
      return (
        <span
          className="absolute top-2 flex -translate-x-1/2 flex-col items-center"
          key={deg}
          style={{ left: (deg + MAX) * PX }}
        >
          <span
            className={
              deg === 0
                ? 'w-px h-3 bg-white'
                : major
                  ? 'w-px h-3 bg-[#A9A9A9]'
                  : 'w-px h-2 bg-[#696969]'
            }
          />
          {deg % 15 === 0 && (
            <span
              className={`mt-1 text-[10px] font-mono tabular-nums ${
                deg === 0 ? 'text-white font-semibold' : 'text-[#808080]'
              }`}
            >
              {deg}
            </span>
          )}
        </span>
      );
    })}
  </>
));

export interface StraightenRulerProps {
  value: number;
  onChange: (degrees: number) => void;
  imageSrc?: string;
}

export const StraightenRuler: React.FC<StraightenRulerProps> = React.memo(({ value, onChange, imageSrc }) => {
  const reduce = useReducedMotion();
  const angle = useMotionValue(value);
  const settle = useRef<AnimationPlaybackControls | null>(null);
  const angleTextRef = useRef<HTMLSpanElement | null>(null);
  const [isAutoDetecting, setIsAutoDetecting] = useState(false);
  const drag = useRef<{
    x: number;
    from: number;
    samples: { x: number; t: number }[];
  } | null>(null);
  const lastPreviewRef = useRef<number>(Math.round(value * 10) / 10);
  const isInteractingRef = useRef(false);

  // Sync external changes (undo/redo/reset) when not actively dragging or settling
  useEffect(() => {
    const rounded = Math.round(clamp(value, -MAX, MAX) * 10) / 10;
    if (!isInteractingRef.current && Math.abs(rounded - lastPreviewRef.current) > 0.01) {
      lastPreviewRef.current = rounded;
      settle.current?.stop();
      angle.set(rounded);
      if (angleTextRef.current) {
        angleTextRef.current.textContent = formatAngle(rounded);
      }
    }
  }, [value, angle]);

  const rulerX = useTransform(angle, (a) => -(a + MAX) * PX);

  // Update DOM readout and LivePreviewCanvas directly on every MotionValue tick (0 React re-renders)
  useMotionValueEvent(angle, 'change', (a) => {
    const v = Math.round(clamp(a, -MAX, MAX) * 10) / 10;
    if (v !== lastPreviewRef.current) {
      lastPreviewRef.current = v;
      if (angleTextRef.current) {
        angleTextRef.current.textContent = formatAngle(v);
      }
      emitStraightenPreview(v);
    }
  });

  const commitFinal = (finalAngle: number) => {
    isInteractingRef.current = false;
    const rounded = Math.round(clamp(finalAngle, -MAX, MAX) * 10) / 10;
    lastPreviewRef.current = rounded;
    if (angleTextRef.current) {
      angleTextRef.current.textContent = formatAngle(rounded);
    }
    // Keep the preview pinned at `rounded` so LivePreviewCanvas never flashes the old prop before React commits
    emitStraightenPreview(rounded);
    onChange(rounded);
  };

  const settleTo = (to: number) => {
    settle.current?.stop();
    if (reduce) {
      angle.set(to);
      commitFinal(to);
      return;
    }
    isInteractingRef.current = true;
    settle.current = animate(angle, to, {
      ...SETTLE,
      onComplete: () => {
        if (!drag.current) {
          commitFinal(to);
        }
      },
    });
  };

  const handlePointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (!event.isPrimary || event.button !== 0 || drag.current) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    settle.current?.stop();
    isInteractingRef.current = true;
    drag.current = {
      x: event.clientX,
      from: angle.get(),
      samples: [{ x: event.clientX, t: event.timeStamp }],
    };
  };

  const handlePointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    angle.set(rubber(d.from - (event.clientX - d.x) / PX));
    d.samples.push({ x: event.clientX, t: event.timeStamp });
    if (d.samples.length > 5) {
      d.samples.shift();
    }
  };

  const endDrag = (event: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    drag.current = null;
    const first = d.samples[0];
    const dt = (event.timeStamp - first.t) / 1000;
    const velocity = dt > 0 && dt < 0.15 ? -(event.clientX - first.x) / PX / dt : 0;
    let to = clamp(angle.get() + velocity * THROW, -MAX, MAX);
    if (Math.abs(to) < SNAP) {
      to = 0;
    } else {
      to = Math.round(to * 10) / 10;
    }
    settleTo(to);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = event.shiftKey ? 1 : 0.1;
    const moves: Record<string, number> = {
      ArrowLeft: -step,
      ArrowDown: -step,
      ArrowRight: step,
      ArrowUp: step,
    };
    if (event.key === 'Home' || event.key === '0') {
      event.preventDefault();
      settleTo(0);
      return;
    }
    const move = moves[event.key];
    if (move === undefined) return;
    event.preventDefault();
    settle.current?.stop();
    const next = clamp(Math.round((angle.get() + move) * 10) / 10, -MAX, MAX);
    angle.set(next);
    commitFinal(next);
  };

  const handleAutoStraighten = async () => {
    if (!imageSrc || isAutoDetecting) return;
    setIsAutoDetecting(true);
    try {
      const detected = await detectAutoStraightenAngle(imageSrc);
      settleTo(detected);
    } finally {
      setIsAutoDetecting(false);
    }
  };

  const displayAngle = Math.round(value * 10) / 10;

  return (
    <div className="space-y-2 select-none">
      <div className="flex items-center justify-between">
        <span className="text-[12px] font-normal text-white/70 tracking-wide">
          Straighten
        </span>
        <div className="flex items-center gap-2">
          {imageSrc && (
            <button
              type="button"
              onClick={handleAutoStraighten}
              disabled={isAutoDetecting}
              title="Auto-straighten horizon"
              className="flex items-center gap-1 px-2 py-0.5 rounded-full bg-white/[0.06] hover:bg-white/15 border border-white/10 text-[10px] font-medium text-[#D3D3D3] hover:text-white transition-colors cursor-pointer disabled:opacity-40"
            >
              <Wand2 size={10} />
              Auto
            </button>
          )}
          <span
            ref={angleTextRef}
            onDoubleClick={() => settleTo(0)}
            title="Double-click to reset (0°)"
            className="text-[12px] font-mono font-bold text-white tabular-nums cursor-pointer"
          >
            {formatAngle(displayAngle)}
          </span>
          {displayAngle !== 0 && (
            <button
              type="button"
              onClick={() => settleTo(0)}
              title="Reset Level"
              className="text-[#A9A9A9] hover:text-white transition-colors cursor-pointer"
            >
              <RotateCcw size={11} />
            </button>
          )}
        </div>
      </div>

      {/* Horizontal ruler dial sliding under a fixed center mark */}
      <div
        aria-label="Straighten"
        aria-valuemax={MAX}
        aria-valuemin={-MAX}
        aria-valuenow={displayAngle}
        aria-valuetext={formatAngle(displayAngle)}
        className="relative h-12 cursor-ew-resize touch-none overflow-hidden rounded-xl bg-white/[0.03] border border-white/10 outline-none [mask-image:linear-gradient(to_right,transparent,black_18%,black_82%,transparent)] focus-visible:ring-1 focus-visible:ring-white/40"
        onDoubleClick={() => settleTo(0)}
        onKeyDown={handleKeyDown}
        onLostPointerCapture={endDrag}
        onPointerCancel={endDrag}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={endDrag}
        role="slider"
        tabIndex={0}
      >
        <motion.div
          className="absolute top-0 left-1/2 h-full will-change-transform"
          style={{ x: rulerX, width: MAX * 2 * PX }}
        >
          <RulerTicks />
        </motion.div>
        <span
          aria-hidden
          className="absolute top-1 left-1/2 h-5 w-0.5 -translate-x-1/2 rounded-full bg-white shadow-[0_0_6px_rgba(255,255,255,0.6)]"
        />
      </div>
    </div>
  );
});
