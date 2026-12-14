/**
 * TransitionsPanel — Seam transitions between consecutive spine clips.
 * Restricted to the catalog supported identically in WebGL preview and
 * FFmpeg xfade export.
 */
import React, { useMemo, useState } from 'react';
import { useNLEStore } from '@/store/nleStore';
import { findSpineClip } from '@/store/nle/helpers';
import type { TransitionType } from '@/types/nle';

interface TransitionPreset {
  type: TransitionType;
  name: string;
  swatch: string;
}

const TRANSITION_PRESETS: TransitionPreset[] = [
  {
    type: 'crossfade',
    name: 'Crossfade',
    swatch: 'linear-gradient(90deg,#3a3a3a 0%,#8a8a8a 50%,#e5a93c 100%)',
  },
  { type: 'dissolve', name: 'Dissolve', swatch: 'linear-gradient(90deg,#2a3a5c 0%,#8a6b3a 100%)' },
  {
    type: 'dip-to-black',
    name: 'Dip to Black',
    swatch: 'linear-gradient(90deg,#666 0%,#000 50%,#666 100%)',
  },
  {
    type: 'dip-to-white',
    name: 'Dip to White',
    swatch: 'linear-gradient(90deg,#888 0%,#fff 50%,#888 100%)',
  },
  {
    type: 'wipe-left',
    name: 'Wipe Left',
    swatch: 'linear-gradient(270deg,#e5a93c 0%,#e5a93c 50%,#333 50%,#333 100%)',
  },
  {
    type: 'wipe-right',
    name: 'Wipe Right',
    swatch: 'linear-gradient(90deg,#e5a93c 0%,#e5a93c 50%,#333 50%,#333 100%)',
  },
  {
    type: 'slide-left',
    name: 'Slide Left',
    swatch: 'linear-gradient(90deg,#333 0%,#666 45%,#e5a93c 55%,#333 100%)',
  },
  {
    type: 'slide-right',
    name: 'Slide Right',
    swatch: 'linear-gradient(270deg,#333 0%,#666 45%,#e5a93c 55%,#333 100%)',
  },
  {
    type: 'zoom-in',
    name: 'Zoom In',
    swatch: 'radial-gradient(circle,#e5a93c 0%,#8a6b3a 55%,#222 100%)',
  },
];

/**
 * TransitionsPanel - Renders transitions panel.
 */
export const TransitionsPanel: React.FC = () => {
  const spine = useNLEStore((s) => s.spine);
  const selectedItem = useNLEStore((s) => s.selectedItem);
  const setSpineClipTransition = useNLEStore((s) => s.setSpineClipTransition);
  const pushHistory = useNLEStore((s) => s.pushHistory);
  const [duration, setDuration] = useState(0.5);

  const selectedClip = useMemo(
    () => (selectedItem?.lane === 'spine' ? findSpineClip(spine, selectedItem.id) : null),
    [spine, selectedItem],
  );
  const selectedIndex = selectedClip ? spine.findIndex((c) => c.id === selectedClip.id) : -1;
  const isLastClip = selectedIndex >= 0 && selectedIndex === spine.length - 1;

  const applyTransition = (type: TransitionType) => {
    if (!selectedClip) return;
    pushHistory();
    setSpineClipTransition(selectedClip.id, {
      type,
      duration: Math.min(2, Math.max(0.1, duration || 0.5)),
    });
  };

  const removeTransition = () => {
    if (!selectedClip) return;
    pushHistory();
    setSpineClipTransition(selectedClip.id, undefined);
  };

  const updateDuration = (value: number) => {
    setDuration(value);
    if (!selectedClip?.transition || isLastClip) return;
    setSpineClipTransition(selectedClip.id, {
      ...selectedClip.transition,
      duration: Math.min(2, Math.max(0.1, value || 0.1)),
    });
  };

  return (
    <div className="w-64 bg-[#151312] border-r border-white/10 flex flex-col shrink-0 select-none">
      <div className="h-10 flex items-center px-3 border-b border-white/10 bg-[#171615]">
        <span className="text-[#f5f0ed] text-xs font-medium">Transitions</span>
      </div>

      {!selectedClip ? (
        <div className="flex-1 flex items-center justify-center px-6">
          <p className="text-zinc-500 text-xs text-center">
            Select a clip to add a transition to the next clip.
          </p>
        </div>
      ) : (
        <div className="flex-1 overflow-y-auto p-2">
          {isLastClip && (
            <p className="text-amber-400/90 text-[10px] leading-relaxed px-1 pb-2">
              This is the last clip — a transition needs a following clip to play.
            </p>
          )}

          <label className="flex items-center justify-between gap-2 px-1 pb-2">
            <span className="text-zinc-400 text-[10px] font-medium uppercase tracking-wider">
              Duration (s)
            </span>
            <input
              type="number"
              min={0.1}
              max={2}
              step={0.1}
              value={selectedClip.transition?.duration ?? duration}
              onChange={(e) => updateDuration(parseFloat(e.target.value))}
              className="w-16 bg-[#1d1b1a] text-zinc-200 text-xs rounded-lg px-2 py-1 border border-white/10 focus:outline-none focus:border-[#e5a93c]/50"
            />
          </label>

          {selectedClip.transition && (
            <button
              onClick={removeTransition}
              className="w-full mb-2 py-1.5 border border-white/10 hover:border-red-400/40 hover:text-red-400 text-zinc-400 text-[11px] font-medium rounded-lg transition-colors cursor-pointer"
            >
              Remove current transition
            </button>
          )}

          <div className="grid grid-cols-2 gap-2">
            {TRANSITION_PRESETS.map((preset) => {
              const isActive = selectedClip.transition?.type === preset.type;
              return (
                <button
                  key={preset.type}
                  onClick={() => applyTransition(preset.type)}
                  className={`flex flex-col items-center gap-1.5 p-2 bg-[#1d1b1a] hover:bg-white/[0.04] border rounded-lg transition-colors cursor-pointer group ${
                    isActive
                      ? 'border-[#e5a93c]/60 bg-[#e5a93c]/10'
                      : 'border-white/10 hover:border-[#e5a93c]/50'
                  }`}
                >
                  <div
                    className="w-full aspect-[4/3] rounded-md border border-white/10 shadow-xs group-hover:scale-[1.02] transition-transform"
                    style={{ background: preset.swatch }}
                  />
                  <span
                    className={`text-[10px] font-medium leading-tight text-center transition-colors ${
                      isActive ? 'text-[#e5a93c]' : 'text-zinc-300 group-hover:text-[#e5a93c]'
                    }`}
                  >
                    {preset.name}
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
};

export default TransitionsPanel;
