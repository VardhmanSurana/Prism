import React, { useState, useEffect, useRef, useMemo } from 'react';
import {
  LucideIcon,
  Palette,
  Cpu,
  Sparkles,
  Lock,
  Settings,
  Search,
  CheckCircle2,
  UserCog,
  Users,
  X,
  Folder,
  Film,
  CalendarHeart,
  Send,
} from 'lucide-react';
import { API_BASE } from '../../constants';
import { useUtilities } from '../../hooks/utilities';
import { Appearance } from '../utilities/Appearance';
import { AISettings } from '../utilities/AISettings';
import { AiCaptionTools } from '../utilities/AiCaptionTools';
import { SyncSettings } from '../utilities/SyncSettings';
import { FaceSettings } from '../utilities/FaceSettings';
import { PeopleSettings } from '../utilities/PeopleSettings';
import { ModelManager } from '../utilities/ModelManager';
import { SecuritySettings } from '../utilities/SecuritySettings';
import { AdvancedSettings } from '../utilities/AdvancedSettings';
import { VideoTranscodingSettings } from './VideoTranscodingSettings';
import { MemorySettings } from './MemorySettings';
import { BackupSettings } from './BackupSettings';
import { EmbeddingEngineCard } from './EmbeddingEngineCard';
import { Dropdown } from '../ui/Dropdown';

export type SettingsTabId = 'appearance' | 'memories' | 'backup' | 'people' | 'video' | 'engine' | 'models' | 'security' | 'advanced';

interface SettingsViewProps {
  initialTab?: SettingsTabId;
}

interface TabDef {
  id: SettingsTabId;
  label: string;
  displayLabel: string;
  description: string;
  icon: LucideIcon;
  tag?: string;
}

const TABS: TabDef[] = [
  {
    id: 'appearance',
    label: 'Appearance',
    displayLabel: 'Theme, Accent & Layout',
    description: 'Visual theme, accent palette, typography, gallery density, and display preferences.',
    icon: Palette,
    tag: 'UI & Theme',
  },
  {
    id: 'memories',
    label: 'Memories',
    displayLabel: 'Daily Memories & Reminders',
    description: 'How often to be reminded of a memory, a test reminder, and memories you have hidden.',
    icon: CalendarHeart,
    tag: 'Reminders',
  },
  {
    id: 'backup',
    label: 'Backup & Offsite',
    displayLabel: 'Telegram Offsite Backup',
    description: 'Opt-in copy of your originals to a private Telegram channel, as documents, split when large.',
    icon: Send,
    tag: 'Opt-in',
  },
  {
    id: 'people',
    label: 'People',
    displayLabel: 'People, Faces & Identity Grouping',
    description: 'Face match confidence, minimum faces threshold, grid density, and card appearance.',
    icon: Users,
    tag: 'Faces & UI',
  },
  {
    id: 'video',
    label: 'Video & Transcoding',
    displayLabel: 'Video Transcoding & Streaming',
    description: 'Transcode policy, resolution, CRF quality, tone-mapping, and GPU acceleration.',
    icon: Film,
    tag: 'FFmpeg',
  },
  {
    id: 'engine',
    label: 'Engine & AI',
    displayLabel: 'Hardware, AI & Watchers',
    description: 'GPU acceleration, worker threads, AI analyzers, watched folders, and face recognition.',
    icon: Cpu,
    tag: 'Pipeline',
  },
  {
    id: 'models',
    label: 'AI Models',
    displayLabel: 'Neural Model Weights & Quantization',
    description: 'ONNX runtime weights, SigLIP2 embeddings, Whisper stems, and FaceNet models.',
    icon: Sparkles,
    tag: 'On-device',
  },
  {
    id: 'security',
    label: 'Security',
    displayLabel: 'Account, Sessions & Access',
    description: 'Who may open this library: signed-in devices, passwords, API key, and local-machine trust.',
    icon: Lock,
    tag: 'Credentials',
  },
  {
    id: 'advanced',
    label: 'Advanced',
    displayLabel: 'Thumbnails, Paths & Updates',
    description: 'Thumbnail storage format (JPEG / WebP), storage directories, auto-updates, and vault keys.',
    icon: Settings,
  },
];

/**
 * SettingsView - Dedicated user & library settings workspace (Appearance, Engine & AI,
 * Models, Plugins, Security, and Advanced), separated from System Utilities.
 */
export const SettingsView: React.FC<SettingsViewProps> = ({ initialTab = 'appearance' }) => {
  const [activeTab, setActiveTab] = useState<SettingsTabId>(initialTab);
  const [searchQuery, setSearchQuery] = useState('');
  const [toastMessage, setToastMessage] = useState<string | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const contentScrollRef = useRef<HTMLDivElement>(null);

  const [gpuMode, setGpuMode] = useState('webgpu');
  const [workerCores, setWorkerCores] = useState(6);
  const [proxyQuality, setProxyQuality] = useState('prores-proxy');
  const [originalsDir, setOriginalsDir] = useState('/Volumes/PrismStudio-NVMe/Master_RAW/');
  const [isSavingEngine, setIsSavingEngine] = useState(false);
  const [engineSaveError, setEngineSaveError] = useState<string | null>(null);

  const showToast = (msg: string) => {
    setToastMessage(msg);
    setTimeout(() => setToastMessage(null), 3500);
  };

  useEffect(() => {
    setActiveTab(initialTab);
  }, [initialTab]);

  useEffect(() => {
    const handler = (e: Event) => {
      const custom = e as CustomEvent<{ tab?: SettingsTabId }>;
      if (custom.detail?.tab) {
        setActiveTab(custom.detail.tab);
      }
    };
    window.addEventListener('prism:open-settings', handler);
    return () => window.removeEventListener('prism:open-settings', handler);
  }, []);

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        searchInputRef.current?.focus();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, []);

  useEffect(() => {
    contentScrollRef.current?.scrollTo({ top: 0 });
  }, [activeTab]);

  const {
    syncEnabled,
    watchedFolders,
    excludedFolders,
    watcherStatus,
    isRescanQueued,
    rescanNow,
    watchedInput,
    setWatchedInput,
    handleAddWatchedFolder,
    handleRemoveWatchedFolder,
    handleBrowseWatched,
    excludedInput,
    setExcludedInput,
    handleAddExcludedFolder,
    handleRemoveExcludedFolder,
    handleBrowseExcluded,
    systemStatus,
    handleToggleSync,
    handleTriggerFaceSync,
  } = useUtilities({});

  const handleSaveEngineConfig = async () => {
    setEngineSaveError(null);
    setIsSavingEngine(true);
    try {
      const currentRes = await fetch(`${API_BASE}/api/v1/settings/general`);
      if (!currentRes.ok) throw new Error(`Failed to read current settings (HTTP ${currentRes.status})`);
      const current = await currentRes.json();
      const payload = { ...current, GPU_MODE: gpuMode, PROXY_QUALITY: proxyQuality };
      const res = await fetch(`${API_BASE}/api/v1/settings/general`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      });
      if (!res.ok) throw new Error(`Save failed (HTTP ${res.status})`);
      showToast('Engine configuration saved');
    } catch (err) {
      setEngineSaveError(err instanceof Error ? err.message : 'Failed to save engine configuration');
    } finally {
      setIsSavingEngine(false);
    }
  };

  const activeTabObj = useMemo(() => TABS.find((t) => t.id === activeTab) || TABS[0], [activeTab]);
  const ActiveTabIcon = activeTabObj.icon;

  const matchedTabs = useMemo(() => {
    if (!searchQuery.trim()) return TABS;
    const q = searchQuery.toLowerCase();
    return TABS.filter(
      (t) =>
        t.label.toLowerCase().includes(q) ||
        t.displayLabel.toLowerCase().includes(q) ||
        t.description.toLowerCase().includes(q) ||
        t.id.toLowerCase().includes(q)
    );
  }, [searchQuery]);

  return (
    <div className="flex h-full min-h-0 w-full flex-col bg-[#151312] text-[#e7e1df] font-sans selection:bg-[#373433] selection:text-[#f5f0ed]">
      {toastMessage && (
        <div className="fixed top-20 right-8 z-50 flex items-center gap-2.5 px-4 py-3 rounded-xl bg-[#211f1e] border border-white/10 shadow-2xl text-sm font-medium text-[#f5f0ed] animate-in fade-in slide-in-from-top-3">
          <CheckCircle2 size={16} className="text-emerald-400 shrink-0" />
          <span>{toastMessage}</span>
        </div>
      )}

      <header className="sticky top-0 z-30 h-16 bg-[#151312]/90 backdrop-blur-xl border-b border-[#2c2928] px-4 sm:px-8 flex items-center justify-between shrink-0 shadow-[0_1px_12px_rgba(0,0,0,0.3)]">
        <div className="flex items-center gap-2 font-mono text-xs text-[#a8a29e]">
          <span
            className="hover:text-[#e7e1df] transition-colors cursor-pointer"
            onClick={() => setActiveTab('appearance')}
          >
            Settings
          </span>
          <span className="text-[#4d4541]">/</span>
          <span className="text-[#f5f0ed] font-medium tracking-tight">{activeTabObj.label}</span>
        </div>

        <div className="relative hidden md:flex items-center">
          <Search className="absolute left-3 text-[#78716c] pointer-events-none" size={15} />
          <input
            ref={searchInputRef}
            type="text"
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            placeholder="Search settings... ⌘K"
            className="w-72 lg:w-96 pl-9 pr-8 py-1.5 rounded-full bg-[#211f1e] hover:bg-[#2c2928] focus:bg-[#2c2928] border border-white/5 focus:border-white/15 text-xs text-[#e7e1df] placeholder:text-[#78716c] focus:outline-none transition-all"
          />
          {searchQuery && (
            <button
              onClick={() => setSearchQuery('')}
              className="absolute right-2.5 text-[#78716c] hover:text-[#e7e1df]"
            >
              <X size={13} />
            </button>
          )}
        </div>
      </header>

      <div className="flex flex-1 min-h-0 flex-col xl:flex-row">
        <aside className="shrink-0 border-b border-[#2c2928] bg-[#131110] xl:flex xl:w-64 xl:flex-col xl:border-b-0 xl:border-r">
          <div className="p-3 no-scrollbar xl:min-h-0 xl:flex-1 xl:overflow-y-auto xl:p-4">
            <div className="hidden px-2 pb-2.5 font-mono text-[10px] uppercase tracking-[0.18em] text-[#78716c] xl:block">
              Preferences
            </div>

            <nav
              role="tablist"
              aria-label="Settings sections"
              className="no-scrollbar flex gap-1 overflow-x-auto xl:flex-col xl:overflow-visible"
            >
              {matchedTabs.map((tab) => {
                const isActive = activeTab === tab.id;
                const Icon = tab.icon;
                return (
                  <button
                    key={tab.id}
                    type="button"
                    role="tab"
                    id={`settings-tab-${tab.id}`}
                    aria-selected={isActive}
                    aria-controls="settings-tabpanel"
                    title={tab.description}
                    onClick={() => setActiveTab(tab.id)}
                    className={`group flex shrink-0 items-center gap-2.5 rounded-xl border px-3 py-2 text-left text-xs font-mono transition-colors duration-200 select-none xl:w-full xl:shrink ${
                      isActive
                        ? 'bg-[#2c2928] text-[#f5f0ed] font-semibold border-white/10 shadow-sm'
                        : 'text-[#a8a29e] hover:text-[#e7e1df] hover:bg-[#1d1b1a] border-transparent'
                    }`}
                  >
                    <Icon
                      size={14}
                      className={`shrink-0 ${
                        isActive ? 'text-white' : 'text-[#78716c] group-hover:text-[#a8a29e]'
                      }`}
                    />
                    <span className="min-w-0 flex-1">
                      <span className="block whitespace-nowrap xl:whitespace-normal xl:leading-snug">
                        {tab.label}
                      </span>
                      {tab.tag && (
                        <span
                          className={`mt-0.5 hidden font-mono text-[9px] uppercase tracking-wider xl:block ${
                            isActive ? 'text-[#a8a29e]' : 'text-[#78716c]'
                          }`}
                        >
                          {tab.tag}
                        </span>
                      )}
                    </span>
                  </button>
                );
              })}

              {matchedTabs.length === 0 && (
                <p className="whitespace-nowrap px-3 py-2 font-mono text-[11px] text-[#78716c] xl:whitespace-normal">
                  No settings match “{searchQuery}”.
                </p>
              )}
            </nav>

            <div className="mt-4 hidden rounded-xl border border-[#2c2928] bg-[#1a1817] p-3 xl:block">
              <div className="mb-1.5 flex items-center gap-1.5 font-mono text-[9px] uppercase tracking-[0.16em] text-[#78716c]">
                <ActiveTabIcon size={11} />
                <span>{activeTabObj.label}</span>
              </div>
              <p className="text-[11px] leading-relaxed text-[#a8a29e]">{activeTabObj.description}</p>
            </div>
          </div>
        </aside>

        <div
          ref={contentScrollRef}
          role="tabpanel"
          id="settings-tabpanel"
          aria-labelledby={`settings-tab-${activeTab}`}
          className="min-h-0 flex-1 overflow-y-auto"
        >
          <div className="flex w-full flex-col gap-8 px-4 py-6 sm:px-8 sm:py-8">
            <div className="flex flex-col gap-1.5 border-b border-[#2c2928] pb-5">
              <div className="flex items-center gap-2.5">
                <ActiveTabIcon size={20} className="text-[#a8a29e]" />
                <h1 className="font-serif text-2xl sm:text-3xl tracking-tight text-[#f5f0ed] font-normal">
                  {activeTabObj.displayLabel}
                </h1>
              </div>
              <p className="text-sm text-[#a8a29e]">{activeTabObj.description}</p>
            </div>

            <div className="pb-16">
              {activeTab === 'appearance' && (
                <div className="space-y-6 animate-in fade-in duration-200">
                  <Appearance />
                </div>
              )}

              {activeTab === 'memories' && (
                <div className="space-y-6 animate-in fade-in duration-200">
                  <MemorySettings />
                </div>
              )}

              {activeTab === 'backup' && (
                <div className="space-y-6 animate-in fade-in duration-200">
                  <BackupSettings />
                </div>
              )}

              {activeTab === 'people' && (
                <div className="space-y-6 animate-in fade-in duration-200">
                  <div className="p-5 rounded-2xl bg-[#211f1e] border border-white/5">
                    <div className="flex items-center gap-2 mb-3">
                      <Users size={15} className="text-[#a8a29e]" />
                      <h3 className="font-serif text-lg text-[#f5f0ed]">
                        Face Recognition &amp; Biometrics Triage
                      </h3>
                    </div>
                    <FaceSettings onTriggerSync={handleTriggerFaceSync} status={systemStatus} />
                  </div>

                  <div className="p-5 rounded-2xl bg-[#211f1e] border border-white/5">
                    <div className="flex items-center gap-2 mb-3">
                      <UserCog size={15} className="text-[#a8a29e]" />
                      <h3 className="font-serif text-lg text-[#f5f0ed]">
                        People Tab &amp; Identity Grouping
                      </h3>
                    </div>
                    <PeopleSettings />
                  </div>
                </div>
              )}

              {activeTab === 'engine' && (
                <div className="space-y-6 animate-in fade-in duration-200">
                  <div className="bg-[#211f1e] border border-white/5 p-6 rounded-2xl flex flex-col gap-6 shadow-sm">
                    <div className="flex flex-col gap-4">
                      <div>
                        <h2 className="font-serif text-xl text-[#f5f0ed]">
                          Hardware &amp; Inference Acceleration
                        </h2>
                        <p className="text-xs text-[#a8a29e]">
                          Direct GPU pipeline bindings and CPU daemon worker allocations.
                        </p>
                      </div>

                      <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
                        <div className="flex flex-col gap-2">
                          <label className="text-xs font-medium text-[#f5f0ed]">
                            GPU Acceleration Mode
                          </label>
                          <Dropdown
                            className="w-full"
                            value={gpuMode}
                            onChange={setGpuMode}
                            options={[
                              { value: 'webgpu', label: 'WebGPU (Metal / Vulkan Hardware SIMD)' },
                              { value: 'dx12', label: 'DirectX 12 Compute (Native Windows)' },
                              { value: 'cpu', label: 'CPU Fallback (Eigen Multi-threading / AVX-512)' },
                            ]}
                          />
                          <span className="text-[11px] text-[#78716c]">
                            Routes vector embeddings and shader image processing to discrete GPU cores.
                          </span>
                        </div>

                        <div className="flex flex-col gap-2">
                          <label className="text-xs font-medium text-[#f5f0ed]">
                            Concurrent Worker Daemons
                          </label>
                          <div className="flex items-center gap-3">
                            <input
                              type="range"
                              min={1}
                              max={10}
                              value={workerCores}
                              onChange={(e) => setWorkerCores(Number(e.target.value))}
                              className="w-full h-2 bg-[#100e0d] rounded-lg appearance-none cursor-pointer accent-[#e5e2e0]"
                            />
                            <span className="px-3 py-1.5 rounded-full bg-[#2c2928] text-xs font-mono text-[#f5f0ed] shrink-0 border border-white/5">
                              {workerCores} Cores
                            </span>
                          </div>
                          <span className="text-[11px] text-[#78716c]">
                            {workerCores} Cores assigned for background extraction (2 Reserved for Host OS latency).
                          </span>
                        </div>
                      </div>
                    </div>

                    <div className="w-full h-px bg-white/5" />

                    <div className="flex flex-col gap-4">
                      <div>
                        <h2 className="font-serif text-xl text-[#f5f0ed]">
                          Library Watcher &amp; Directory Paths
                        </h2>
                        <p className="text-xs text-[#a8a29e]">
                          Active volume mount-points and low-resolution proxy pipelines.
                        </p>
                      </div>

                      <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
                        <div className="flex flex-col gap-2">
                          <label className="text-xs font-medium text-[#f5f0ed]">
                            Primary Originals Directory
                          </label>
                          <div className="flex items-center gap-2">
                            <input
                              type="text"
                              value={originalsDir}
                              onChange={(e) => setOriginalsDir(e.target.value)}
                              className="w-full px-4 py-2.5 rounded-xl bg-[#1d1b1a] border border-white/10 font-mono text-xs text-[#e7e1df] focus:outline-none focus:border-white/20"
                            />
                            <button
                              onClick={() => showToast('Opening system folder directory chooser...')}
                              className="px-4 py-2.5 rounded-xl bg-[#2c2928] hover:bg-[#373433] text-xs font-mono text-[#f5f0ed] border border-white/10 transition-colors shrink-0"
                            >
                              Browse...
                            </button>
                          </div>
                          <span className="text-[11px] text-[#78716c]">
                            Local filesystem root monitored via kernel kqueue / fsevents descriptors.
                          </span>
                        </div>

                        <div className="flex flex-col gap-2">
                          <label className="text-xs font-medium text-[#f5f0ed]">
                            Proxy Generation Quality
                          </label>
                          <Dropdown
                            className="w-full"
                            value={proxyQuality}
                            onChange={setProxyQuality}
                            options={[
                              { value: 'prores-proxy', label: 'ProRes 422 Proxy (1080p, 50% Bitrate)' },
                              { value: 'hevc-10bit', label: 'H.265 / HEVC 10-bit (Fast scrubbing)' },
                              { value: 'av1', label: 'AV1 Near-Lossless (High compression)' },
                            ]}
                          />
                          <span className="text-[11px] text-[#78716c]">
                            High-performance intermediate render target for real-time video playback.
                          </span>
                        </div>
                      </div>
                    </div>

                    <div className="flex flex-col gap-2 pt-2 border-t border-white/5">
                      {engineSaveError && (
                        <span role="alert" className="self-end text-[11px] font-mono text-rose-400">
                          {engineSaveError}
                        </span>
                      )}
                      <div className="flex justify-end gap-3">
                        <button
                          onClick={() => {
                            setGpuMode('webgpu');
                            setWorkerCores(6);
                            setProxyQuality('prores-proxy');
                            setOriginalsDir('/Volumes/PrismStudio-NVMe/Master_RAW/');
                            setEngineSaveError(null);
                            showToast('Reverted engine settings to defaults');
                          }}
                          disabled={isSavingEngine}
                          className="px-4 py-2 rounded-full bg-[#2c2928] hover:bg-[#373433] text-xs font-mono text-[#a8a29e] hover:text-[#f5f0ed] transition-colors border border-white/5 disabled:opacity-50 disabled:cursor-not-allowed"
                        >
                          Discard Changes
                        </button>
                        <button
                          onClick={handleSaveEngineConfig}
                          disabled={isSavingEngine}
                          className="px-4 py-2 rounded-full bg-[#e5e2e0] hover:bg-white text-[#151312] text-xs font-semibold tracking-tight transition-all shadow-sm disabled:opacity-60 disabled:cursor-not-allowed"
                        >
                          {isSavingEngine ? 'Saving...' : 'Save Engine Configuration'}
                        </button>
                      </div>
                    </div>
                  </div>

                  <div className="space-y-6 pt-2">
                    <AISettings />
                    <AiCaptionTools />

                    <div className="p-5 rounded-2xl bg-[#211f1e] border border-white/5">
                      <div className="flex items-center gap-2 mb-3">
                        <Folder size={15} className="text-[#a8a29e]" />
                        <h3 className="font-serif text-lg text-[#f5f0ed]">
                          Watched Territories &amp; Directory Sync
                        </h3>
                      </div>
                      <SyncSettings
                        syncEnabled={syncEnabled}
                        onToggleSync={handleToggleSync}
                        watcherStatus={watcherStatus}
                        isRescanQueued={isRescanQueued}
                        onRescanNow={rescanNow}
                        watchedFolders={watchedFolders}
                        watchedInput={watchedInput}
                        setWatchedInput={setWatchedInput}
                        onBrowseWatched={handleBrowseWatched}
                        onAddWatchedFolder={handleAddWatchedFolder}
                        onRemoveWatchedFolder={handleRemoveWatchedFolder}
                        excludedFolders={excludedFolders}
                        excludedInput={excludedInput}
                        setExcludedInput={setExcludedInput}
                        onBrowseExcluded={handleBrowseExcluded}
                        onAddExcludedFolder={handleAddExcludedFolder}
                        onRemoveExcludedFolder={handleRemoveExcludedFolder}
                      />
                    </div>
                  </div>
                </div>
              )}

              {activeTab === 'models' && (
                <div className="space-y-6 animate-in fade-in duration-200">
                  <EmbeddingEngineCard />
                  <ModelManager />
                </div>
              )}

              {activeTab === 'security' && (
                <div className="space-y-6 animate-in fade-in duration-200">
                  <SecuritySettings />
                </div>
              )}

              {activeTab === 'advanced' && (
                <div className="space-y-6 animate-in fade-in duration-200">
                  <AdvancedSettings />
                </div>
              )}

              {activeTab === 'video' && (
                <div className="space-y-6 animate-in fade-in duration-200">
                  <VideoTranscodingSettings onSaved={showToast} />
                </div>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
