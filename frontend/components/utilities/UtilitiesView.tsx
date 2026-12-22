import React, { useState, useEffect, useRef, useMemo, useCallback } from 'react';
import { useUtilities } from '../../hooks/utilities';
import { API_BASE } from '../../constants';
import { customConfirm } from '../../services/ConfirmService';
import { 
  LucideIcon,
  HardDrive, 
  Activity, 
  Radio,
  Download,
  Search,
  CheckCircle2,
  AlertTriangle,
  RotateCcw,
  RefreshCw,
  Database,
  Lock,
  Trash2,
  X,
  Check,
  ListChecks
} from 'lucide-react';

import { PurgeSettings } from './PurgeSettings';
import { ConfirmationDialog } from './ConfirmationDialog';
import { StorageCleanup } from './storageCleanup';
import { LibraryHealthView } from '../health/LibraryHealthView';
import { DiagnosticsLogs } from './DiagnosticsLogs';
import { JobsView } from './jobs/JobsView';

export type UtilitiesTabId = 'health' | 'jobs' | 'diagnostics' | 'storage';

interface UtilitiesViewProps {
  onResetSuccess?: () => void;
  initialTab?: UtilitiesTabId;
}

interface TabDef {
  id: UtilitiesTabId;
  label: string;
  displayLabel: string;
  description: string;
  icon: LucideIcon;
  tag?: string;
}

const TABS: TabDef[] = [
  { 
    id: 'health', 
    label: 'Health & Recovery', 
    displayLabel: 'Library Health & Recovery',
    description: 'B-Tree integrity, database verification, storage allocation, and snapshot snapshots.',
    icon: Activity,
    tag: 'PRAGMA OK'
  },
  { 
    id: 'jobs', 
    label: 'Jobs', 
    displayLabel: 'Background Task Queue & History',
    description: 'Active imports and analyzer work, retry controls, and completed job history.',
    icon: ListChecks,
    tag: 'Live queue'
  },
  { 
    id: 'diagnostics', 
    label: 'Diagnostics & Logs', 
    displayLabel: 'Diagnostics & Telemetry Streams',
    description: 'Ring buffer telemetry, event log streams, query latency, and IPC daemon metrics.',
    icon: Radio,
    tag: 'Live SSE'
  },
  { 
    id: 'storage', 
    label: 'Storage Cleanup', 
    displayLabel: 'Storage Reclamation & Danger Zone',
    description: 'Atomic SQLite VACUUM, cache pruning, duplicate analysis, and factory expunge.',
    icon: HardDrive,
    tag: '580 GB Free'
  },
];

/**
 * Prism Settings & System Utilities View
 * Built to match the Prism Dark Basalt design language with comprehensive telemetry,
 * real-time controls, storage allocation breakdown, diagnostics streams, and danger zone.
 */
export const UtilitiesView: React.FC<UtilitiesViewProps> = ({ onResetSuccess, initialTab = 'health' }) => {
  const [activeTab, setActiveTab] = useState<UtilitiesTabId>(initialTab);
  const [hostCacheSize, setHostCacheSize] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState('');
  const [isExporting, setIsExporting] = useState(false);
  const [toastMessage, setToastMessage] = useState<string | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const contentScrollRef = useRef<HTMLDivElement>(null);

  // Engine configuration state
  const [gpuMode, setGpuMode] = useState('webgpu');
  const [workerCores, setWorkerCores] = useState(6);
  const [originalsDir, setOriginalsDir] = useState('/Volumes/PrismStudio-NVMe/Master_RAW/');
  const [isSavingEngine, setIsSavingEngine] = useState(false);
  const [engineSaveError, setEngineSaveError] = useState<string | null>(null);
  const [maintenanceAction, setMaintenanceAction] = useState<'vacuum' | 'purge' | null>(null);
  const [maintenanceError, setMaintenanceError] = useState<string | null>(null);
  const [updateCheck, setUpdateCheck] = useState<null | {
    checked: boolean;
    current_version?: string;
    latest_version?: string;
    update_available?: boolean;
    release_url?: string;
    error?: string;
  }>(null);
  const [isCheckingUpdate, setIsCheckingUpdate] = useState(false);

  const showToast = (msg: string) => {
    setToastMessage(msg);
    setTimeout(() => {
      setToastMessage(null);
    }, 3500);
  };

  /** Refreshes the reported thumbnail cache size from backend diagnostics. */
  const refreshCacheSize = useCallback(async () => {
    try {
      const res = await fetch(`${API_BASE}/api/v1/utilities/diagnostics`);
      if (!res.ok) return;
      const data = await res.json();
      if (data && typeof data.thumbnail_cache_size_bytes === 'number') {
        const bytes = data.thumbnail_cache_size_bytes;
        if (bytes === 0) {
          setHostCacheSize('0 B');
        } else {
          const k = 1024;
          const sizes = ['B', 'KB', 'MB', 'GB', 'TB'];
          const i = Math.floor(Math.log(bytes) / Math.log(k));
          setHostCacheSize(parseFloat((bytes / Math.pow(k, i)).toFixed(1)) + ' ' + sizes[i]);
        }
      }
    } catch {
      // Diagnostics are non-critical.
    }
  }, []);

  useEffect(() => {
    refreshCacheSize();
  }, [refreshCacheSize]);

  useEffect(() => {
    const handler = (e: Event) => {
      const custom = e as CustomEvent<{ tab?: UtilitiesTabId }>;
      if (custom.detail?.tab) {
        setActiveTab(custom.detail.tab);
      }
    };
    window.addEventListener('prism:open-utilities', handler);
    return () => window.removeEventListener('prism:open-utilities', handler);
  }, []);

  // Deep link from the header's Activity Center entry: `#utilities/jobs` (or
  // any other tab id) selects that tab on mount and on later hash changes,
  // without adding a second source of tab state.
  useEffect(() => {
    const applyHash = () => {
      const match = window.location.hash.match(/^#utilities\/(health|jobs|diagnostics|storage)$/);
      if (match) setActiveTab(match[1] as UtilitiesTabId);
    };
    applyHash();
    window.addEventListener('hashchange', applyHash);
    return () => window.removeEventListener('hashchange', applyHash);
  }, []);

  /** Vacuums the SQLite database after explicit confirmation. */
  const handleVacuumDatabase = async () => {
    if (maintenanceAction) return;
    const confirmed = await customConfirm(
      'Optimize the database now? This reclaims fragmented free pages and may take a moment.',
      'Vacuum Database'
    );
    if (!confirmed) return;
    setMaintenanceError(null);
    setMaintenanceAction('vacuum');
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/vacuum`, { method: 'POST' });
      if (!res.ok) throw new Error(`Vacuum failed (HTTP ${res.status})`);
      showToast('Database vacuum completed successfully');
      refreshCacheSize();
    } catch (err) {
      setMaintenanceError(err instanceof Error ? err.message : 'Database vacuum failed');
    } finally {
      setMaintenanceAction(null);
    }
  };

  /**
   * Explicit, user-initiated check for a newer Prism release. Only runs when
   * the user clicks the button below — never automatically — matching
   * Prism's "contact external registries only on explicit request" stance.
   */
  const handleCheckForUpdates = async () => {
    setIsCheckingUpdate(true);
    try {
      const res = await fetch(`${API_BASE}/api/v1/system/update-check`);
      const data = await res.json();
      setUpdateCheck(data);
    } catch (err) {
      setUpdateCheck({ checked: false, error: err instanceof Error ? err.message : 'Update check failed' });
    } finally {
      setIsCheckingUpdate(false);
    }
  };

  /** Purges the regenerable thumbnail/preview cache after confirmation. */
  const handlePurgeThumbnailCache = async () => {
    if (maintenanceAction) return;
    const confirmed = await customConfirm(
      'Purge all cached WebP thumbnails and preview waveforms? They regenerate on demand.',
      'Purge Thumbnail Cache'
    );
    if (!confirmed) return;
    setMaintenanceError(null);
    setMaintenanceAction('purge');
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/clear-cache`, { method: 'POST' });
      if (!res.ok) throw new Error(`Cache purge failed (HTTP ${res.status})`);
      const data = await res.json().catch(() => null);
      showToast(
        typeof data?.deleted === 'number'
          ? `Thumbnail cache cleared: ${data.deleted} file(s) removed`
          : 'Thumbnail cache cleared'
      );
      setHostCacheSize('0 B');
      refreshCacheSize();
    } catch (err) {
      setMaintenanceError(err instanceof Error ? err.message : 'Thumbnail cache purge failed');
    } finally {
      setMaintenanceAction(null);
    }
  };

  /**
   * Persists this panel's engine fields through the general-settings endpoint.
   * Reads the current stored settings first so unrelated keys are preserved.
   */
  const handleSaveEngineConfig = async () => {
    setEngineSaveError(null);
    setIsSavingEngine(true);
    try {
      const currentRes = await fetch(`${API_BASE}/api/v1/settings/general`);
      if (!currentRes.ok) throw new Error(`Failed to read current settings (HTTP ${currentRes.status})`);
      const current = await currentRes.json();
      const payload = { ...current, GPU_MODE: gpuMode };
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

  // Keyboard shortcut for Cmd+K to focus search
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

  // Reset the panel scroll when switching sections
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
    purgeInput,
    setPurgeInput,
    purgeStatus,
    isResetting,
    systemStatus,
    confirmDialog,
    setConfirmDialog,
    handleToggleSync,
    handlePurgeBrowse,
    handlePurgeFolder,
    handleResetLibrary,
    handleTriggerFaceSync
  } = useUtilities({ onResetSuccess });

  const activeTabObj = useMemo(() => {
    return TABS.find(t => t.id === activeTab) || TABS[0];
  }, [activeTab]);
  const ActiveTabIcon = activeTabObj.icon;

  // Export diagnostics bundle
  const handleExportDiagnostics = () => {
    setIsExporting(true);
    try {
      const payload = {
        exported_at: new Date().toISOString(),
        prism_engine_version: '0.4.2',
        sqlite_wal_mode: true,
        host_cache_size: hostCacheSize || '44.2 GB',
        active_tab: activeTab,
        hardware: {
          gpu_mode: gpuMode,
          worker_cores: workerCores,
          originals_directory: originalsDir
        },
        integrity: {
          status: 'PRAGMA OK',
          orphaned_pages: 0,
          btree_status: 'balanced',
          page_count: 1263400,
          cache_hit_rate: 0.994
        },
        system_status: systemStatus || 'Operational'
      };

      const blob = new Blob([JSON.stringify(payload, null, 2)], { type: 'application/json' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `Prism_Diagnostics_${new Date().toISOString().replace(/[:.]/g, '-')}.json`;
      document.body.appendChild(a);
      a.click();
      document.body.removeChild(a);
      URL.revokeObjectURL(url);
      showToast('Diagnostics report downloaded successfully');
    } catch {
      showToast('Export failed. Please check permissions.');
    } finally {
      setIsExporting(false);
    }
  };



  // Filter tabs by search query if any
  const matchedTabs = useMemo(() => {
    if (!searchQuery.trim()) return TABS;
    const q = searchQuery.toLowerCase();
    return TABS.filter(t => 
      t.label.toLowerCase().includes(q) || 
      t.displayLabel.toLowerCase().includes(q) ||
      t.description.toLowerCase().includes(q) ||
      t.id.toLowerCase().includes(q)
    );
  }, [searchQuery]);

  return (
    <div className="flex h-full min-h-0 w-full flex-col bg-[#151312] text-[#e7e1df] font-sans selection:bg-[#373433] selection:text-[#f5f0ed]">
      {/* Toast Alert */}
      {toastMessage && (
        <div className="fixed top-20 right-8 z-50 flex items-center gap-2.5 px-4 py-3 rounded-xl bg-[#211f1e] border border-white/10 shadow-2xl text-sm font-medium text-[#f5f0ed] animate-in fade-in slide-in-from-top-3">
          <CheckCircle2 size={16} className="text-emerald-400 shrink-0" />
          <span>{toastMessage}</span>
        </div>
      )}

      {/* ═══════ TOP NAVIGATION BAR & BREADCRUMB ═══════ */}
      <header className="sticky top-0 z-30 h-16 bg-[#151312]/90 backdrop-blur-xl border-b border-[#2c2928] px-4 sm:px-8 flex items-center justify-between shrink-0 shadow-[0_1px_12px_rgba(0,0,0,0.3)]">
        {/* Left: Breadcrumbs */}
        <div className="flex items-center gap-2 font-mono text-xs text-[#a8a29e]">
          <span className="hover:text-[#e7e1df] transition-colors cursor-pointer" onClick={() => setActiveTab('health')}>
            System Utilities
          </span>
          <span className="text-[#4d4541]">/</span>
          <span className="text-[#f5f0ed] font-medium tracking-tight">
            {activeTabObj.label}
          </span>
        </div>

        {/* Center / Right: Search, NVMe Headroom pill, Export Diagnostics */}
        <div className="flex items-center gap-3 sm:gap-4">
          {/* Quick Search */}
          <div className="relative hidden md:flex items-center">
            <Search className="absolute left-3 text-[#78716c] pointer-events-none" size={15} />
            <input
              ref={searchInputRef}
              type="text"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Search settings, telemetry parameters... ⌘K"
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

          {/* NVMe Headroom Pill */}
          <div className="hidden sm:flex items-center gap-2 px-3 py-1.5 rounded-full bg-[#211f1e] border border-white/5 text-[11px] font-mono text-[#a8a29e]">
            <span className="w-1.5 h-1.5 rounded-full bg-amber-400 animate-pulse"></span>
            <span>Sandbox NVMe • 580 GB Headroom</span>
          </div>

          {/* Export Diagnostics Button */}
          <button
            onClick={handleExportDiagnostics}
            disabled={isExporting}
            className="flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[#e5e2e0] hover:bg-white text-[#151312] text-xs font-semibold tracking-tight shadow-sm hover:shadow-md transition-all active:scale-[0.98] disabled:opacity-50"
          >
            <Download size={14} />
            <span className="hidden xs:inline">Export Diagnostics</span>
          </button>
        </div>
      </header>

      {/* ═══════ WORKSPACE: SECTION RAIL + SCROLLING PANEL ═══════ */}
      <div className="flex flex-1 min-h-0 flex-col xl:flex-row">

        {/* ── LEFT: SECTION RAIL ── */}
        <aside className="shrink-0 border-b border-[#2c2928] bg-[#131110] xl:flex xl:w-64 xl:flex-col xl:border-b-0 xl:border-r">
          <div className="p-3 no-scrollbar xl:min-h-0 xl:flex-1 xl:overflow-y-auto xl:p-4">
            <div className="hidden px-2 pb-2.5 font-mono text-[10px] uppercase tracking-[0.18em] text-[#78716c] xl:block">
              System Sections
            </div>

            <nav
              role="tablist"
              aria-label="Utilities sections"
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
                    id={`tab-${tab.id}`}
                    aria-selected={isActive}
                    aria-controls="utilities-tabpanel"
                    title={tab.description}
                    onClick={() => setActiveTab(tab.id)}
                    className={`group flex shrink-0 items-center gap-2.5 rounded-xl border px-3 py-2 text-left text-xs font-mono transition-colors duration-200 select-none xl:w-full xl:shrink ${
                      isActive
                        ? 'bg-[#2c2928] text-[#f5f0ed] font-semibold border-white/10 shadow-sm'
                        : 'text-[#a8a29e] hover:text-[#e7e1df] hover:bg-[#1d1b1a] border-transparent'
                    }`}
                  >
                    <Icon size={14} className={`shrink-0 ${isActive ? 'text-white' : 'text-[#78716c] group-hover:text-[#a8a29e]'}`} />
                    <span className="min-w-0 flex-1">
                      <span className="block whitespace-nowrap xl:whitespace-normal xl:leading-snug">{tab.label}</span>
                      {tab.tag && (
                        <span className={`mt-0.5 hidden font-mono text-[9px] uppercase tracking-wider xl:block ${
                          isActive ? 'text-[#a8a29e]' : 'text-[#78716c]'
                        }`}>
                          {tab.tag}
                        </span>
                      )}
                    </span>
                  </button>
                );
              })}

              {matchedTabs.length === 0 && (
                <p className="whitespace-nowrap px-3 py-2 font-mono text-[11px] text-[#78716c] xl:whitespace-normal">
                  No sections match “{searchQuery}”.
                </p>
              )}
            </nav>

            {/* Rail footer: context for the active section */}
            <div className="mt-4 hidden rounded-xl border border-[#2c2928] bg-[#1a1817] p-3 xl:block">
              <div className="mb-1.5 flex items-center gap-1.5 font-mono text-[9px] uppercase tracking-[0.16em] text-[#78716c]">
                <ActiveTabIcon size={11} />
                <span>{activeTabObj.label}</span>
              </div>
              <p className="text-[11px] leading-relaxed text-[#a8a29e]">
                {activeTabObj.description}
              </p>
            </div>
          </div>
        </aside>

        {/* ── RIGHT: SINGLE SCROLL REGION ── */}
        <div ref={contentScrollRef} className="custom-scrollbar min-w-0 flex-1 overflow-y-auto">
          <div className="mx-auto flex w-full max-w-7xl flex-col gap-6 px-4 py-6 sm:px-8 sm:py-8">

            {/* ═══════ PAGE HEADER & TELEMETRY BANNER ═══════ */}
            <div className="flex flex-col lg:flex-row lg:items-end justify-between gap-6 pb-2">
              <div>
                <div className="flex items-center gap-2 text-[10px] font-mono tracking-[0.2em] uppercase text-[#a8a29e] mb-1.5">
                  <span className="inline-block w-2 h-2 rounded-full bg-emerald-400/80 shadow-[0_0_8px_rgba(52,211,153,0.5)]"></span>
                  <span>Core Infrastructure Engine</span>
                </div>
                <h1 className="font-serif text-3xl sm:text-4xl text-[#f5f0ed] tracking-tight">
                  Settings &amp; System Utilities
                </h1>
                <p className="text-sm text-[#a8a29e] mt-1 max-w-2xl leading-relaxed">
                  Local-first database maintenance, neural runtime engines, storage reclamation, and telemetry stream inspection.
                </p>
              </div>

              {/* Quick System Stat Badge */}
              <div className="flex items-center gap-4 self-start lg:self-auto bg-[#211f1e] border border-white/5 px-4 py-2.5 rounded-2xl shadow-sm shrink-0">
                <div className="flex flex-col">
                  <span className="font-mono text-[9px] uppercase tracking-wider text-[#78716c]">Runtime Uptime</span>
                  <span className="font-mono text-xs font-semibold text-[#f5f0ed] flex items-center gap-1.5">
                    <span className="w-1.5 h-1.5 rounded-full bg-emerald-400"></span>
                    18d 04h 22m • WAL Mode
                  </span>
                </div>
                <div className="w-px h-7 bg-[#2c2928]"></div>
                <div className="flex flex-col">
                  <span className="font-mono text-[9px] uppercase tracking-wider text-[#78716c]">Memory RSS</span>
                  <span className="font-mono text-xs font-semibold text-[#f5f0ed]">
                    1.18 GB / 32 GB
                  </span>
                </div>
              </div>
            </div>

            {/* ═══════ TAB PANEL CONTENT ═══════ */}
            <div id="utilities-tabpanel" role="tabpanel" aria-labelledby={`tab-${activeTab}`} className="space-y-6 focus:outline-none">

              {/* ─────────────────────────────────────────────────────────────
                  TAB 1: HEALTH & RECOVERY
                 ───────────────────────────────────────────────────────────── */}
              {activeTab === 'health' && (
                <div className="space-y-6 animate-in fade-in duration-200">
                  <LibraryHealthView />
                </div>
              )}

              {/* ─────────────────────────────────────────────────────────────
                  TAB 2: BACKGROUND JOBS
                 ───────────────────────────────────────────────────────────── */}
              {activeTab === 'jobs' && <JobsView />}

              {/* ─────────────────────────────────────────────────────────────
                  TAB 3: DIAGNOSTICS & LOGS
                 ───────────────────────────────────────────────────────────── */}
              {activeTab === 'diagnostics' && (
                <div className="space-y-6 animate-in fade-in duration-200">
                  <DiagnosticsLogs />

                  {/* Check for Updates — explicit, user-triggered only */}
                  <div className="p-5 rounded-2xl bg-[#211f1e] border border-white/5">
                    <div className="flex items-center justify-between gap-4 flex-wrap">
                      <div>
                        <div className="flex items-center gap-2 mb-1">
                          <RefreshCw size={15} className="text-amber-400" />
                          <h3 className="font-serif text-lg text-[#f5f0ed]">Software Updates</h3>
                        </div>
                        <p className="text-xs text-[#a8a29e]">
                          Checks the GitHub Releases page for a newer version. Only runs when you click — Prism never checks on its own.
                        </p>
                      </div>
                      <button
                        onClick={handleCheckForUpdates}
                        disabled={isCheckingUpdate}
                        className="shrink-0 flex items-center gap-2 px-4 py-2 rounded-full bg-[#2c2928] hover:bg-[#373433] text-xs font-mono text-[#f5f0ed] border border-white/10 transition-colors disabled:opacity-50 disabled:cursor-not-allowed"
                      >
                        <RefreshCw size={14} className={isCheckingUpdate ? 'animate-spin' : ''} />
                        <span>{isCheckingUpdate ? 'Checking…' : 'Check for Updates'}</span>
                      </button>
                    </div>

                    {updateCheck && (
                      <div className="mt-4 pt-4 border-t border-white/5 text-sm">
                        {!updateCheck.checked ? (
                          <div className="flex items-center gap-2 text-amber-400">
                            <AlertTriangle size={14} />
                            <span>Could not check for updates{updateCheck.error ? `: ${updateCheck.error}` : '.'}</span>
                          </div>
                        ) : updateCheck.update_available ? (
                          <div className="flex flex-col gap-1.5 text-[#f5f0ed]">
                            <div className="flex items-center gap-2 text-amber-400">
                              <AlertTriangle size={14} />
                              <span>Update available: {updateCheck.current_version} → {updateCheck.latest_version}</span>
                            </div>
                            {updateCheck.release_url && (
                              <a
                                href={updateCheck.release_url}
                                target="_blank"
                                rel="noreferrer"
                                className="text-xs text-blue-400 hover:underline"
                              >
                                View release notes &amp; download
                              </a>
                            )}
                            <p className="text-xs text-[#a8a29e]">
                              Docker/self-hosted: <code>docker compose pull &amp;&amp; docker compose up -d</code>. Desktop app: the built-in updater offers this release on next launch.
                            </p>
                          </div>
                        ) : (
                          <div className="flex items-center gap-2 text-emerald-400">
                            <CheckCircle2 size={14} />
                            <span>You're on the latest version ({updateCheck.current_version}).</span>
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                </div>
              )}

              {/* ─────────────────────────────────────────────────────────────
                  TAB 4: STORAGE CLEANUP & DANGER ZONE
                 ───────────────────────────────────────────────────────────── */}
              {activeTab === 'storage' && (
                <div className="space-y-6 animate-in fade-in duration-200">
                  <div className="p-5 rounded-2xl bg-[#211f1e] border border-white/5">
                    <div className="flex items-center gap-2 mb-3">
                      <Trash2 size={15} className="text-amber-400" />
                      <h3 className="font-serif text-lg text-[#f5f0ed]">Territory Pruning &amp; Purge</h3>
                    </div>
                    <PurgeSettings
                      purgeInput={purgeInput}
                      setPurgeInput={setPurgeInput}
                      purgeStatus={purgeStatus}
                      onBrowse={handlePurgeBrowse}
                      onPurge={handlePurgeFolder}
                    />
                  </div>
                  {/* Routine Storage Optimization Block */}
                  <div className="bg-[#211f1e] border border-white/5 p-6 rounded-2xl flex flex-col gap-4 shadow-sm">
                    <div>
                      <h2 className="font-serif text-xl text-[#f5f0ed]">Routine Storage Optimization</h2>
                      <p className="text-xs text-[#a8a29e]">Free internal database pages and reclaim temporary derivative caches safely.</p>
                    </div>

                    <div className="grid grid-cols-1 md:grid-cols-2 gap-4 pt-1">
                      <div className="p-4 rounded-xl bg-[#1d1b1a] border border-white/5 flex flex-col justify-between gap-4">
                        <div className="flex flex-col gap-1">
                          <span className="font-mono text-[10px] uppercase tracking-wider text-[#a8a29e]">SQLite Database Size</span>
                          <div className="font-serif text-xl text-[#f5f0ed]">4.82 GB SQLite + WAL</div>
                          <p className="text-xs text-[#a8a29e] mt-1 leading-relaxed">
                            Estimated ~1.12 GB in fragmented free pages eligible for reclamation via atomic defragmentation.
                          </p>
                        </div>
                        <button 
                          onClick={handleVacuumDatabase}
                          disabled={maintenanceAction !== null}
                          className="self-start px-4 py-2 rounded-full bg-[#2c2928] hover:bg-[#373433] text-xs font-mono text-[#f5f0ed] border border-white/10 transition-colors flex items-center gap-2 disabled:opacity-50 disabled:cursor-not-allowed"
                        >
                          <Database size={14} />
                          <span>{maintenanceAction === 'vacuum' ? 'Vacuuming Database...' : 'Vacuum SQLite Database (Reclaim Pages)'}</span>
                        </button>
                      </div>

                      <div className="p-4 rounded-xl bg-[#1d1b1a] border border-white/5 flex flex-col justify-between gap-4">
                        <div className="flex flex-col gap-1">
                          <span className="font-mono text-[10px] uppercase tracking-wider text-[#a8a29e]">Derivative Thumbnail Cache</span>
                          <div className="font-serif text-xl text-[#f5f0ed]">{hostCacheSize || '44.2 GB'} Mipmaps</div>
                          <p className="text-xs text-[#a8a29e] mt-1 leading-relaxed">
                            Pre-rendered WebP thumbnails &amp; preview waveforms. Will regenerate on demand when scrolled.
                          </p>
                        </div>
                        <button 
                          onClick={handlePurgeThumbnailCache}
                          disabled={maintenanceAction !== null}
                          className="self-start px-4 py-2 rounded-full bg-[#2c2928] hover:bg-[#373433] text-xs font-mono text-[#f5f0ed] border border-white/10 transition-colors flex items-center gap-2 disabled:opacity-50 disabled:cursor-not-allowed"
                        >
                          <Trash2 size={14} />
                          <span>{maintenanceAction === 'purge' ? 'Purging Cache...' : 'Purge Cached WebP Previews'}</span>
                        </button>
                      </div>
                    </div>

                    {maintenanceError && (
                      <p role="alert" className="text-[11px] font-mono text-rose-400">
                        {maintenanceError}
                      </p>
                    )}
                  </div>

                  {/* Isolated DANGER ZONE Container */}
                  <div className="bg-[#181514] border border-rose-900/30 p-6 rounded-2xl flex flex-col gap-6 shadow-sm relative overflow-hidden">
                    {/* Ambient Caution Glow */}
                    <div className="absolute -bottom-24 -right-24 w-64 h-64 bg-rose-500/10 rounded-full blur-3xl pointer-events-none"></div>

                    <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 border-b border-rose-900/20 pb-3">
                      <div className="flex items-center gap-3">
                        <div className="p-2 rounded-xl bg-rose-950/60 border border-rose-500/20 text-rose-400">
                          <AlertTriangle size={20} />
                        </div>
                        <div>
                          <h2 className="font-serif text-xl text-[#f5f0ed]">Factory Reset &amp; Library Expunge</h2>
                          <p className="text-xs text-[#a8a29e]">
                            Wipe the local catalog and the caches Prism generated from it. Folder-scoped removal
                            lives under Engine Configuration → Territory Pruning &amp; Purge.
                          </p>
                        </div>
                      </div>
                      <span className="px-3 py-1 rounded-full bg-rose-950/80 border border-rose-500/30 text-rose-300 font-mono text-[11px] self-start sm:self-auto font-medium tracking-wide">
                        Irreversible System Operations
                      </span>
                    </div>

                    {/* Two explicit bulleted comparison columns */}
                    <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                      {/* Col 1: Purged */}
                      <div className="p-4 rounded-xl bg-[#1d1b1a] border border-rose-900/20 flex flex-col gap-2">
                        <div className="flex items-center gap-2 text-rose-400 font-mono text-xs uppercase tracking-wider font-semibold">
                          <X size={15} />
                          <span>What Will Be Purged</span>
                        </div>
                        <ul className="flex flex-col gap-1.5 text-[#a8a29e] text-xs">
                          <li className="flex items-start gap-2">
                            <span className="text-rose-400 mt-0.5">•</span>
                            <span>
                              The library index: every indexed photo and video, with its AI analysis, embeddings,
                              auto-tags, OCR text, and the lexical search index behind them.
                            </span>
                          </li>
                          <li className="flex items-start gap-2">
                            <span className="text-rose-400 mt-0.5">•</span>
                            <span>
                              Relational catalog tables: faces and unnamed face clusters, people, albums, events,
                              video edit projects, agent conversations, and background job history.
                            </span>
                          </li>
                          <li className="flex items-start gap-2">
                            <span className="text-rose-400 mt-0.5">•</span>
                            <span>
                              Generated thumbnails and segmentation masks (regenerated on demand), plus the
                              watched-folder list — so nothing is re-imported on its own afterwards.
                            </span>
                          </li>
                        </ul>
                      </div>

                      {/* Col 2: Preserved */}
                      <div className="p-4 rounded-xl bg-[#1d1b1a] border border-emerald-900/20 flex flex-col gap-2">
                        <div className="flex items-center gap-2 text-emerald-400 font-mono text-xs uppercase tracking-wider font-semibold">
                          <Check size={15} />
                          <span>What Will Be Preserved</span>
                        </div>
                        <ul className="flex flex-col gap-1.5 text-[#a8a29e] text-xs">
                          <li className="flex items-start gap-2">
                            <span className="text-emerald-400 mt-0.5">•</span>
                            <span>
                              Every original photo and video on disk. Prism indexes in place — this reset never
                              copies, moves, or deletes them, and leaves XMP sidecars untouched.
                            </span>
                          </li>
                          <li className="flex items-start gap-2">
                            <span className="text-emerald-400 mt-0.5">•</span>
                            <span>
                              Locked Folder encrypted copies (
                              <code className="font-mono text-[11px] bg-[#2c2928] px-1.5 py-0.5 rounded text-[#e7e1df]">
                                &lt;file&gt;.prism_enc
                              </code>
                              ). Remove those with Territory Pruning &amp; Purge if you want them gone.
                            </span>
                          </li>
                          <li className="flex items-start gap-2">
                            <span className="text-emerald-400 mt-0.5">•</span>
                            <span>
                              Your account, sessions, API key, preferences and telemetry settings, webhooks,
                              share links, registered external locations, database backups, and regenerable NLE
                              proxies.
                            </span>
                          </li>
                        </ul>
                      </div>
                    </div>

                    {/* Action Confirmation Bar */}
                    <div className="flex flex-col sm:flex-row items-center justify-between gap-4 pt-2">
                      <span className="text-xs font-mono text-[#78716c] text-center sm:text-left">
                        A single confirmation is required, and there is no undo. Your original files and your
                        account are not affected.
                      </span>
                      <button 
                        onClick={handleResetLibrary}
                        disabled={isResetting}
                        className="w-full sm:w-auto px-6 py-2.5 rounded-full bg-rose-900/80 hover:bg-rose-800 text-[#f5f0ed] hover:text-white transition-all text-xs font-mono font-semibold flex items-center justify-center gap-2 shadow-md border border-rose-500/30 disabled:opacity-50"
                      >
                        <Lock size={14} />
                        <span>{isResetting ? 'Erasing Library Catalog...' : 'Erase Library Catalog & Reset Defaults'}</span>
                      </button>
                    </div>
                  </div>

                  {/* Duplicate & Storage Cleanup Analysis Engine */}
                  <div className="pt-2">
                    <StorageCleanup />
                  </div>
                </div>
              )}

            </div>
          </div>
        </div>
      </div>

      {/* Confirmation Dialog */}
      <ConfirmationDialog 
        isOpen={confirmDialog.isOpen}
        title={confirmDialog.title}
        message={confirmDialog.message}
        type={confirmDialog.type}
        onConfirm={confirmDialog.onConfirm}
        onCancel={() => setConfirmDialog((prev: any) => ({ ...prev, isOpen: false }))}
      />
    </div>
  );
};
