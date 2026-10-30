/**
 * ClusterSummaries — spec §4.4/Intent §2.6: the strip of cluster cards under
 * the canvas header. Each card shows label, count, and a 3×3 contact sheet
 * of the cluster's top-9 seed photo thumbnails; clicking promotes (one
 * active at a time). Cards not promoted render dimmed (55 % opacity, gray
 * border); the aggregated "+N" pseudo-cluster always sorts last.
 */
import React, { useMemo } from 'react';

import { ClusterSummary } from './types';
import { useMediaGraphStore } from '../../store/mediaGraphStore';
import { contactSheetPhotoIds } from './wire';
import { ClusterActionsBar } from './ClusterActionsBar';

/** Pseudo-cluster ids the derivation emits beyond MAX_CLUSTERS (§3.3). */
const PSEUDO_LABEL_PATTERN = / · aggregated$/i;

interface ClusterCardProps {
  cluster: ClusterSummary;
  active: boolean;
  busy: boolean;
  thumbs: string[];
  deepenAvailable: boolean;
  onPromote: (id: string) => void;
  onDeepen: () => void;
}

const ClusterCard: React.FC<ClusterCardProps> = ({
  cluster,
  active,
  busy,
  thumbs,
  deepenAvailable,
  onPromote,
  onDeepen,
}) => {
  return (
    <div
      className={`group/scard relative w-56 shrink-0 rounded-2xl border p-3 transition-all duration-200 ${
        active
          ? 'border-[#FCBC00]/70 bg-[#26221f] shadow-[0_0_28px_rgba(252,188,0,0.14)]'
          : 'border-white/10 bg-[#1f1c1a] opacity-[0.55] hover:opacity-90'
      }`}
    >
      <button
        type="button"
        onClick={() => onPromote(cluster.id)}
        disabled={busy}
        className="flex w-full flex-col items-start gap-2 text-left"
        aria-pressed={active}
        aria-label={`Promote cluster ${cluster.label} with ${cluster.count} photos`}
      >
        <div className="flex w-full items-center justify-between gap-2">
          <span
            className="text-xs font-semibold tracking-wide text-[#f5f0ed] truncate"
            title={cluster.label}
          >
            {cluster.label}
          </span>
          <span className="text-[10px] font-mono text-[#998f8a] shrink-0">
            {cluster.count}
          </span>
        </div>
        {/* 3×3 contact sheet — placeholder gray discs where no thumb exists. */}
        <div className="grid w-full max-w-[11rem] grid-cols-3 gap-1">
          {Array.from({ length: 9 }).map((_, i) => {
            const url = thumbs[i];
            return url ? (
              <img
                key={`${cluster.id}-sheet-${i}`}
                src={url}
                alt=""
                loading="lazy"
                className="aspect-square w-full rounded-md object-cover ring-1 ring-black/30"
              />
            ) : (
              <div
                key={`${cluster.id}-sheet-${i}`}
                className="aspect-square w-full rounded-md bg-[#2b2724] ring-1 ring-white/5"
              />
            );
          })}
        </div>
      </button>

      {/* §4.5 step 4: single "+ deepen" chip under the ACTIVE card. */}
      {active && deepenAvailable && (
        <button
          type="button"
          onClick={onDeepen}
          disabled={busy}
          className="mt-2 w-full rounded-lg border border-[#FCBC00]/40 bg-[#FCBC00]/10 px-2 py-1 text-[10px] font-semibold uppercase tracking-widest text-[#FCBC00] hover:bg-[#FCBC00]/20 transition-colors disabled:opacity-50 cursor-pointer"
          aria-label="Deepen the active cluster by raising max nodes by 120"
        >
          + deepen
        </button>
      )}

      {/* D10 launcher: album/slideshow/share on hover, gallery call sites. */}
      <ClusterActionsBar cluster={cluster} active={active} />
    </div>
  );
};

/**
 * ClusterSummaries - The strip itself. Pure store consumer: cards hydrate
 * from `clusters`, thumbnails resolve from the store's URL index (never raw
 * `${API_BASE}` — the store resolved everything through `photoSrc`).
 */
export const ClusterSummaries: React.FC = () => {
  const clusters = useMediaGraphStore((s) => s.clusters);
  const activeClusterId = useMediaGraphStore((s) => s.activeClusterId);
  const graph = useMediaGraphStore((s) => s.graph);
  const busy = useMediaGraphStore((s) => s.busy);
  const thumbByPhotoId = useMediaGraphStore((s) => s.thumbByPhotoId);
  const promote = useMediaGraphStore((s) => s.promote);
  const deepen = useMediaGraphStore((s) => s.deepen);

  // Aggregate "+N more · aggregated" pseudo-cluster always sorts last (§2.6).
  const ordered = useMemo(() => {
    const real = clusters.filter((c) => !PSEUDO_LABEL_PATTERN.test(c.label));
    const pseudo = clusters.filter((c) => PSEUDO_LABEL_PATTERN.test(c.label));
    return [...real, ...pseudo];
  }, [clusters]);

  return (
    <div className="pointer-events-auto flex w-full items-stretch gap-2 overflow-x-auto px-4 pb-3 pt-1 custom-scrollbar">
      {ordered.length === 0 && (
        <p className="px-2 py-3 text-xs text-[#998f8a]">
          Ask the assistant something in the panel — clusters appear here as cards.
        </p>
      )}
      {ordered.map((cluster) => {
        const isPseudo = PSEUDO_LABEL_PATTERN.test(cluster.label);
        const thumbs = contactSheetPhotoIds(cluster)
          .map((id) => thumbByPhotoId[String(id)])
          .filter((u): u is string => typeof u === 'string');
        return (
          <ClusterCard
            key={cluster.id}
            cluster={cluster}
            active={activeClusterId === cluster.id}
            busy={busy}
            thumbs={isPseudo ? [] : thumbs}
            deepenAvailable={!!graph && graph.id === cluster.id && graph.moreAvailable}
            onPromote={(id) => void promote(id)}
            onDeepen={() => void deepen()}
          />
        );
      })}
    </div>
  );
};
