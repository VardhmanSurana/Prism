/**
 * MagicEraserPanel.tsx
 * AI-powered Magic Eraser panel with brush tools,
 * interactive segmentation, and neural object removal/replacement.
 */

import React, { useCallback } from 'react';
import {
  Eraser,
  Paintbrush,
  Wand2,
  Undo2,
  Redo2,
  Trash2,
  Sparkles,
  Loader2,
} from 'lucide-react';
import { EditorSlider } from '@/components/Editor/ImageEditor/ui/EditorSlider';

export type MagicEraserMode = 'brush' | 'erase' | 'interactive' | 'auto';
export type MagicEraserOperation = 'remove' | 'replace' | 'outpaint';

export interface MagicEraserSettings {
  brushSize: number;
  brushHardness: number;
  model: string;
  guidance: number;
  steps: number;
  prompt?: string;
  maskOpacity: number;
  showMask: boolean;
}

export type InpaintMode = MagicEraserMode;
export type InpaintOperation = MagicEraserOperation;
export type InpaintSettings = MagicEraserSettings;

export interface MagicEraserPanelProps {
  mode: MagicEraserMode;
  operation: MagicEraserOperation;
  settings: MagicEraserSettings;
  onModeChange: (mode: MagicEraserMode) => void;
  onOperationChange: (op: MagicEraserOperation) => void;
  onSettingsChange: (settings: MagicEraserSettings) => void;
  onUndo: () => void;
  onRedo: () => void;
  onClearMask: () => void;
  onProcess: () => void;
  canUndo: boolean;
  canRedo: boolean;
  isProcessing: boolean;
  infoMessage?: string | null;
  onClearInfoMessage?: () => void;
  /** Interactive mode: generate a SAM mask from the placed points. */
  onGenerateSegmentMask?: () => void;
  /** Interactive mode: at least one prompt point has been placed. */
  canSegment?: boolean;
  /** Interactive mode: clear the placed prompt points. */
  onClearSegmentPoints?: () => void;
  /** Number of interactive points placed. */
  interactivePointsCount?: number;
}

export type InpaintPanelProps = MagicEraserPanelProps;

export const MagicEraserPanel: React.FC<MagicEraserPanelProps> = ({
  mode,
  settings,
  onModeChange,
  onSettingsChange,
  onUndo,
  onRedo,
  onClearMask,
  onProcess,
  canUndo,
  canRedo,
  isProcessing,
  infoMessage,
  onClearInfoMessage,
  onGenerateSegmentMask,
  canSegment,
  onClearSegmentPoints,
  interactivePointsCount,
}) => {
  const handleBrushSizeChange = useCallback((value: number) => {
    onSettingsChange({ ...settings, brushSize: value });
  }, [settings, onSettingsChange]);

  const handleBrushHardnessChange = useCallback((value: number) => {
    onSettingsChange({ ...settings, brushHardness: value });
  }, [settings, onSettingsChange]);

  return (
    <div className="flex-1 w-full min-h-full overflow-y-auto overflow-x-hidden custom-scrollbar bg-[#0d0f14]">
      {/* ── Studio Header ── */}
      <div className="flex items-center justify-between px-5 pt-4 pb-3 border-b border-white/10">
        <div className="flex items-center gap-2.5">
          <div className="p-2 rounded-lg bg-blue-500/10 text-blue-400 border border-blue-500/20">
            <Eraser size={16} />
          </div>
          <div>
            <h3 className="font-semibold text-white tracking-tight text-sm">Magic Eraser</h3>
            <p className="text-[10px] text-gray-400">Brush over objects to erase them cleanly</p>
          </div>
        </div>
      </div>

      {infoMessage && (
        <div className="mx-4 mt-2 mb-1 px-3 py-2.5 rounded-lg bg-amber-500/10 border border-amber-500/20 text-amber-300 text-[10px] font-medium leading-relaxed flex items-start gap-2">
          <Sparkles size={12} className="shrink-0 mt-0.5" />
          <span className="flex-1">{infoMessage}</span>
          {onClearInfoMessage && (
            <button onClick={onClearInfoMessage} className="text-amber-400/60 hover:text-amber-300 shrink-0">×</button>
          )}
        </div>
      )}

      {/* ── Brush Tools ── */}
      <div className="px-5 pt-4 pb-3">
        <p className="text-[10px] font-bold uppercase tracking-[0.2em] text-white/20 mb-4">
          Selection Tools
        </p>
        <div className="grid grid-cols-4 gap-2 mb-6">
          {[
            { id: 'brush', icon: <Paintbrush size={14} />, title: 'Brush' },
            { id: 'erase', icon: <Eraser size={14} />, title: 'Eraser' },
            { id: 'interactive', icon: <Wand2 size={14} />, title: 'Interactive' },
            { id: 'auto', icon: <Sparkles size={14} />, title: 'Auto' },
          ].map(tool => (
            <button
              key={tool.id}
              onClick={() => onModeChange(tool.id as InpaintMode)}
              className={`editor-btn editor-card-btn ${
                mode === tool.id ? 'active' : ''
              } h-11 flex items-center justify-center`}
              title={tool.title}
            >
              {tool.icon}
            </button>
          ))}
        </div>

        {/* Brush Size */}
        <div className="mb-4">
          <EditorSlider
            label="Brush Size"
            value={settings.brushSize}
            onChange={handleBrushSizeChange}
            min={5}
            max={200}
            defaultValue={30}
            unit=" px"
          />
        </div>

        {/* Brush Hardness */}
        <div className="mb-4">
          <EditorSlider
            label="Brush Hardness"
            value={settings.brushHardness}
            onChange={handleBrushHardnessChange}
            min={0}
            max={100}
            defaultValue={50}
            unit="%"
          />
        </div>

        {/* History Controls */}
        <div className="flex gap-2">
          <button
            onClick={onUndo}
            disabled={!canUndo}
            className={`flex-1 flex items-center justify-center gap-1.5 py-2 rounded-lg text-xs font-medium transition-all border ${
              canUndo
                ? 'border-white/10 text-white/50 hover:text-white hover:bg-white/5'
                : 'border-transparent text-white/15 cursor-default'
            }`}
          >
            <Undo2 size={11} />
            Undo
          </button>
          <button
            onClick={onRedo}
            disabled={!canRedo}
            className={`flex-1 flex items-center justify-center gap-1.5 py-2 rounded-lg text-xs font-medium transition-all border ${
              canRedo
                ? 'border-white/10 text-white/50 hover:text-white hover:bg-white/5'
                : 'border-transparent text-white/15 cursor-default'
            }`}
          >
            <Redo2 size={11} />
            Redo
          </button>
          <button
            onClick={onClearMask}
            className="flex items-center justify-center p-2 rounded-lg text-xs font-medium transition-all border border-white/10 text-white/50 hover:text-white hover:bg-white/5"
            title="Clear Mask"
          >
            <Trash2 size={11} />
          </button>
        </div>
      </div>

      {/* ── Process Button ── */}
      <div className="px-4 pb-4">
        <button
          onClick={onProcess}
          disabled={isProcessing}
          className="w-full flex items-center justify-center gap-2 py-3 rounded-lg text-sm font-medium transition-all bg-primary text-black hover:bg-primary/90 disabled:opacity-50 disabled:cursor-not-allowed"
        >
          {isProcessing ? (
            <>
              <Loader2 size={14} className="animate-spin" />
              Processing...
            </>
          ) : (
            <>
              <Sparkles size={14} />
              Erase Selected Area
            </>
          )}
        </button>

        {mode === 'interactive' && (
          <div className="mt-2 space-y-1.5">
            <div className="flex gap-2">
              <button
                onClick={onGenerateSegmentMask}
                disabled={!canSegment || isProcessing}
                className="w-full flex items-center justify-center gap-2 py-2.5 rounded-lg text-xs font-medium transition-all border border-white/10 text-white/70 hover:text-white hover:bg-white/5 disabled:opacity-40 disabled:cursor-not-allowed"
              >
                <Sparkles size={12} />
                Generate Mask from Points
              </button>
              <button
                onClick={onClearSegmentPoints}
                disabled={!canSegment || isProcessing}
                className="flex items-center justify-center p-2.5 rounded-lg text-xs font-medium transition-all border border-white/10 text-white/50 hover:text-white hover:bg-white/5 disabled:opacity-40 disabled:cursor-not-allowed"
                title="Clear Points"
              >
                <Trash2 size={12} />
              </button>
            </div>
            {canSegment && (
              <div className="text-center text-[10px] text-emerald-400 font-medium">
                {interactivePointsCount ? `${interactivePointsCount} prompt points placed` : 'Points placed — click Generate Mask'}
              </div>
            )}
          </div>
        )}
      </div>

      {/* ── Usage Tips ── */}
      <div className="px-4 pb-4">
        <div className="bg-white/5 border border-white/10 rounded-lg p-3">
          <p className="text-[9px] font-bold uppercase tracking-[0.15em] text-white/40 mb-2">
            Tips
          </p>
          <ul className="text-[10px] text-white/50 space-y-1.5">
            {mode === 'brush' && (
              <>
                <li>• Paint over areas to mask</li>
                <li>• Hold Shift for straight lines</li>
                <li>• Adjust brush size with [ and ]</li>
              </>
            )}
            {mode === 'interactive' && (
              <>
                <li>• Left click to select regions</li>
                <li>• Right click to deselect</li>
                <li>• Click multiple times for refinement</li>
              </>
            )}
            {mode === 'auto' && (
              <>
                <li>• AI automatically detects objects</li>
                <li>• Click detected objects to select</li>
              </>
            )}
          </ul>
        </div>
      </div>
    </div>
  );
};

export const InpaintPanel = MagicEraserPanel;

