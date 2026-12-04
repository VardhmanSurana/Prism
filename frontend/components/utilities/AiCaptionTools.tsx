import React, { useCallback, useEffect, useState } from 'react';
import { Sparkles, Tags, Loader2, AlertTriangle } from 'lucide-react';
import { API_BASE } from '../../constants';
import { ConfirmationDialog } from './ConfirmationDialog';

interface CaptionStatus {
  processed: number;
  total: number;
  progress: number;
  pending: number;
  processing: number;
  failed: number;
  completed: number;
}

/**
 * On-demand AI captioning. Vision/Florence-2 are deliberately excluded from the
 * default indexing pipeline (two LLM calls per photo), so captions and tags are
 * queued from here as `ai_caption` jobs on the same background worker.
 */
export const AiCaptionTools: React.FC = () => {
  const [status, setStatus] = useState<CaptionStatus | null>(null);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [isEnqueuing, setIsEnqueuing] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  const fetchStatus = useCallback(async () => {
    try {
      const res = await fetch(`${API_BASE}/api/v1/utilities/background-jobs/status`);
      if (!res.ok) return;
      const data = await res.json();
      setStatus(data.ai_caption ?? null);
    } catch {
      // Status polling is best-effort; the card keeps its last snapshot.
    }
  }, []);

  useEffect(() => {
    fetchStatus();
    const interval = setInterval(fetchStatus, 3000);
    return () => clearInterval(interval);
  }, [fetchStatus]);

  const uncaptioned = status ? Math.max(0, status.total - status.processed) : 0;
  const inFlight = status ? status.pending + status.processing : 0;
  const isRunning = inFlight > 0;
  const progressPct = status ? Math.min(100, Math.max(0, status.progress)) : 0;

  const enqueue = async () => {
    setIsEnqueuing(true);
    setMessage(null);
    try {
      const res = await fetch(`${API_BASE}/api/v1/utilities/ai-captions`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ scope: 'uncaptioned' }),
      });
      if (!res.ok) {
        throw new Error((await res.text()) || `HTTP ${res.status}`);
      }
      const data = await res.json();
      setMessage(
        data.enqueued > 0
          ? `Queued ${data.enqueued.toLocaleString()} photo${data.enqueued === 1 ? '' : 's'} for captioning.`
          : 'No uncaptioned photos left to process.'
      );
      await fetchStatus();
    } catch (err: any) {
      setMessage(err.message || 'Failed to queue captioning');
    } finally {
      setIsEnqueuing(false);
    }
  };

  return (
    <div className="bg-[#211f1e] border border-white/5 p-5 rounded-2xl shadow-sm space-y-4">
      <div className="flex items-start justify-between gap-3">
        <div className="flex items-center gap-2">
          <Sparkles size={15} className="text-[#e5a93c]" />
          <h3 className="font-serif text-lg text-[#f5f0ed]">AI Captions &amp; Tags</h3>
        </div>
        <span
          className={`px-2 py-0.5 rounded text-[10px] font-mono font-bold uppercase border ${
            isRunning
              ? 'border-blue-500/20 bg-blue-500/5 text-blue-400'
              : 'border-white/10 bg-[#1d1b1a] text-[#a8a29e]'
          }`}
        >
          {isRunning ? `Running · ${inFlight}` : 'On-demand'}
        </span>
      </div>

      <p className="text-xs text-[#a8a29e] leading-relaxed">
        Gemma vision captions and object tags feed keyword search, agent chat, and Explore
        facets. They are no longer generated during indexing — queue them here when you want
        that extra text coverage.
      </p>

      <div className="space-y-1">
        <div className="flex items-center justify-between text-[10px] font-mono text-[#78716c]">
          <span>
            {status ? `${status.processed.toLocaleString()} / ${status.total.toLocaleString()} captioned` : 'Loading…'}
          </span>
          <span className="text-[#a8a29e]">{progressPct.toFixed(1)}%</span>
        </div>
        <div className="h-1.5 w-full bg-[#100e0d] rounded-full overflow-hidden border border-white/5">
          <div
            className="h-full rounded-full bg-[#e5a93c] transition-all duration-300"
            style={{ width: `${progressPct}%` }}
          />
        </div>
      </div>

      <div className="grid grid-cols-3 gap-2">
        {[
          { label: 'Queued', value: status?.pending ?? 0 },
          { label: 'Processing', value: status?.processing ?? 0 },
          { label: 'Failed', value: status?.failed ?? 0 },
        ].map((stat) => (
          <div key={stat.label} className="p-3 rounded-xl bg-[#1d1b1a] border border-white/5">
            <div className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">{stat.label}</div>
            <div className="font-serif text-lg text-[#f5f0ed]">{stat.value.toLocaleString()}</div>
          </div>
        ))}
      </div>

      <div className="flex items-center justify-between gap-3 pt-1">
        <button
          type="button"
          onClick={() => setConfirmOpen(true)}
          disabled={isEnqueuing || isRunning || uncaptioned === 0}
          className="px-4 py-2 rounded-full bg-[#e5e2e0] hover:bg-white disabled:opacity-40 disabled:cursor-not-allowed text-[#151312] text-xs font-semibold tracking-tight transition-all shadow-sm flex items-center gap-2"
        >
          {isEnqueuing ? <Loader2 size={14} className="animate-spin" /> : <Tags size={14} />}
          <span>
            {isRunning
              ? 'Caption jobs in progress'
              : uncaptioned > 0
                ? `Caption ${uncaptioned.toLocaleString()} uncaptioned photo${uncaptioned === 1 ? '' : 's'}`
                : 'All photos captioned'}
          </span>
        </button>
        <span className="text-[10px] font-mono text-[#78716c]">
          Runs on the background worker
        </span>
      </div>

      {message && (
        <div className="flex items-center gap-2 text-[11px] text-[#a8a29e]">
          <AlertTriangle size={12} className="text-[#e5a93c] shrink-0" />
          <span>{message}</span>
        </div>
      )}

      <ConfirmationDialog
        isOpen={confirmOpen}
        title="Generate AI captions?"
        message={`Queue ${uncaptioned.toLocaleString()} uncaptioned photo${
          uncaptioned === 1 ? '' : 's'
        } for Gemma captioning and tagging. This is the heaviest AI stage (about two LLM calls per photo), so it can take a while on large libraries. It runs on the background worker and can be paused from the Dashboard.`}
        type="primary"
        onConfirm={enqueue}
        onCancel={() => setConfirmOpen(false)}
      />
    </div>
  );
};
