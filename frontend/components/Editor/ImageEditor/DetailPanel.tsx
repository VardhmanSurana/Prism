/**
 * DetailPanel.tsx
 * Renders Detail controls (Clarity, Sharpness, Noise Reduction) + Tilt-Shift depth blur.
 */

import React, { useCallback, useMemo } from 'react';
import { RotateCcw } from 'lucide-react';
import { Adjustments } from './filterEngine';
import { EditorSlider } from './ui/EditorSlider';

// UI Group Definitions

type DetailKey = 'clarity' | 'sharpness' | 'noiseReduction';

interface DetailItem {
  key:   DetailKey;
  label: string;
  min:   number;
  max:   number;
}

interface DetailGroup {
  label: string;
  items: DetailItem[];
}

const DETAIL_GROUPS: DetailGroup[] = [
  {
    label: 'Detail',
    items: [
      { key: 'clarity',        label: 'Clarity',         min: -100, max: 100 },
      { key: 'sharpness',      label: 'Sharpness',       min: -150, max: 150 },
      { key: 'noiseReduction', label: 'Noise Reduction', min: 0,    max: 100 },
    ],
  },
];

const DEFAULT_DETAIL: Pick<Adjustments, DetailKey> = {
  clarity:        0,
  sharpness:      0,
  noiseReduction: 0,
};

interface DetailPanelProps {
  adjustments: Adjustments;
  onChange:    (adj: Adjustments) => void;
}

/**
 * DetailPanel - Renders detail panel.
 */
export const DetailPanel: React.FC<DetailPanelProps> = ({ adjustments, onChange }) => {
  const isDefault = useMemo(() => {
    return (
      adjustments.clarity === DEFAULT_DETAIL.clarity &&
      adjustments.sharpness === DEFAULT_DETAIL.sharpness &&
      adjustments.noiseReduction === DEFAULT_DETAIL.noiseReduction
    );
  }, [adjustments]);

  /**
   * handleResetDetail - Handles reset detail.
   */
  const handleResetDetail = () => {
    onChange({
      ...adjustments,
      ...DEFAULT_DETAIL,
    });
  };

  const handleChange = useCallback(
    (key: DetailKey, value: number) => {
      onChange({ ...adjustments, [key]: value });
    },
    [adjustments, onChange],
  );

  return (
    <div className="flex-1 w-full min-h-full overflow-y-auto overflow-x-hidden custom-scrollbar bg-[#1d1b1a]">
      {/* ── Action buttons ── */}
      <div className="px-4 pt-4 pb-3 flex gap-2">
        <button
          onClick={handleResetDetail}
          disabled={isDefault}
          className={`flex-1 flex items-center justify-center gap-1.5 py-2 rounded-lg text-xs font-medium transition-all border ${
            !isDefault
              ? 'border-white/10 text-white/50 hover:text-white hover:bg-white/5 cursor-pointer'
              : 'border-transparent text-white/15 cursor-default'
          }`}
        >
          <RotateCcw size={11} />
          Reset
        </button>
      </div>

      {/* ── Detail Sliders ── */}
      <div className="px-4 pb-5 space-y-5">
        <p className="text-[9px] font-bold uppercase tracking-[0.15em] text-white/25 mb-4">
          Detail Controls
        </p>
        {DETAIL_GROUPS[0].items.map(item => (
          <EditorSlider
            key={item.key}
            label={item.label}
            value={adjustments[item.key] ?? 0}
            onChange={val => handleChange(item.key, val)}
            min={item.min}
            max={item.max}
            defaultValue={0}
            bipolar={item.min < 0}
          />
        ))}
      </div>
    </div>
  );
};
