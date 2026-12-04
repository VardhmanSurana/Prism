import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Bike,
  Calendar,
  Check,
  Compass,
  Globe,
  Grid,
  LayoutGrid,
  Layers,
  Moon,
  Mountain,
  Palette,
  RotateCcw,
  Sun,
} from 'lucide-react';
import {
  useGalleryLayout,
  migrateLegacyDensity,
  type ImageGrouping,
  type PhotoDensity,
} from '../../hooks/useGalleryLayout';
import { useTelemetry } from '../../hooks/useTelemetry';
import { API_BASE } from '../../constants';
import { MAP_STYLES } from '../MapView/constants';
import {
  ACCENT_DEFINITIONS,
  DEFAULT_ACCENT,
  getAccentDefinition,
  getStoredAccent,
  persistAccent,
  type AccentTone,
} from '../../lib/accent';

export type { AccentTone } from '../../lib/accent';
export type InterfaceDensity = 'compact' | 'standard' | 'spacious';

const SAVED_LABEL = 'Saved on this device';
const getMapStyleEndpoint = () => `${API_BASE}/api/v1/settings/map-style`;
const DEFAULT_MAP_STYLE = 'dark';

const SAMPLE_IMAGES = [
  { id: 'nature', url: '/sample_images/nature.png', label: 'Nature' },
  { id: 'pet', url: '/sample_images/pet.png', label: 'Pet' },
  { id: 'woman', url: '/sample_images/woman.png', label: 'Portrait' },
];

const IMAGE_GROUPING_OPTIONS: { value: ImageGrouping; label: string; description: string; icon: React.ReactNode }[] = [
  { value: 'none', label: 'All Photos', description: 'Continuous fluid grid without date section headers', icon: <Grid size={16} /> },
  { value: 'months', label: 'Months Grouping', description: 'Group photos chronologically by month', icon: <Calendar size={16} /> },
  { value: 'years', label: 'Years Grouping', description: 'High-level annual view for multi-year libraries', icon: <Layers size={16} /> },
];

const DENSITY_OPTIONS: { value: InterfaceDensity; store: PhotoDensity; label: string }[] = [
  { value: 'compact', store: 'compact', label: 'Compact' },
  { value: 'standard', store: 'default', label: 'Standard' },
  { value: 'spacious', store: 'relaxed', label: 'Spacious' },
];

const MAP_STYLE_META: Record<string, { description: string; icon: React.ElementType }> = {
  dark: { description: 'Dark vector tiles tuned for low-light studio editing.', icon: Moon },
  light: { description: 'Standard street map for daylight reference.', icon: Sun },
  satellite: { description: 'Aerial imagery with terrain relief and elevation.', icon: Globe },
  topo: { description: 'Contour lines and hypsometric terrain shading.', icon: Mountain },
  cycle: { description: 'Street detail optimized for cycling routes.', icon: Bike },
};

/** Keys written by the previous placeholder UI; they are no longer read anywhere. */
const DEAD_SETTING_KEYS = [
  'prism_theme',
  'prism_language',
  'prism_density',
  'prism_preview_quality',
  'prism_sort_order',
  'prism_aspect_ratio',
  'prism_burst_grouping',
  'prism_auto_advance',
  'prism_playhead_snapping',
  'prism_kinetic_scrolling',
  'prism_map_style',
  'prism_location_fuzzing',
] as const;

/** normalizeMapStyleId - Maps unknown backend ids onto a style the map can render. */
function normalizeMapStyleId(id: string): string {
  if (MAP_STYLES.some((style) => style.id === id)) return id;
  if (id === 'positron') return 'light';
  return DEFAULT_MAP_STYLE;
}

function clearLegacySettingKeys(): void {
  DEAD_SETTING_KEYS.forEach((key) => {
    try {
      localStorage.removeItem(key);
    } catch {
      // Ignore blocked storage; these keys have no consumers.
    }
  });
}

export const Appearance: React.FC = () => {
  const { settings, setImageGrouping, setCornerRadius, setPhotoDensity } = useGalleryLayout();
  const { logAction } = useTelemetry();

  // Accent tone
  const [accent, setAccent] = useState<AccentTone>(() => getStoredAccent());

  // Map style mirrors the backend setting used by MapView.
  const [mapStyleId, setMapStyleId] = useState<string>(DEFAULT_MAP_STYLE);
  const [mapStyleLoading, setMapStyleLoading] = useState<boolean>(true);

  // Corner radius sample state
  const [selectedSample, setSelectedSample] = useState(SAMPLE_IMAGES[0].url);
  const [prevRadius, setPrevRadius] = useState(settings.cornerRadius > 0 ? settings.cornerRadius : 8);

  // Stable baseline plus a transient confirmation message.
  const [saveStatus, setSaveStatus] = useState<string>(SAVED_LABEL);
  const saveTimer = useRef<number | null>(null);

  const notifySaved = useCallback((message: string = SAVED_LABEL) => {
    setSaveStatus(message);
    if (saveTimer.current !== null) {
      window.clearTimeout(saveTimer.current);
    }
    saveTimer.current = window.setTimeout(() => {
      setSaveStatus(SAVED_LABEL);
      saveTimer.current = null;
    }, 2200);
  }, []);

  useEffect(() => {
    return () => {
      if (saveTimer.current !== null) {
        window.clearTimeout(saveTimer.current);
      }
    };
  }, []);

  // Pull late legacy density writes (for example from onboarding) into the store.
  useEffect(() => {
    migrateLegacyDensity();
    clearLegacySettingKeys();
  }, []);

  useEffect(() => {
    let cancelled = false;

    const loadMapStyle = async () => {
      try {
        const response = await fetch(getMapStyleEndpoint());
        if (!response.ok) return;
        const data = await response.json() as { map_style?: string };
        if (!cancelled && data.map_style) {
          setMapStyleId(normalizeMapStyleId(data.map_style));
        }
      } catch {
        // Keep the local default when the backend is unavailable.
      } finally {
        if (!cancelled) setMapStyleLoading(false);
      }
    };

    loadMapStyle();
    return () => {
      cancelled = true;
    };
  }, []);

  const saveMapStyle = useCallback(async (styleId: string) => {
    const response = await fetch(getMapStyleEndpoint(), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ map_style: styleId }),
    });
    if (!response.ok) {
      throw new Error(`Map style save failed (${response.status})`);
    }
  }, []);

  const handleAccentChange = (tone: AccentTone) => {
    setAccent(tone);
    persistAccent(tone);
    logAction('Appearance', 'accent_tone', { value: tone });
    notifySaved('Accent updated');
  };

  const densityValue: InterfaceDensity = settings.photoDensity === 'compact'
    ? 'compact'
    : settings.photoDensity === 'relaxed'
      ? 'spacious'
      : 'standard';

  const handleDensityChange = (option: (typeof DENSITY_OPTIONS)[number]) => {
    setPhotoDensity(option.store);
    try {
      localStorage.removeItem('prism_density');
    } catch {
      // The store already holds the canonical value.
    }
    logAction('Appearance', 'interface_density', { value: option.store });
    notifySaved('Gallery density updated');
  };

  const handleMapStyleChange = async (styleId: string) => {
    setMapStyleId(styleId);
    logAction('Appearance', 'map_style', { value: styleId });
    try {
      await saveMapStyle(styleId);
      notifySaved('Map style saved');
    } catch {
      notifySaved('Map style could not be saved');
    }
  };

  const handleResetDefaults = async () => {
    setAccent(DEFAULT_ACCENT);
    persistAccent(DEFAULT_ACCENT);

    setPhotoDensity('default');
    setImageGrouping('none');
    setCornerRadius(0);
    setPrevRadius(8);

    setMapStyleId(DEFAULT_MAP_STYLE);
    clearLegacySettingKeys();

    logAction('Appearance', 'reset_defaults');
    try {
      await saveMapStyle(DEFAULT_MAP_STYLE);
      notifySaved('Defaults restored');
    } catch {
      notifySaved('Defaults restored locally; map style not synced');
    }
  };

  const accentDefinition = getAccentDefinition(accent);

  return (
    <div className="relative min-h-screen bg-[#151312] text-[#e7e1df] p-4 sm:p-8 select-none overflow-x-hidden">
      {/* Atmospheric Editorial Backlight Orbs */}
      <div className="pointer-events-none absolute -top-12 -left-20 w-96 h-96 rounded-full bg-[#c6c6c7]/5 blur-3xl -z-10" />
      <div className="pointer-events-none absolute top-1/3 -right-24 w-[28rem] h-[28rem] rounded-full bg-[#484745]/20 blur-3xl -z-10" />
      <div className="pointer-events-none absolute top-2/3 left-1/4 w-80 h-80 rounded-full bg-[#373433]/30 blur-3xl -z-10" />

      <div className="max-w-5xl mx-auto space-y-8 pb-24 relative z-10">
        {/* Sticky Header & Action Bar */}
        <header className="sticky top-0 z-30 pt-2 pb-5 bg-[#151312]/90 backdrop-blur-md border-b border-white/[0.04]">
          <div className="flex flex-col lg:flex-row lg:items-end justify-between gap-4">
            <div className="space-y-1 max-w-2xl">
              <div className="flex items-center gap-2">
                <span className="font-mono text-[10px] tracking-widest text-[#998f8a] uppercase">
                  Studio Preferences
                </span>
                <span className="inline-block w-1 h-1 rounded-full bg-[#998f8a]" />
                <span className="font-mono text-[10px] text-[#c9c6c4]">v4.8.2-r1</span>
              </div>
              <h1 className="font-serif text-3xl sm:text-4xl text-[#e7e1df] tracking-tight font-normal">
                Appearance &amp; Personalization
              </h1>
              <p className="text-xs sm:text-sm text-[#a8a29e] font-light leading-relaxed">
                Tune the accent tint, gallery density, grouping, roundness, and map cartography across your local studio workspace.
              </p>
            </div>

            <div className="flex flex-col items-start lg:items-end gap-1.5 shrink-0">
              <button
                type="button"
                onClick={handleResetDefaults}
                className="group inline-flex items-center gap-2 px-4 py-2 rounded-full bg-[#211f1e] hover:bg-[#2c2928] text-[#e7e1df] border border-white/5 transition-all active:scale-95 shadow-sm text-xs font-mono"
                title="Restore accent, gallery layout, and map style defaults"
              >
                <RotateCcw size={14} className="text-[#a8a29e] transition-transform group-hover:-rotate-45" />
                <span>Reset to Defaults</span>
              </button>
              <div className="inline-flex items-center gap-1.5 font-mono text-[11px] text-[#998f8a]">
                <span className="w-1.5 h-1.5 rounded-full bg-emerald-400/80 animate-pulse" />
                <span>{saveStatus}</span>
              </div>
            </div>
          </div>
        </header>

        {/* Settings Sections */}
        <div className="space-y-6">
          {/* ═══════════ SECTION 1: ACCENT & VISUALS ═══════════ */}
          <section className="bg-[#1d1b1a] rounded-2xl p-6 sm:p-8 space-y-6 border border-white/5 shadow-sm">
            <div className="flex items-center justify-between pb-1 border-b border-white/[0.04]">
              <div className="flex items-center gap-2.5">
                <div className="w-7 h-7 rounded-full bg-[#211f1e] flex items-center justify-center text-[#c6c6c7]">
                  <Palette size={16} />
                </div>
                <h2 className="font-serif text-xl text-[#e7e1df]">Accent &amp; Visuals</h2>
              </div>
              <span className="font-mono text-[10px] uppercase tracking-wider text-[#998f8a]">
                01 // Chromatics
              </span>
            </div>

            <div className="bg-[#211f1e] p-5 rounded-xl border border-white/5 flex flex-col md:flex-row md:items-center justify-between gap-4 hover:border-white/10 transition-colors">
              <div className="space-y-1 max-w-lg">
                <div className="flex items-center gap-2">
                  <span className="font-serif text-base text-[#e7e1df]">Accent Tone</span>
                  <span className="px-2 py-0.5 rounded-full font-mono text-[10px] bg-[#373433] text-[#d0c4be]">
                    Applies instantly
                  </span>
                </div>
                <p className="text-xs text-[#a8a29e] font-light leading-relaxed">
                  Highlight tint applied to active states, selection rings, and editor controls across Prism. Every tone stays readable on the dark basalt surfaces.
                </p>
              </div>

              <div className="flex flex-col items-start md:items-end gap-2 self-start md:self-center">
                <div className="flex items-center gap-2 bg-[#100e0d] p-1.5 rounded-full border border-white/5">
                  {ACCENT_DEFINITIONS.map((tone) => {
                    const isActive = accent === tone.id;
                    return (
                      <button
                        key={tone.id}
                        type="button"
                        onClick={() => handleAccentChange(tone.id)}
                        title={tone.label}
                        aria-label={tone.label}
                        aria-pressed={isActive}
                        className={`w-9 h-9 rounded-full flex items-center justify-center transition-transform hover:scale-105 border ${
                          isActive ? 'bg-[#3b3937] border-white/40 shadow-sm' : 'border-transparent'
                        }`}
                      >
                        <span
                          className="w-6 h-6 rounded-full flex items-center justify-center"
                          style={{ backgroundColor: tone.hex }}
                        >
                          {isActive && <Check size={12} className="text-[#100e0d] stroke-[3]" />}
                        </span>
                      </button>
                    );
                  })}
                </div>
                <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
                  {accentDefinition.label}
                </span>
              </div>
            </div>
          </section>

          {/* ═══════════ SECTION 2: LAYOUT & DENSITY ═══════════ */}
          <section className="bg-[#1d1b1a] rounded-2xl p-6 sm:p-8 space-y-6 border border-white/5 shadow-sm">
            <div className="flex items-center justify-between pb-1 border-b border-white/[0.04]">
              <div className="flex items-center gap-2.5">
                <div className="w-7 h-7 rounded-full bg-[#211f1e] flex items-center justify-center text-[#c6c6c7]">
                  <LayoutGrid size={16} />
                </div>
                <h2 className="font-serif text-xl text-[#e7e1df]">Layout &amp; Density</h2>
              </div>
              <span className="font-mono text-[10px] uppercase tracking-wider text-[#998f8a]">
                02 // Spatial Grid
              </span>
            </div>

            <div className="space-y-4">
              {/* Interface Density */}
              <div className="bg-[#211f1e] p-5 rounded-xl border border-white/5 flex flex-col md:flex-row md:items-center justify-between gap-4 hover:border-white/10 transition-colors">
                <div className="space-y-1 max-w-lg">
                  <div className="flex items-center gap-2">
                    <span className="font-serif text-base text-[#e7e1df]">Interface Density</span>
                    <span className="px-2 py-0.5 rounded-full font-mono text-[10px] bg-[#373433] text-[#d0c4be]">
                      Gallery
                    </span>
                  </div>
                  <p className="text-xs text-[#a8a29e] font-light leading-relaxed">
                    Controls row height and spacing in the photo grid. Compact fits more photos per screen; Spacious gives each frame more breathing room.
                  </p>
                </div>

                <div className="inline-flex p-1 bg-[#100e0d] rounded-full gap-1 self-start md:self-center border border-white/5">
                  {DENSITY_OPTIONS.map((option) => (
                    <button
                      key={option.value}
                      type="button"
                      onClick={() => handleDensityChange(option)}
                      aria-pressed={densityValue === option.value}
                      className={`px-4 py-1.5 rounded-full font-mono text-xs transition-all ${
                        densityValue === option.value
                          ? 'bg-[#3b3937] text-[#e7e1df] shadow-sm font-medium'
                          : 'text-[#998f8a] hover:text-[#e7e1df]'
                      }`}
                    >
                      {option.label}
                    </button>
                  ))}
                </div>
              </div>

              {/* Gallery Grouping */}
              <div className="bg-[#211f1e] p-5 rounded-xl border border-white/5 space-y-4 hover:border-white/10 transition-colors">
                <div className="space-y-1 max-w-lg">
                  <div className="flex items-center gap-2">
                    <span className="font-serif text-base text-[#e7e1df]">Gallery Grouping Hierarchy</span>
                    <span className="px-2 py-0.5 rounded-full font-mono text-[10px] bg-[#373433] text-[#d0c4be]">
                      Gallery
                    </span>
                  </div>
                  <p className="text-xs text-[#a8a29e] font-light leading-relaxed">
                    Structure the chronological timeline with section headers or continuous scrolling.
                  </p>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                  {IMAGE_GROUPING_OPTIONS.map((opt) => {
                    const isActive = settings.imageGrouping === opt.value;
                    return (
                      <button
                        key={opt.value}
                        type="button"
                        onClick={() => {
                          logAction('Appearance', 'image_grouping', { value: opt.value });
                          setImageGrouping(opt.value);
                          notifySaved('Gallery grouping updated');
                        }}
                        aria-pressed={isActive}
                        className={`p-3.5 rounded-xl text-left border transition-all flex flex-col justify-between ${
                          isActive
                            ? 'bg-[#2c2928] border-white/20 text-[#f5f0ed] shadow-md'
                            : 'bg-[#100e0d] border-white/5 text-[#998f8a] hover:border-white/10 hover:text-[#e7e1df]'
                        }`}
                      >
                        <div className="flex items-center justify-between mb-2">
                          <div className="flex items-center gap-2">
                            <span className={isActive ? 'text-white' : 'text-[#998f8a]'}>{opt.icon}</span>
                            <span className="text-xs font-medium font-serif">{opt.label}</span>
                          </div>
                          {isActive && <Check size={12} className="text-emerald-400" />}
                        </div>
                        <span className="text-[11px] text-[#78716c] font-light leading-normal">
                          {opt.description}
                        </span>
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* Corner Roundness */}
              <div className="bg-[#211f1e] p-5 rounded-xl border border-white/5 space-y-4 hover:border-white/10 transition-colors">
                <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
                  <div className="space-y-1">
                    <div className="flex items-center gap-2">
                      <span className="font-serif text-base text-[#e7e1df]">Corner Roundness Studio</span>
                      <span className="px-2 py-0.5 rounded-full font-mono text-[10px] bg-[#373433] text-[#d0c4be]">
                        Live preview
                      </span>
                    </div>
                    <p className="text-xs text-[#a8a29e] font-light leading-relaxed">
                      Adjust border radiuses for gallery tiles, lightbox previews, and thumbnail sheet cards.
                    </p>
                  </div>

                  <div className="flex items-center gap-3">
                    <span className="font-mono text-xs text-emerald-400 bg-emerald-500/10 px-2.5 py-1 rounded-full border border-emerald-500/20">
                      {settings.cornerRadius}px
                    </span>
                    <button
                      type="button"
                      aria-label="Toggle rounded corners"
                      aria-pressed={settings.cornerRadius > 0}
                      onClick={() => {
                        const next = settings.cornerRadius > 0 ? 0 : prevRadius;
                        setCornerRadius(next);
                        notifySaved('Corner radius updated');
                      }}
                      className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer rounded-full transition-colors duration-200 ease-in-out border border-white/10 ${
                        settings.cornerRadius > 0 ? 'bg-[#c6c6c7]' : 'bg-[#100e0d]'
                      }`}
                    >
                      <span
                        className={`pointer-events-none inline-block h-5 w-5 transform rounded-full bg-[#100e0d] shadow-md transition duration-200 ease-in-out mt-0.5 ml-0.5 ${
                          settings.cornerRadius > 0 ? 'translate-x-5' : 'translate-x-0'
                        }`}
                      />
                    </button>
                  </div>
                </div>

                <div className="flex flex-col sm:flex-row items-center gap-5 p-4 rounded-xl bg-[#100e0d] border border-white/5">
                  <div className="flex flex-col items-center gap-2 shrink-0">
                    <img
                      src={selectedSample}
                      alt="Corner radius preview"
                      className="w-20 h-20 object-cover shadow-lg border border-white/20 transition-[border-radius] duration-200 ease-out"
                      style={{ borderRadius: `${settings.cornerRadius}px` }}
                    />
                    <span className="text-[10px] font-mono text-[#78716c]">Live Sample</span>
                  </div>

                  <div className="flex-1 w-full space-y-3">
                    <div className="flex items-center justify-between">
                      <div className="flex items-center gap-2">
                        <span className="text-xs font-mono text-[#998f8a]">Sample Asset:</span>
                        <div className="flex gap-1.5">
                          {SAMPLE_IMAGES.map((img) => (
                            <button
                              key={img.id}
                              type="button"
                              onClick={() => setSelectedSample(img.url)}
                              className={`text-[10px] font-mono px-2 py-0.5 rounded transition-all ${
                                selectedSample === img.url
                                  ? 'bg-[#2c2928] text-[#f5f0ed] border border-white/20 font-medium'
                                  : 'bg-white/5 text-[#998f8a] hover:text-[#e7e1df]'
                              }`}
                            >
                              {img.label}
                            </button>
                          ))}
                        </div>
                      </div>
                    </div>

                    <input
                      type="range"
                      min={0}
                      max={32}
                      value={settings.cornerRadius}
                      aria-label="Corner radius"
                      onChange={(e) => {
                        const value = Number(e.target.value);
                        setCornerRadius(value);
                        if (value > 0) setPrevRadius(value);
                        notifySaved('Corner radius updated');
                      }}
                      className="w-full h-2 appearance-none bg-[#211f1e] rounded-full outline-none [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:w-4 [&::-webkit-slider-thumb]:h-4 [&::-webkit-slider-thumb]:rounded-full [&::-webkit-slider-thumb]:bg-[#e7e1df] [&::-webkit-slider-thumb]:shadow-md cursor-pointer border border-white/5"
                    />
                    <div className="flex justify-between font-mono text-[10px] text-[#78716c]">
                      <span>0px (Sharp)</span>
                      <span>8px</span>
                      <span>16px</span>
                      <span>32px (Pill)</span>
                    </div>
                  </div>
                </div>
              </div>
            </div>
          </section>

          {/* ═══════════ SECTION 3: MAP & GEOGRAPHY ═══════════ */}
          <section className="bg-[#1d1b1a] rounded-2xl p-6 sm:p-8 space-y-6 border border-white/5 shadow-sm">
            <div className="flex items-center justify-between pb-1 border-b border-white/[0.04]">
              <div className="flex items-center gap-2.5">
                <div className="w-7 h-7 rounded-full bg-[#211f1e] flex items-center justify-center text-[#c6c6c7]">
                  <Compass size={16} />
                </div>
                <h2 className="font-serif text-xl text-[#e7e1df]">Map &amp; Geography</h2>
              </div>
              <span className="font-mono text-[10px] uppercase tracking-wider text-[#998f8a]">
                03 // Spatial Cartography
              </span>
            </div>

            <div className="bg-[#211f1e] p-5 rounded-xl border border-white/5 space-y-4 hover:border-white/10 transition-colors">
              <div className="flex flex-col sm:flex-row sm:items-start justify-between gap-2">
                <div className="space-y-1">
                  <div className="flex items-center gap-2">
                    <span className="font-serif text-base text-[#e7e1df]">Map Style</span>
                    <span className="px-2 py-0.5 rounded-full font-mono text-[10px] bg-[#373433] text-[#d0c4be]">
                      Synced to backend
                    </span>
                  </div>
                  <p className="text-xs text-[#a8a29e] font-light leading-relaxed max-w-2xl">
                    Base tile provider for the map view. This is the same setting exposed by the map&apos;s layer menu, stored by the local backend.
                  </p>
                </div>
                {mapStyleLoading && (
                  <span className="font-mono text-[10px] text-[#78716c] shrink-0">
                    Loading saved style...
                  </span>
                )}
              </div>

              <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
                {MAP_STYLES.map((style) => {
                  const meta = MAP_STYLE_META[style.id] ?? {
                    description: 'Additional map layer.',
                    icon: Layers,
                  };
                  const StyleIcon = meta.icon;
                  const isActive = mapStyleId === style.id;

                  return (
                    <button
                      key={style.id}
                      type="button"
                      onClick={() => { void handleMapStyleChange(style.id); }}
                      aria-pressed={isActive}
                      className={`p-3.5 rounded-xl text-left border transition-all flex flex-col gap-2 ${
                        isActive
                          ? 'bg-[#2c2928] border-white/20 text-[#f5f0ed] shadow-md'
                          : 'bg-[#100e0d] border-white/5 text-[#998f8a] hover:border-white/10 hover:text-[#e7e1df]'
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex items-center gap-2 min-w-0">
                          <StyleIcon size={15} className={isActive ? 'text-[#e5a93c]' : 'text-[#78716c]'} />
                          <span className="text-xs font-medium font-serif truncate">{style.name}</span>
                        </div>
                        {isActive && <Check size={12} className="text-emerald-400 shrink-0" />}
                      </div>
                      <span className="text-[11px] text-[#78716c] font-light leading-normal">
                        {meta.description}
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>
          </section>
        </div>
      </div>
    </div>
  );
};

export default Appearance;
