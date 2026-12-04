/**
 * MediaGraphView — media-graph M3, spec §4.1/§4.4: the full-screen view the
 * router mounts. Shell = canvas (owns the screen, like agent/map) + cluster
 * summary strip + collapsible agent rail + the §6 canvas-center error
 * surface (the 413 "add a filter" prompt included).
 */
import React, { useEffect, useState, useCallback } from 'react';
import { RotateCcw, MapPin, PanelRightOpen, Network, Sparkles } from 'lucide-react';

import { GraphCanvas } from './GraphCanvas';
import { ClusterSummaries } from './ClusterSummaries';
import { GraphAgentPanel } from './GraphAgentPanel';
import { useMediaGraphStore } from '../../store/mediaGraphStore';
import { useFocusTrap } from '../../hooks/useFocusTrap';
import { Photo } from '../../types';

/**
 * MediaGraphView - Screen shell.
 */
export const MediaGraphView: React.FC = () => {
  const panelOpen = useMediaGraphStore((s) => s.panelOpen);
  const setPanel = useMediaGraphStore((s) => s.setPanel);
  const clusters = useMediaGraphStore((s) => s.clusters);
  const graph = useMediaGraphStore((s) => s.graph);
  const activeClusterId = useMediaGraphStore((s) => s.activeClusterId);
  const clearFocus = useMediaGraphStore((s) => s.clearFocus);
  const dismissError = useMediaGraphStore((s) => s.dismissError);
  const error = useMediaGraphStore((s) => s.error);
  const needsFilter = useMediaGraphStore((s) => s.needsFilter);
  const busy = useMediaGraphStore((s) => s.busy);
  const setSessionId = useMediaGraphStore((s) => s.setSessionId);
  const attributeFilter = useMediaGraphStore((s) => s.attributeFilter);
  const setAttributeFilter = useMediaGraphStore((s) => s.setAttributeFilter);
  const promote = useMediaGraphStore((s) => s.promote);

  // Photo hover surface → place hub geo hint is a stub for M4 referents.
  const [hoverPhoto, setHoverPhoto] = useState<Photo | null>(null);

  // Session-scope cleanup (D9): leaving the view un-promotes; the strip
  // survives for the session.
  useEffect(() => {
    // Nothing to do on mount; the store lives app-long.
    return () => {
      /* spec §4.3: clearFocus is an explicit user gesture, not navigation */
      setSessionId(null);
    };
  }, [setSessionId]);

  const errorRef = React.useRef<HTMLDivElement>(null);
  useFocusTrap(!!error, errorRef, dismissError);

  const handleTogglePanel = useCallback(() => {
    setPanel(!panelOpen);
  }, [panelOpen, setPanel]);

  return (
    <div data-media-graph-view className="relative flex h-full w-full overflow-hidden bg-[#151312]">
      {/* Graph space: canvas + strip; the panel shrinks it, never overlays. */}
      <div className="flex min-w-0 flex-1 flex-col">
        {/* View header */}
        <div className="flex h-12 items-center justify-between gap-2 border-b border-[#242220] px-4">
          <div className="flex items-center gap-2 text-xs text-[#998f8a]">
            <MapPin size={13} className="text-[#FCBC00]" />
            <span className="font-serif text-sm tracking-tight text-[#f5f0ed]">Media Graph</span>
            {graph && (
              <span className="rounded-full bg-[#262220] px-2 py-0.5 text-[10px] font-mono text-[#998f8a]">
                {graph.nodes.length} nodes · {graph.edges.length} edges
              </span>
            )}
            {busy && <span className="text-[10px] text-[#FCBC00]">expanding…</span>}
          </div>
          <div className="flex items-center gap-2">
            {/* Quick attribute filter toggles */}
            <button
              type="button"
              onClick={() => {
                const nextFav = attributeFilter.isFavorite ? undefined : true;
                setAttributeFilter({ isFavorite: nextFav });
                if (activeClusterId) void promote(activeClusterId);
              }}
              className={`rounded-lg border px-2 py-1 text-[10px] font-medium transition-colors cursor-pointer ${
                attributeFilter.isFavorite
                  ? 'border-[#FCBC00]/60 bg-[#FCBC00]/15 text-[#FCBC00]'
                  : 'border-white/10 text-[#998f8a] hover:text-white hover:bg-white/5'
              }`}
              title="Filter expansion to favorites only"
            >
              ★ Favorites
            </button>
            <button
              type="button"
              onClick={() => {
                const active = attributeFilter.contentTypeNot?.includes('screenshot');
                setAttributeFilter({
                  contentTypeNot: active ? [] : ['screenshot', 'document'],
                });
                if (activeClusterId) void promote(activeClusterId);
              }}
              className={`rounded-lg border px-2 py-1 text-[10px] font-medium transition-colors cursor-pointer ${
                attributeFilter.contentTypeNot?.includes('screenshot')
                  ? 'border-[#FCBC00]/60 bg-[#FCBC00]/15 text-[#FCBC00]'
                  : 'border-white/10 text-[#998f8a] hover:text-white hover:bg-white/5'
              }`}
              title="Exclude screenshots and documents from expansion"
            >
              No screens/docs
            </button>
            {activeClusterId && (
              <button
                type="button"
                onClick={clearFocus}
                className="flex items-center gap-1 rounded-lg border border-white/10 px-2.5 py-1 text-[11px] text-[#998f8a] hover:text-white hover:bg-white/5 transition-colors cursor-pointer"
                aria-label="Clear the active cluster and unmount the canvas"
              >
                <RotateCcw size={12} /> Reset focus
              </button>
            )}

            {!panelOpen && (
              <button
                type="button"
                onClick={() => setPanel(true)}
                className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1f1c1a] px-2.5 py-1 text-[11px] font-medium text-[#f5f0ed] hover:bg-[#2a2622] transition-colors cursor-pointer"
                aria-label="Open graph agent panel"
              >
                <PanelRightOpen size={13} />
                Agent
              </button>
            )}
          </div>
        </div>

        {/* Canvas */}
        <div className="relative min-h-0 flex-1">
          <GraphCanvas cluster={graph?.id === activeClusterId ? graph : null} onPhotoHover={setHoverPhoto} />

          {/* Empty state guidance when no cluster is mounted */}
          {!graph && clusters.length === 0 && (
            <div className="absolute inset-0 flex flex-col items-center justify-center p-6 text-center pointer-events-none">
              <div className="flex h-16 w-16 items-center justify-center rounded-2xl border border-white/10 bg-white/5 text-[#FCBC00] shadow-xl">
                <Network size={32} />
              </div>
              <h3 className="mt-4 text-base font-semibold text-[#f5f0ed]">
                Agent-Driven Media Graph
              </h3>
              <p className="mt-1.5 max-w-sm text-xs text-[#998f8a] leading-relaxed">
                Ask the assistant to explore your media spatially. Your photos will be grouped into clusters (people, events, places) that expand onto this canvas.
              </p>
              {!panelOpen ? (
                <button
                  type="button"
                  onClick={() => setPanel(true)}
                  className="mt-4 pointer-events-auto flex items-center gap-2 rounded-xl bg-[#FCBC00] px-4 py-2 text-xs font-semibold text-black hover:bg-[#e5aa00] transition-colors cursor-pointer shadow-lg shadow-[#FCBC00]/10"
                >
                  <Sparkles size={14} />
                  Open Assistant to Start
                </button>
              ) : (
                <div className="mt-4 flex items-center gap-2 rounded-xl border border-white/10 bg-white/5 px-3 py-1.5 text-xs text-[#FCBC00]/90">
                  <Sparkles size={13} className="text-[#FCBC00]" />
                  <span>Use the assistant panel on the right to search or choose a prompt</span>
                </div>
              )}
            </div>
          )}

          {!graph && clusters.length > 0 && !activeClusterId && (
            <div className="absolute inset-0 flex flex-col items-center justify-center p-6 text-center pointer-events-none">
              <div className="flex h-12 w-12 items-center justify-center rounded-xl border border-white/10 bg-white/5 text-[#FCBC00]">
                <Network size={24} />
              </div>
              <h3 className="mt-3 text-sm font-semibold text-[#f5f0ed]">
                Select a Cluster Below
              </h3>
              <p className="mt-1 max-w-xs text-xs text-[#998f8a]">
                Click any cluster card along the bottom strip to mount and explore its network.
              </p>
              {clusters[0] && (
                <button
                  type="button"
                  onClick={() => void promote(clusters[0].id)}
                  className="mt-3 pointer-events-auto flex items-center gap-2 rounded-xl bg-[#FCBC00] px-4 py-2 text-xs font-semibold text-black hover:bg-[#e5aa00] transition-colors cursor-pointer shadow-lg shadow-[#FCBC00]/10"
                >
                  Mount &quot;{clusters[0].label}&quot;
                </button>
              )}
            </div>
          )}

          {hoverPhoto && (
            <div className="pointer-events-none absolute left-3 top-3 max-w-[260px] rounded-xl border border-white/10 bg-black/85 px-3 py-2 text-[11px] text-gray-200 shadow-xl">
              <p className="truncate">{hoverPhoto.caption || hoverPhoto.filename}</p>
              {hoverPhoto.ai_summary && (
                <p className="mt-0.5 truncate text-[10px] text-[#998f8a]">{hoverPhoto.ai_summary}</p>
              )}
            </div>
          )}

          {/* §6 canvas-center error surface */}
          {error && (
            <div
              ref={errorRef}
              role="alert"
              tabIndex={-1}
              className="absolute inset-x-0 top-1/2 mx-auto w-fit max-w-md -translate-y-1/2 rounded-2xl border border-white/15 bg-black/90 px-5 py-4 text-center shadow-2xl"
            >
              <p className="text-sm font-medium text-[#f5f0ed]">
                {needsFilter ? 'Add a filter — filter before expand' : 'Expand failed'}
              </p>
              <p className="mt-1 text-xs text-[#998f8a]">
                {needsFilter
                  ? 'Your library has more than 4,000 photos. Apply an attribute filter to narrow the expansion candidate universe.'
                  : error}
              </p>
              {needsFilter ? (
                <div className="mt-3 flex flex-wrap justify-center gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      setAttributeFilter({ contentTypeNot: ['screenshot', 'document'] });
                      dismissError();
                      if (activeClusterId) void promote(activeClusterId);
                    }}
                    className="rounded-lg border border-[#FCBC00]/50 bg-[#FCBC00]/10 px-3 py-1.5 text-[11px] font-semibold text-[#FCBC00] hover:bg-[#FCBC00]/20 cursor-pointer"
                  >
                    Exclude Screens & Docs
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setAttributeFilter({ isFavorite: true });
                      dismissError();
                      if (activeClusterId) void promote(activeClusterId);
                    }}
                    className="rounded-lg border border-white/20 bg-white/10 px-3 py-1.5 text-[11px] font-medium text-white hover:bg-white/20 cursor-pointer"
                  >
                    Favorites Only
                  </button>
                  <button
                    type="button"
                    onClick={dismissError}
                    className="rounded-lg border border-white/10 px-3 py-1.5 text-[11px] text-[#998f8a] hover:text-white cursor-pointer"
                  >
                    Dismiss
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  onClick={dismissError}
                  className="mt-3 rounded-lg border border-[#FCBC00]/50 bg-[#FCBC00]/10 px-3 py-1.5 text-[11px] font-semibold text-[#FCBC00] hover:bg-[#FCBC00]/20 cursor-pointer"
                >
                  Dismiss
                </button>
              )}
            </div>
          )}
        </div>

        {/* Summary strip */}
        <ClusterSummaries />
      </div>

      {/* Agent rail (collapsible, sessionStorage per D9) */}
      <GraphAgentPanel open={panelOpen} onToggle={handleTogglePanel} />
    </div>
  );
};
