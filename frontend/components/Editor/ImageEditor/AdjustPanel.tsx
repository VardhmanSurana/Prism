/**
 * AdjustPanel.tsx
 * Renders all adjustment sliders, grouped by category (LIGHT, TONE CURVE, COLOR) matching the design.
 * Completely stateless — parent owns the Adjustments object.
 */

import React, { useCallback, useMemo, useState } from 'react';
import { RotateCcw, Sparkles, Loader2, ChevronDown, ChevronUp, Sun, Palette } from 'lucide-react';
import { Adjustments } from './filterEngine';
import { apiClient } from '@/services/apiClient';
import { EditorSlider } from './ui/EditorSlider';

export type AdjustSliderKey =
  | 'brightness' | 'contrast' | 'exposure'
  | 'highlights' | 'shadows'
  | 'temperature' | 'tint' | 'saturation' | 'vibrance';

export interface AdjItem {
  key:   AdjustSliderKey;
  label: string;
  min:   number;
  max:   number;
  step?: number;
}

const DEFAULT_ADJUST_SLIDERS: Pick<Adjustments, AdjustSliderKey> = {
  brightness:  0,
  contrast:    0,
  exposure:    0,
  highlights:  0,
  shadows:     0,
  temperature: 0,
  tint:        0,
  saturation:  0,
  vibrance:    0,
};

interface AdjustPanelProps {
  adjustments: Adjustments;
  onChange:    (adj: Adjustments) => void;
  photoId?:    number | string;
  imageSrc?:   string;
  filterString?: string;
  onAutoEnhance?: () => Promise<void> | void;
  isAutoEnhancing?: boolean;
}

/**
 * AdjustPanel - Renders simple Light and Color sliders + Auto Enhance for daily users.
 */
export const AdjustPanel: React.FC<AdjustPanelProps> = ({ adjustments, onChange, photoId, onAutoEnhance: onAutoEnhanceProp, isAutoEnhancing: isAutoEnhancingProp }) => {
  const [isAutoEnhancingInternal, setIsAutoEnhancingInternal] = useState(false);
  const isAutoEnhancing = isAutoEnhancingProp !== undefined ? isAutoEnhancingProp : isAutoEnhancingInternal;

  const [lightOpen, setLightOpen] = useState(true);
  const [colorOpen, setColorOpen] = useState(true);

  const isDefault = useMemo(() => {
    const keys: AdjustSliderKey[] = [
      'brightness', 'contrast', 'exposure', 'highlights', 'shadows',
      'temperature', 'tint', 'saturation', 'vibrance',
    ];
    return keys.every(k => adjustments[k] === DEFAULT_ADJUST_SLIDERS[k]);
  }, [adjustments]);

  /**
   * handleReset - Handles reset.
   */
  const handleReset = useCallback(() => {
    onChange({ ...adjustments, ...DEFAULT_ADJUST_SLIDERS });
  }, [onChange, adjustments]);

  /**
   * handleAutoEnhance - Handles auto enhance.
   */
  const handleAutoEnhance = useCallback(async () => {
    // If parent controls auto-enhance (e.g. for keyboard shortcut sharing), delegate to parent
    if (onAutoEnhanceProp) {
      await onAutoEnhanceProp();
      return;
    }
    if (!photoId) return;
    setIsAutoEnhancingInternal(true);
    try {
      const params = await apiClient.post<Partial<Adjustments>>(`/api/v1/photos/auto-enhance/${photoId}`, {});
      onChange({
        ...adjustments,
        ...params
      });
    } catch (e) {
      console.error("Auto enhance failed", e);
    } finally {
      setIsAutoEnhancingInternal(false);
    }
  }, [photoId, onChange, adjustments, onAutoEnhanceProp]);

  const handleChange = useCallback(
    (key: keyof Adjustments, value: number) => {
      onChange({ ...adjustments, [key]: value });
    },
    [adjustments, onChange],
  );

  // Sliders display helpers
  /**
   * formatExposure - Formats format exposure.
   */
  const formatExposure = (val: number) => {
    const dec = val / 100;
    if (dec > 0) return `+${dec.toFixed(2)}`;
    return dec.toFixed(2);
  };

  const formatGeneric = (val: number) => {
    if (val > 0) return `+${val}`;
    return String(val);
  };

  return (
    <div className="flex-1 w-full min-h-full overflow-y-auto overflow-x-hidden custom-scrollbar bg-[#1d1b1a] text-[#f5f0ed]">
      {/* ── Action buttons ── */}
      <div className="px-4 pt-4 pb-2 flex gap-2">
        <button
          onClick={handleAutoEnhance}
          disabled={!photoId || isAutoEnhancing}
          className="flex-[2] flex items-center justify-center gap-1.5 py-1.5 rounded-lg bg-white hover:bg-[#E5E4E2] text-[#111111] text-[11px] font-semibold transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-default shadow-xs"
        >
          {isAutoEnhancing ? <Loader2 size={12} className="animate-spin" /> : <Sparkles size={12} />}
          Auto Enhance
        </button>

        <button
          onClick={handleReset}
          disabled={isDefault}
          className={`flex-1 flex items-center justify-center gap-1.5 py-1.5 rounded-lg text-[11px] font-medium transition-colors border ${
            !isDefault
              ? 'border-white/10 text-zinc-300 hover:text-white hover:bg-white/5 cursor-pointer bg-white/[0.04]'
              : 'border-transparent text-zinc-600 cursor-default'
          }`}
        >
          <RotateCcw size={11} />
          Reset
        </button>
      </div>

      {/* ── 1. LIGHT ACCORDION ── */}
      <div className="border-b border-white/10">
        <button
          onClick={() => setLightOpen(!lightOpen)}
          className="w-full px-4 py-3 flex items-center justify-between hover:bg-white/5 transition-colors cursor-pointer"
        >
          <div className="flex items-center gap-2">
            <Sun size={14} className="text-[#D3D3D3]" />
            <span className="text-[11px] font-bold uppercase tracking-wider text-zinc-300">Light</span>
          </div>
          {lightOpen ? <ChevronUp size={14} className="text-zinc-500" /> : <ChevronDown size={14} className="text-zinc-500" />}
        </button>

        {lightOpen && (
          <div className="px-4 pb-4 pt-2 space-y-3.5">
            {([
              { key: 'exposure', label: 'Exposure', min: -100, max: 100, formatter: formatExposure },
              { key: 'brightness', label: 'Brightness', min: -100, max: 100, formatter: formatGeneric },
              { key: 'contrast', label: 'Contrast', min: -100, max: 100, formatter: formatGeneric },
              { key: 'highlights', label: 'Highlights', min: -100, max: 100, formatter: formatGeneric },
              { key: 'shadows', label: 'Shadows', min: -100, max: 100, formatter: formatGeneric },
            ] as const).map(item => (
              <EditorSlider
                key={item.key}
                label={item.label}
                value={adjustments[item.key] ?? 0}
                onChange={val => handleChange(item.key, val)}
                min={item.min}
                max={item.max}
                defaultValue={0}
                formatValue={item.formatter}
                bipolar
              />
            ))}
          </div>
        )}
      </div>

      {/* ── 2. COLOR ACCORDION ── */}
      <div className="border-b border-white/10">
        <button
          onClick={() => setColorOpen(!colorOpen)}
          className="w-full px-4 py-3 flex items-center justify-between hover:bg-white/5 transition-colors cursor-pointer"
        >
          <div className="flex items-center gap-2">
            <Palette size={14} className="text-[#D3D3D3]" />
            <span className="text-[11px] font-bold uppercase tracking-wider text-zinc-300">Color</span>
          </div>
          {colorOpen ? <ChevronUp size={14} className="text-zinc-500" /> : <ChevronDown size={14} className="text-zinc-500" />}
        </button>

        {colorOpen && (
          <div className="px-4 pb-5 pt-2 space-y-3.5">
            <EditorSlider
              label="Warmth"
              value={adjustments.temperature ?? 0}
              onChange={val => handleChange('temperature', val)}
              min={-100}
              max={100}
              defaultValue={0}
              formatValue={formatGeneric}
              trackBackground="linear-gradient(to right, #3b82f6 0%, #4b5563 50%, #f59e0b 100%)"
              bipolar
            />
            <EditorSlider
              label="Tint"
              value={adjustments.tint ?? 0}
              onChange={val => handleChange('tint', val)}
              min={-100}
              max={100}
              defaultValue={0}
              formatValue={formatGeneric}
              trackBackground="linear-gradient(to right, #22c55e 0%, #4b5563 50%, #d946ef 100%)"
              bipolar
            />
            <EditorSlider
              label="Vibrance"
              value={adjustments.vibrance ?? 0}
              onChange={val => handleChange('vibrance', val)}
              min={-100}
              max={100}
              defaultValue={0}
              formatValue={formatGeneric}
              bipolar
            />
            <EditorSlider
              label="Saturation"
              value={adjustments.saturation ?? 0}
              onChange={val => handleChange('saturation', val)}
              min={-100}
              max={100}
              defaultValue={0}
              formatValue={formatGeneric}
              bipolar
            />
          </div>
        )}
      </div>

    </div>
  );
};
