/**
 * ClipElement — One clip block in a fixed linear lane (spine / overlays /
 * audio), with trim handles and lane theming. ThumbnailStrip and
 * WaveformBar are shared lane content helpers.
 */
import React, { useEffect, useState } from 'react';
import { API_BASE } from '@/constants';
import { Volume2 } from 'lucide-react';

export type LaneKind = 'spine' | 'overlays' | 'audio';

interface ClipElementProps {
  lane: LaneKind;
  label: string;
  startFrame: number;
  durationFrames: number;
  pixelsPerSec: number;
  fps: number;
  isSelected: boolean;
  isDragging?: boolean;
  badges?: React.ReactNode;
  children?: React.ReactNode;
  onSelect: () => void;
  onDragStart: (type: 'move' | 'trim-in' | 'trim-out', mouseX: number) => void;
  onDetachAudio?: () => void;
}

function themeClasses(lane: LaneKind, isSelected: boolean, isDragging?: boolean): string {
  if (isDragging) {
    return 'bg-[#2563eb] border-2 border-blue-400 shadow-lg shadow-blue-500/25 ring-2 ring-blue-500/20';
  }
  if (isSelected) {
    switch (lane) {
      case 'audio':
        return 'bg-[#183327] border-2 border-[#10b981] shadow-lg shadow-emerald-500/20';
      case 'overlays':
        return 'bg-[#2f1d38] border-2 border-[#a855f7] shadow-lg shadow-purple-500/20';
      default:
        return 'bg-[#1d2d44] border-2 border-blue-500 shadow-lg shadow-blue-500/20';
    }
  }
  switch (lane) {
    case 'audio':
      return 'bg-[#10241b] border border-emerald-500/35 hover:bg-[#153024] hover:border-emerald-500/50';
    case 'overlays':
      return 'bg-[#1f1225] border border-purple-500/35 hover:bg-[#2a1a32] hover:border-purple-500/50';
    default:
      return 'bg-[#132030] border border-blue-500/35 hover:bg-[#1a2b42] hover:border-blue-500/50';
  }
}

/**
 * ClipElement - Renders clip element.
 */
export const ClipElement: React.FC<ClipElementProps> = ({
  lane,
  label,
  startFrame,
  durationFrames,
  pixelsPerSec,
  fps,
  isSelected,
  isDragging,
  badges,
  children,
  onSelect,
  onDragStart,
  onDetachAudio,
}) => {
  const [showContextMenu, setShowContextMenu] = useState(false);
  const [contextPos, setContextPos] = useState<{ x: number; y: number }>({ x: 0, y: 0 });

  const left = (startFrame / fps) * pixelsPerSec;
  const width = (durationFrames / fps) * pixelsPerSec;

  return (
    <div
      className={`absolute top-1 bottom-1 rounded-[4px] cursor-pointer overflow-hidden select-none ${themeClasses(lane, isSelected, isDragging)}`}
      style={{ left, width: Math.max(width, 6) }}
      onClick={(e) => {
        e.stopPropagation();
        onSelect();
      }}
      onContextMenu={(e) => {
        if (!onDetachAudio) return;
        e.preventDefault();
        e.stopPropagation();
        setContextPos({ x: e.clientX, y: e.clientY });
        setShowContextMenu(true);
      }}
    >
      {/* Left trim handle */}
      <div
        className="absolute left-0 top-0 bottom-0 w-2 cursor-col-resize hover:bg-white/10 z-20 flex items-center justify-center border-r border-white/5"
        onMouseDown={(e) => {
          e.stopPropagation();
          onSelect();
          onDragStart('trim-in', e.clientX);
        }}
      >
        <div className="w-[1.5px] h-3 bg-white/40 rounded-full" />
      </div>

      {/* Clip content - draggable */}
      <div
        className="absolute inset-0 px-2.5 overflow-hidden cursor-grab active:cursor-grabbing"
        onMouseDown={(e) => {
          e.stopPropagation();
          onSelect();
          onDragStart('move', e.clientX);
        }}
      >
        {children}
        <div className="absolute top-0 left-0 right-0 h-5 bg-gradient-to-b from-black/70 to-transparent px-2.5 py-0.5 pointer-events-none z-10">
          <div className="text-[9px] text-white/90 font-medium truncate leading-none select-none">
            {label}
          </div>
        </div>
        {badges && (
          <div className="absolute bottom-1 left-2.5 pointer-events-none z-10 flex gap-1">
            {badges}
          </div>
        )}
      </div>

      {/* Right trim handle */}
      <div
        className="absolute right-0 top-0 bottom-0 w-2 cursor-col-resize hover:bg-white/10 z-20 flex items-center justify-center border-l border-white/5"
        onMouseDown={(e) => {
          e.stopPropagation();
          onSelect();
          onDragStart('trim-out', e.clientX);
        }}
      >
        <div className="w-[1.5px] h-3 bg-white/40 rounded-full" />
      </div>

      {showContextMenu && onDetachAudio && (
        <div
          className="fixed z-[100] bg-[#1d1b1a] border border-white/10 rounded-lg shadow-2xl py-1 text-xs text-zinc-300"
          style={{ left: contextPos.x, top: contextPos.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            onClick={() => {
              setShowContextMenu(false);
              onDetachAudio();
            }}
            className="w-full px-3 py-1.5 text-left hover:bg-[#e5a93c]/15 hover:text-[#e5a93c] flex items-center gap-2 cursor-pointer transition-colors"
          >
            <Volume2 className="w-3.5 h-3.5" />
            <span>Detach Audio</span>
          </button>
        </div>
      )}
    </div>
  );
};

const waveformCache = new Map<string, number[]>();

/**
 * WaveformBar - Renders waveform bar.
 */
export const WaveformBar: React.FC<{
  sourcePath: string;
  width: number;
  height: number;
  inPoint: number;
  outPoint: number;
}> = ({ sourcePath, width, height, inPoint, outPoint }) => {
  const cacheKey = `${sourcePath}_${inPoint}_${outPoint}`;
  const [peaks, setPeaks] = useState<number[]>(() => waveformCache.get(cacheKey) || []);

  useEffect(() => {
    if (waveformCache.has(cacheKey)) {
      setPeaks(waveformCache.get(cacheKey)!);
      return;
    }
    let cancelled = false;
    const mediaUrl = `${API_BASE}/api/v1/nle/stream?path=${encodeURIComponent(sourcePath)}`;

    const fallbackExtract = () => {
      import('@/utils/audioWaveformExtractor')
        .then(({ extractAudioPeaks }) =>
          extractAudioPeaks(mediaUrl, Math.max(30, Math.floor(width / 4))),
        )
        .then((extracted) => {
          if (!cancelled && extracted.length > 0) {
            waveformCache.set(cacheKey, extracted);
            setPeaks(extracted);
          }
        })
        .catch(() => {});
    };

    fetch(`${API_BASE}/api/v1/nle/clips/waveform`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ source_path: sourcePath, in_point: inPoint, out_point: outPoint }),
    })
      .then((r) => r.json())
      .then((data) => {
        if (!cancelled && data.peaks && data.peaks.length > 0) {
          waveformCache.set(cacheKey, data.peaks);
          setPeaks(data.peaks);
        } else if (!cancelled) {
          fallbackExtract();
        }
      })
      .catch(() => {
        if (!cancelled) fallbackExtract();
      });

    return () => {
      cancelled = true;
    };
  }, [sourcePath, width, inPoint, outPoint, cacheKey]);

  if (peaks.length === 0) return null;
  const barWidth = width / peaks.length;
  return (
    <svg className="absolute inset-0 pointer-events-none" width={width} height={height}>
      {peaks.map((p, i) => (
        <rect
          key={i}
          x={i * barWidth}
          y={height / 2 - (p * height) / 2.5}
          width={Math.max(barWidth - 0.5, 0.5)}
          height={p * height * 0.8}
          fill="rgba(52, 211, 153, 0.45)"
        />
      ))}
    </svg>
  );
};

/**
 * ThumbnailStrip - Renders thumbnail strip.
 */
export const ThumbnailStrip: React.FC<{
  sourcePath: string;
  width: number;
  height: number;
  inPoint: number;
  outPoint: number;
}> = ({ sourcePath, width, height, inPoint, outPoint }) => {
  const [thumbs, setThumbs] = useState<string[]>([]);
  useEffect(() => {
    let cancelled = false;
    fetch(`${API_BASE}/api/v1/nle/clips/thumbnail-strip`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        source_path: sourcePath,
        num_thumbnails: Math.max(3, Math.floor(width / 80)),
        in_point: inPoint,
        out_point: outPoint,
      }),
    })
      .then((r) => r.json())
      .then((data) => {
        if (!cancelled && data.thumbnails) setThumbs(data.thumbnails);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [sourcePath, width, inPoint, outPoint]);

  if (thumbs.length === 0) return null;
  const thumbWidth = width / thumbs.length;
  return (
    <div className="absolute inset-0 flex overflow-hidden pointer-events-none">
      {thumbs.map((b64, i) => (
        <img
          key={i}
          src={`data:image/jpeg;base64,${b64}`}
          className="h-full object-cover select-none pointer-events-none opacity-85"
          style={{ width: thumbWidth }}
          alt=""
        />
      ))}
    </div>
  );
};
