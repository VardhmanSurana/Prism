import React, { ReactNode } from 'react';
import {
  Image,
  Layers,
  Archive,
  ShieldCheck,
  FolderInput,
  AlertTriangle,
} from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import type {
  BackgroundJobsStatus,
  LibraryHealth,
  PhotoStats,
  StageProgress,
  WatcherStatus,
} from './useDashboardStats';
import { formatStorageBytes } from './StorageDistributionCard';

interface DashboardMetricsProps {
  photoStats: PhotoStats | null;
  libraryHealth: LibraryHealth | null;
  watcherStatus: WatcherStatus | null;
  pipelineStatus: BackgroundJobsStatus | null;
  /** Timestamp of the latest successful poll; keeps age labels pure per render. */
  nowMs: number;
}

const DAY_MS = 24 * 60 * 60 * 1000;

/**
 * formatAge - Short relative age for scan/backup timestamps.
 * Returns null when either timestamp is missing.
 */
function formatAge(timestampMs: number, nowMs: number): string | null {
  if (!timestampMs || !nowMs) return null;
  const seconds = Math.max(0, Math.floor((nowMs - timestampMs) / 1000));
  if (seconds < 60) return `${seconds}s ago`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ago`;
  return `${Math.floor(hours / 24)}d ago`;
}

interface CardShellProps {
  label: string;
  icon: LucideIcon;
  iconClass: string;
  children: ReactNode;
}

const CardShell: React.FC<CardShellProps> = ({ label, icon: Icon, iconClass, children }) => (
  <div className="bg-[#151312] border border-[#211f1e] hover:border-white/10 p-5 rounded-2xl transition-all shadow-lg relative overflow-hidden group">
    <div className="flex items-center justify-between mb-3">
      <span className="font-mono text-[10px] uppercase tracking-wider text-[#998f8a]">
        {label}
      </span>
      <div className={`w-8 h-8 rounded-full bg-[#211f1e] border border-white/5 flex items-center justify-center ${iconClass} group-hover:scale-105 transition-transform`}>
        <Icon size={15} />
      </div>
    </div>
    {children}
  </div>
);

const CardFooter: React.FC<{ left: ReactNode; right: ReactNode }> = ({ left, right }) => (
  <div className="text-[11px] text-[#78716c] font-mono flex items-center justify-between gap-2 border-t border-white/[0.04] pt-2.5 mt-2">
    <span className="truncate">{left}</span>
    <span className="shrink-0">{right}</span>
  </div>
);

export const DashboardMetrics: React.FC<DashboardMetricsProps> = ({
  photoStats,
  libraryHealth,
  watcherStatus,
  pipelineStatus,
  nowMs,
}) => {
  const totalPhotos = photoStats?.total_photos ?? 0;
  const totalVideos = photoStats?.total_videos ?? 0;
  const totalMedia = totalPhotos + totalVideos;

  // Coverage is the mean of the automatic analyzers the backend reports.
  // AI captions are opt-in/on-demand, so counting them would make a healthy
  // library look permanently incomplete.
  const stageEntries: StageProgress[] = [
    pipelineStatus?.thumbnail,
    pipelineStatus?.clip,
    pipelineStatus?.face,
    pipelineStatus?.ocr,
  ].filter((stage): stage is StageProgress => !!stage && stage.total > 0);
  const coveragePct = stageEntries.length
    ? Math.round(stageEntries.reduce((sum, stage) => sum + stage.progress, 0) / stageEntries.length)
    : null;

  const trashCount = photoStats?.trash_count ?? null;
  const lockedCount = photoStats?.locked_count ?? null;
  const missingCount = libraryHealth?.missing_count ?? null;

  const hasHealth = libraryHealth !== null;
  const integrityOk =
    !!libraryHealth &&
    libraryHealth.integrity_status.toLowerCase() === 'ok' &&
    libraryHealth.is_healthy;

  const backup = libraryHealth?.last_backup ?? null;
  const backupTimestamp = backup?.created_at ? new Date(backup.created_at).getTime() : null;
  const backupAgeMs =
    backupTimestamp !== null && nowMs > 0 ? nowMs - backupTimestamp : null;
  const backupDays = backupAgeMs !== null ? backupAgeMs / DAY_MS : null;
  const backupOverdue = backupDays === null || backupDays > 7;
  const backupDegraded = !!backup && backup.integrity_status.toLowerCase() !== 'ok';

  const scanAge = watcherStatus ? formatAge(watcherStatus.last_scan_finished_ms, nowMs) : null;
  const scanStartedAge = watcherStatus ? formatAge(watcherStatus.last_scan_started_ms, nowMs) : null;
  const scanHasRun = !!watcherStatus && watcherStatus.last_scan_finished_ms > 0;
  const scanning = !!watcherStatus?.is_scanning;

  return (
    <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-5 gap-4">
      {/* 1. Library size */}
      <CardShell label="Total Media" icon={Image} iconClass="text-emerald-400">
        <div className="flex items-baseline gap-2 mb-1.5">
          <span className="font-serif text-3xl sm:text-4xl text-[#f5f0ed] tracking-tight">
            {photoStats ? totalMedia.toLocaleString() : '—'}
          </span>
          <span className="font-mono text-xs text-[#a8a29e]">
            {photoStats ? 'assets' : 'No data'}
          </span>
        </div>
        <CardFooter
          left={photoStats ? `${totalPhotos.toLocaleString()} photos` : 'Photo stats unavailable'}
          right={photoStats ? `${totalVideos.toLocaleString()} videos` : '—'}
        />
      </CardShell>

      {/* 2. Analyzer coverage */}
      <CardShell label="Indexing Coverage" icon={Layers} iconClass="text-sky-400">
        <div className="flex items-baseline gap-2 mb-1.5">
          <span className="font-serif text-3xl sm:text-4xl text-[#f5f0ed] tracking-tight">
            {coveragePct !== null ? `${coveragePct}%` : '—'}
          </span>
          <span className="font-mono text-xs text-[#a8a29e]">
            {coveragePct !== null ? 'avg. stage' : 'Not yet run'}
          </span>
        </div>
        <CardFooter
          left="Mean across analyzers"
          right={`${stageEntries.length}/4 reporting`}
        />
      </CardShell>

      {/* 3. Trash / locked / missing */}
      <CardShell label="Housekeeping" icon={Archive} iconClass="text-amber-400">
        <div className="flex items-baseline gap-2 mb-1.5">
          <span className="font-serif text-3xl sm:text-4xl text-[#f5f0ed] tracking-tight">
            {trashCount !== null ? trashCount.toLocaleString() : '—'}
          </span>
          <span className="font-mono text-xs text-[#a8a29e]">
            {trashCount !== null ? 'in trash' : 'No data'}
          </span>
        </div>
        <CardFooter
          left={lockedCount !== null ? `${lockedCount.toLocaleString()} locked` : 'Trash stats unavailable'}
          right={
            missingCount === null ? (
              '—'
            ) : missingCount > 0 ? (
              <span className="text-amber-400">{missingCount.toLocaleString()} missing</span>
            ) : (
              'No missing files'
            )
          }
        />
      </CardShell>

      {/* 4. Integrity + backup freshness */}
      <CardShell
        label="Integrity & Backup"
        icon={backupOverdue || backupDegraded || (hasHealth && !integrityOk) ? AlertTriangle : ShieldCheck}
        iconClass={!hasHealth ? 'text-[#78716c]' : integrityOk ? 'text-emerald-400' : 'text-amber-400'}
      >
        <div className="flex items-baseline gap-2 mb-1.5">
          <span
            className={`font-serif text-3xl sm:text-4xl tracking-tight ${
              !hasHealth ? 'text-[#78716c]' : integrityOk ? 'text-emerald-400' : 'text-amber-400'
            }`}
          >
            {hasHealth ? (integrityOk ? 'Intact' : 'Degraded') : 'Unavailable'}
          </span>
          <span className="font-mono text-xs text-[#a8a29e] ml-auto">
            {hasHealth ? `quick_check ${libraryHealth.integrity_status.toUpperCase()}` : 'No status'}
          </span>
        </div>
        <CardFooter
          left={
            backup ? (
              `Backup ${backupTimestamp !== null ? formatAge(backupTimestamp, nowMs) ?? 'unknown' : 'unknown'}`
            ) : (
              'No backup yet'
            )
          }
          right={
            backupOverdue || backupDegraded ? (
              <span className="text-amber-400">
                {backup
                  ? `${backupOverdue ? 'Overdue (>7d)' : backup.integrity_status.toUpperCase()} · ${formatStorageBytes(backup.size_bytes)}`
                  : 'Backup overdue'}
              </span>
            ) : (
              <span className="text-[#a8a29e]">
                {backup
                  ? `${formatStorageBytes(backup.size_bytes)} · ${backup.integrity_status.toUpperCase()}`
                  : ''}
              </span>
            )
          }
        />
      </CardShell>

      {/* 5. Watch-folder intake */}
      <CardShell label="Import Intake" icon={FolderInput} iconClass="text-violet-400">
        <div className="flex items-baseline gap-2 mb-1.5">
          <span className="font-serif text-3xl sm:text-4xl text-[#f5f0ed] tracking-tight">
            {!watcherStatus
              ? '—'
              : scanning
                ? 'Scanning'
                : scanHasRun
                  ? watcherStatus.last_scan_imported.toLocaleString()
                  : '—'}
          </span>
          <span className="font-mono text-xs text-[#a8a29e]">
            {!watcherStatus
              ? 'No data'
              : scanning
                ? 'in progress'
                : scanHasRun
                  ? 'imported'
                  : 'Not yet run'}
          </span>
        </div>
        <CardFooter
          left={
            scanning && !scanHasRun
              ? `Scan started ${scanStartedAge ?? 'just now'}`
              : scanHasRun
                ? `Last scan ${scanAge}`
                : watcherStatus
                  ? 'Watched folders idle'
                  : 'No watcher telemetry'
          }
          right={
            scanHasRun ? (
              <>
                {watcherStatus.last_scan_skipped.toLocaleString()} skipped
                {watcherStatus.last_scan_failed > 0 ? (
                  <span className="text-rose-400"> · {watcherStatus.last_scan_failed} failed</span>
                ) : (
                  ' · 0 failed'
                )}
              </>
            ) : (
              '—'
            )
          }
        />
      </CardShell>
    </div>
  );
};
