import React, { useEffect, useState } from 'react';
import { Film, Cpu, Sliders, RotateCcw, Check, Zap, Trash2 } from 'lucide-react';
import { API_BASE } from '../../constants';
import { Dropdown } from '../ui/Dropdown';

export interface VideoTranscodeSettings {
  policy: string;
  target_resolution: string;
  video_codec: string;
  audio_codec: string;
  crf: number;
  preset: string;
  max_bitrate_kbps: number;
  threads: number;
  tone_mapping: string;
  two_pass: boolean;
  hw_accel: string;
  hw_decode: boolean;
  temporal_aq: boolean;
  vaapi_device: string;
  keyframe_interval: number;
  background_prewarm: boolean;
  realtime_streaming: boolean;
  allow_native_hevc: boolean;
}

const DEFAULT_SETTINGS: VideoTranscodeSettings = {
  policy: 'incompatible_only',
  target_resolution: 'auto',
  video_codec: 'h264',
  audio_codec: 'aac',
  crf: 23,
  preset: 'veryfast',
  max_bitrate_kbps: 0,
  threads: 0,
  tone_mapping: 'disabled',
  two_pass: false,
  hw_accel: 'auto',
  hw_decode: false,
  temporal_aq: false,
  vaapi_device: '/dev/dri/renderD128',
  keyframe_interval: 0,
  background_prewarm: true,
  realtime_streaming: true,
  allow_native_hevc: false,
};

interface VideoTranscodingSettingsProps {
  onSaved?: (msg: string) => void;
}

export const VideoTranscodingSettings: React.FC<VideoTranscodingSettingsProps> = ({ onSaved }) => {
  const [settings, setSettings] = useState<VideoTranscodeSettings>(DEFAULT_SETTINGS);
  const [detectedEncoder, setDetectedEncoder] = useState<string>('detecting…');
  const [cacheStats, setCacheStats] = useState<{ files: number; bytes: number }>({ files: 0, bytes: 0 });
  const [clearingCache, setClearingCache] = useState(false);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [savedFlag, setSavedFlag] = useState(false);

  useEffect(() => {
    let active = true;
    fetch(`${API_BASE}/api/v1/utilities/video-transcode-settings`)
      .then((res) => res.json())
      .then((data) => {
        if (!active) return;
        if (data?.settings) setSettings({ ...DEFAULT_SETTINGS, ...data.settings });
        if (data?.detected_encoder) setDetectedEncoder(data.detected_encoder);
        setCacheStats({
          files: Number(data?.proxy_cache_files ?? 0),
          bytes: Number(data?.proxy_cache_bytes ?? 0),
        });
      })
      .catch((e) => {
        if (active) setError(`Failed to load transcode settings: ${e}`);
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, []);

  const update = <K extends keyof VideoTranscodeSettings>(key: K, val: VideoTranscodeSettings[K]) => {
    setSettings((prev) => ({ ...prev, [key]: val }));
    setSavedFlag(false);
  };

  const handleSave = async (next: VideoTranscodeSettings = settings) => {
    setSaving(true);
    setError(null);
    try {
      const res = await fetch(`${API_BASE}/api/v1/utilities/video-transcode-settings`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(next),
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = await res.json();
      if (data?.settings) setSettings({ ...DEFAULT_SETTINGS, ...data.settings });
      setSavedFlag(true);
      onSaved?.('Video transcoding settings saved');
      setTimeout(() => setSavedFlag(false), 2500);
    } catch (e) {
      setError(`Failed to save settings: ${e}`);
    } finally {
      setSaving(false);
    }
  };

  const handleReset = () => {
    setSettings(DEFAULT_SETTINGS);
    void handleSave(DEFAULT_SETTINGS);
  };

  const handleClearCache = async () => {
    setClearingCache(true);
    setError(null);
    try {
      const res = await fetch(`${API_BASE}/api/v1/utilities/video-transcode-settings/cache`, {
        method: 'DELETE',
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      setCacheStats({ files: 0, bytes: 0 });
      onSaved?.('Cleared video proxy cache');
    } catch (e) {
      setError(`Failed to clear proxy cache: ${e}`);
    } finally {
      setClearingCache(false);
    }
  };

  const formatBytes = (b: number) => {
    if (b >= 1024 * 1024 * 1024) return `${(b / (1024 * 1024 * 1024)).toFixed(2)} GB`;
    if (b >= 1024 * 1024) return `${(b / (1024 * 1024)).toFixed(1)} MB`;
    if (b >= 1024) return `${(b / 1024).toFixed(0)} KB`;
    return `${b} B`;
  };

  if (loading) {
    return (
      <div className="p-6 rounded-2xl bg-[#1d1b1a] border border-white/10 text-xs text-zinc-400">
        Loading video transcoding configuration…
      </div>
    );
  }

  return (
    <div className="space-y-6">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-3 p-4 rounded-2xl bg-[#1d1b1a] border border-white/10">
        <div>
          <h3 className="text-sm font-medium text-[#f5f0ed] flex items-center gap-2">
            <Film size={16} className="text-[#e5a93c]" />
            Video Transcoding & Streaming
          </h3>
          <p className="text-xs text-zinc-400 mt-0.5">
            Detected host encoder: <span className="font-mono text-[#e5a93c]">{detectedEncoder}</span>
            {' · '}Proxy cache:{' '}
            <span className="font-mono text-zinc-300">
              {formatBytes(cacheStats.bytes)} ({cacheStats.files} files)
            </span>
          </p>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={handleClearCache}
            disabled={clearingCache || cacheStats.files === 0}
            className="px-3 py-1.5 rounded-xl text-xs text-zinc-300 hover:text-white bg-white/5 hover:bg-white/10 disabled:opacity-40 border border-white/10 flex items-center gap-1.5 transition-colors cursor-pointer"
          >
            <Trash2 size={13} />
            {clearingCache ? 'Clearing…' : 'Clear Cache'}
          </button>
          <button
            type="button"
            onClick={handleReset}
            disabled={saving}
            className="px-3 py-1.5 rounded-xl text-xs text-zinc-300 hover:text-white bg-white/5 hover:bg-white/10 border border-white/10 flex items-center gap-1.5 transition-colors cursor-pointer"
          >
            <RotateCcw size={13} />
            Reset
          </button>
          <button
            type="button"
            onClick={() => handleSave()}
            disabled={saving}
            className="px-4 py-1.5 rounded-xl text-xs font-medium bg-[#e5a93c] text-black hover:bg-[#eab85a] disabled:opacity-50 flex items-center gap-1.5 transition-colors cursor-pointer"
          >
            {savedFlag ? <Check size={13} /> : null}
            {saving ? 'Saving…' : savedFlag ? 'Saved' : 'Save Changes'}
          </button>
        </div>
      </div>

      {error && (
        <div className="p-3 rounded-xl bg-red-500/10 border border-red-500/30 text-xs text-red-300">
          {error}
        </div>
      )}

      {/* Transcode Policy */}
      <section className="p-5 rounded-2xl bg-[#1d1b1a] border border-white/10 space-y-4">
        <div className="flex items-center gap-2 text-xs font-semibold uppercase tracking-wider text-zinc-400">
          <Sliders size={14} />
          Transcode Policy & Streaming
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          <div className="space-y-1.5">
            <span className="text-xs text-zinc-300 block">When to transcode</span>
            <Dropdown
              className="w-full"
              value={settings.policy}
              onChange={(v) => update('policy', v)}
              options={[
                { value: 'incompatible_only', label: 'Only unsupported codecs (HEVC, ProRes, 10-bit)' },
                { value: 'higher_than_target', label: 'Higher than target resolution or unsupported codec' },
                { value: 'all', label: 'All videos' },
                { value: 'disabled', label: 'Disabled (direct play only)' },
              ]}
            />
          </div>

          <div className="space-y-1.5">
            <span className="text-xs text-zinc-300 block">Target resolution</span>
            <Dropdown
              className="w-full"
              value={settings.target_resolution}
              onChange={(v) => update('target_resolution', v)}
              options={[
                { value: 'auto', label: 'Auto (1080p for HD/4K, 720p for smaller)' },
                { value: '2160p', label: '4K (2160p)' },
                { value: '1440p', label: '1440p' },
                { value: '1080p', label: '1080p' },
                { value: '720p', label: '720p' },
                { value: '480p', label: '480p' },
                { value: 'original', label: 'Original resolution' },
              ]}
            />
          </div>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-3 gap-3 pt-1">
          <label className="flex items-center justify-between p-3 rounded-xl bg-[#171615] border border-white/5 cursor-pointer">
            <div>
              <div className="text-xs text-[#f5f0ed]">Background pre-warming</div>
              <div className="text-[11px] text-zinc-500">Transcode in background for instant play</div>
            </div>
            <input
              type="checkbox"
              checked={settings.background_prewarm}
              onChange={(e) => update('background_prewarm', e.target.checked)}
              className="accent-[#e5a93c] cursor-pointer"
            />
          </label>

          <label className="flex items-center justify-between p-3 rounded-xl bg-[#171615] border border-white/5 cursor-pointer">
            <div>
              <div className="text-xs text-[#f5f0ed]">Real-time fMP4 streaming</div>
              <div className="text-[11px] text-zinc-500">Stream uncached videos immediately</div>
            </div>
            <input
              type="checkbox"
              checked={settings.realtime_streaming}
              onChange={(e) => update('realtime_streaming', e.target.checked)}
              className="accent-[#e5a93c] cursor-pointer"
            />
          </label>

          <label className="flex items-center justify-between p-3 rounded-xl bg-[#171615] border border-white/5 cursor-pointer">
            <div>
              <div className="text-xs text-[#f5f0ed]">Allow native HEVC</div>
              <div className="text-[11px] text-zinc-500">Skip proxy on Safari/WKWebView</div>
            </div>
            <input
              type="checkbox"
              checked={settings.allow_native_hevc}
              onChange={(e) => update('allow_native_hevc', e.target.checked)}
              className="accent-[#e5a93c] cursor-pointer"
            />
          </label>
        </div>
      </section>

      {/* Encoding Options */}
      <section className="p-5 rounded-2xl bg-[#1d1b1a] border border-white/10 space-y-4">
        <div className="flex items-center gap-2 text-xs font-semibold uppercase tracking-wider text-zinc-400">
          <Zap size={14} />
          Encoding Options
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4">
          <div className="space-y-1.5">
            <span className="text-xs text-zinc-300 block">Proxy video codec</span>
            <Dropdown
              className="w-full"
              value={settings.video_codec}
              onChange={(v) => update('video_codec', v)}
              options={[
                { value: 'h264', label: 'H.264 (Best compatibility)' },
                { value: 'hevc', label: 'H.265 / HEVC (Smaller files)' },
                { value: 'vp9', label: 'VP9 (Web-optimised)' },
                { value: 'av1', label: 'AV1 (Smallest files, slowest)' },
              ]}
            />
          </div>

          <div className="space-y-1.5">
            <span className="text-xs text-zinc-300 block">Audio codec</span>
            <Dropdown
              className="w-full"
              value={settings.audio_codec}
              onChange={(v) => update('audio_codec', v)}
              options={[
                { value: 'aac', label: 'AAC (Best compatibility)' },
                { value: 'mp3', label: 'MP3' },
                { value: 'opus', label: 'Opus (Highest efficiency)' },
              ]}
            />
          </div>

          <label className="space-y-1.5 block">
            <span className="text-xs text-zinc-300">Quality (CRF / CQ: {settings.crf})</span>
            <input
              type="number"
              min={10}
              max={51}
              value={settings.crf}
              onChange={(e) => update('crf', Math.max(10, Math.min(51, Number(e.target.value) || 23)))}
              className="w-full bg-[#171615] border border-white/10 rounded-xl px-3 py-2 text-xs text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
            />
          </label>

          <div className="space-y-1.5">
            <span className="text-xs text-zinc-300 block">Preset (-preset)</span>
            <Dropdown
              className="w-full"
              value={settings.preset}
              onChange={(v) => update('preset', v)}
              options={['ultrafast', 'superfast', 'veryfast', 'faster', 'fast', 'medium', 'slow'].map(
                (p) => ({ value: p, label: p }),
              )}
            />
          </div>

          <div className="space-y-1.5">
            <span className="text-xs text-zinc-300 block">HDR tone-mapping</span>
            <Dropdown
              className="w-full"
              value={settings.tone_mapping}
              onChange={(v) => update('tone_mapping', v)}
              options={[
                { value: 'disabled', label: 'Disabled' },
                { value: 'hable', label: 'Hable (Preserves detail)' },
                { value: 'mobius', label: 'Mobius (Preserves color)' },
                { value: 'reinhard', label: 'Reinhard (Preserves brightness)' },
              ]}
            />
          </div>

          <label className="space-y-1.5 block">
            <span className="text-xs text-zinc-300">Max bitrate (kbps, 0 = unlimited)</span>
            <input
              type="number"
              min={0}
              step={500}
              value={settings.max_bitrate_kbps}
              onChange={(e) => update('max_bitrate_kbps', Math.max(0, Number(e.target.value) || 0))}
              className="w-full bg-[#171615] border border-white/10 rounded-xl px-3 py-2 text-xs text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
            />
          </label>

          <label className="space-y-1.5 block">
            <span className="text-xs text-zinc-300">CPU threads (0 = auto)</span>
            <input
              type="number"
              min={0}
              max={128}
              value={settings.threads}
              onChange={(e) => update('threads', Math.max(0, Number(e.target.value) || 0))}
              className="w-full bg-[#171615] border border-white/10 rounded-xl px-3 py-2 text-xs text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
            />
          </label>

          <label className="space-y-1.5 block">
            <span className="text-xs text-zinc-300">Keyframe interval (-g, 0 = auto)</span>
            <input
              type="number"
              min={0}
              max={600}
              value={settings.keyframe_interval}
              onChange={(e) => update('keyframe_interval', Math.max(0, Number(e.target.value) || 0))}
              className="w-full bg-[#171615] border border-white/10 rounded-xl px-3 py-2 text-xs text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
            />
          </label>
        </div>
      </section>

      {/* Hardware Acceleration */}
      <section className="p-5 rounded-2xl bg-[#1d1b1a] border border-white/10 space-y-4">
        <div className="flex items-center gap-2 text-xs font-semibold uppercase tracking-wider text-zinc-400">
          <Cpu size={14} />
          Hardware Acceleration
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          <div className="space-y-1.5">
            <span className="text-xs text-zinc-300 block">Acceleration API</span>
            <Dropdown
              className="w-full"
              value={settings.hw_accel}
              onChange={(v) => update('hw_accel', v)}
              options={[
                { value: 'auto', label: 'Auto-detect best GPU' },
                { value: 'nvenc', label: 'NVIDIA NVENC' },
                { value: 'vaapi', label: 'VAAPI (Intel / AMD Linux)' },
                { value: 'videotoolbox', label: 'Apple VideoToolbox' },
                { value: 'cpu', label: 'Disabled (Software libx264)' },
              ]}
            />
          </div>

          <label className="space-y-1.5 block">
            <span className="text-xs text-zinc-300">Preferred VAAPI DRI device</span>
            <input
              type="text"
              value={settings.vaapi_device}
              onChange={(e) => update('vaapi_device', e.target.value)}
              className="w-full bg-[#171615] border border-white/10 rounded-xl px-3 py-2 text-xs font-mono text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
            />
          </label>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-3 pt-1">
          <label className="flex items-center justify-between p-3 rounded-xl bg-[#171615] border border-white/5 cursor-pointer">
            <div>
              <div className="text-xs text-[#f5f0ed]">Hardware decoding</div>
              <div className="text-[11px] text-zinc-500">End-to-end GPU decode + encode (CUDA)</div>
            </div>
            <input
              type="checkbox"
              checked={settings.hw_decode}
              onChange={(e) => update('hw_decode', e.target.checked)}
              className="accent-[#e5a93c] cursor-pointer"
            />
          </label>

          <label className="flex items-center justify-between p-3 rounded-xl bg-[#171615] border border-white/5 cursor-pointer">
            <div>
              <div className="text-xs text-[#f5f0ed]">NVENC Temporal AQ</div>
              <div className="text-[11px] text-zinc-500">Boost detail in low-motion scenes</div>
            </div>
            <input
              type="checkbox"
              checked={settings.temporal_aq}
              onChange={(e) => update('temporal_aq', e.target.checked)}
              className="accent-[#e5a93c] cursor-pointer"
            />
          </label>
        </div>
      </section>
    </div>
  );
};
