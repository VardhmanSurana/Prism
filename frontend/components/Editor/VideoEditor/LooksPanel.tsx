/**
 * LooksPanel — Color presets plus simple adjust sliders for the selected
 * spine clip. (Merged PresetsPanel + AdjustPanel.)
 */
import React, { useMemo } from 'react';
import { useNLEStore } from '@/store/nleStore';
import { findSpineClip } from '@/store/nle/helpers';
import type { ClipEffects } from '@/types/nle';
import { DEFAULT_EFFECTS, isDefaultEffects } from '@/types/nle';
import { EffectSlider } from './EffectSlider';

interface GradingPreset {
  name: string;
  swatch: string;
  effects: Partial<ClipEffects>;
}

const GRADING_PRESETS: GradingPreset[] = [
  {
    name: 'None',
    swatch: 'linear-gradient(135deg, #444 0%, #666 100%)',
    effects: { ...DEFAULT_EFFECTS },
  },
  {
    name: 'Warm',
    swatch: 'linear-gradient(135deg, #d4956b 0%, #e8b87a 100%)',
    effects: { temperature: 40, saturation: 15, brightness: 5 },
  },
  {
    name: 'Cool',
    swatch: 'linear-gradient(135deg, #6b8fd4 0%, #7ab8e8 100%)',
    effects: { temperature: -35, saturation: 10, contrast: 10 },
  },
  {
    name: 'Cinematic',
    swatch: 'linear-gradient(135deg, #2a3a5c 0%, #8a6b3a 100%)',
    effects: { contrast: 25, saturation: -20, temperature: -10, shadows: -15 },
  },
  {
    name: 'Vintage',
    swatch: 'linear-gradient(135deg, #c4a87c 0%, #8b7355 100%)',
    effects: { saturation: -30, contrast: 15, temperature: 20, vignette: 30 },
  },
  {
    name: 'Vivid',
    swatch: 'linear-gradient(135deg, #e84393 0%, #6c5ce7 100%)',
    effects: { saturation: 40, contrast: 15, brightness: 5 },
  },
  {
    name: 'Noir',
    swatch: 'linear-gradient(135deg, #1a1a1a 0%, #555 100%)',
    effects: { saturation: -100, contrast: 35, brightness: -5 },
  },
  {
    name: 'Fade',
    swatch: 'linear-gradient(135deg, #b0b0b0 0%, #d4c9be 100%)',
    effects: { saturation: -15, contrast: -20, brightness: 10, shadows: 20 },
  },
  {
    name: 'Dramatic',
    swatch: 'linear-gradient(135deg, #1a0a2e 0%, #5c1a1a 100%)',
    effects: { contrast: 30, saturation: -10, shadows: -20, highlights: 15 },
  },
  {
    name: 'Sunset',
    swatch: 'linear-gradient(135deg, #e85d04 0%, #dc2f02 50%, #9d0208 100%)',
    effects: { temperature: 50, saturation: 25, contrast: 10 },
  },
  {
    name: 'Ocean',
    swatch: 'linear-gradient(135deg, #023e8a 0%, #0077b6 50%, #0096c7 100%)',
    effects: { temperature: -40, saturation: 15, brightness: 5 },
  },
  {
    name: 'Forest',
    swatch: 'linear-gradient(135deg, #2d6a4f 0%, #40916c 50%, #52b788 100%)',
    effects: { temperature: -10, saturation: 20, contrast: 5 },
  },
  {
    name: 'Matte',
    swatch: 'linear-gradient(135deg, #8d99ae 0%, #adb5bd 100%)',
    effects: { contrast: -15, saturation: -20, shadows: 15, brightness: 5 },
  },
  {
    name: 'Chrome',
    swatch: 'linear-gradient(135deg, #c0c0c0 0%, #e8e8e8 50%, #a0a0a0 100%)',
    effects: { saturation: -40, contrast: 20, sharpness: 10 },
  },
  {
    name: 'Night',
    swatch: 'linear-gradient(135deg, #0d1b2a 0%, #1b263b 50%, #415a77 100%)',
    effects: { brightness: -15, contrast: 15, temperature: -20, saturation: -10 },
  },
  {
    name: 'Golden Hour',
    swatch: 'linear-gradient(135deg, #f4a261 0%, #e76f51 50%, #e63946 100%)',
    effects: { temperature: 60, saturation: 20, brightness: 10, contrast: -5 },
  },
];

const SLIDERS: { key: keyof ClipEffects; label: string; min: number; max: number }[] = [
  { key: 'brightness', label: 'Brightness', min: -100, max: 100 },
  { key: 'contrast', label: 'Contrast', min: -100, max: 100 },
  { key: 'saturation', label: 'Saturation', min: -100, max: 100 },
  { key: 'temperature', label: 'Warmth', min: -100, max: 100 },
  { key: 'highlights', label: 'Highlights', min: -100, max: 100 },
  { key: 'shadows', label: 'Shadows', min: -100, max: 100 },
  { key: 'sharpness', label: 'Sharpness', min: 0, max: 100 },
  { key: 'vignette', label: 'Vignette', min: 0, max: 100 },
  { key: 'noiseReduction', label: 'Noise reduction', min: 0, max: 100 },
];

/**
 * LooksPanel - Renders presets and adjust sliders.
 */
export const LooksPanel: React.FC = () => {
  const spine = useNLEStore((s) => s.spine);
  const selectedItem = useNLEStore((s) => s.selectedItem);
  const setSpineClipEffects = useNLEStore((s) => s.setSpineClipEffects);
  const pushHistory = useNLEStore((s) => s.pushHistory);

  const selectedClip = useMemo(
    () => (selectedItem?.lane === 'spine' ? findSpineClip(spine, selectedItem.id) : null),
    [spine, selectedItem],
  );

  const onGestureStart = () => pushHistory();

  const applyPreset = (preset: GradingPreset) => {
    if (!selectedClip) return;
    pushHistory();
    setSpineClipEffects(selectedClip.id, preset.effects);
  };

  const updateEffect = (key: keyof ClipEffects, value: number) => {
    if (!selectedClip) return;
    setSpineClipEffects(selectedClip.id, { [key]: value });
  };

  const resetAll = () => {
    if (!selectedClip) return;
    pushHistory();
    setSpineClipEffects(selectedClip.id, { ...DEFAULT_EFFECTS });
  };

  return (
    <div className="w-64 bg-[#151312] border-r border-white/10 flex flex-col shrink-0 select-none">
      <div className="h-10 flex items-center justify-between px-3 border-b border-white/10 bg-[#171615]">
        <span className="text-[#f5f0ed] text-xs font-medium">Looks</span>
        {selectedClip && !isDefaultEffects(selectedClip.effects) && (
          <button
            onClick={resetAll}
            className="text-[10px] text-zinc-400 hover:text-[#e5a93c] transition-colors cursor-pointer"
          >
            Reset all
          </button>
        )}
      </div>

      {!selectedClip ? (
        <div className="flex-1 flex items-center justify-center px-6">
          <p className="text-zinc-500 text-xs text-center">
            Select a video clip on the timeline to apply a look.
          </p>
        </div>
      ) : (
        <div className="flex-1 overflow-y-auto">
          <div className="p-2">
            <div className="grid grid-cols-2 gap-2">
              {GRADING_PRESETS.map((preset) => (
                <button
                  key={preset.name}
                  onClick={() => applyPreset(preset)}
                  className="flex flex-col items-center gap-1.5 p-2 bg-[#1d1b1a] hover:bg-white/[0.04] border border-white/10 hover:border-[#e5a93c]/50 rounded-lg transition-colors cursor-pointer group"
                >
                  <div
                    className="w-full aspect-square rounded-md border border-white/10 shadow-xs group-hover:scale-[1.02] transition-transform"
                    style={{ background: preset.swatch }}
                  />
                  <span className="text-zinc-300 group-hover:text-[#e5a93c] text-[10px] font-medium leading-tight text-center transition-colors">
                    {preset.name}
                  </span>
                </button>
              ))}
            </div>
          </div>

          <div className="px-3 py-2 border-t border-white/10 space-y-1">
            <span className="text-zinc-400 text-[10px] font-medium block uppercase tracking-wider">
              Adjust
            </span>
            {SLIDERS.map((slider) => (
              <EffectSlider
                key={slider.key}
                label={slider.label}
                value={selectedClip.effects[slider.key]}
                onChange={(v) => updateEffect(slider.key, v)}
                onGestureStart={onGestureStart}
                min={slider.min}
                max={slider.max}
              />
            ))}
            <p className="text-zinc-600 text-[10px] leading-relaxed pt-1">
              Sharpness and noise reduction apply on export.
            </p>
          </div>
        </div>
      )}
    </div>
  );
};

export default LooksPanel;
