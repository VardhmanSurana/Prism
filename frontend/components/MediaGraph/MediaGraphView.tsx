/**
 * MediaGraphView — media-graph M3, spec §4.1/§4.4: the full-screen view the
 * router mounts. Shell = canvas (owns the screen, like agent/map) + cluster
 * summary strip + collapsible agent rail + the §6 canvas-center error
 * surface (the 413 "add a filter" prompt included).
 */
import React, { useEffect, useState } from 'react';
import { RotateCcw, MapPin } from 'lucide-react';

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
  const graph = useMediaGraphStore((s) => s.graph);
  const activeClusterId = useMediaGraphStore((s) => s.activeClusterId);
  const clearFocus = useMediaGraphStore((s) => s.clearFocus);
  const dismissError = useMediaGraphStore((s) => s.dismissError);
  const error = useMediaGraphStore((s) => s.error);
  const needsFilter = useMediaGraphStore((s) => s.needsFilter);
  const busy = useMediaGraphStore((s) => s.busy);
  const setSessionId = useMediaGraphStore((s) => s.setSessionId);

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
          {activeClusterId && (
            <button
              type="button"
              onClick={clearFocus}
              className="flex items-center gap-1 rounded-lg border border-white/10 px-2.5 py-1.5 text-[11px] text-[#998f8a] hover:text-white hover:bg-white/5 transition-colors cursor-pointer"
              aria-label="Clear the active cluster and unmount the canvas"
            >
              <RotateCcw size={12} /> Reset focus
            </button>
          )}
        </div>

        {/* Canvas */}
        <div className="relative min-h-0 flex-1">
          <GraphCanvas cluster={graph?.id === activeClusterId ? graph : null} onPhotoHover={setHoverPhoto} />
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
              <p className="mt-1 text-xs text-[#998f8a]">{error}</p>
              <button
                type="button"
                onClick={dismissError}
                className="mt-3 rounded-lg border border-[#FCBC00]/50 bg-[#FCBC00]/10 px-3 py-1.5 text-[11px] font-semibold text-[#FCBC00] hover:bg-[#FCBC00]/20 cursor-pointer"
              >
                {needsFilter ? 'OK, add a filter' : 'Dismiss'}
              </button>
            </div>
          )}
        </div>

        {/* Summary strip */}
        <ClusterSummaries />
      </div>

      {/* Agent rail (collapsible, sessionStorage per D9) */}
      <GraphAgentPanel open={panelOpen} onToggle={() => setPanel(!panelOpen)} />
    </div>
  );
};
