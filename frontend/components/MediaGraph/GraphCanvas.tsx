/**
 * GraphCanvas — media-graph M3, spec §4.4 (D2: react-force-graph-2d).
 *
 * The library draws nothing itself here (`nodeCanvasObjectMode: 'replace'`)
 * — this module paints every node and edge so glow/dim/label rules live in
 * one pass. Layout is fully client-side; the only coordinates that arrive
 * from the backend are geographic (place hubs, used for nothing here).
 *
 * Entry ceremony (§4.5 step 2): nodes revealed by an expansion enter pinned
 * at the active cluster's centroid (or canvas centre on first compose) and
 * are released with a 600 ms ease — the previous sim state of surviving
 * nodes is preserved because the canvas merges into a persistent node-object
 * list rather than re-mounting graphData from scratch on every merge.
 */
import React, { useCallback, useEffect, useRef, useState } from 'react';
import ForceGraph2D, { ForceGraphMethods } from 'react-force-graph-2d';

import { GraphCluster, GraphNode, Photo } from './types';
import { useReducedMotion } from '../../hooks/useReducedMotion';
import { photoSrc } from '../../constants';

/** §4.5/§5: strict legibility cap — at most 180 nodes are ever painted. */
export const MAX_PAINTED_NODES = 180;
/** Radius exponent (§4.4): a 300-member hub must not swamp 30 leaves. */
const HUB_RADIUS_EXPONENT = 0.7;
/** Photo thumbnails render as 40 px circles (spec §4.4). */
const PHOTO_NODE_RADIUS = 20;
/** Hub label truncation threshold (§4.4): > 16 chars takes an ellipsis. */
const HUB_LABEL_MAX = 16;

/** Theme ink: the view's canvas sits on the app's near-black base. */
const BG = '#151312';
/** Relationship `kind` colours — Tailwind-appropriate hex (spec §4.4). */
export const EDGE_COLORS: Record<string, string> = {
  depicts: '#60a5fa', // blue-400 — people
  part_of: '#fbbf24', // amber-400 — events
  similar: '#9ca3af', // gray-400 — similarity
  belong_to: '#4ade80', // green-400 — places
};
const EDGE_ALPHA: Record<string, string> = {
  depicts: 'cc',
  part_of: 'cc',
  similar: '55',
  belong_to: 'cc',
};

/* ───────────────── thumbnail cache — module-level, shared across repaints ── */

const imageCache = new Map<string, HTMLImageElement>();
let rafPending = false;
const repaintListeners = new Set<() => void>();

const notifyImageLoaded = () => {
  if (rafPending) return;
  rafPending = true;
  if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
    window.requestAnimationFrame(() => {
      rafPending = false;
      repaintListeners.forEach((fn) => fn());
    });
  } else {
    rafPending = false;
    repaintListeners.forEach((fn) => fn());
  }
};

/**
 * getThumbImage - Synchronously claim a slot in the cache, kicking off the
 * (async) load once; repainting until load completes is cheap because a
 * missing image draws as the placeholder circle. Notifies listeners on load
 * so a settled simulation repaints without waiting for mouse movement.
 */
const getThumbImage = (node: GraphNode): HTMLImageElement | null => {
  const url = node.thumbUrl;
  if (!url) return null;
  const cached = imageCache.get(url);
  if (cached) return cached.complete && cached.naturalWidth > 0 ? cached : null;
  if (typeof window === 'undefined' || typeof Image === 'undefined') return null;
  const img = new Image();
  img.decoding = 'async';
  img.referrerPolicy = 'same-origin';
  img.onload = notifyImageLoaded;
  img.src = url;
  img.crossOrigin = 'anonymous';
  imageCache.set(url, img);
  return null;
};

/**
 * thumbUrlForPhoto - Resolve a Photo payload to a media URL (auth token
 * attached via constants) — the same path every thumbnail in the app uses.
 */
const thumbUrlForPhoto = (photo: Photo | undefined, size = 112): string | undefined =>
  photo ? photoSrc(photo, size) : undefined;

/* ─────────────────────────────── data shaping ─────────────────────────────── */

type SimNode = GraphNode & {
  __node: GraphNode;
  /** Sim/space props force-graph augments; our paint + pin logic reads them. */
  x?: number;
  y?: number;
  fx?: number;
  fy?: number;
  __pinnedAt?: number;
  [extra: string]: unknown;
};
type SimLink = { source: string; target: string; kind: string; __paint: string };

/**
 * limitNodes - The painted subset of a subgraph (≤ MAX_PAINTED_NODES). The
 * backend's pack order (seeds → similarity → hubs) ranks legibility, so the
 * cut keeps the head of the list — no re-priority tricks here.
 */
export const limitNodes = (cluster: GraphCluster): GraphNode[] =>
  cluster.nodes.slice(0, MAX_PAINTED_NODES);

/**
 * buildGraphData - Merge semantics: the SAME node objects survive across
 * merges (keyed by id) so force-graph keeps their simulated x/y — the
 * spec's "alpha preserved, never restarted" ceremony. Newly arrived nodes
 * are pinned at the centroid of the existing ones (or the canvas centre on
 * first compose) and released after the 600 ms ease.
 */
export const buildGraphData = (
  cluster: GraphCluster,
  previous: { nodes: SimNode[]; links: SimLink[] } | null,
  centre: { x: number; y: number },
  updatedAt: number,
  pin: boolean
): { nodes: SimNode[]; links: SimLink[] } => {
  const visible = limitNodes(cluster);
  const previousById = new Map((previous?.nodes ?? []).map((n) => [n.id, n]));

  const cx =
    previousById.size > 0
      ? [...previousById.values()].reduce((acc, n) => acc + (n.x ?? 0), 0) / previousById.size
      : centre.x;
  const cy =
    previousById.size > 0
      ? [...previousById.values()].reduce((acc, n) => acc + (n.y ?? 0), 0) / previousById.size
      : centre.y;

  const golden = Math.PI * (3 - Math.sqrt(5)); // phyllotaxis spread for pins
  const painted = visible.map((node, index) => {
    const pre = previousById.get(node.id);
    if (pre) {
      pre.__node = node;
      pre.label = node.label;
      pre.degree = node.degree;
      pre.thumbUrl = node.thumbUrl ?? pre.thumbUrl;
      return pre;
    }
    // Fresh arrival: pinned position, released by the 600 ms ease below.
    const r = 14 * Math.sqrt(index) + 8;
    const theta = index * golden;
    // Fresh arrivals pin on EVERY expansion (§4.5 step 2): enter at the
    // parent-cluster centroid, released by the 600 ms ease. Survivors take
    // the early-return branch and keep their simulated coordinates.
    const pinned = pin;
    const sim: SimNode = {
      ...node,
      thumbUrl: node.thumbUrl ?? (node.photo ? thumbUrlForPhoto(node.photo) : undefined),
      __node: node,
      x: pinned ? cx + Math.cos(theta) * r : undefined,
      y: pinned ? cy + Math.sin(theta) * r : undefined,
      fx: pinned ? cx + Math.cos(theta) * r : undefined,
      fy: pinned ? cy + Math.sin(theta) * r : undefined,
      __pinnedAt: pinned ? updatedAt : undefined,
    };
    return sim;
  });

  const paintedIds = new Set(painted.map((n) => n.id));
  const links: SimLink[] = cluster.edges
    .filter((e) => paintedIds.has(e.source) && paintedIds.has(e.target))
    .map((e) => ({ source: e.source, target: e.target, kind: e.kind, __paint: e.kind }));

  return { nodes: painted, links };
};

const RELEASE_MS = 600;

/**
 * GraphCanvasProps - Props of the canvas mount.
 */
export interface GraphCanvasProps {
  cluster: GraphCluster | null;
  /** Canvas-side hover surface for photo tooltips (parent renders them). */
  onPhotoHover?: (photo: Photo | null) => void;
  className?: string;
}

/**
 * GraphCanvas - force-digraph canvas for the active cluster (§4.4).
 */
export const GraphCanvas: React.FC<GraphCanvasProps> = ({ cluster, onPhotoHover }) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const [dimensions, setDimensions] = useState({ width: 0, height: 0 });
  // Data object identity must be STABLE across merges: the sim reads it.
  const [graphData, setGraphData] = useState<{ nodes: SimNode[]; links: SimLink[] }>({
    nodes: [],
    links: [],
  });
  const [hovered, setHovered] = useState<SimNode | null>(null);
  const reducedMotion = useReducedMotion();
  const graphRef = useRef<ForceGraphMethods | undefined>(undefined);
  const [, setRepaint] = useState(0);

  // Repaint canvas when asynchronously loaded thumbnails complete.
  useEffect(() => {
    const handleRepaint = () => {
      setRepaint((n) => n + 1);
      try {
        (graphRef.current as { refresh?: () => void })?.refresh?.();
      } catch {
        // no-op
      }
    };
    repaintListeners.add(handleRepaint);
    return () => {
      repaintListeners.delete(handleRepaint);
    };
  }, []);

  // Observe the rail-less region the canvas owns.
  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const observer = new ResizeObserver((entries) => {
      const rect = entries[0].contentRect;
      setDimensions({ width: rect.width, height: rect.height });
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // Merge cluster updates into the persistent sim object list. The merge
  // timestamp stamps fresh pins; it is captured inside the effect, not at
  // render, because Date.now is impure (react-hooks/purity).
  useEffect(() => {
    if (!cluster) return;
    const updatedAt = Date.now();
    // eslint-disable-next-line react-hooks/set-state-in-effect -- merging an incoming prop into the sim list is exactly the external-system sync this effect exists for
    setGraphData((previous) =>
      buildGraphData(
        cluster,
        previous.nodes.length > 0 ? previous : null,
        { x: dimensions.width / 2, y: dimensions.height / 2 },
        updatedAt,
        !reducedMotion // reduced-motion skips the pinned-entry ceremony
      )
    );
  }, [cluster, dimensions.width, dimensions.height, reducedMotion]);

  // Release pins after the 600 ms ease (reduced-motion keeps them put).
  useEffect(() => {
    if (reducedMotion) return;
    const timer = window.setTimeout(() => {
      setGraphData((previous) => {
        if (!previous.nodes.some((n) => n.fx !== undefined)) return previous;
        return {
          ...previous,
          nodes: previous.nodes.map((n) =>
            n.fx === undefined ? n : { ...n, fx: undefined, fy: undefined }
          ),
        };
      });
    }, RELEASE_MS);
    return () => window.clearTimeout(timer);
  }, [graphData, reducedMotion]);

  // Recentre on the painted set once per cluster mount (first compose).
  useEffect(() => {
    const graph = graphRef.current;
    if (graph && graphData.nodes.length > 0) {
      graph.zoomToFit(600, 48);
    }
    // Only on cluster identity change, not every tick.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cluster?.id]);

  /* ───────────────────────────── paint pass ─────────────────────────────── */

  const paintNode = useCallback(
    (raw: unknown, ctx: CanvasRenderingContext2D, globalScale: number) => {
      const sim = raw as SimNode;
      const node = sim.__node;
      const x = sim.x ?? 0;
      const y = sim.y ?? 0;
      const isHovered = hovered && hovered.id === sim.id;

      if (node.type === 'photo') {
        // Photo leaf: 40 px circle, clipped thumbnail, glow on seeds/hover.
        const r = isHovered ? PHOTO_NODE_RADIUS + 3 : PHOTO_NODE_RADIUS;
        ctx.beginPath();
        ctx.arc(x, y, r, 0, 2 * Math.PI);
        if (node.isSeed || isHovered) {
          ctx.save();
          ctx.shadowColor = 'rgba(252, 188, 0, 0.55)';
          ctx.shadowBlur = 12;
          ctx.fillStyle = '#26221f';
          ctx.fill();
          ctx.restore();
        } else {
          ctx.fillStyle = '#26221f';
          ctx.fill();
        }
        ctx.strokeStyle = node.isSeed ? 'rgba(252, 188, 0, 0.9)' : 'rgba(255,255,255,0.25)';
        ctx.lineWidth = Math.max(1 / globalScale, 1.2);
        ctx.stroke();

        const img = getThumbImage(node);
        if (img) {
          ctx.save();
          ctx.beginPath();
          ctx.arc(x, y, r, 0, 2 * Math.PI);
          ctx.clip();
          const size = r * 2;
          ctx.drawImage(img, x - r, y - r, size, size);
          ctx.restore();
        } else {
          // Placeholder: gray disc + tiny glyph — never a broken tile.
          ctx.beginPath();
          ctx.arc(x, y, r - 2, 0, 2 * Math.PI);
          ctx.fillStyle = '#3a3634';
          ctx.fill();
          ctx.fillStyle = '#8a7f7a';
          ctx.font = `${10 / globalScale < 8 ? 8 : 10 / globalScale}px sans-serif`;
          ctx.textAlign = 'center';
          ctx.textBaseline = 'middle';
        }
        return;
      }

      // Hub: sublinear radius, relationship-coloured ring, truncated label.
      const members = Math.max(node.degree, 1);
      const radius = Math.max(6, Math.pow(members, HUB_RADIUS_EXPONENT) * 2.1);
      const color = EDGE_COLORS[node.type === 'place' ? 'belong_to' : node.type === 'event' ? 'part_of' : 'depicts'];

      ctx.save();
      ctx.shadowColor = color;
      ctx.shadowBlur = isHovered ? 26 : 14;
      ctx.beginPath();
      ctx.arc(x, y, radius, 0, 2 * Math.PI);
      ctx.fillStyle = 'rgba(30,27,25,0.92)';
      ctx.fill();
      ctx.restore();

      ctx.beginPath();
      ctx.arc(x, y, radius, 0, 2 * Math.PI);
      ctx.strokeStyle = color;
      ctx.lineWidth = Math.max(1.4, 2 / globalScale);
      ctx.stroke();

      if (node.label) {
        const label =
          node.label.length > HUB_LABEL_MAX ? `${node.label.slice(0, HUB_LABEL_MAX)}…` : node.label;
        ctx.fillStyle = '#f5f0ed';
        ctx.font = `${Math.max(9, 11 / globalScale < 9 ? 9 : 11)}px sans-serif`;
        ctx.textAlign = 'center';
        ctx.textBaseline = 'top';
        // Halo behind text so it stays over dark ink.
        ctx.shadowColor = 'rgba(0,0,0,0.9)';
        ctx.shadowBlur = 4;
        ctx.fillText(label, x, y + radius + 3);
      }
    },
    [hovered]
  );

  const paintImmediateNode = useCallback(
    (raw: unknown, _paintColor: string, ctx: CanvasRenderingContext2D) => {
      // Pointer-area proxy: a generous invisible disc so hover/clicks hit.
      const sim = raw as SimNode;
      const radius =
        sim.__node.type === 'photo'
          ? PHOTO_NODE_RADIUS + 4
          : Math.max(10, Math.pow(Math.max(sim.__node.degree, 1), HUB_RADIUS_EXPONENT) * 2.1 + 8);
      ctx.beginPath();
      ctx.arc(sim.x ?? 0, sim.y ?? 0, radius, 0, 2 * Math.PI);
      ctx.globalAlpha = 0;
      ctx.fill();
      ctx.globalAlpha = 1;
    },
    []
  );

  const linkColor = useCallback((raw: unknown) => {
    const link = raw as SimLink;
    const base = EDGE_COLORS[link.__paint] ?? EDGE_COLORS.similar;
    return `${base}${EDGE_ALPHA[link.__paint] ?? '88'}`;
  }, []);

  const handleHover = useCallback(
    (node: unknown, _previous: unknown) => {
      const sim = (node ?? null) as SimNode | null;
      setHovered(sim);
      onPhotoHover?.(sim?.__node.type === 'photo' ? (sim.__node.photo ?? null) : null);
    },
    [onPhotoHover]
  );

  const handleNodeClick = useCallback((raw: unknown) => {
    // Photo leaves cycle the camera; hub clicks are left for M4 referents.
    const sim = raw as SimNode;
    if (sim.__node.type === 'photo') {
      graphRef.current?.zoomToFit(400, 48);
    }
  }, []);

  if (!cluster) return <div ref={containerRef} className="h-full w-full" />;

  return (
    <div
      ref={containerRef}
      className="relative h-full w-full overflow-hidden"
      style={{ background: BG }}
      role="img"
      aria-label="Media graph canvas of the active cluster"
    >
      {dimensions.width > 0 && dimensions.height > 0 && graphData.nodes.length > 0 && (
        <ForceGraph2D
          ref={graphRef}
          graphData={graphData}
          width={dimensions.width}
          height={dimensions.height}
          backgroundColor={BG}
          nodeCanvasObjectMode={() => 'replace'}
          nodeCanvasObject={paintNode}
          nodePointerAreaPaint={paintImmediateNode}
          linkColor={linkColor}
          linkWidth={1}
          onNodeHover={handleHover}
          onNodeClick={handleNodeClick}
          warmupTicks={reducedMotion ? 40 : 16}
          cooldownTicks={reducedMotion ? 40 : Infinity}
          d3AlphaDecay={0.03}
          enableNodeDrag
        />
      )}
      {graphData.nodes.length === 0 && (
        <p className="absolute inset-0 grid place-items-center text-xs text-[#998f8a]">
          Promote a cluster to mount its subgraph.
        </p>
      )}
    </div>
  );
};
