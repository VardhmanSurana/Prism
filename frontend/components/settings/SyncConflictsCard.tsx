import React, { useCallback, useEffect, useState } from 'react';
import { AlertTriangle, Check, GitMerge, RefreshCw, Server } from 'lucide-react';
import { API_BASE } from '../../constants';

interface SyncConflict {
  entity_kind: string;
  entity_id: string;
  field: string;
  current_value: string | null;
  losing_value: string;
  losing_origin: string;
  winning_origin: string;
}

const api = (path: string) => `${API_BASE}/api/v1${path}`;

/** Pretty-print a JSON-encoded field value ("\"sunset\"" → sunset). */
const displayValue = (raw: string): string => {
  try {
    const parsed = JSON.parse(raw);
    if (parsed === null) return '(empty)';
    if (typeof parsed === 'object') return JSON.stringify(parsed);
    return String(parsed);
  } catch {
    return raw;
  }
};

const shortId = (id: string): string => (id.length > 12 ? `${id.slice(0, 8)}…` : id);

/**
 * SyncConflictsCard - multi-device sync: when two devices edited the same
 * field offline, both values are kept and one is shown here. Picking a side
 * writes the choice as a new version, which wins on every device on the next
 * sync. Nothing is ever dropped silently.
 */
export const SyncConflictsCard: React.FC = () => {
  const [conflicts, setConflicts] = useState<SyncConflict[]>([]);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setError(null);
    try {
      const res = await fetch(api('/sync/conflicts'));
      if (!res.ok) throw new Error(`Could not load conflicts (HTTP ${res.status})`);
      const body = (await res.json()) as { conflicts?: SyncConflict[] };
      setConflicts(body.conflicts ?? []);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not load conflicts.');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const resolve = async (conflict: SyncConflict, keepLosing: boolean) => {
    const key = `${conflict.entity_id}:${conflict.field}`;
    setBusy(key);
    setError(null);
    try {
      const res = await fetch(api('/sync/conflicts/resolve'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          entity_kind: conflict.entity_kind,
          entity_id: conflict.entity_id,
          field: conflict.field,
          keep_losing: keepLosing,
        }),
      });
      if (!res.ok) throw new Error(`Could not resolve (HTTP ${res.status})`);
      setConflicts((current) => current.filter((c) => `${c.entity_id}:${c.field}` !== key));
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not resolve the conflict.');
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="rounded-2xl border border-white/5 bg-[#211f1e] p-5">
      <div className="flex items-start justify-between gap-3">
        <div>
          <div className="mb-1 flex items-center gap-2">
            <GitMerge size={15} className="text-[#a8a29e]" />
            <h3 className="font-serif text-lg text-[#f5f0ed]">Sync conflicts</h3>
          </div>
          <p className="text-xs text-[#a8a29e]">
            When two devices change the same field before syncing, Prism keeps both values instead
            of overwriting one. Choose which one wins; the choice reaches every device.
          </p>
        </div>
        <button
          type="button"
          onClick={() => void load()}
          disabled={loading}
          className="mt-1 inline-flex shrink-0 items-center gap-1.5 rounded-full border border-white/10 px-3 py-1.5 text-xs text-[#d6d3d1] transition-colors hover:bg-[#2c2928] disabled:opacity-40"
        >
          <RefreshCw size={12} /> Refresh
        </button>
      </div>

      {error && (
        <p className="mt-3 flex items-start gap-1.5 text-xs text-amber-300">
          <AlertTriangle size={13} className="mt-0.5 shrink-0" />
          <span>{error}</span>
        </p>
      )}

      {loading ? (
        <p className="mt-4 text-xs text-[#a8a29e]">Checking for conflicts…</p>
      ) : conflicts.length === 0 ? (
        <p className="mt-4 flex items-center gap-1.5 text-xs text-emerald-300">
          <Check size={13} /> No conflicts. Every device agrees.
        </p>
      ) : (
        <ul className="mt-4 space-y-3">
          {conflicts.map((conflict) => {
            const key = `${conflict.entity_id}:${conflict.field}`;
            return (
              <li key={key} className="rounded-xl border border-white/5 bg-[#1a1817] p-3">
                <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[11px] text-[#78716c]">
                  <span className="rounded-full border border-white/10 px-2 py-0.5 text-[10px] uppercase tracking-wide text-[#a8a29e]">
                    {conflict.entity_kind}
                  </span>
                  <span className="font-mono">{shortId(conflict.entity_id)}</span>
                  <span>·</span>
                  <span className="text-[#d6d3d1]">{conflict.field}</span>
                </div>
                <div className="mt-2 grid gap-2 sm:grid-cols-2">
                  <div className="rounded-lg border border-emerald-400/20 bg-emerald-500/5 p-2">
                    <div className="mb-1 text-[10px] uppercase tracking-wider text-emerald-300/80">
                      Keeping now
                    </div>
                    <div className="line-clamp-3 break-words text-xs text-[#e7e1df]">
                      {conflict.current_value === null
                        ? '(empty)'
                        : displayValue(conflict.current_value)}
                    </div>
                    <button
                      type="button"
                      disabled={busy === key}
                      onClick={() => void resolve(conflict, false)}
                      className="mt-2 rounded-full border border-white/10 px-2.5 py-1 text-[11px] text-[#d6d3d1] hover:bg-[#2c2928] disabled:opacity-40"
                    >
                      Keep this one
                    </button>
                  </div>
                  <div className="rounded-lg border border-amber-400/20 bg-amber-500/5 p-2">
                    <div className="mb-1 text-[10px] uppercase tracking-wider text-amber-300/80">
                      Other device ({shortId(conflict.losing_origin || 'unknown')})
                    </div>
                    <div className="line-clamp-3 break-words text-xs text-[#e7e1df]">
                      {displayValue(conflict.losing_value)}
                    </div>
                    <button
                      type="button"
                      disabled={busy === key}
                      onClick={() => void resolve(conflict, true)}
                      className="mt-2 rounded-full border border-white/10 px-2.5 py-1 text-[11px] text-[#d6d3d1] hover:bg-[#2c2928] disabled:opacity-40"
                    >
                      Use this instead
                    </button>
                  </div>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      <p className="mt-4 flex items-center gap-1.5 text-[11px] text-[#78716c]">
        <Server size={11} /> Reached through this server at {API_BASE}
      </p>
    </div>
  );
};
