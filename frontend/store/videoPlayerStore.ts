import { useEffect, useState } from 'react';
import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import { settingsRegistry } from '@/services/settingsRegistry';

/**
 * Persistent video preferences that survive between video opens.
 * All transient playback state (isPlaying, currentTime, etc.) lives
 * in VideoPlayer component local state to avoid race conditions.
 */
interface VideoPreferencesState {
  volume: number;
  isMuted: boolean;
  playbackRate: number;

  setVolume: (volume: number) => void;
  setMuted: (muted: boolean) => void;
  setPlaybackRate: (rate: number) => void;
}

/**
 * useVideoPlayerStore - Hook managing video player store.
 */
export const useVideoPlayerStore = create<VideoPreferencesState>()(
  persist(
    (set) => ({
      volume: 1,
      isMuted: false,
      playbackRate: 1,

      setVolume: (volume) => set({ volume, isMuted: volume === 0 }),
      setMuted: (isMuted) => set({ isMuted }),
      setPlaybackRate: (playbackRate) => set({ playbackRate }),
    }),
    { name: 'prism-video-player' }
  )
);

export type PlayerAccentColor = 'purple' | 'blue' | 'emerald' | 'amber' | 'rose';
export type PlayerPlaybackQuality = 'auto' | '1080p' | '720p';
export type PlayerUiStyle = 'default' | 'glass' | 'material' | 'minimal' | 'cinema';
export type PlayerProgressIndicator = 'dot' | 'glow' | 'nyan';
export type PlayerActionId = 'volume' | 'speed' | 'rotate' | 'pip' | 'settings' | 'fullscreen';

export const DEFAULT_PLAYER_ACTIONS_ORDER: PlayerActionId[] = [
  'volume',
  'speed',
  'rotate',
  'pip',
  'settings',
  'fullscreen',
];

export const PLAYER_ACTION_LABELS: Record<PlayerActionId, string> = {
  volume: 'Volume',
  speed: 'Speed',
  rotate: 'Rotate',
  pip: 'PiP',
  settings: 'Settings',
  fullscreen: 'Fullscreen',
};

export const PLAYER_UI_THEMES: Record<
  PlayerUiStyle,
  { label: string; barClass: string; buttonClass: string; playButtonClass: string }
> = {
  default: {
    label: 'Prism Dark',
    barClass: 'bg-[#1d1b1a] border border-white/10 rounded-2xl shadow-2xl px-4 py-3',
    buttonClass: 'rounded-lg text-white/60 hover:text-white hover:bg-white/10',
    playButtonClass: 'bg-white/10 border border-white/15 text-white hover:bg-white/20',
  },
  glass: {
    label: 'Glassmorphism',
    barClass:
      'bg-white/10 backdrop-blur-2xl border border-white/25 rounded-3xl shadow-[0_8px_32px_rgba(0,0,0,0.45)] px-5 py-3',
    buttonClass: 'rounded-full text-white/80 hover:text-white hover:bg-white/15',
    playButtonClass: 'bg-white/20 backdrop-blur-md border border-white/30 text-white hover:bg-white/30',
  },
  material: {
    label: 'Material You',
    barClass:
      'bg-[#211f26] border border-[#49454f]/70 rounded-[28px] shadow-[0_12px_36px_rgba(0,0,0,0.65)] px-5 py-3.5',
    buttonClass: 'rounded-full text-[#e6e0e9]/75 hover:text-white hover:bg-[#4a4458]/60',
    playButtonClass: 'bg-[#d0bcff]/20 border border-[#d0bcff]/40 text-[#eaddff] hover:bg-[#d0bcff]/30',
  },
  minimal: {
    label: 'Minimal',
    barClass:
      'bg-gradient-to-t from-black/90 via-black/65 to-black/20 border-0 rounded-xl shadow-none px-4 py-3',
    buttonClass: 'rounded-md text-white/65 hover:text-white hover:bg-white/10',
    playButtonClass: 'bg-white/10 border-0 text-white hover:bg-white/20',
  },
  cinema: {
    label: 'Cinema Pill',
    barClass:
      'bg-black/80 backdrop-blur-md border border-white/10 rounded-full shadow-2xl px-6 py-2.5',
    buttonClass: 'rounded-full text-white/70 hover:text-white hover:bg-white/15',
    playButtonClass: 'bg-white/15 border border-white/20 text-white hover:bg-white/25',
  },
};

export const PLAYER_ACCENT_THEMES: Record<
  PlayerAccentColor,
  { gradient: string; thumb: string; text: string; activeBg: string; swatch: string }
> = {
  purple: {
    gradient: 'linear-gradient(90deg, #9333ea, #a855f7)',
    thumb: '#c084fc',
    text: 'text-purple-400',
    activeBg: 'bg-purple-500/15',
    swatch: '#a855f7',
  },
  blue: {
    gradient: 'linear-gradient(90deg, #2563eb, #3b82f6)',
    thumb: '#60a5fa',
    text: 'text-blue-400',
    activeBg: 'bg-blue-500/15',
    swatch: '#3b82f6',
  },
  emerald: {
    gradient: 'linear-gradient(90deg, #059669, #10b981)',
    thumb: '#34d399',
    text: 'text-emerald-400',
    activeBg: 'bg-emerald-500/15',
    swatch: '#10b981',
  },
  amber: {
    gradient: 'linear-gradient(90deg, #d97706, #f59e0b)',
    thumb: '#fbbf24',
    text: 'text-amber-400',
    activeBg: 'bg-amber-500/15',
    swatch: '#f59e0b',
  },
  rose: {
    gradient: 'linear-gradient(90deg, #e11d48, #f43f5e)',
    thumb: '#fb7185',
    text: 'text-rose-400',
    activeBg: 'bg-rose-500/15',
    swatch: '#f43f5e',
  },
};

export interface VideoPlayerSettings {
  autoPlay: boolean;
  loop: boolean;
  seekStepSeconds: number;
  playbackQuality: PlayerPlaybackQuality;
  accentColor: PlayerAccentColor;
  hoverPreview: boolean;
  uiStyle: PlayerUiStyle;
  progressIndicator: PlayerProgressIndicator;
  actionsOrder: PlayerActionId[];
}

function parseActionsOrder(raw: string): PlayerActionId[] {
  const valid = new Set<PlayerActionId>(DEFAULT_PLAYER_ACTIONS_ORDER);
  const parsed = raw
    .split(',')
    .map((s) => s.trim() as PlayerActionId)
    .filter((id, idx, arr) => valid.has(id) && arr.indexOf(id) === idx);
  for (const id of DEFAULT_PLAYER_ACTIONS_ORDER) {
    if (!parsed.includes(id)) parsed.push(id);
  }
  return parsed;
}

function readVideoPlayerSettings(): VideoPlayerSettings {
  const get = <T,>(id: string, fallback: T): T => {
    const resolved = settingsRegistry.resolve(id);
    return resolved ? (resolved.value as T) : fallback;
  };
  const seekRaw = Number(get<string>('video.playerSeekStepSeconds', '10'));
  const qualityRaw = get<string>('video.playerPlaybackQuality', 'auto');
  const accentRaw = get<string>('video.playerAccentColor', 'purple');
  const uiStyleRaw = get<string>('video.playerUiStyle', 'default');
  const indicatorRaw = get<string>('video.playerProgressIndicator', 'dot');
  const orderRaw = get<string>(
    'video.playerActionsOrder',
    DEFAULT_PLAYER_ACTIONS_ORDER.join(','),
  );

  return {
    autoPlay: Boolean(get<boolean>('video.playerAutoPlay', true)),
    loop: Boolean(get<boolean>('video.playerLoop', false)),
    seekStepSeconds: [5, 10, 15, 30].includes(seekRaw) ? seekRaw : 10,
    playbackQuality:
      qualityRaw === '1080p' || qualityRaw === '720p' ? qualityRaw : 'auto',
    accentColor:
      accentRaw in PLAYER_ACCENT_THEMES
        ? (accentRaw as PlayerAccentColor)
        : 'purple',
    hoverPreview: Boolean(get<boolean>('video.playerHoverPreview', true)),
    uiStyle:
      uiStyleRaw in PLAYER_UI_THEMES
        ? (uiStyleRaw as PlayerUiStyle)
        : 'default',
    progressIndicator:
      indicatorRaw === 'nyan' || indicatorRaw === 'glow' ? indicatorRaw : 'dot',
    actionsOrder: parseActionsOrder(orderRaw),
  };
}

/**
 * Reactive hook syncing Video Player customization options with settingsRegistry.
 */
export function useVideoPlayerSettings() {
  const [settings, setSettings] = useState<VideoPlayerSettings>(readVideoPlayerSettings);

  useEffect(() => {
    const sync = () => setSettings(readVideoPlayerSettings());
    return settingsRegistry.subscribe(sync);
  }, []);

  return {
    ...settings,
    setAutoPlay: (v: boolean) => settingsRegistry.setUserValue('video.playerAutoPlay', v),
    setLoop: (v: boolean) => settingsRegistry.setUserValue('video.playerLoop', v),
    setSeekStepSeconds: (v: number) =>
      settingsRegistry.setUserValue('video.playerSeekStepSeconds', String(v)),
    setPlaybackQuality: (v: PlayerPlaybackQuality) =>
      settingsRegistry.setUserValue('video.playerPlaybackQuality', v),
    setAccentColor: (v: PlayerAccentColor) =>
      settingsRegistry.setUserValue('video.playerAccentColor', v),
    setHoverPreview: (v: boolean) =>
      settingsRegistry.setUserValue('video.playerHoverPreview', v),
    setUiStyle: (v: PlayerUiStyle) =>
      settingsRegistry.setUserValue('video.playerUiStyle', v),
    setProgressIndicator: (v: PlayerProgressIndicator) =>
      settingsRegistry.setUserValue('video.playerProgressIndicator', v),
    setActionsOrder: (order: PlayerActionId[]) =>
      settingsRegistry.setUserValue('video.playerActionsOrder', order.join(',')),
    resetActionsOrder: () =>
      settingsRegistry.setUserValue(
        'video.playerActionsOrder',
        DEFAULT_PLAYER_ACTIONS_ORDER.join(','),
      ),
  };
}
