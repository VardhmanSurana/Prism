import React, { useEffect } from 'react';
import { useJobsStore } from '@/store/jobsStore';
import { Activity, AlertTriangle } from 'lucide-react';
import { TaskQueueCard } from './TaskQueueCard';

const POLL_INTERVAL_MS = 5000;

interface SummaryTileProps {
  label: string;
  value: number;
  tone: string;
}

const SummaryTile: React.FC<SummaryTileProps> = ({ label, value, tone }) => (
  <div className="bg-[#1d1b1a] border border-white/5 rounded-xl px-4 py-3">
    <div className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">{label}</div>
    <div className={`font-serif text-2xl mt-0.5 ${tone}`}>{value.toLocaleString()}</div>
  </div>
);

/**
 * JobsView - Dedicated operational surface for the background job queue.
 * The dashboard no longer owns the useJobsStore subscription or its polling.
 */
export const JobsView: React.FC = () => {
  const {
    jobs,
    counts,
    isWorkerPaused,
    isWorkerProcessing,
    error,
    fetchJobs,
    cancelJob,
    retryJob,
    pruneJobs,
  } = useJobsStore();

  useEffect(() => {
    void fetchJobs();
    const interval = setInterval(() => void fetchJobs(), POLL_INTERVAL_MS);
    return () => clearInterval(interval);
  }, [fetchJobs]);

  return (
    <div className="space-y-6 animate-in fade-in duration-200">
      <div className="bg-[#211f1e] border border-white/5 rounded-2xl p-6 flex flex-col gap-4 shadow-sm">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div>
            <div className="flex items-center gap-2">
              <span className="font-mono text-[10px] uppercase tracking-wider text-[#998f8a]">Operations</span>
              <span className="text-[#4d4541] text-[10px]">•</span>
              <h2 className="font-serif text-xl text-[#f5f0ed]">Background Jobs</h2>
            </div>
            <p className="text-xs text-[#a8a29e] mt-0.5">
              Active work, retries, and completed job history for importers and analyzers.
            </p>
          </div>
          <span
            className={`self-start px-3 py-1 rounded-full font-mono text-[10px] border ${
              isWorkerPaused
                ? 'bg-amber-500/10 text-amber-400 border-amber-500/20'
                : isWorkerProcessing
                  ? 'bg-blue-500/10 text-blue-400 border-blue-500/20'
                  : 'bg-emerald-500/10 text-emerald-400 border-emerald-500/20'
            }`}
          >
            {isWorkerPaused ? 'WORKER PAUSED' : isWorkerProcessing ? 'PROCESSING' : 'WORKER IDLE'}
          </span>
        </div>

        {error && (
          <div className="flex items-center gap-2 rounded-xl border border-rose-500/20 bg-rose-500/10 px-3 py-2 font-mono text-[11px] text-rose-400">
            <AlertTriangle size={14} className="shrink-0" />
            <span>{error}</span>
          </div>
        )}

        <div className="grid grid-cols-2 lg:grid-cols-4 gap-3">
          <SummaryTile label="Processing" value={counts.processing} tone="text-blue-400" />
          <SummaryTile label="Queued" value={counts.pending} tone="text-amber-400" />
          <SummaryTile label="Failed" value={counts.failed} tone={counts.failed > 0 ? 'text-rose-400' : 'text-[#f5f0ed]'} />
          <SummaryTile label="Completed" value={counts.completed} tone="text-emerald-400" />
        </div>

        <div className="flex items-center gap-1.5 font-mono text-[10px] text-[#78716c]">
          <Activity size={11} />
          <span>Live queue · refreshes every {POLL_INTERVAL_MS / 1000}s</span>
        </div>
      </div>

      <TaskQueueCard
        jobs={jobs}
        onCancelJob={cancelJob}
        onRetryJob={retryJob}
        onPruneJobs={pruneJobs}
      />
    </div>
  );
};
