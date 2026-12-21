import React from 'react';
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Info,
  PauseCircle,
  XCircle,
} from 'lucide-react';
import type { LiveStageKey, LiveStatus, NotificationType } from '@/store/notificationStore';

export const NOTIFICATION_STYLES: Record<
  NotificationType,
  { container: string; icon: string }
> = {
  success: {
    container: 'border-emerald-500/25 bg-emerald-500/10',
    icon: 'text-emerald-400',
  },
  warning: {
    container: 'border-amber-500/25 bg-amber-500/10',
    icon: 'text-amber-400',
  },
  error: {
    container: 'border-red-500/25 bg-red-500/10',
    icon: 'text-red-400',
  },
  info: {
    container: 'border-sky-500/25 bg-sky-500/10',
    icon: 'text-sky-400',
  },
};

const PAUSED_STAGE_LABELS: Record<string, string> = {
  siglip: 'Vision indexing',
  embedding: 'Vision indexing',
  embeddings: 'Vision indexing',
  face: 'Face detection',
  faces: 'Face detection',
  face_detection: 'Face detection',
  face_id: 'Face detection',
  ocr: 'Text extraction',
  ocr_bbox: 'Text extraction',
  rapid_ocr: 'Text extraction',
  vision: 'AI captioning',
  gemma: 'AI captioning',
  summary: 'AI captioning',
  florence2: 'AI captioning',
  caption: 'AI captioning',
  captions: 'AI captioning',
  thumbnail: 'Thumbnails',
  thumbnails: 'Thumbnails',
  thumbnail_backfill: 'Thumbnails',
};

export function pausedStageLabel(stage: string): string {
  return PAUSED_STAGE_LABELS[stage] ?? stage.replace(/_/g, ' ');
}

export const STAGE_BAR_COLORS: Record<LiveStageKey, string> = {
  thumbnail: 'bg-[#e5a93c]',
  vision: 'bg-indigo-400',
  face: 'bg-pink-400',
  ocr: 'bg-teal-400',
  caption: 'bg-violet-400',
};

export function NotificationTypeIcon({ type }: { type: NotificationType }) {
  const className = `h-3 w-3 ${NOTIFICATION_STYLES[type].icon}`;
  switch (type) {
    case 'success':
      return <CheckCircle2 className={className} aria-hidden="true" />;
    case 'warning':
      return <AlertTriangle className={className} aria-hidden="true" />;
    case 'error':
      return <XCircle className={className} aria-hidden="true" />;
    case 'info':
    default:
      return <Info className={className} aria-hidden="true" />;
  }
}

/**
 * liveStatusIsActive - True when the snapshot has anything worth showing: an
 * import scan, a paused worker, or a stage with progress.
 */
export function liveStatusIsActive(live: LiveStatus): boolean {
  return live.scanning || live.paused || live.stages.length > 0;
}

interface AttentionSummaryProps {
  live: LiveStatus;
  /** Extra classes for the surrounding box. */
  className?: string;
}

/**
 * AttentionSummary - What the background worker is doing right now: paused
 * reason, import scan, and per-stage progress bars. Shared by the header
 * popover and the Activity Center drawer so both tell the same story.
 */
export const AttentionSummary: React.FC<AttentionSummaryProps> = ({ live, className = '' }) => {
  return (
    <div className={className}>
      <div className="mb-2 flex items-center gap-1.5">
        <Activity
          size={12}
          className={liveStatusIsActive(live) ? 'text-emerald-400' : 'text-[#78716c]'}
          aria-hidden="true"
        />
        <span className="text-[10px] font-bold uppercase tracking-[0.18em] text-[#a8a29e]">
          Live
        </span>
      </div>

      {live.paused && (
        <div className="mb-2 flex items-start gap-2 rounded-lg border border-amber-500/20 bg-amber-500/5 px-2.5 py-2">
          <PauseCircle
            size={12}
            className="mt-0.5 shrink-0 text-amber-400"
            aria-hidden="true"
          />
          <div className="min-w-0 text-[10px] leading-relaxed text-[#a8a29e]">
            <span className="font-semibold text-amber-300">Paused</span>
            {live.pauseReason && <span> · {live.pauseReason}</span>}
            {live.pausedStages.length > 0 && (
              <div className="mt-0.5 text-[#78716c]">
                {live.pausedStages.map(pausedStageLabel).join(', ')}
              </div>
            )}
          </div>
        </div>
      )}

      <div className="space-y-2.5">
        {live.scanning && (
          <div className="space-y-1">
            <div className="flex items-center justify-between gap-2 text-[10px]">
              <span className="font-medium text-[#d6d3d1]">
                Importing &amp; Syncing Library
              </span>
              <span className="text-[#78716c]">Scanning…</span>
            </div>
            <div
              className="h-1 overflow-hidden rounded-full bg-[#292524]"
              role="progressbar"
              aria-label="Watched folder scan in progress"
              aria-valuetext="Scanning watched folders"
            >
              <div className="h-full w-1/3 animate-pulse rounded-full bg-emerald-400" />
            </div>
          </div>
        )}

        {live.stages.map((stage) => (
          <div key={stage.key} className="space-y-1">
            <div className="flex items-center justify-between gap-2 text-[10px]">
              <span className="truncate font-medium text-[#d6d3d1]">{stage.label}</span>
              <span className="shrink-0 font-mono text-[9px] text-[#78716c]">
                {stage.processed.toLocaleString()} / {stage.total.toLocaleString()}
                {stage.detail ? ` · ${stage.detail}` : ''}
              </span>
            </div>
            <div
              className="h-1 overflow-hidden rounded-full bg-[#292524]"
              role="progressbar"
              aria-label={`${stage.label} progress`}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(stage.progress)}
              aria-valuetext={`${stage.processed} of ${stage.total}${
                stage.detail ? `, ${stage.detail}` : ''
              }`}
            >
              <div
                className={`h-full rounded-full transition-[width] duration-500 ease-out ${
                  STAGE_BAR_COLORS[stage.key]
                }`}
                style={{ width: `${Math.max(2, stage.progress)}%` }}
              />
            </div>
          </div>
        ))}

        {!live.scanning && live.stages.length === 0 && !live.paused && (
          <p className="text-[11px] text-[#78716c]">Nothing is running right now.</p>
        )}
      </div>
    </div>
  );
};
