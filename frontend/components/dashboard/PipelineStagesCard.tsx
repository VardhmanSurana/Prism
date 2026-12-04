import React from 'react';
import { Layers } from 'lucide-react';
import type { BackgroundJobsStatus, StageProgress } from './useDashboardStats';

interface StageConfig {
  key: 'thumbnail' | 'clip' | 'face' | 'gemma' | 'ocr';
  name: string;
  subtext: string;
  color: string;
  onDemand?: boolean;
}

const PIPELINE_STAGES: StageConfig[] = [
  {
    key: 'thumbnail',
    name: 'Thumbnails',
    subtext: 'WebP preview pyramid',
    color: '#38bdf8',
  },
  {
    key: 'clip',
    name: 'Semantic Vectors',
    subtext: 'SigLIP-2 embeddings',
    color: '#10b981',
  },
  {
    key: 'face',
    name: 'Faces',
    subtext: 'ArcFace embeddings & clusters',
    color: '#c084fc',
  },
  {
    key: 'gemma',
    name: 'AI Captions',
    subtext: 'On demand · vision + Florence-2',
    color: '#fb7185',
    onDemand: true,
  },
  {
    key: 'ocr',
    name: 'OCR Text',
    subtext: 'FTS5 document text index',
    color: '#f59e0b',
  },
];

interface PipelineStagesCardProps {
  status: BackgroundJobsStatus | null;
}

/**
 * Read-only coverage bars. Pause controls live with the engine settings, and
 * `is_processing` here is a single worker-wide flag, so it is not shown per stage.
 */
export const PipelineStagesCard: React.FC<PipelineStagesCardProps> = ({ status }) => {
  const hasMedia = (status?.total_photos ?? 0) > 0;

  return (
    <div className="bg-[#151312] border border-[#211f1e] hover:border-white/10 rounded-2xl p-6 transition-all shadow-xl flex flex-col justify-between h-full">
      <div>
        <div className="flex items-center justify-between mb-4">
          <div>
            <div className="flex items-center gap-2">
              <span className="font-mono text-[10px] uppercase tracking-wider text-[#998f8a]">Index Health</span>
              <span className="text-[#4d4541] text-[10px]">•</span>
              <h2 className="font-serif text-lg text-[#f5f0ed] tracking-tight">Indexing Progress by Stage</h2>
            </div>
            <p className="text-xs text-[#a8a29e] mt-0.5">
              Share of the library processed by each analyzer
            </p>
          </div>
          <div className="w-8 h-8 rounded-full bg-[#211f1e] border border-white/5 flex items-center justify-center text-sky-400">
            <Layers size={15} />
          </div>
        </div>

        {!status ? (
          <div className="py-12 text-center text-[#78716c] rounded-2xl border border-dashed border-[#2c2928] bg-[#100e0d]">
            <p className="text-xs font-mono">Waiting for the first indexing snapshot</p>
          </div>
        ) : (
          <div className="space-y-4">
            {PIPELINE_STAGES.map((stage) => {
              const progressInfo: StageProgress | undefined = status[stage.key];
              const hasSamples = hasMedia && !!progressInfo && progressInfo.total > 0;
              const pct = hasSamples
                ? Math.min(100, Math.max(0, Math.round(progressInfo.progress)))
                : 0;

              return (
                <div key={stage.key} className="space-y-1.5">
                  <div className="flex items-baseline justify-between gap-3">
                    <div className="flex items-baseline gap-2 min-w-0">
                      <span className="text-xs font-medium text-[#f5f0ed]">{stage.name}</span>
                      <span className="text-[10px] font-mono text-[#78716c] truncate">
                        {stage.subtext}
                      </span>
                    </div>
                    <span className="font-mono text-[11px] text-[#a8a29e] shrink-0">
                      {hasSamples ? `${pct}%` : <span className="text-[#78716c]">No samples</span>}
                    </span>
                  </div>
                  <div className="h-2 w-full bg-[#100e0d] rounded-full overflow-hidden border border-white/5">
                    <div
                      className="h-full rounded-full transition-all duration-300"
                      style={{
                        width: `${pct}%`,
                        backgroundColor: stage.color,
                      }}
                    />
                  </div>
                  <div className="flex items-center justify-between text-[10px] font-mono text-[#78716c]">
                    <span>
                      {hasSamples
                        ? `${progressInfo.processed.toLocaleString()} / ${progressInfo.total.toLocaleString()} media`
                        : stage.onDemand
                          ? 'Run from Utilities when needed'
                          : 'Not yet run'}
                    </span>
                    <span>
                      {hasSamples
                        ? stage.onDemand
                          ? 'on demand'
                          : `${(progressInfo.total - progressInfo.processed).toLocaleString()} remaining`
                        : ''}
                    </span>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
};
