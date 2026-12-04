import React from 'react';
import { ListChecks, RefreshCw, ArrowRight, AlertTriangle } from 'lucide-react';
import type { ViewMode } from '@/types';
import { DashboardMetrics } from './DashboardMetrics';
import { StorageDistributionCard } from './StorageDistributionCard';
import { ThroughputTrendCard } from './ThroughputTrendCard';
import { PipelineStagesCard } from './PipelineStagesCard';
import { SystemResourceCard } from './SystemResourceCard';
import { useDashboardStats } from './useDashboardStats';

interface DashboardViewProps {
  onNavigate?: (view: ViewMode) => void;
}

export const DashboardView: React.FC<DashboardViewProps> = ({ onNavigate }) => {
  const {
    photoStats,
    libraryHealth,
    pipelineStatus,
    hardwareProfile,
    watcherStatus,
    isLoading,
    error,
    lastUpdated,
    refresh,
  } = useDashboardStats(8000);

  const hardware = pipelineStatus?.hardware ?? null;
  const queue = pipelineStatus?.queue;

  const originalsBytes = libraryHealth?.storage.originals_bytes ?? 0;
  const dbBytes = libraryHealth?.storage.database_bytes ?? 0;
  const thumbBytes = libraryHealth?.storage.thumbnails_bytes ?? 0;
  const modelBytes = libraryHealth?.storage.models_bytes ?? 0;
  const proxiesBytes = libraryHealth?.storage.proxies_bytes ?? 0;

  const gpuAvailable = hardwareProfile?.profile?.gpu_name != null;
  const gpuDevice =
    hardwareProfile?.profile?.gpu_name ||
    (hardwareProfile?.profile?.backend
      ? `${hardwareProfile.profile.backend.toUpperCase()} Engine`
      : null);

  const workerStatus = !pipelineStatus
    ? { label: 'Awaiting telemetry', dot: 'bg-[#78716c]', text: 'text-[#a8a29e]' }
    : pipelineStatus.paused
      ? { label: 'Worker paused', dot: 'bg-amber-400', text: 'text-amber-300' }
      : pipelineStatus.is_processing
        ? {
            label: `${queue?.processing ?? 0} active · ${queue?.pending ?? 0} queued`,
            dot: 'bg-blue-400 animate-pulse',
            text: 'text-blue-300',
          }
        : (queue?.pending ?? 0) > 0
          ? { label: `${queue?.pending ?? 0} queued`, dot: 'bg-blue-400', text: 'text-blue-300' }
          : { label: 'Workers idle', dot: 'bg-emerald-400', text: 'text-emerald-300' };

  return (
    <div className="relative min-h-screen bg-[#151312] text-[#e7e1df] p-4 sm:p-8 flex-1 overflow-x-hidden select-none">
      {/* Diffuse background lighting */}
      <div className="absolute -top-32 left-1/4 w-[36rem] h-[36rem] rounded-full bg-[#2c2928]/35 blur-[130px] pointer-events-none" />
      <div className="absolute top-1/3 -right-24 w-[32rem] h-[32rem] rounded-full bg-[#373433]/25 blur-[140px] pointer-events-none" />

      <div className="max-w-7xl mx-auto space-y-6 relative z-10">
        {/* Header */}
        <div className="flex flex-col lg:flex-row lg:items-center justify-between gap-5 pb-5 border-b border-[#211f1e]">
          <div>
            <div className="flex items-center gap-2 mb-1">
              <span className="font-mono text-[10px] uppercase tracking-widest text-[#998f8a]">
                Library Overview • Health &amp; Indexing
              </span>
            </div>
            <div className="flex flex-wrap items-center gap-3">
              <h1 className="font-serif text-3xl sm:text-4xl text-[#f5f0ed] tracking-tight">
                Dashboard
              </h1>
              <div className="flex items-center gap-1.5 px-3 py-1 rounded-full bg-[#1d1b1a] border border-white/5">
                <span className={`w-2 h-2 rounded-full ${workerStatus.dot}`} />
                <span className={`font-mono text-[11px] ${workerStatus.text}`}>
                  {workerStatus.label}
                </span>
              </div>
            </div>
            <p className="text-xs text-[#a8a29e] mt-1 font-light max-w-2xl leading-relaxed">
              Library size, analyzer coverage, storage composition, import intake, and hardware headroom.
            </p>
          </div>

          <div className="flex items-center gap-2.5 flex-wrap">
            <span className="font-mono text-[11px] text-[#998f8a] bg-[#1d1b1a] px-3 py-1.5 rounded-xl border border-white/5">
              {lastUpdated ? `Updated ${lastUpdated.toLocaleTimeString()}` : 'Loading telemetry'}
            </span>

            <button
              type="button"
              onClick={() => onNavigate?.('utilities')}
              className="flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-[#1d1b1a] hover:bg-[#2c2928] text-[#a8a29e] hover:text-[#f5f0ed] border border-white/5 text-xs font-mono transition-all"
              title="Open Settings & Utilities (job queue lives under the Jobs tab)"
            >
              <ListChecks size={14} />
              <span>Open Utilities</span>
              <ArrowRight size={13} />
            </button>

            <button
              type="button"
              onClick={refresh}
              className={`p-2 rounded-xl bg-[#1d1b1a] hover:bg-[#2c2928] text-[#a8a29e] hover:text-[#f5f0ed] border border-white/5 transition-all ${
                isLoading ? 'animate-spin text-white' : ''
              }`}
              title="Refresh dashboard"
            >
              <RefreshCw size={15} />
            </button>
          </div>
        </div>

        {error && (
          <div className="flex items-center gap-2.5 px-4 py-3 rounded-2xl bg-amber-500/10 border border-amber-500/20 text-amber-300 text-xs font-mono">
            <AlertTriangle size={15} className="shrink-0" />
            <span>{error}</span>
          </div>
        )}

        {/* KPIs */}
        <DashboardMetrics
          photoStats={photoStats}
          libraryHealth={libraryHealth}
          watcherStatus={watcherStatus}
          pipelineStatus={pipelineStatus}
          nowMs={lastUpdated?.getTime() ?? 0}
        />

        {/* Storage composition + telemetry trend */}
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-6">
          <div className="lg:col-span-5 flex flex-col">
            <StorageDistributionCard
              databaseSizeBytes={dbBytes}
              thumbnailCacheSizeBytes={thumbBytes}
              modelsDirSizeBytes={modelBytes}
              originalSizeBytes={originalsBytes}
              proxiesSizeBytes={proxiesBytes}
              totalDiskFreeBytes={hardware?.disk_free_bytes}
            />
          </div>
          <div className="lg:col-span-7 flex flex-col">
            <ThroughputTrendCard />
          </div>
        </div>

        {/* Indexing coverage + hardware */}
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-6">
          <div className="lg:col-span-7">
            <PipelineStagesCard status={pipelineStatus} />
          </div>
          <div className="lg:col-span-5">
            <SystemResourceCard
              hardware={hardware}
              gpuAvailable={gpuAvailable}
              gpuDevice={gpuDevice}
              inferenceSlot={hardwareProfile?.inference_slot}
            />
          </div>
        </div>
      </div>
    </div>
  );
};

export default DashboardView;
