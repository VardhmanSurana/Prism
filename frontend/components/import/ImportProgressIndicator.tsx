import React, { useEffect, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { API_BASE } from '@/constants';
import type { ImportStatus } from '@/hooks/appState/useImportStatus';

interface ImportProgressIndicatorProps {
  status: ImportStatus;
}

interface QueueSnapshot {
  indexed: number;
  totalPhotos: number;
  pending: number;
  processing: number;
  failed: number;
}

/** How often the scheduler queue is polled while AI indexing is running. */
const QUEUE_POLL_MS = 4000;
/** Grace period before hiding once the queue drains. */
const QUEUE_HIDE_DELAY_MS = 5000;

/**
 * fetchQueueSnapshot - Reads library-wide AI indexing progress from the scheduler.
 */
async function fetchQueueSnapshot(): Promise<QueueSnapshot | null> {
  try {
    const res = await fetch(`${API_BASE}/api/v1/utilities/background-jobs/status`);
    if (!res.ok) return null;
    const data = await res.json();
    return {
      indexed: Number(data?.clip?.processed ?? 0),
      totalPhotos: Number(data?.total_photos ?? 0),
      pending: Number(data?.queue?.pending ?? 0),
      processing: Number(data?.queue?.processing ?? 0),
      failed: Number(data?.queue?.failed ?? 0),
    };
  } catch {
    return null;
  }
}

/**
 * ImportProgressIndicator - Bottom-right progress card for file imports and
 * the AI indexing pass that follows them.
 *
 * Shown while the client is importing, then while the backend scheduler still
 * has frames queued; hidden when both are idle.
 */
export const ImportProgressIndicator: React.FC<ImportProgressIndicatorProps> = ({ status }) => {
  const importing = status.is_scanning || status.total_files > 0;
  const [queue, setQueue] = useState<QueueSnapshot | null>(null);

  // Watch the scheduler queue drain after an import (and on app boot).
  // While importing, the queue view is masked by the import branch below and
  // the next poll refreshes it as soon as the import finishes.
  useEffect(() => {
    if (importing) return;

    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const poll = async () => {
      const snapshot = await fetchQueueSnapshot();
      if (cancelled) return;
      setQueue(snapshot);

      const active = snapshot ? snapshot.pending + snapshot.processing : 0;
      if (active > 0) {
        timer = setTimeout(poll, QUEUE_POLL_MS);
      } else {
        timer = setTimeout(() => {
          if (!cancelled) setQueue(null);
        }, QUEUE_HIDE_DELAY_MS);
      }
    };

    poll();
    return () => {
      cancelled = true;
      if (timer) clearTimeout(timer);
    };
  }, [importing]);

  const activeJobs = queue ? queue.pending + queue.processing : 0;
  const indexing = !importing && activeJobs > 0;
  const visible = importing || indexing;

  const importPercent = Math.min(100, Math.max(0, Math.round(status.progress)));
  const indexPercent =
    queue && queue.totalPhotos > 0
      ? Math.min(100, Math.max(0, Math.round((queue.indexed / queue.totalPhotos) * 100)))
      : 0;

  const scanning = importing && status.total_files === 0;
  const percent = importing ? importPercent : indexPercent;

  // Mint marks operational readiness (imports); lavender marks creative
  // intelligence (AI indexing). See DESIGN.md — Atmospheric Glow Orbs.
  const accent = importing
    ? {
        orb: 'bg-[#86efac] shadow-[0_0_8px_rgba(134,239,172,0.85)]',
        fill: 'bg-[#86efac] shadow-[0_0_12px_rgba(134,239,172,0.4)]',
        aura: 'bg-[#86efac]/10',
      }
    : {
        orb: 'bg-[#c084fc] shadow-[0_0_8px_rgba(192,132,252,0.85)]',
        fill: 'bg-[#c084fc] shadow-[0_0_12px_rgba(192,132,252,0.4)]',
        aura: 'bg-[#c084fc]/10',
      };

  const phase = scanning ? 'Scanning' : importing ? 'Importing' : 'Indexing';
  const counter = importing
    ? scanning
      ? '…'
      : `${status.processed_files}/${status.total_files}`
    : `${queue?.indexed ?? 0}/${queue?.totalPhotos ?? 0}`;
  const detail = scanning
    ? 'Reading folders'
    : importing
      ? 'Indexing in place'
      : `${queue?.processing ?? 0} analyzing · ${queue?.pending ?? 0} queued`;

  return (
    <AnimatePresence>
      {visible && (
        <motion.div
          key="import-progress"
          initial={{ opacity: 0, y: 16, scale: 0.97 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          exit={{ opacity: 0, y: 12, scale: 0.97 }}
          transition={{ duration: 0.2, ease: [0.32, 0.72, 0, 1] }}
          className="pointer-events-none fixed bottom-24 right-4 z-40 w-80 max-w-[calc(100vw-2rem)] md:bottom-6 md:right-6"
          role="status"
          aria-live="polite"
        >
          <div className="relative overflow-hidden rounded-2xl border border-[#332e2b] bg-basalt-800/80 p-5 shadow-[inset_0_1px_0_rgba(255,255,255,0.05),0_20px_40px_-15px_rgba(0,0,0,0.7)] backdrop-blur-lg">
            {/* Diffuse chromatic aura + top hairline highlight */}
            <div
              className={`pointer-events-none absolute -right-10 -top-12 h-28 w-28 rounded-full blur-3xl ${accent.aura}`}
              aria-hidden="true"
            />
            <div
              className="pointer-events-none absolute inset-x-0 top-0 h-px bg-white/5"
              aria-hidden="true"
            />

            <div className="relative flex items-center justify-between gap-3">
              <span className="inline-flex items-center gap-2 rounded-full border border-basalt-border bg-[#24201d] px-3 py-1">
                <span
                  className={`h-1.5 w-1.5 shrink-0 animate-pulse rounded-full ${accent.orb}`}
                  aria-hidden="true"
                />
                <span className="text-[11px] font-semibold uppercase leading-[14px] tracking-[0.08em] text-basalt-muted">
                  {phase}
                </span>
              </span>
              <span className="shrink-0 font-serif text-[15px] leading-none text-basalt-text">
                {counter}
              </span>
            </div>

            <div className="relative mt-4 h-1 w-full overflow-hidden rounded-full bg-basalt-950">
              <motion.div
                className={`h-full rounded-full ${accent.fill}`}
                initial={false}
                animate={{ width: `${scanning ? 12 : Math.max(2, percent)}%` }}
                transition={{ duration: 0.35, ease: 'easeOut' }}
              />
            </div>

            <div className="relative mt-3 flex items-baseline justify-between gap-3">
              <span className="shrink-0 text-[11px] font-semibold uppercase tracking-[0.08em] text-basalt-subtle">
                {scanning ? 'Discovering files' : `${percent}% complete`}
              </span>
              <span className="truncate text-[13px] font-normal leading-5 tracking-[0.015em] text-basalt-muted">
                {detail}
                {!importing && (queue?.failed ?? 0) > 0 && (
                  <span className="text-[#fdba74]"> · {queue?.failed} failed</span>
                )}
              </span>
            </div>
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
};
