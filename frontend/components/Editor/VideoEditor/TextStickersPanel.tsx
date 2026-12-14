/**
 * TextStickersPanel — Text presets/custom text plus vector sticker shapes.
 * Everything lands on the single `overlays` lane at the playhead.
 */
import React, { useState, useCallback } from 'react';
import { Sparkles } from 'lucide-react';
import { useNLEStore } from '@/store/nleStore';
import { nextOverlayId } from '@/store/nle/helpers';
import type { OverlayItem, StickerId } from '@/types/nle';
import { Dropdown } from '@/components/ui/Dropdown';
import { ColorPicker } from '@/components/ui/ColorPicker';

const FONT_OPTIONS = [
  'Arial',
  'Helvetica',
  'Georgia',
  'Times New Roman',
  'Courier New',
  'Verdana',
  'Impact',
  'Comic Sans MS',
  'Trebuchet MS',
  'Palatino',
];

const TEXT_PRESETS: {
  label: string;
  text: string;
  fontSize: number;
  fontFamily: string;
  y?: number;
}[] = [
  { label: 'Title', text: 'Title Text', fontSize: 72, fontFamily: 'Arial' },
  { label: 'Subtitle', text: 'Subtitle', fontSize: 36, fontFamily: 'Helvetica', y: 120 },
  { label: 'Lower Third', text: 'Name • Title', fontSize: 28, fontFamily: 'Helvetica', y: 160 },
  { label: 'Caption', text: 'Caption text here', fontSize: 24, fontFamily: 'Arial', y: 180 },
  { label: 'Watermark', text: '© Your Name', fontSize: 18, fontFamily: 'Arial', y: -180 },
];

interface StickerPreset {
  name: string;
  icon: string;
  stickerId?: StickerId;
  text?: string;
  fontColor: string;
  fontSize: number;
  y?: number;
}

const STICKER_PRESETS: StickerPreset[] = [
  { name: 'Circle', icon: '●', stickerId: 'circle', fontColor: '#3b82f6', fontSize: 96 },
  { name: 'Square', icon: '■', stickerId: 'square', fontColor: '#ef4444', fontSize: 96 },
  { name: 'Triangle', icon: '▲', stickerId: 'triangle', fontColor: '#22c55e', fontSize: 96 },
  { name: 'Star', icon: '★', stickerId: 'star', fontColor: '#eab308', fontSize: 96 },
  { name: 'Heart', icon: '♥', stickerId: 'heart', fontColor: '#ec4899', fontSize: 96 },
  { name: 'Diamond', icon: '◆', stickerId: 'diamond', fontColor: '#06b6d4', fontSize: 96 },
  { name: 'Arrow', icon: '➤', stickerId: 'arrow', fontColor: '#f97316', fontSize: 96 },
  { name: 'Sparkle', icon: '✦', stickerId: 'sparkle', fontColor: '#a855f7', fontSize: 96 },
  { name: 'Badge', icon: '✪', stickerId: 'badge', fontColor: '#e5a93c', fontSize: 96 },
  { name: 'Fire', icon: '🔥', text: '🔥', fontColor: '#ffffff', fontSize: 80 },
  { name: 'Sparkles', icon: '✨', text: '✨', fontColor: '#ffffff', fontSize: 80 },
  { name: 'Thumbs Up', icon: '👍', text: '👍', fontColor: '#ffffff', fontSize: 80 },
  { name: 'Rocket', icon: '🚀', text: '🚀', fontColor: '#ffffff', fontSize: 80 },
  { name: 'Lightning', icon: '⚡', text: '⚡', fontColor: '#ffffff', fontSize: 80 },
  {
    name: 'Progress Bar',
    icon: '▓',
    text: '▓▓▓▓▓▓▓▓░░░░░░░░',
    fontColor: '#3b82f6',
    fontSize: 20,
    y: 130,
  },
];

/**
 * TextStickersPanel - Renders text & stickers panel.
 */
export const TextStickersPanel: React.FC = () => {
  const projectFps = useNLEStore((s) => s.projectFps);
  const addOverlayItem = useNLEStore((s) => s.addOverlayItem);
  const selectItem = useNLEStore((s) => s.selectItem);
  const generateSubtitles = useNLEStore((s) => s.generateSubtitles);
  const spine = useNLEStore((s) => s.spine);
  const selectedItem = useNLEStore((s) => s.selectedItem);

  const [customText, setCustomText] = useState('');
  const [fontSize, setFontSize] = useState(36);
  const [fontFamily, setFontFamily] = useState('Arial');
  const [fontColor, setFontColor] = useState('#ffffff');
  const [captionBusy, setCaptionBusy] = useState(false);

  const playheadFrame = useCallback(
    () => Math.round(useNLEStore.getState().playheadPosition * projectFps),
    [projectFps],
  );

  const addOverlay = useCallback(
    (item: Omit<OverlayItem, 'id' | 'startFrame'>) => {
      const id = nextOverlayId();
      addOverlayItem({ ...item, id, startFrame: playheadFrame() });
      selectItem({ lane: 'overlays', id });
    },
    [addOverlayItem, playheadFrame, selectItem],
  );

  const addText = useCallback(
    (text: string, size: number, family: string, color: string, y = 0) => {
      addOverlay({
        kind: 'text',
        durationFrames: 5 * projectFps,
        text,
        fontSize: size,
        fontFamily: family,
        fontColor: color,
        x: 0,
        y,
        scale: 1,
        rotation: 0,
        opacity: 1,
      });
    },
    [addOverlay, projectFps],
  );

  const handleAddCustom = useCallback(() => {
    if (!customText.trim()) return;
    addText(customText.trim(), fontSize, fontFamily, fontColor);
    setCustomText('');
  }, [customText, fontSize, fontFamily, fontColor, addText]);

  const handleAddSticker = useCallback(
    (preset: StickerPreset) => {
      addOverlay({
        kind: preset.stickerId ? 'sticker' : 'text',
        durationFrames: 3 * projectFps,
        text: preset.text ?? '',
        ...(preset.stickerId ? { stickerId: preset.stickerId } : {}),
        fontSize: preset.fontSize,
        fontFamily: 'Arial',
        fontColor: preset.fontColor,
        x: 0,
        y: preset.y ?? 0,
        scale: 1,
        rotation: 0,
        opacity: 1,
      });
    },
    [addOverlay, projectFps],
  );

  const handleCaptions = useCallback(async () => {
    const selectedSpine =
      selectedItem?.lane === 'spine' ? spine.find((c) => c.id === selectedItem.id) : undefined;
    const target = selectedSpine ?? spine[0];
    if (!target || captionBusy) return;
    setCaptionBusy(true);
    try {
      const photoId = typeof target.sourceId === 'number' ? target.sourceId : undefined;
      await generateSubtitles(target.proxyPath || target.sourcePath, photoId);
    } finally {
      setCaptionBusy(false);
    }
  }, [spine, selectedItem, generateSubtitles, captionBusy]);

  return (
    <div className="w-64 bg-[#151312] border-r border-white/10 flex flex-col shrink-0 select-none">
      <div className="h-10 flex items-center px-3 border-b border-white/10 bg-[#171615]">
        <span className="text-[#f5f0ed] text-xs font-medium">Text &amp; Stickers</span>
      </div>

      <div className="flex-1 overflow-y-auto">
        {/* Custom text */}
        <div className="p-3 border-b border-white/10 space-y-2">
          <input
            type="text"
            value={customText}
            onChange={(e) => setCustomText(e.target.value)}
            placeholder="Type your text..."
            className="w-full bg-[#1d1b1a] text-zinc-200 text-xs rounded-lg px-2.5 py-1.5 border border-white/10 placeholder-zinc-500 focus:outline-none focus:border-[#e5a93c]/50"
            onKeyDown={(e) => e.key === 'Enter' && handleAddCustom()}
          />
          <div className="grid grid-cols-2 gap-2">
            <Dropdown
              value={fontFamily}
              onChange={(val) => setFontFamily(val as string)}
              options={FONT_OPTIONS.map((f) => ({ value: f, label: f }))}
              className="w-full"
            />
            <input
              type="number"
              value={fontSize}
              onChange={(e) => setFontSize(parseInt(e.target.value) || 24)}
              min="8"
              max="200"
              className="bg-[#1d1b1a] text-zinc-200 text-xs rounded-lg px-2 py-1.5 border border-white/10 focus:outline-none focus:border-[#e5a93c]/50"
            />
          </div>
          <ColorPicker value={fontColor} onChange={setFontColor} className="w-full" />
          <button
            onClick={handleAddCustom}
            className="w-full py-1.5 bg-[#e5a93c] hover:bg-[#d4982b] text-[#151312] text-xs font-semibold rounded-lg transition-colors cursor-pointer shadow-sm"
          >
            Add Text
          </button>
          <button
            onClick={() => void handleCaptions()}
            disabled={spine.length === 0 || captionBusy}
            className="w-full flex items-center justify-center gap-1.5 py-1.5 bg-white/[0.04] hover:bg-white/[0.08] disabled:opacity-40 disabled:cursor-not-allowed text-zinc-200 text-xs font-medium rounded-lg border border-white/10 transition-colors cursor-pointer"
            title="Generate captions from the selected (or first) clip's audio"
          >
            <Sparkles size={13} />
            {captionBusy ? 'Listening…' : 'Auto captions'}
          </button>
        </div>

        {/* Text presets */}
        <div className="p-3 border-b border-white/10">
          <span className="text-zinc-400 text-[10px] font-medium block mb-2 uppercase tracking-wider">
            Presets
          </span>
          <div className="space-y-1.5">
            {TEXT_PRESETS.map((preset) => (
              <button
                key={preset.label}
                onClick={() =>
                  addText(preset.text, preset.fontSize, preset.fontFamily, '#ffffff', preset.y)
                }
                className="w-full text-left px-3 py-2 bg-[#1d1b1a] hover:bg-white/[0.04] border border-white/10 hover:border-white/20 rounded-lg transition-colors cursor-pointer group"
              >
                <div className="text-zinc-200 text-[11px] font-medium group-hover:text-[#e5a93c] transition-colors">
                  {preset.label}
                </div>
                <div className="text-zinc-400 text-[10px] mt-0.5 truncate">{preset.text}</div>
              </button>
            ))}
          </div>
        </div>

        {/* Stickers & shapes */}
        <div className="p-3">
          <span className="text-zinc-400 text-[10px] font-medium block mb-2 uppercase tracking-wider">
            Stickers &amp; shapes
          </span>
          <div className="grid grid-cols-3 gap-1.5">
            {STICKER_PRESETS.map((preset) => (
              <button
                key={preset.name}
                onClick={() => handleAddSticker(preset)}
                className="flex flex-col items-center gap-1.5 p-2.5 bg-[#1d1b1a] hover:bg-white/[0.04] rounded-lg border border-white/10 hover:border-[#e5a93c]/50 transition-colors cursor-pointer group"
                title={`Add ${preset.name}`}
              >
                <span className="text-2xl group-hover:scale-110 transition-transform">
                  {preset.icon}
                </span>
                <span className="text-zinc-400 group-hover:text-zinc-200 text-[9px] text-center leading-tight">
                  {preset.name}
                </span>
              </button>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
};

export default TextStickersPanel;
