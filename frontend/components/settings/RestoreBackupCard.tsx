import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { AlertTriangle, CheckCircle2, Download, RefreshCw, Square } from 'lucide-react';
import { API_BASE } from '../../constants';

export type RestoreDestination = 's3' | 'webdav';

export interface RestorePlanItem {
  content_sha256: string;
  file_name: string;
  mime_type: string | null;
  file_size: number;
  part_total: number;
  parts_uploaded: number;
  already_present: boolean;
}

export interface RestorePlan {
  destination: string;
  files: number;
  already_present: number;
  items: RestorePlanItem[];
}

export interface RestoreJob {
  id: number;
  destination: string;
  status: string;
  total: number;
  done: number;
  skipped: number;
  failed: number;
  bytes_restored: number;
  current_file: string | null;
  last_error: string | null;
  cancel_requested: boolean;
}

const api = (destination: RestoreDestination, suffix = '') =>
  `${API_BASE}/api/v1/backups/${destination}/restore${suffix}`;

const formatBytes = (bytes: number): string => {
  if (!bytes) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  const power = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
  const value = bytes / 1024 ** power;
  return `${value >= 10 || power === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[power]}`;
};

const errorText = async (res: Response): Promise<string> => {
  const text = (await res.text()).trim();
  return text || `Request failed (HTTP ${res.status})`;
};

const isComplete = (item: RestorePlanItem) =>
  item.part_total > 0 && item.parts_uploaded >= item.part_total;

export const readyToRestore = (plan: RestorePlan | null): RestorePlanItem[] =>
  (plan?.items ?? []).filter((item) => !item.already_present && isComplete(item));

export const incompleteUploads = (plan: RestorePlan | null): RestorePlanItem[] =>
  (plan?.items ?? []).filter((item) => !isComplete(item));

/**
 * RestoreBackupCard - one-click, hash-verified restore from an S3 or WebDAV
 * backup into the current library. The server reassembles the parts, checks
 * SHA-256 before importing each file, and skips anything already present.
 */
export const RestoreBackupCard: React.FC<{ destination: RestoreDestination }> = ({
  destination,
}) => {
  const [plan, setPlan] = useState<RestorePlan | null>(null);
  const [planLoading, setPlanLoading] = useState(true);
  const [confirming, setConfirming] = useState(false);
  const [job, setJob] = useState<RestoreJob | null>(null);
  const [polling, setPolling] = useState(false);
  const [busy, setBusy] = useState<'start' | 'cancel' | null>(null);
  const [message, setMessage] = useState<{ tone: 'ok' | 'warn'; text: string } | null>(null);

  const loadPlan = useCallback(async () => {
    setPlanLoading(true);
    try {
      const res = await fetch(api(destination, '/plan'));
      if (!res.ok) throw new Error(await errorText(res));
      setPlan((await res.json()) as RestorePlan);
    } catch (err) {
      setMessage({
        tone: 'warn',
        text: err instanceof Error ? err.message : 'Could not load the restore plan.',
      });
    } finally {
      setPlanLoading(false);
    }
  }, [destination]);

  useEffect(() => {
    void loadPlan();
  }, [loadPlan]);

  useEffect(() => {
    if (!polling || !job) return;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout>;
    const tick = async () => {
      try {
        const res = await fetch(api(destination, `/${job.id}`));
        if (!res.ok) throw new Error(await errorText(res));
        const next = (await res.json()) as RestoreJob;
        if (cancelled) return;
        setJob(next);
        if (next.status === 'running') {
          timer = setTimeout(() => void tick(), 1000);
        } else {
          setPolling(false);
          void loadPlan();
        }
      } catch (err) {
        if (cancelled) return;
        setPolling(false);
        setMessage({
          tone: 'warn',
          text: err instanceof Error ? err.message : 'Could not check restore progress.',
        });
      }
    };
    timer = setTimeout(() => void tick(), 400);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [polling, job?.id, destination, loadPlan]);

  const ready = useMemo(() => readyToRestore(plan), [plan]);
  const incomplete = useMemo(() => incompleteUploads(plan), [plan]);

  const startRestore = async () => {
    setBusy('start');
    setMessage(null);
    setConfirming(false);
    try {
      const res = await fetch(api(destination), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({}),
      });
      if (!res.ok) throw new Error(await errorText(res));
      const started = (await res.json()) as { job_id: number; status: string };
      setJob({
        id: started.job_id,
        destination,
        status: 'running',
        total: ready.length,
        done: 0,
        skipped: 0,
        failed: 0,
        bytes_restored: 0,
        current_file: null,
        last_error: null,
        cancel_requested: false,
      });
      setPolling(true);
    } catch (err) {
      setMessage({
        tone: 'warn',
        text: err instanceof Error ? err.message : 'Could not start the restore.',
      });
    } finally {
      setBusy(null);
    }
  };

  const cancelRestore = async () => {
    if (!job) return;
    setBusy('cancel');
    try {
      const res = await fetch(api(destination, `/${job.id}/cancel`), { method: 'POST' });
      if (!res.ok) throw new Error(await errorText(res));
      setMessage({ tone: 'ok', text: 'Restore will stop after the current file.' });
    } catch (err) {
      setMessage({
        tone: 'warn',
        text: err instanceof Error ? err.message : 'Could not cancel the restore.',
      });
    } finally {
      setBusy(null);
    }
  };

  const finished = job && !polling && job.status !== 'running';

  return (
    <div className="rounded-2xl border border-white/5 bg-[#211f1e] p-5">
      <div className="flex items-start justify-between gap-3">
        <div>
          <div className="mb-1 flex items-center gap-2">
            <Download size={15} className="text-[#a8a29e]" />
            <h3 className="font-serif text-lg text-[#f5f0ed]">Restore from this backup</h3>
          </div>
          <p className="text-xs text-[#a8a29e]">
            {planLoading
              ? 'Checking the backup…'
              : plan
                ? `${plan.files} file(s) in backup, ${plan.already_present} already in library.`
                : 'No restore plan available.'}
          </p>
        </div>
        <button
          type="button"
          aria-label="Refresh restore plan"
          disabled={planLoading || polling}
          onClick={() => void loadPlan()}
          className="rounded-full border border-white/10 p-1.5 text-[#a8a29e] transition-colors hover:bg-[#2c2928] disabled:opacity-40"
        >
          <RefreshCw size={13} />
        </button>
      </div>

      {plan && !planLoading && (
        <div className="mt-3 space-y-2 text-xs text-[#a8a29e]">
          <div>
            {ready.length > 0 ? (
              <span className="text-[#e7e1df]">{ready.length} file(s) ready to restore.</span>
            ) : (
              <span>Every complete file in this backup is already in your library.</span>
            )}
          </div>
          {incomplete.length > 0 && (
            <p className="flex items-start gap-1.5 text-amber-300">
              <AlertTriangle size={13} className="mt-0.5 shrink-0" />
              <span>
                {incomplete.length} file(s) have missing parts and will be skipped. Run a backup to
                finish uploading them first.
              </span>
            </p>
          )}
        </div>
      )}

      {!confirming && !polling && (
        <div className="mt-4 flex flex-wrap gap-2">
          <button
            type="button"
            disabled={planLoading || ready.length === 0 || busy !== null}
            onClick={() => setConfirming(true)}
            className="inline-flex items-center gap-1.5 rounded-full border border-white/10 px-3 py-1.5 text-xs text-[#d6d3d1] transition-colors hover:bg-[#2c2928] disabled:cursor-not-allowed disabled:opacity-40"
          >
            <Download size={12} /> Restore missing files
          </button>
        </div>
      )}

      {confirming && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label="Confirm restore"
          className="mt-4 rounded-xl border border-white/10 bg-[#1a1817] p-4"
        >
          <p className="text-xs text-[#e7e1df]">
            Restore {ready.length} file(s) into your current library? Files already present are
            skipped, and every restored file is verified against its SHA-256 hash before import.
          </p>
          <div className="mt-3 flex flex-wrap gap-2">
            <button
              type="button"
              disabled={busy !== null}
              onClick={() => void startRestore()}
              className="rounded-full border border-emerald-400/40 bg-emerald-500/70 px-3 py-1.5 text-xs text-[#f5f0ed] transition-colors hover:bg-emerald-500/80 disabled:opacity-40"
            >
              {busy === 'start' ? 'Starting…' : 'Restore now'}
            </button>
            <button
              type="button"
              disabled={busy !== null}
              onClick={() => setConfirming(false)}
              className="rounded-full border border-white/10 px-3 py-1.5 text-xs text-[#d6d3d1] transition-colors hover:bg-[#2c2928] disabled:opacity-40"
            >
              Cancel
            </button>
          </div>
        </div>
      )}

      {job && polling && (
        <div className="mt-4 rounded-xl border border-white/10 bg-[#1a1817] p-4" role="status">
          <div className="text-xs text-[#f5f0ed]">
            Restoring {job.done} of {job.total} file(s)…
          </div>
          <div className="mt-2 h-1.5 w-full overflow-hidden rounded-full bg-[#2c2928]">
            <div
              className="h-full rounded-full bg-emerald-500/70 transition-all"
              style={{ width: `${job.total ? Math.round((job.done / job.total) * 100) : 0}%` }}
            />
          </div>
          <div className="mt-2 text-[11px] text-[#a8a29e]">
            {formatBytes(job.bytes_restored)} restored
            {job.skipped > 0 ? `, ${job.skipped} skipped` : ''}
            {job.failed > 0 ? `, ${job.failed} failed` : ''}
            {job.cancel_requested ? ' · stopping after current file' : ''}
          </div>
          <button
            type="button"
            disabled={busy !== null || job.cancel_requested}
            onClick={() => void cancelRestore()}
            className="mt-3 inline-flex items-center gap-1.5 rounded-full border border-white/10 px-3 py-1.5 text-xs text-[#d6d3d1] transition-colors hover:bg-[#2c2928] disabled:opacity-40"
          >
            <Square size={11} /> {busy === 'cancel' ? 'Stopping…' : 'Stop restore'}
          </button>
        </div>
      )}

      {finished && (
        <div
          role="status"
          className={`mt-4 flex items-start gap-1.5 text-xs ${
            job.status === 'completed' && job.failed === 0 ? 'text-emerald-300' : 'text-amber-300'
          }`}
        >
          {job.status === 'completed' && job.failed === 0 ? (
            <CheckCircle2 size={13} className="mt-0.5 shrink-0" />
          ) : (
            <AlertTriangle size={13} className="mt-0.5 shrink-0" />
          )}
          <span>
            {job.status === 'cancelled'
              ? `Restore stopped after ${job.done} file(s). ${job.skipped} skipped, ${job.failed} failed.`
              : `Restore ${job.status}: ${job.done} restored, ${job.skipped} skipped, ${job.failed} failed, ${formatBytes(job.bytes_restored)}.`}
            {job.last_error ? ` ${job.last_error}` : ''}
          </span>
        </div>
      )}

      {message && (
        <p
          role="status"
          className={`mt-3 flex items-start gap-1.5 text-xs ${
            message.tone === 'ok' ? 'text-emerald-300' : 'text-amber-300'
          }`}
        >
          {message.tone === 'ok' ? (
            <CheckCircle2 size={13} className="mt-0.5 shrink-0" />
          ) : (
            <AlertTriangle size={13} className="mt-0.5 shrink-0" />
          )}
          <span>{message.text}</span>
        </p>
      )}
    </div>
  );
};
