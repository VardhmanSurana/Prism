/**
 * InspectorPanel — Context-aware inspector for the selected linear item
 * (spine clip, overlay, or audio clip).
 */
import React, { useMemo } from 'react';
import { Trash2 } from 'lucide-react';
import { useNLEStore } from '@/store/nleStore';
import { findAudioClip, findOverlayItem, findSpineClip } from '@/store/nle/helpers';
import type {
  AudioClip,
  ClipAudioEQ,
  ClipEffects,
  MediaFitMode,
  OverlayItem,
  SpineClip,
} from '@/types/nle';
import { DEFAULT_AUDIO_EQ, isDefaultTransform } from '@/types/nle';
import { EffectSlider } from '../EffectSlider';
import { ColorPresets } from './ColorPresets';

const Section: React.FC<{ title: string; children: React.ReactNode }> = ({ title, children }) => (
  <div className="px-3 py-2.5 border-b border-white/10">
    <span className="text-zinc-400 text-[10px] font-medium block mb-2 uppercase tracking-wider">
      {title}
    </span>
    {children}
  </div>
);

const RangeRow: React.FC<{
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  format?: (v: number) => string;
  onChange: (v: number) => void;
  onGestureStart?: () => void;
}> = ({ label, value, min, max, step, format, onChange, onGestureStart }) => (
  <div className="mb-2.5">
    <div className="flex items-center justify-between mb-1">
      <span className="text-white/50 text-[10px] font-medium">{label}</span>
      <span className="text-white/70 text-[10px] font-mono tabular-nums">
        {format ? format(value) : value}
      </span>
    </div>
    <input
      type="range"
      min={min}
      max={max}
      step={step}
      value={value}
      onPointerDown={onGestureStart}
      onFocus={onGestureStart}
      onChange={(e) => onChange(parseFloat(e.target.value))}
      className="w-full accent-[#e5a93c] h-1 cursor-pointer"
    />
  </div>
);

const NumRow: React.FC<{
  label: string;
  value: number;
  step?: number;
  onChange: (v: number) => void;
  onGestureStart?: () => void;
}> = ({ label, value, step = 1, onChange, onGestureStart }) => (
  <label className="flex items-center justify-between gap-2 mb-1.5">
    <span className="text-zinc-400 text-[11px]">{label}</span>
    <input
      type="number"
      step={step}
      value={value}
      onFocus={onGestureStart}
      onChange={(e) => onChange(parseFloat(e.target.value) || 0)}
      className="w-20 bg-[#1d1b1a] text-zinc-200 text-[11px] rounded-lg px-2 py-1 border border-white/10 focus:outline-none focus:border-[#e5a93c]/50"
    />
  </label>
);

const EQ_PRESETS: { name: string; eq: ClipAudioEQ }[] = [
  { name: 'Flat', eq: { ...DEFAULT_AUDIO_EQ } },
  { name: 'Voice', eq: { lowGain: -2, midGain: 4, highGain: 2, ducking: false } },
  { name: 'Bass Boost', eq: { lowGain: 6, midGain: 0, highGain: -1, ducking: false } },
  { name: 'Bright', eq: { lowGain: -1, midGain: 1, highGain: 5, ducking: false } },
];

const EqControls: React.FC<{
  eq: ClipAudioEQ;
  showDucking: boolean;
  onChange: (patch: Partial<ClipAudioEQ>) => void;
  onGestureStart: () => void;
}> = ({ eq, showDucking, onChange, onGestureStart }) => (
  <div>
    <RangeRow
      label="Bass"
      value={eq.lowGain}
      min={-12}
      max={12}
      step={1}
      format={(v) => `${v} dB`}
      onChange={(v) => onChange({ lowGain: v })}
      onGestureStart={onGestureStart}
    />
    <RangeRow
      label="Mid"
      value={eq.midGain}
      min={-12}
      max={12}
      step={1}
      format={(v) => `${v} dB`}
      onChange={(v) => onChange({ midGain: v })}
      onGestureStart={onGestureStart}
    />
    <RangeRow
      label="Treble"
      value={eq.highGain}
      min={-12}
      max={12}
      step={1}
      format={(v) => `${v} dB`}
      onChange={(v) => onChange({ highGain: v })}
      onGestureStart={onGestureStart}
    />
    <div className="flex flex-wrap gap-1 mt-1">
      {EQ_PRESETS.map((preset) => (
        <button
          key={preset.name}
          onClick={() => {
            onGestureStart();
            onChange({ ...preset.eq, ducking: eq.ducking });
          }}
          className="px-2 py-1 text-[10px] rounded-md bg-white/[0.04] border border-white/10 text-zinc-300 hover:border-[#e5a93c]/50 hover:text-white transition-colors cursor-pointer"
        >
          {preset.name}
        </button>
      ))}
    </div>
    {showDucking && (
      <label className="flex items-center justify-between mt-3 cursor-pointer">
        <span className="text-zinc-300 text-[11px]">Auto-lower during speech</span>
        <input
          type="checkbox"
          checked={eq.ducking}
          onChange={(e) => {
            onGestureStart();
            onChange({ ducking: e.target.checked });
          }}
          className="accent-[#e5a93c] w-3.5 h-3.5"
        />
      </label>
    )}
  </div>
);

const EFFECT_SLIDERS: { key: keyof ClipEffects; label: string; min: number; max: number }[] = [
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
 * SpineInspector - Controls for a selected spine clip.
 */
const SpineInspector: React.FC<{ clip: SpineClip }> = ({ clip }) => {
  const pushHistory = useNLEStore((s) => s.pushHistory);
  const setSpineClipSpeed = useNLEStore((s) => s.setSpineClipSpeed);
  const setSpineClipFitMode = useNLEStore((s) => s.setSpineClipFitMode);
  const setSpineClipVolume = useNLEStore((s) => s.setSpineClipVolume);
  const setSpineClipMuted = useNLEStore((s) => s.setSpineClipMuted);
  const setSpineClipFadeIn = useNLEStore((s) => s.setSpineClipFadeIn);
  const setSpineClipFadeOut = useNLEStore((s) => s.setSpineClipFadeOut);
  const setSpineClipEQ = useNLEStore((s) => s.setSpineClipEQ);
  const setSpineClipEffects = useNLEStore((s) => s.setSpineClipEffects);
  const setSpineClipTransform = useNLEStore((s) => s.setSpineClipTransform);
  const setSpineClipTransition = useNLEStore((s) => s.setSpineClipTransition);
  const removeSpineClip = useNLEStore((s) => s.removeSpineClip);
  const projectFps = useNLEStore((s) => s.projectFps);

  const onGestureStart = () => pushHistory();
  const isFreeze = clip.speed === 0;

  const setFit = (fitMode: MediaFitMode) => {
    pushHistory();
    setSpineClipFitMode(clip.id, fitMode);
  };

  return (
    <>
      <Section title="Clip">
        <div className="text-zinc-200 text-xs truncate font-medium">
          {clip.sourcePath.split('/').pop()}
        </div>
        <div className="text-zinc-500 text-[10px] mt-0.5 font-mono">
          {clip.sourceDuration.toFixed(1)}s source · {(clip.durationFrames / projectFps).toFixed(1)}
          s timeline
        </div>
        <div className="flex gap-1 mt-2.5">
          {(['fit', 'fill'] as const).map((mode) => (
            <button
              key={mode}
              onClick={() => setFit(mode)}
              className={`flex-1 px-2 py-1 text-[10px] rounded-md border transition-colors cursor-pointer capitalize ${
                clip.fitMode === mode
                  ? 'bg-[#e5a93c] text-[#151312] border-[#e5a93c] font-semibold'
                  : 'bg-white/[0.04] text-zinc-400 border-white/10 hover:text-zinc-200'
              }`}
            >
              {mode === 'fit' ? 'Fit (letterbox)' : 'Fill (crop)'}
            </button>
          ))}
        </div>
      </Section>

      <Section title="Speed">
        {isFreeze ? (
          <div className="flex items-center justify-between">
            <span className="text-zinc-300 text-[11px]">Freeze frame</span>
            <button
              onClick={() => {
                pushHistory();
                setSpineClipSpeed(clip.id, 1);
              }}
              className="px-2 py-1 text-[10px] rounded-md bg-white/[0.04] border border-white/10 text-zinc-300 hover:border-[#e5a93c]/50 transition-colors cursor-pointer"
            >
              Unfreeze
            </button>
          </div>
        ) : (
          <RangeRow
            label="Speed"
            value={clip.speed}
            min={0.25}
            max={4}
            step={0.05}
            format={(v) => `${v.toFixed(2)}×`}
            onGestureStart={onGestureStart}
            onChange={(v) => setSpineClipSpeed(clip.id, v)}
          />
        )}
      </Section>

      <Section title="Audio">
        <RangeRow
          label="Volume"
          value={clip.volume}
          min={0}
          max={1}
          step={0.01}
          format={(v) => `${Math.round(v * 100)}%`}
          onGestureStart={onGestureStart}
          onChange={(v) => setSpineClipVolume(clip.id, v)}
        />
        <label className="flex items-center justify-between cursor-pointer mb-1">
          <span className="text-zinc-300 text-[11px]">Mute clip audio</span>
          <input
            type="checkbox"
            checked={clip.muted}
            onChange={(e) => {
              pushHistory();
              setSpineClipMuted(clip.id, e.target.checked);
            }}
            className="accent-[#e5a93c] w-3.5 h-3.5"
          />
        </label>
        <NumRow
          label="Fade in (s)"
          step={0.1}
          value={clip.fadeIn}
          onGestureStart={onGestureStart}
          onChange={(v) => setSpineClipFadeIn(clip.id, v)}
        />
        <NumRow
          label="Fade out (s)"
          step={0.1}
          value={clip.fadeOut}
          onGestureStart={onGestureStart}
          onChange={(v) => setSpineClipFadeOut(clip.id, v)}
        />
        <div className="mt-3">
          <EqControls
            eq={clip.eq ?? DEFAULT_AUDIO_EQ}
            showDucking={false}
            onGestureStart={onGestureStart}
            onChange={(patch) => setSpineClipEQ(clip.id, patch)}
          />
        </div>
      </Section>

      <Section title="Position & opacity">
        <NumRow
          label="Offset X (px)"
          value={clip.transform.x}
          onGestureStart={onGestureStart}
          onChange={(v) => setSpineClipTransform(clip.id, { x: v })}
        />
        <NumRow
          label="Offset Y (px)"
          value={clip.transform.y}
          onGestureStart={onGestureStart}
          onChange={(v) => setSpineClipTransform(clip.id, { y: v })}
        />
        <NumRow
          label="Scale"
          step={0.05}
          value={clip.transform.scaleX}
          onGestureStart={onGestureStart}
          onChange={(v) => setSpineClipTransform(clip.id, { scaleX: v, scaleY: v })}
        />
        <NumRow
          label="Rotation (°)"
          value={clip.transform.rotation}
          onGestureStart={onGestureStart}
          onChange={(v) => setSpineClipTransform(clip.id, { rotation: v })}
        />
        <RangeRow
          label="Opacity"
          value={clip.transform.opacity}
          min={0}
          max={1}
          step={0.01}
          format={(v) => `${Math.round(v * 100)}%`}
          onGestureStart={onGestureStart}
          onChange={(v) => setSpineClipTransform(clip.id, { opacity: v })}
        />
        {!isDefaultTransform(clip.transform) && (
          <button
            onClick={() => {
              pushHistory();
              setSpineClipTransform(clip.id, {
                x: 0,
                y: 0,
                scaleX: 1,
                scaleY: 1,
                rotation: 0,
                opacity: 1,
              });
            }}
            className="text-[10px] text-zinc-400 hover:text-[#e5a93c] transition-colors cursor-pointer"
          >
            Reset transform
          </button>
        )}
      </Section>

      <Section title="Look">
        <ColorPresets
          currentEffects={clip.effects}
          onApply={(effects) => {
            pushHistory();
            setSpineClipEffects(clip.id, effects);
          }}
        />
        {EFFECT_SLIDERS.map((slider) => (
          <EffectSlider
            key={slider.key}
            label={slider.label}
            value={clip.effects[slider.key]}
            onChange={(v) => setSpineClipEffects(clip.id, { [slider.key]: v })}
            onGestureStart={onGestureStart}
            min={slider.min}
            max={slider.max}
          />
        ))}
      </Section>

      <Section title="Transition to next clip">
        {clip.transition ? (
          <div className="flex items-center justify-between">
            <span className="text-zinc-200 text-[11px] capitalize">
              {clip.transition.type} · {clip.transition.duration.toFixed(2)}s
            </span>
            <button
              onClick={() => {
                pushHistory();
                setSpineClipTransition(clip.id, undefined);
              }}
              className="px-2 py-1 text-[10px] rounded-md bg-white/[0.04] border border-white/10 text-zinc-300 hover:border-red-400/40 hover:text-red-400 transition-colors cursor-pointer"
            >
              Remove
            </button>
          </div>
        ) : (
          <p className="text-zinc-500 text-[11px] leading-relaxed">
            None — pick one in the Transitions panel.
          </p>
        )}
      </Section>

      <div className="p-3">
        <button
          onClick={() => removeSpineClip(clip.id)}
          className="w-full flex items-center justify-center gap-2 border border-white/10 hover:border-red-400/40 hover:text-red-400 text-zinc-400 text-[11px] font-medium px-3 py-2 rounded-lg transition-colors cursor-pointer"
        >
          <Trash2 className="w-3.5 h-3.5" />
          Delete clip
        </button>
      </div>
    </>
  );
};

/**
 * OverlayInspector - Controls for a selected overlay item.
 */
const OverlayInspector: React.FC<{ item: OverlayItem }> = ({ item }) => {
  const pushHistory = useNLEStore((s) => s.pushHistory);
  const updateOverlayItem = useNLEStore((s) => s.updateOverlayItem);
  const removeOverlayItem = useNLEStore((s) => s.removeOverlayItem);
  const onGestureStart = () => pushHistory();
  const patch = (p: Partial<OverlayItem>) => updateOverlayItem(item.id, p);
  const isSticker = item.kind === 'sticker';

  return (
    <>
      <Section title={isSticker ? `Sticker · ${item.stickerId ?? 'star'}` : 'Text'}>
        {!isSticker && (
          <input
            type="text"
            value={item.text}
            onFocus={onGestureStart}
            onChange={(e) => patch({ text: e.target.value })}
            className="w-full bg-[#1d1b1a] text-zinc-200 text-xs rounded-lg px-2.5 py-1.5 border border-white/10 focus:outline-none focus:border-[#e5a93c]/50 mb-2"
          />
        )}
        {!isSticker && (
          <NumRow
            label="Font size"
            value={item.fontSize}
            onGestureStart={onGestureStart}
            onChange={(v) => patch({ fontSize: v })}
          />
        )}
        <label className="flex items-center justify-between gap-2 mb-1.5">
          <span className="text-zinc-400 text-[11px]">{isSticker ? 'Color' : 'Font color'}</span>
          <input
            type="color"
            value={item.fontColor}
            onFocus={onGestureStart}
            onChange={(e) => patch({ fontColor: e.target.value })}
            className="w-10 h-6 rounded cursor-pointer bg-transparent border border-white/10"
          />
        </label>
        {!isSticker && (
          <>
            <label className="flex items-center justify-between gap-2 mb-1.5">
              <span className="text-zinc-400 text-[11px]">Background pill</span>
              <span className="flex items-center gap-1.5">
                <input
                  type="color"
                  value={item.backgroundColor ?? '#000000'}
                  onFocus={onGestureStart}
                  onChange={(e) => patch({ backgroundColor: e.target.value })}
                  className="w-10 h-6 rounded cursor-pointer bg-transparent border border-white/10"
                />
                {item.backgroundColor && (
                  <button
                    onClick={() => {
                      pushHistory();
                      patch({ backgroundColor: undefined });
                    }}
                    className="text-[10px] text-zinc-400 hover:text-red-400 cursor-pointer"
                  >
                    Off
                  </button>
                )}
              </span>
            </label>
          </>
        )}
      </Section>

      <Section title="Position & opacity">
        <NumRow
          label="Offset X (px)"
          value={item.x}
          onGestureStart={onGestureStart}
          onChange={(v) => patch({ x: v })}
        />
        <NumRow
          label="Offset Y (px)"
          value={item.y}
          onGestureStart={onGestureStart}
          onChange={(v) => patch({ y: v })}
        />
        <NumRow
          label="Scale"
          step={0.05}
          value={item.scale}
          onGestureStart={onGestureStart}
          onChange={(v) => patch({ scale: v })}
        />
        <NumRow
          label="Rotation (°)"
          value={item.rotation}
          onGestureStart={onGestureStart}
          onChange={(v) => patch({ rotation: v })}
        />
        <RangeRow
          label="Opacity"
          value={item.opacity}
          min={0}
          max={1}
          step={0.01}
          format={(v) => `${Math.round(v * 100)}%`}
          onGestureStart={onGestureStart}
          onChange={(v) => patch({ opacity: v })}
        />
      </Section>

      <div className="p-3">
        <button
          onClick={() => removeOverlayItem(item.id)}
          className="w-full flex items-center justify-center gap-2 border border-white/10 hover:border-red-400/40 hover:text-red-400 text-zinc-400 text-[11px] font-medium px-3 py-2 rounded-lg transition-colors cursor-pointer"
        >
          <Trash2 className="w-3.5 h-3.5" />
          Delete overlay
        </button>
      </div>
    </>
  );
};

/**
 * AudioInspector - Controls for a selected audio-lane clip.
 */
const AudioInspector: React.FC<{ clip: AudioClip }> = ({ clip }) => {
  const pushHistory = useNLEStore((s) => s.pushHistory);
  const setAudioClipVolume = useNLEStore((s) => s.setAudioClipVolume);
  const setAudioClipMuted = useNLEStore((s) => s.setAudioClipMuted);
  const setAudioClipFadeIn = useNLEStore((s) => s.setAudioClipFadeIn);
  const setAudioClipFadeOut = useNLEStore((s) => s.setAudioClipFadeOut);
  const setAudioClipEQ = useNLEStore((s) => s.setAudioClipEQ);
  const removeAudioClip = useNLEStore((s) => s.removeAudioClip);
  const onGestureStart = () => pushHistory();

  return (
    <>
      <Section title="Track">
        <div className="text-zinc-200 text-xs truncate font-medium">
          {clip.filename ?? clip.sourcePath.split('/').pop()}
        </div>
        <div className="text-zinc-500 text-[10px] mt-0.5 font-mono">
          {clip.sourceDuration.toFixed(1)}s source
        </div>
      </Section>

      <Section title="Audio">
        <RangeRow
          label="Volume"
          value={clip.volume}
          min={0}
          max={1}
          step={0.01}
          format={(v) => `${Math.round(v * 100)}%`}
          onGestureStart={onGestureStart}
          onChange={(v) => setAudioClipVolume(clip.id, v)}
        />
        <label className="flex items-center justify-between cursor-pointer mb-1">
          <span className="text-zinc-300 text-[11px]">Mute track</span>
          <input
            type="checkbox"
            checked={clip.muted}
            onChange={(e) => {
              pushHistory();
              setAudioClipMuted(clip.id, e.target.checked);
            }}
            className="accent-[#e5a93c] w-3.5 h-3.5"
          />
        </label>
        <NumRow
          label="Fade in (s)"
          step={0.1}
          value={clip.fadeIn}
          onGestureStart={onGestureStart}
          onChange={(v) => setAudioClipFadeIn(clip.id, v)}
        />
        <NumRow
          label="Fade out (s)"
          step={0.1}
          value={clip.fadeOut}
          onGestureStart={onGestureStart}
          onChange={(v) => setAudioClipFadeOut(clip.id, v)}
        />
      </Section>

      <Section title="Equalizer">
        <EqControls
          eq={clip.eq ?? DEFAULT_AUDIO_EQ}
          showDucking
          onGestureStart={onGestureStart}
          onChange={(patch) => setAudioClipEQ(clip.id, patch)}
        />
      </Section>

      <div className="p-3">
        <button
          onClick={() => removeAudioClip(clip.id)}
          className="w-full flex items-center justify-center gap-2 border border-white/10 hover:border-red-400/40 hover:text-red-400 text-zinc-400 text-[11px] font-medium px-3 py-2 rounded-lg transition-colors cursor-pointer"
        >
          <Trash2 className="w-3.5 h-3.5" />
          Delete track
        </button>
      </div>
    </>
  );
};

/**
 * InspectorPanel - Renders inspector panel.
 */
export const InspectorPanel: React.FC = () => {
  const spine = useNLEStore((s) => s.spine);
  const overlays = useNLEStore((s) => s.overlays);
  const audio = useNLEStore((s) => s.audio);
  const selectedItem = useNLEStore((s) => s.selectedItem);

  const selectedSpine = useMemo(
    () => (selectedItem?.lane === 'spine' ? findSpineClip(spine, selectedItem.id) : null),
    [spine, selectedItem],
  );
  const selectedOverlay = useMemo(
    () => (selectedItem?.lane === 'overlays' ? findOverlayItem(overlays, selectedItem.id) : null),
    [overlays, selectedItem],
  );
  const selectedAudio = useMemo(
    () => (selectedItem?.lane === 'audio' ? findAudioClip(audio, selectedItem.id) : null),
    [audio, selectedItem],
  );

  return (
    <div className="w-64 bg-[#1d1b1a] border-l border-white/10 flex flex-col shrink-0 select-none">
      <div className="h-10 flex items-center px-3 border-b border-white/10 bg-[#171615] shrink-0">
        <span className="text-[#f5f0ed] text-xs font-medium">Inspector</span>
        <span className="ml-auto text-[10px] text-zinc-500">
          {selectedSpine
            ? 'Video clip'
            : selectedOverlay
              ? 'Overlay'
              : selectedAudio
                ? 'Music / audio'
                : ''}
        </span>
      </div>

      <div className="flex-1 overflow-y-auto">
        {selectedSpine ? (
          <SpineInspector key={selectedSpine.id} clip={selectedSpine} />
        ) : selectedOverlay ? (
          <OverlayInspector key={selectedOverlay.id} item={selectedOverlay} />
        ) : selectedAudio ? (
          <AudioInspector key={selectedAudio.id} clip={selectedAudio} />
        ) : (
          <div className="flex items-center justify-center px-6 py-16">
            <p className="text-zinc-500 text-xs text-center leading-relaxed">
              Select a clip, text, sticker, or music track on the timeline to edit it here.
            </p>
          </div>
        )}
      </div>
    </div>
  );
};

export default InspectorPanel;
