import React, { useEffect, useState } from 'react';
import { AlertTriangle, CheckCircle2, Cpu, RefreshCw } from 'lucide-react';
import { API_BASE } from '../../constants';

interface EmbeddingStatus {
  engine: string;
  embeddinggemma2_installed: boolean;
  siglip2_installed: boolean;
  embedded_photos: number;
  queued_jobs: number;
}

const ENGINE_LABELS: Record<string, string> = {
  embeddinggemma2: 'EmbeddingGemma 2',
  siglip2: 'SigLIP 2',
};

const api = (path: string) => `${API_BASE}/api/v1${path}`;

const errorText = async (res: Response): Promise<string> => {
  const text = (await res.text()).trim();
  return text || `Request failed (HTTP ${res.status})`;
};

/**
 * EmbeddingEngineCard - Shows which embedding engine is active and offers a
 * confirmed re-embed. The engine is selected from installed weights, so this
 * card also explains when Prism is still falling back to SigLIP 2.
 */
export const EmbeddingEngineCard: React.FC = () => {
  const [status, setStatus] = useState<EmbeddingStatus | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ tone: 'ok' | 'warn'; text: string } | null>(null);

  const refresh = async () => {
    try {
      const res = await fetch(api('/settings/embedding'));
      if (!res.ok) throw new Error(await errorText(res));
      setStatus((await res.json()) as EmbeddingStatus);
    } catch (err) {
      setMessage({
        tone: 'warn',
        text: err instanceof Error ? err.message : 'Could not read the embedding engine status.',
      });
    }
  };

  useEffect(() => {
    let cancelled = false;
    fetch(api('/settings/embedding'))
      .then(async (res) => {
        if (!res.ok) throw new Error(await errorText(res));
        return (await res.json()) as EmbeddingStatus;
      })
      .then((data) => {
        if (!cancelled) setStatus(data);
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setMessage({
            tone: 'warn',
            text: err instanceof Error ? err.message : 'Could not read the embedding engine status.',
          });
        }
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const reembed = async () => {
    setBusy(true);
    setMessage(null);
    try {
      const res = await fetch(api('/settings/embedding/reindex'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ confirm: true }),
      });
      if (!res.ok) throw new Error(await errorText(res));
      const result = (await res.json()) as { engine: string; cleared: number; queued: number };
      setMessage({
        tone: 'ok',
        text: `Cleared ${result.cleared} vector(s) and queued ${result.queued} photo(s) for re-embedding with ${ENGINE_LABELS[result.engine] ?? result.engine}. This runs in the background.`,
      });
      setConfirming(false);
      await refresh();
    } catch (err) {
      setMessage({
        tone: 'warn',
        text: err instanceof Error ? err.message : 'Re-embedding could not be started.',
      });
    } finally {
      setBusy(false);
    }
  };

  const engine = status?.engine ?? '';
  const label = ENGINE_LABELS[engine] ?? engine;

  return (
    <div className="rounded-2xl border border-white/5 bg-[#211f1e] p-5">
      <div className="mb-1 flex items-center gap-2">
        <Cpu size={15} className="text-[#a8a29e]" />
        <h3 className="font-serif text-lg text-[#f5f0ed]">Embedding engine</h3>
      </div>
      <p className="mb-4 text-xs text-[#a8a29e]">
        Powers semantic search and auto-albums. Prism prefers EmbeddingGemma 2 when its weights are
        installed and falls back to SigLIP 2 otherwise.
      </p>

      <div className="grid gap-3 sm:grid-cols-3">
        <div className="rounded-xl border border-white/5 bg-[#1a1817] p-3">
          <div className="text-[10px] uppercase tracking-wider text-[#78716c]">Active engine</div>
          <div className="mt-1 text-sm text-[#f5f0ed]">{label || '…'}</div>
        </div>
        <div className="rounded-xl border border-white/5 bg-[#1a1817] p-3">
          <div className="text-[10px] uppercase tracking-wider text-[#78716c]">Embedded photos</div>
          <div className="mt-1 font-mono text-sm text-[#f5f0ed]">{status?.embedded_photos ?? '…'}</div>
        </div>
        <div className="rounded-xl border border-white/5 bg-[#1a1817] p-3">
          <div className="text-[10px] uppercase tracking-wider text-[#78716c]">Queued analysis jobs</div>
          <div className="mt-1 font-mono text-sm text-[#f5f0ed]">{status?.queued_jobs ?? '…'}</div>
        </div>
      </div>

      <div className="mt-3 space-y-1 text-[11px] text-[#78716c]">
        <p>
          EmbeddingGemma 2 weights:{' '}
          {status?.embeddinggemma2_installed ? (
            <span className="text-emerald-300">installed</span>
          ) : (
            <span className="text-amber-300">
              not installed – download “Google EmbeddingGemma 2 (Multimodal)” below to use it
            </span>
          )}
        </p>
        <p>
          SigLIP 2 weights:{' '}
          {status?.siglip2_installed ? (
            <span className="text-emerald-300">installed</span>
          ) : (
            <span className="text-amber-300">not installed</span>
          )}
        </p>
      </div>

      {confirming ? (
        <div className="mt-4 rounded-xl border border-amber-400/20 bg-amber-500/5 p-3">
          <p className="flex items-start gap-1.5 text-xs text-amber-200">
            <AlertTriangle size={13} className="mt-0.5 shrink-0" />
            This discards every stored vector and rebuilds the search index. Photos are then
            re-embedded in the background with {label}. It can take a while and search quality is
            degraded until it finishes.
          </p>
          <div className="mt-3 flex gap-2">
            <button
              type="button"
              disabled={busy}
              onClick={() => void reembed()}
              className="rounded-full bg-amber-500/80 px-3 py-1.5 text-xs font-medium text-[#1a1817] transition-colors hover:bg-amber-400 disabled:opacity-40"
            >
              {busy ? 'Starting…' : 'Re-embed library'}
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => setConfirming(false)}
              className="rounded-full border border-white/10 px-3 py-1.5 text-xs text-[#d6d3d1] transition-colors hover:bg-[#2c2928] disabled:opacity-40"
            >
              Cancel
            </button>
          </div>
        </div>
      ) : (
        <div className="mt-4 flex flex-wrap gap-2">
          <button
            type="button"
            onClick={() => setConfirming(true)}
            className="rounded-full border border-white/10 px-3 py-1.5 text-xs text-[#d6d3d1] transition-colors hover:bg-[#2c2928]"
          >
            Re-embed library
          </button>
          <button
            type="button"
            onClick={() => void refresh()}
            className="inline-flex items-center gap-1.5 rounded-full border border-white/10 px-3 py-1.5 text-xs text-[#d6d3d1] transition-colors hover:bg-[#2c2928]"
          >
            <RefreshCw size={12} /> Refresh
          </button>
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
