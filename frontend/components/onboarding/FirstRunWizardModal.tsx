import React, { useCallback, useEffect, useState } from 'react';
import { motion } from 'framer-motion';
import {
  Check,
  Download,
  FolderOpen,
  Layers,
  Loader2,
  MessageSquare,
  ScanFace,
  ScanText,
  Search,
  ShieldCheck,
  Smartphone,
  Type,
  Wand2,
  X,
} from 'lucide-react';
import QRCode from 'qrcode';
import { API_BASE } from '../../constants';
import { markOnboardingCompleted } from '../../services/onboarding';
import { openFileFolderBrowser } from '../../services/FileFolderBrowserService';
import { useGalleryLayoutStore, type PhotoDensity } from '../../store/galleryLayoutStore';
import { useSettingsStore } from '../../store/settingsStore';
import { persistAccent } from '../../lib/accent';

interface FirstRunWizardModalProps {
  isOpen: boolean;
  onComplete: () => void;
}

type AccentTone = 'gold' | 'gray' | 'emerald' | 'indigo';
type AiFeatureId = 'vision' | 'face' | 'ocr' | 'caption' | 'inpaint' | 'background';

/** General-settings keys written by the AI settings panel, keyed by our tile ids. */
const AI_FLAGS: Record<AiFeatureId, string> = {
  vision: 'ENABLE_AI_CLIP',
  face: 'ENABLE_AI_FACE',
  ocr: 'ENABLE_AI_OCR',
  caption: 'ENABLE_AI_CAPTION',
  inpaint: 'ENABLE_AI_INPAINTING',
  background: 'ENABLE_IMAGE_BG_PROCESS',
};

const DEFAULT_AI: Record<AiFeatureId, boolean> = {
  vision: true,
  face: true,
  ocr: true,
  caption: false,
  inpaint: true,
  background: true,
};

const AI_META: Record<
  Exclude<AiFeatureId, 'background'>,
  { title: string; description: string; icon: React.ReactNode }
> = {
  vision: {
    title: 'Vision search',
    description: 'Find photos by describing them — powered by SigLIP.',
    icon: <Search size={17} />,
  },
  face: {
    title: 'Face grouping',
    description: 'Group photos of the same people automatically.',
    icon: <ScanFace size={17} />,
  },
  ocr: {
    title: 'Text recognition',
    description: 'Search words inside screenshots and documents.',
    icon: <ScanText size={17} />,
  },
  caption: {
    title: 'AI captions',
    description: 'Generate scene descriptions on demand.',
    icon: <Type size={17} />,
  },
  inpaint: {
    title: 'Inpainting',
    description: 'Remove unwanted objects and retouch with AI.',
    icon: <Wand2 size={17} />,
  },
};

const AI_GRID_ORDER: Exclude<AiFeatureId, 'background'>[] = [
  'vision',
  'face',
  'ocr',
  'caption',
  'inpaint',
];

const ACCENTS: { value: AccentTone; label: string; color: string }[] = [
  { value: 'gold', label: 'Gold', color: '#e5a93c' },
  { value: 'gray', label: 'Gray', color: '#a8a29e' },
  { value: 'emerald', label: 'Emerald', color: '#34d399' },
  { value: 'indigo', label: 'Indigo', color: '#818cf8' },
];

const DENSITIES: { value: PhotoDensity; label: string; previewColumns: number }[] = [
  { value: 'relaxed', label: 'Relaxed', previewColumns: 2 },
  { value: 'default', label: 'Standard', previewColumns: 3 },
  { value: 'compact', label: 'Compact', previewColumns: 4 },
];

const accentColorOf = (accent: AccentTone): string =>
  ACCENTS.find((option) => option.value === accent)?.color ?? '#a8a29e';

/** Core models offered as a one-click download during onboarding. */
const RECOMMENDED_MODEL_IDS = ['siglip2', 'face_id', 'rapid_ocr'] as const;

interface ModelRow {
  id: string;
  name: string;
  is_downloaded: boolean;
  total_size_bytes?: number;
  gated?: boolean;
}

interface ModelProgressRow {
  status: 'not_downloaded' | 'downloading' | 'completed' | 'error' | 'paused' | string;
  progress_percent?: number;
}

const formatModelSize = (bytes?: number): string => {
  if (!bytes || bytes <= 0) return '';
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  return `${Math.round(bytes / 1024 ** 2)} MB`;
};

const readStoredAccent = (): AccentTone => {
  if (typeof window === 'undefined') return 'gray';
  const stored = localStorage.getItem('prism_accent');
  return ACCENTS.some((option) => option.value === stored) ? (stored as AccentTone) : 'gray';
};

import { Switch } from '../ui/Switch';

/** Pill toggle used by the privacy rows. */
const SetupSwitch: React.FC<{
  checked: boolean;
  disabled?: boolean;
  label: string;
  accent: string;
  onToggle: () => void;
}> = ({ checked, disabled, label, onToggle }) => (
  <Switch
    label=""
    compact
    ariaLabel={label}
    checked={checked}
    disabled={disabled}
    onToggle={onToggle}
  />
);

export const FirstRunWizardModal: React.FC<FirstRunWizardModalProps> = ({ isOpen, onComplete }) => {
  const [watchedFolders, setWatchedFolders] = useState<string[]>([]);

  const [accent, setAccent] = useState<AccentTone>(readStoredAccent);
  const [density, setDensity] = useState<PhotoDensity>(
    () => useGalleryLayoutStore.getState().settings.photoDensity,
  );
  const [cornerRadius, setCornerRadius] = useState<number>(
    () => useGalleryLayoutStore.getState().settings.cornerRadius,
  );
  const [aiFeatures, setAiFeatures] = useState<Record<AiFeatureId, boolean>>({ ...DEFAULT_AI });

  const setPhotoDensity = useGalleryLayoutStore((state) => state.setPhotoDensity);
  const setCornerRadiusSetting = useGalleryLayoutStore((state) => state.setCornerRadius);

  const telemetryEnabled = useSettingsStore((state) => state.telemetryEnabled);
  const telemetryResponseLogging = useSettingsStore((state) => state.telemetryResponseLogging);
  const setTelemetryEnabled = useSettingsStore((state) => state.setTelemetryEnabled);
  const setTelemetryResponseLogging = useSettingsStore((state) => state.setTelemetryResponseLogging);
  const fetchTelemetrySettings = useSettingsStore((state) => state.fetchTelemetrySettings);

  const [isFinishing, setIsFinishing] = useState(false);

  const [models, setModels] = useState<ModelRow[]>([]);
  const [modelProgress, setModelProgress] = useState<Record<string, ModelProgressRow>>({});
  const [modelsError, setModelsError] = useState<string | null>(null);
  const [startingDownloads, setStartingDownloads] = useState(false);
  const [networkInfo, setNetworkInfo] = useState<{ local_ip?: string; port?: number } | null>(null);
  const [qrDataUrl, setQrDataUrl] = useState<string | null>(null);

  const accentHex = accentColorOf(accent);
  const previewColumns = DENSITIES.find((option) => option.value === density)?.previewColumns ?? 3;

  const refreshModels = useCallback(async () => {
    try {
      const [modelsRes, progressRes] = await Promise.all([
        fetch(`${API_BASE}/api/v1/models`),
        fetch(`${API_BASE}/api/v1/models/progress`),
      ]);
      if (modelsRes.ok) {
        const data = (await modelsRes.json()) as { models?: ModelRow[] };
        setModels(Array.isArray(data.models) ? data.models : []);
        setModelsError(null);
      }
      if (progressRes.ok) {
        const data = (await progressRes.json()) as {
          progress?: Record<string, ModelProgressRow>;
        };
        setModelProgress(data.progress ?? {});
      }
    } catch {
      // The wizard works without model status; the button just stays unavailable.
    }
  }, []);

  useEffect(() => {
    if (!isOpen) return;
    void fetchTelemetrySettings();
    void refreshModels();
    void fetch(`${API_BASE}/api/v1/lan/network-info`)
      .then((res) => (res.ok ? res.json() : null))
      .then((data: { local_ip?: string; port?: number } | null) => {
        if (data && data.local_ip) setNetworkInfo(data);
      })
      .catch(() => {});
  }, [isOpen, fetchTelemetrySettings, refreshModels]);

  const recommendedModels = RECOMMENDED_MODEL_IDS.map((id) => models.find((m) => m.id === id)).filter(
    (m): m is ModelRow => Boolean(m)
  );
  const recommendedDownloading = recommendedModels.some(
    (m) => modelProgress[m.id]?.status === 'downloading'
  );

  // Poll progress while a recommended download is running so the wizard shows live state.
  useEffect(() => {
    if (!isOpen || !recommendedDownloading) return;
    const interval = setInterval(() => void refreshModels(), 1000);
    return () => clearInterval(interval);
  }, [isOpen, recommendedDownloading, refreshModels]);

  const handleDownloadRecommended = useCallback(async () => {
    if (startingDownloads) return;
    setStartingDownloads(true);
    setModelsError(null);
    const pending = recommendedModels.filter((m) => {
      const progress = modelProgress[m.id];
      if (m.is_downloaded || progress?.status === 'completed') return false;
      if (progress?.status === 'downloading') return false;
      return !m.gated;
    });
    if (pending.length === 0) {
      setStartingDownloads(false);
      return;
    }
    const failures: string[] = [];
    for (const model of pending) {
      try {
        const res = await fetch(`${API_BASE}/api/v1/models/download/${model.id}`, {
          method: 'POST',
        });
        if (!res.ok) failures.push(model.name);
      } catch {
        failures.push(model.name);
      }
    }
    if (failures.length > 0) {
      setModelsError(`Could not start the download for ${failures.join(', ')}.`);
    }
    await refreshModels();
    setStartingDownloads(false);
  }, [modelProgress, recommendedModels, refreshModels, startingDownloads]);

  const phoneUrl =
    networkInfo?.local_ip && networkInfo.local_ip !== '127.0.0.1' && networkInfo.port
      ? `http://${networkInfo.local_ip}:${networkInfo.port}`
      : null;

  useEffect(() => {
    if (!isOpen || !phoneUrl) {
      setQrDataUrl(null);
      return;
    }
    let cancelled = false;
    QRCode.toDataURL(phoneUrl, { width: 168, margin: 1 })
      .then((url) => {
        if (!cancelled) setQrDataUrl(url);
      })
      .catch(() => {
        if (!cancelled) setQrDataUrl(null);
      });
    return () => {
      cancelled = true;
    };
  }, [isOpen, phoneUrl]);

  const toggleAi = (id: AiFeatureId) =>
    setAiFeatures((prev) => ({ ...prev, [id]: !prev[id] }));

  const handleChooseFolders = async () => {
    try {
      const result = await openFileFolderBrowser({
        directoryOnly: true,
        multiple: true,
        title: 'Choose folders for Prism to watch',
      });
      if (result && result.paths.length > 0) {
        setWatchedFolders((prev) => {
          const next = [...prev];
          result.paths.forEach((path) => {
            if (!next.includes(path)) next.push(path);
          });
          return next;
        });
      }
    } catch {
      const custom = window.prompt('Enter a folder path for Prism to watch:');
      if (custom && !watchedFolders.includes(custom)) {
        setWatchedFolders((prev) => [...prev, custom]);
      }
    }
  };

  const handleRemoveFolder = (folder: string) =>
    setWatchedFolders((prev) => prev.filter((item) => item !== folder));

  const handleFinish = useCallback(async () => {
    if (isFinishing) return;
    setIsFinishing(true);
    try {
      markOnboardingCompleted();
      persistAccent(accent);

      setPhotoDensity(density);
      setCornerRadiusSetting(cornerRadius);

      await fetch(`${API_BASE}/api/v1/settings/folders`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ watched_folders: watchedFolders, excluded_folders: [] }),
      }).catch(() => {});

      try {
        const current = await fetch(`${API_BASE}/api/v1/settings/general`)
          .then((response) => (response.ok ? response.json() : {}))
          .catch(() => ({}));
        const merged: Record<string, unknown> = { ...current };
        (Object.keys(AI_FLAGS) as AiFeatureId[]).forEach((id) => {
          merged[AI_FLAGS[id]] = aiFeatures[id];
        });
        await fetch(`${API_BASE}/api/v1/settings/general`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(merged),
        }).catch(() => {});
      } catch {
        /* non-fatal */
      }

      const enabledAiCount = Object.values(aiFeatures).filter(Boolean).length;
      const aiProfile =
        enabledAiCount === 0 ? 'minimalist' : aiFeatures.caption ? 'master' : 'balanced';

      await fetch(`${API_BASE}/api/v1/settings/onboarding`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          storage_mode: 'index_in_place',
          ai_profile: aiProfile,
          preset: 'balanced',
          thumb_quality: 'balanced',
          completed: true,
        }),
      }).catch(() => {});
    } finally {
      setIsFinishing(false);
      onComplete();
    }
  }, [
    accent,
    aiFeatures,
    cornerRadius,
    density,
    isFinishing,
    onComplete,
    setCornerRadiusSetting,
    setPhotoDensity,
    watchedFolders,
  ]);

  useEffect(() => {
    if (!isOpen) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key === 'Enter') {
        event.preventDefault();
        void handleFinish();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [isOpen, handleFinish]);

  if (!isOpen) return null;

  const folderSummary =
    watchedFolders.length === 0
      ? 'No folder selected'
      : watchedFolders.length === 1
        ? watchedFolders[0]
        : `${watchedFolders.length} folders selected`;

  const focusRing =
    'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#e5e2e0] focus-visible:ring-offset-2 focus-visible:ring-offset-[#151312]';

  return (
    <div className="fixed inset-0 z-[60] overflow-y-auto bg-[#151312] text-[#e7e1df]">
      <header className="sticky top-0 z-10 border-b border-[#211f1e] bg-[#151312]">
        <div className="mx-auto flex h-16 w-full max-w-[720px] items-center justify-between gap-4 px-5 sm:px-8">
          <div className="flex min-w-0 items-center gap-2.5">
            <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-[7px] border border-[#373433] bg-[#1d1b1a]">
              <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <path
                  d="M8 1.75 14.25 13H1.75L8 1.75Z"
                  stroke="#e5e2e0"
                  strokeWidth="1.2"
                  strokeLinejoin="round"
                />
                <path
                  d="M8 5.75v4.5"
                  stroke={accentHex}
                  strokeWidth="1.4"
                  strokeLinecap="round"
                />
              </svg>
            </span>
            <span className="truncate font-serif text-[17px] tracking-wide text-[#f5f0ed]">
              Prism
            </span>
          </div>

          <div className="flex shrink-0 items-center gap-2 sm:gap-3">
            <button
              type="button"
              onClick={() => void handleFinish()}
              disabled={isFinishing}
              className={`rounded px-2 py-1 text-[13px] text-[#a8a29e] transition-colors hover:text-[#f5f0ed] disabled:opacity-40 ${focusRing}`}
            >
              Skip
            </button>
            <button
              type="button"
              onClick={() => void handleFinish()}
              disabled={isFinishing}
              className={`inline-flex items-center gap-2 rounded-md bg-[#e5e2e0] px-3.5 py-1.5 text-[13px] font-medium text-[#151312] transition-colors hover:bg-white disabled:opacity-60 ${focusRing}`}
            >
              <span>{isFinishing ? 'Finishing…' : 'Finish Setup'}</span>
              <kbd className="hidden rounded border border-black/15 bg-black/[0.08] px-1.5 py-0.5 font-mono text-[10px] font-normal text-[#151312]/70 sm:inline">
                Ctrl ↵
              </kbd>
            </button>
          </div>
        </div>
      </header>

      <motion.main
        initial={{ opacity: 0, y: 6 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.25, ease: 'easeOut' }}
        className="mx-auto w-full max-w-[720px] px-5 pb-10 sm:px-8"
      >
        <div className="pb-9 pt-10 sm:pt-14">
          <h1
            id="onboarding-title"
            className="font-serif text-[34px] leading-tight text-[#f5f0ed] sm:text-[42px]"
          >
            Welcome to Prism
          </h1>
          <p className="mt-2 text-[15px] font-light italic text-[#a8a29e]">
            Your photos, organized privately on your own machine.
          </p>
        </div>

        {/* ── Library ─────────────────────────────────────────────── */}
        <section aria-labelledby="onboarding-library" className="border-t border-[#211f1e] py-8">
          <div className="mb-4">
            <h2 id="onboarding-library" className="font-serif text-[18px] text-[#f5f0ed]">
              Library
            </h2>
            <p className="mt-1 text-[12.5px] text-[#8f8883]">
              Point Prism at the folders where your photos already live.
            </p>
          </div>

          <div className="flex items-center gap-3 rounded-md border border-[#2c2928] bg-[#1a1817] px-3.5 py-2.5">
            <FolderOpen size={17} className="shrink-0 text-[#8f8883]" />
            <div className="min-w-0 flex-1">
              <div
                className={`truncate font-mono text-[12px] ${
                  watchedFolders.length === 0 ? 'text-[#78716c]' : 'text-[#e7e1df]'
                }`}
                title={watchedFolders.length === 1 ? watchedFolders[0] : undefined}
              >
                {folderSummary}
              </div>
              <div className="mt-0.5 text-[11px] text-[#78716c]">
                {watchedFolders.length === 0
                  ? 'Choose a folder to get started'
                  : 'Indexed in place — originals stay put'}
              </div>
            </div>
            <button
              type="button"
              onClick={() => void handleChooseFolders()}
              className={`shrink-0 rounded border border-[#373433] bg-[#211f1e] px-3 py-1.5 text-[12px] text-[#e7e1df] transition-colors hover:bg-[#2c2928] ${focusRing}`}
            >
              {watchedFolders.length === 0 ? 'Choose folder' : 'Change'}
            </button>
          </div>

          {watchedFolders.length > 1 && (
            <ul className="mt-2 space-y-1">
              {watchedFolders.map((folder) => (
                <li
                  key={folder}
                  className="flex items-center justify-between gap-3 rounded border border-[#211f1e] px-3 py-1.5"
                >
                  <span className="truncate font-mono text-[11px] text-[#a8a29e]" title={folder}>
                    {folder}
                  </span>
                  <button
                    type="button"
                    onClick={() => handleRemoveFolder(folder)}
                    aria-label={`Remove ${folder}`}
                    className={`flex h-6 w-6 shrink-0 items-center justify-center rounded text-[#78716c] transition-colors hover:bg-[#211f1e] hover:text-[#f87171] ${focusRing}`}
                  >
                    <X size={12} />
                  </button>
                </li>
              ))}
            </ul>
          )}

          <p className="mt-3 flex items-start gap-2 text-[11.5px] leading-relaxed text-[#78716c]">
            <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/80" />
            Prism indexes in place. Your files never leave this device.
          </p>
        </section>

        {/* ── Appearance ──────────────────────────────────────────── */}
        <section aria-labelledby="onboarding-appearance" className="border-t border-[#211f1e] py-8">
          <div className="mb-4">
            <h2 id="onboarding-appearance" className="font-serif text-[18px] text-[#f5f0ed]">
              Appearance
            </h2>
            <p className="mt-1 text-[12.5px] text-[#8f8883]">
              Choose how the gallery feels. Prism stays dark either way.
            </p>
          </div>

          <div className="grid gap-6 sm:grid-cols-[minmax(0,1fr)_216px]">
            <div className="space-y-5">
              <div>
                <span
                  id="density-label"
                  className="mb-2 block font-mono text-[10px] uppercase tracking-[0.14em] text-[#8f8883]"
                >
                  Grid density
                </span>
                <div
                  role="group"
                  aria-labelledby="density-label"
                  className="grid grid-cols-3 gap-0.5 rounded-md border border-[#2c2928] bg-[#1a1817] p-0.5"
                >
                  {DENSITIES.map((option) => {
                    const selected = density === option.value;
                    return (
                      <button
                        key={option.value}
                        type="button"
                        aria-pressed={selected}
                        onClick={() => setDensity(option.value)}
                        className={`rounded px-2 py-1.5 text-[12px] transition-colors ${focusRing} ${
                          selected
                            ? 'bg-[#2c2928] text-[#f5f0ed]'
                            : 'text-[#8f8883] hover:text-[#e7e1df]'
                        }`}
                      >
                        {option.label}
                      </button>
                    );
                  })}
                </div>
              </div>

              <div>
                <span
                  id="accent-label"
                  className="mb-2 block font-mono text-[10px] uppercase tracking-[0.14em] text-[#8f8883]"
                >
                  Accent
                </span>
                <div
                  role="group"
                  aria-labelledby="accent-label"
                  className="grid grid-cols-2 gap-2 sm:grid-cols-4"
                >
                  {ACCENTS.map((option) => {
                    const selected = accent === option.value;
                    return (
                      <button
                        key={option.value}
                        type="button"
                        aria-pressed={selected}
                        onClick={() => setAccent(option.value)}
                        className={`flex items-center gap-2 rounded-md border bg-[#1a1817] px-2.5 py-2 text-[12px] transition-colors ${focusRing} ${
                          selected ? 'text-[#f5f0ed]' : 'text-[#8f8883] hover:text-[#e7e1df]'
                        }`}
                        style={{ borderColor: selected ? option.color : '#2c2928' }}
                      >
                        <span
                          className="flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full"
                          style={{ backgroundColor: option.color }}
                        >
                          {selected && (
                            <Check size={9} strokeWidth={3} className="text-[#151312]" />
                          )}
                        </span>
                        <span className="truncate">{option.label}</span>
                      </button>
                    );
                  })}
                </div>
              </div>

              <div>
                <div className="mb-2 flex items-center justify-between">
                  <label
                    htmlFor="corner-radius"
                    className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#8f8883]"
                  >
                    Corner radius
                  </label>
                  <span className="font-mono text-[10px] text-[#78716c]">{cornerRadius}px</span>
                </div>
                <input
                  id="corner-radius"
                  type="range"
                  min={0}
                  max={24}
                  step={2}
                  value={cornerRadius}
                  onChange={(event) => setCornerRadius(Number(event.target.value))}
                  className={`h-1.5 w-full cursor-pointer ${focusRing}`}
                  style={{ accentColor: accentHex }}
                />
              </div>
            </div>

            {/* Live preview of density, accent and corner radius. */}
            <div className="rounded-md border border-[#211f1e] bg-[#1a1817] p-3">
              <div className="mb-2 font-mono text-[10px] uppercase tracking-[0.14em] text-[#78716c]">
                Preview
              </div>
              <div className="rounded border border-[#2c2928] bg-[#151312] p-2">
                <div className="mb-2 flex items-center gap-1.5">
                  <span
                    className="h-1.5 w-1.5 rounded-full"
                    style={{ backgroundColor: accentHex }}
                  />
                  <span className="h-1 w-10 rounded-full bg-[#373433]" />
                  <span className="h-1 w-5 rounded-full bg-[#2c2928]" />
                </div>
                <div
                  className="grid gap-1.5"
                  style={{ gridTemplateColumns: `repeat(${previewColumns}, minmax(0, 1fr))` }}
                >
                  {Array.from({ length: previewColumns * 2 }).map((_, index) => (
                    <div
                      key={index}
                      className="aspect-square"
                      style={{
                        borderRadius: cornerRadius,
                        background: `linear-gradient(135deg, ${accentHex}${
                          index % 3 === 0 ? '55' : index % 3 === 1 ? '2e' : '1a'
                        }, #262322)`,
                      }}
                    />
                  ))}
                </div>
                <div
                  className="mt-2 flex h-5 items-center justify-center text-[9px] font-medium text-[#151312]"
                  style={{
                    backgroundColor: accentHex,
                    borderRadius: Math.min(cornerRadius, 8),
                  }}
                >
                  Open library
                </div>
              </div>
            </div>
          </div>
        </section>

        {/* ── Smart features ──────────────────────────────────────── */}
        <section aria-labelledby="onboarding-smart" className="border-t border-[#211f1e] py-8">
          <div className="mb-4">
            <h2 id="onboarding-smart" className="font-serif text-[18px] text-[#f5f0ed]">
              Smart features
            </h2>
            <p className="mt-1 text-[12.5px] text-[#8f8883]">
              Choose what runs locally. You can tune each model later.
            </p>
          </div>

          <div className="grid gap-2 sm:grid-cols-2">
            {AI_GRID_ORDER.map((id) => {
              const meta = AI_META[id];
              const selected = aiFeatures[id];
              return (
                <button
                  key={id}
                  type="button"
                  aria-pressed={selected}
                  onClick={() => toggleAi(id)}
                  className={`flex flex-col items-start gap-1.5 rounded-md border bg-[#1a1817] px-3.5 py-3 text-left transition-colors hover:border-[#373433] ${focusRing}`}
                  style={{ borderColor: selected ? `${accentHex}80` : '#2c2928' }}
                >
                  <span className="flex w-full items-center justify-between">
                    <span style={{ color: selected ? accentHex : '#78716c' }}>{meta.icon}</span>
                    <span
                      className={`flex h-4 w-4 items-center justify-center rounded-full border ${
                        selected ? '' : 'border-[#373433]'
                      }`}
                      style={
                        selected
                          ? { backgroundColor: accentHex, borderColor: accentHex }
                          : undefined
                      }
                    >
                      {selected && (
                        <Check size={10} strokeWidth={3} className="text-[#151312]" />
                      )}
                    </span>
                  </span>
                  <span className="text-[13px] font-medium text-[#e7e1df]">{meta.title}</span>
                  <span className="text-[11.5px] leading-snug text-[#8f8883]">
                    {meta.description}
                  </span>
                </button>
              );
            })}
          </div>

          <div className="mt-2 flex items-center justify-between gap-4 rounded-md border border-[#211f1e] bg-[#1a1817] px-3.5 py-3">
            <div className="flex min-w-0 items-start gap-3">
              <span
                className="mt-0.5 shrink-0"
                style={{ color: aiFeatures.background ? accentHex : '#78716c' }}
              >
                <Layers size={17} />
              </span>
              <div className="min-w-0">
                <div className="text-[13px] font-medium text-[#e7e1df]">Background indexing</div>
                <div className="mt-0.5 text-[11.5px] leading-snug text-[#8f8883]">
                  Process new photos as they arrive, without blocking the app.
                </div>
              </div>
            </div>
            <SetupSwitch
              checked={aiFeatures.background}
              label="Toggle background indexing"
              accent={accentHex}
              onToggle={() => toggleAi('background')}
            />
          </div>

          <div className="mt-4 rounded-md border border-[#211f1e] bg-[#1a1817] p-3.5">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="min-w-0">
                <div className="text-[13px] font-medium text-[#e7e1df]">Recommended models</div>
                <p className="mt-0.5 text-[11.5px] leading-snug text-[#8f8883]">
                  Vision search, face grouping and text recognition need a one-time model download.
                  Skippable — you can download them later in Utilities → Models.
                </p>
              </div>
              <button
                type="button"
                onClick={() => void handleDownloadRecommended()}
                disabled={
                  startingDownloads ||
                  recommendedDownloading ||
                  recommendedModels.length === 0 ||
                  recommendedModels.every((m) => m.is_downloaded)
                }
                className={`inline-flex shrink-0 items-center gap-1.5 rounded border border-[#373433] bg-[#211f1e] px-3 py-1.5 text-[12px] text-[#e7e1df] transition-colors hover:bg-[#2c2928] disabled:opacity-50 ${focusRing}`}
              >
                {startingDownloads || recommendedDownloading ? (
                  <Loader2 size={13} className="animate-spin" />
                ) : (
                  <Download size={13} />
                )}
                <span>
                  {recommendedDownloading
                    ? 'Downloading…'
                    : recommendedModels.length > 0 && recommendedModels.every((m) => m.is_downloaded)
                      ? 'Models downloaded'
                      : 'Download recommended models'}
                </span>
              </button>
            </div>
            {modelsError && (
              <p className="mt-2 text-[11.5px] text-amber-300/90">{modelsError}</p>
            )}
            {recommendedModels.length > 0 && (
              <ul className="mt-3 space-y-1.5">
                {recommendedModels.map((model) => {
                  const progress = modelProgress[model.id];
                  const downloading = progress?.status === 'downloading';
                  const done = model.is_downloaded || progress?.status === 'completed';
                  const percent = Math.max(0, Math.min(100, Math.round(progress?.progress_percent ?? 0)));
                  return (
                    <li key={model.id} className="flex items-center justify-between gap-3 text-[11.5px]">
                      <span className="truncate text-[#d6d3d1]">
                        {model.name}
                        {formatModelSize(model.total_size_bytes) && (
                          <span className="ml-1.5 font-mono text-[10px] text-[#78716c]">
                            {formatModelSize(model.total_size_bytes)}
                          </span>
                        )}
                      </span>
                      <span
                        className={`shrink-0 font-mono text-[10px] uppercase tracking-wider ${
                          done ? 'text-emerald-400/90' : downloading ? 'text-[#e5a93c]' : 'text-[#78716c]'
                        }`}
                      >
                        {done ? 'Downloaded' : downloading ? `${percent}%` : 'Not downloaded'}
                      </span>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>

          <p className="mt-3 flex items-start gap-2 text-[11.5px] leading-relaxed text-[#78716c]">
            <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/80" />
            All models run on this device using your GPU or CPU. Nothing is uploaded.
          </p>
        </section>

        {/* ── Privacy ─────────────────────────────────────────────── */}
        <section aria-labelledby="onboarding-privacy" className="border-t border-[#211f1e] py-8">
          <div className="mb-2">
            <h2 id="onboarding-privacy" className="font-serif text-[18px] text-[#f5f0ed]">
              Privacy
            </h2>
            <p className="mt-1 text-[12.5px] text-[#8f8883]">
              Local diagnostics help fix problems; both switches stay on this machine.
            </p>
          </div>

          <div>
            <div className="flex items-start justify-between gap-4 border-b border-[#211f1e] py-4">
              <div className="min-w-0">
                <div className="text-[13px] text-[#e7e1df]">Usage diagnostics</div>
                <p className="mt-0.5 text-[11.5px] leading-relaxed text-[#8f8883]">
                  Keep a local log of feature usage and errors to help diagnose problems.
                </p>
              </div>
              <SetupSwitch
                checked={telemetryEnabled}
                label="Toggle usage diagnostics"
                accent={accentHex}
                onToggle={() => void setTelemetryEnabled(!telemetryEnabled)}
              />
            </div>

            <div
              className={`flex items-start justify-between gap-4 py-4 transition-opacity ${
                telemetryEnabled ? '' : 'opacity-45'
              }`}
            >
              <div className="min-w-0">
                <div className="text-[13px] text-[#e7e1df]">Response details</div>
                <p className="mt-0.5 text-[11.5px] leading-relaxed text-[#8f8883]">
                  Include short API response summaries in the diagnostic log.
                </p>
              </div>
              <SetupSwitch
                checked={telemetryResponseLogging}
                disabled={!telemetryEnabled}
                label="Toggle response detail logging"
                accent={accentHex}
                onToggle={() => void setTelemetryResponseLogging(!telemetryResponseLogging)}
              />
            </div>
          </div>
        </section>

        {/* ── Connect your phone ──────────────────────────────────── */}
        <section aria-labelledby="onboarding-phone" className="border-t border-[#211f1e] py-8">
          <div className="mb-4">
            <h2 id="onboarding-phone" className="font-serif text-[18px] text-[#f5f0ed]">
              Connect your phone
            </h2>
            <p className="mt-1 text-[12.5px] text-[#8f8883]">
              Scan this with the Prism app, or open the address in any browser on your Wi-Fi.
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-5 rounded-md border border-[#211f1e] bg-[#1a1817] p-4">
            {qrDataUrl ? (
              <img
                src={qrDataUrl}
                alt={phoneUrl ? `QR code for ${phoneUrl}` : 'QR code'}
                width={140}
                height={140}
                className="shrink-0 rounded bg-white p-1.5"
              />
            ) : (
              <div className="flex h-[140px] w-[140px] shrink-0 items-center justify-center rounded border border-dashed border-[#373433] text-[#78716c]">
                <Smartphone size={28} />
              </div>
            )}
            <div className="min-w-0 flex-1">
              {phoneUrl ? (
                <code className="block break-all font-mono text-[12px] text-[#e7e1df]">
                  {phoneUrl}
                </code>
              ) : (
                <p className="text-[12px] leading-relaxed text-[#8f8883]">
                  Connect from another device using this machine&apos;s network address and port
                  {networkInfo?.port ? ` ${networkInfo.port}` : ''}.
                </p>
              )}
              <p className="mt-2 text-[11.5px] leading-relaxed text-[#78716c]">
                Your phone will ask for the username and password you set up. On this machine, just
                open{' '}
                <span className="font-mono text-[#a8a29e]">
                  http://localhost{networkInfo?.port ? `:${networkInfo.port}` : ':8269'}
                </span>{' '}
                — no password needed while &ldquo;Trust this machine&rdquo; is on.
              </p>
            </div>
          </div>
        </section>

        <div className="flex items-center justify-between gap-4 border-t border-[#211f1e] py-6 text-[11px] text-[#78716c]">
          <span>You can change any of this later in Settings.</span>
          <span className="hidden font-mono sm:inline">Ctrl ↵ to finish</span>
        </div>
      </motion.main>
    </div>
  );
};
