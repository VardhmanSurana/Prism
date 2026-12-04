/**
 * mediaGraphStore — media-graph M3, docs/spec/media-graph.md §4.3.
 *
 * Single Zustand store; NO imports from other stores (D10): the graph is
 * downstream of the agent's result chunks only. Photos are *copied* at
 * hydrate time (indexed by id for actions/summaries) — the agent store keeps
 * its own objects and neither ever mutates the other's.
 *
 * Deepening memory (§4.5): `expandedSeenCount[clusterId]` counts nodes seen
 * across expansions (the spec's field); `deepenRounds[clusterId]` is the
 * internal round counter the "+ deepen" chip drives — max_nodes ascends
 * 180 → +120 per round, clamped 40..400 exactly like the server.
 */
import { create } from 'zustand';

import {
  AgentResultChunk,
  ClusterSummary,
  GraphCluster,
  Photo,
  WireGraphContext,
} from '../components/MediaGraph/types';
import {
  graphClusterFromWire,
  hydrateClusters,
} from '../components/MediaGraph/wire';
import {
  clampMaxNodes,
  DEFAULT_MAX_NODES,
  DEEPEN_STEP,
  expandCluster,
} from '../components/MediaGraph/expandApi';
import { photoSrc } from '../constants';

/** sessionStorage key for the panel transition (D9: session scope only). */
const PANEL_KEY = 'prism_media_graph_panel';

export interface MediaGraphFilter {
  contentTypeNot?: string[];
  isFavorite?: boolean;
  dateRange?: string[];
}

interface MediaGraphState {
  clusters: ClusterSummary[];
  activeClusterId: string | null;
  graph: GraphCluster | null;
  /** Per-cluster deepening memory: cumulative nodes seen (spec §4.3). */
  expandedSeenCount: Record<string, number>;
  /** Internal deepening counter per cluster (drives the +120 ascend). */
  deepenRounds: Record<string, number>;
  /** Photos copied from result chunks at hydrate, indexed for actions. */
  photosById: Record<string, Photo>;
  /** Resolved thumbnail URL per photo id (contact sheets, canvas). */
  thumbByPhotoId: Record<string, string>;
  panelOpen: boolean;
  busy: boolean;
  error?: string;
  /** True when `error` is the 413 contract — the add-a-filter affordance. */
  needsFilter: boolean;
  /** Active attribute filter for universe pruning before expand (§2.5). */
  attributeFilter: MediaGraphFilter;
  /** Session id the panel chats/expand with (never persisted — D9). */
  sessionId: string | null;

  hydrateFromResult(chunk: AgentResultChunk | WireGraphContext): void;
  /** §4.5 step 1: mark active + fire expand. */
  promote(id: string): Promise<void>;
  /** §4.5 step 4: "+ deepen" — same expand, max_nodes raised by 120. */
  deepen(): Promise<void>;
  /** §4.5 step 2: incremental merge of an expansion response. */
  applyExpansion(clusterId: string, subgraph: GraphCluster): void;
  /** §4.3: on view exit, NOT on message select. */
  clearFocus(): void;
  /** M4 hook-up ("re-focus" from a session message): promote + open panel. */
  agentJumpTo(clusterId: string): void;
  setPanel(open: boolean): void;
  setSessionId(id: string | null): void;
  setAttributeFilter(filter: Partial<MediaGraphFilter>): void;
  clearAttributeFilter(): void;
  dismissError(): void;
}

/** maxNodesFor - The request budget for a cluster's nth expansion. */
const maxNodesFor = (rounds: number): number =>
  clampMaxNodes(DEFAULT_MAX_NODES + DEEPEN_STEP * Math.max(0, rounds));

const initialPanelOpen = (): boolean => {
  try {
    if (typeof window === 'undefined' || !window.sessionStorage) return true;
    return sessionStorage.getItem(PANEL_KEY) !== 'closed';
  } catch {
    return true;
  }
};

const persistPanel = (open: boolean): void => {
  try {
    if (typeof window === 'undefined' || !window.sessionStorage) return;
    if (open) sessionStorage.removeItem(PANEL_KEY);
    else sessionStorage.setItem(PANEL_KEY, 'closed');
  } catch {
    // Storage refused (sandbox/test): the in-memory value still flows.
  }
};

/**
 * useMediaGraphStore - The single media-graph store. Leaf-level: imports
 * types, wire helpers, the expand client, and constants only — no app store
 * deps so the graph view cannot drag the gallery into its module graph.
 */
export const useMediaGraphStore = create<MediaGraphState>((set, get) => ({
  clusters: [],
  activeClusterId: null,
  graph: null,
  expandedSeenCount: {},
  deepenRounds: {},
  photosById: {},
  thumbByPhotoId: {},
  panelOpen: initialPanelOpen(),
  busy: false,
  error: undefined,
  needsFilter: false,
  attributeFilter: {},
  sessionId: null,

  /**
   * hydrateFromResult - §4.3: consumes a focus-mode result chunk (or a
   * persisted `graph_context` for M4's re-seed), copies photos into the
   * local index, and indexes clusters by id. Legacy chunks without clusters
   * are a no-op — byte-behaviour-identical to pre-M3 streams.
   */
  hydrateFromResult: (chunk) => {
    const clusters = hydrateClusters(chunk);
    // Legacy / clarify / summary chunk: leave everything untouched.
    if (!clusters) return;

    // Copy photo payloads out of the agent's array (spec §4.3: objects
    // copied, none retained) and resolve thumbnail URLs once, here. The
    // union narrows on `type` — a persisted graph_context carries none.
    const photosById = { ...get().photosById };
    const thumbByPhotoId = { ...get().thumbByPhotoId };
    const result = (('type' in chunk) && (chunk as AgentResultChunk).type === 'result'
      ? (chunk as AgentResultChunk)
      : null);
    if (result && Array.isArray(result.photos)) {
      for (const photo of result.photos as Photo[]) {
        const key = String(photo.id);
        photosById[key] = { ...photo };
        if (!thumbByPhotoId[key] && photo.url) {
          thumbByPhotoId[key] = photoSrc(photo, 96);
        }
      }
    }

    const previous = get();
    // Stale-tolerant: a rehydrate whose active cluster vanished un-promotes
    // (single-active invariant), but a failed expand never clears a mounted
    // graph — errors and rehydrate are different channels.
    const staleActive =
      previous.activeClusterId && !clusters.some((c) => c.id === previous.activeClusterId);

    set({
      clusters,
      photosById,
      thumbByPhotoId,
      error: undefined,
      needsFilter: false,
      ...(staleActive || !previous.activeClusterId
        ? { activeClusterId: null, graph: null, expandedSeenCount: {} }
        : {}),
    });
  },

  /**
   * promote - Marks the single active cluster and fires the §4.5 expansion.
   * Switching clusters clears the previous active + mounted graph before the
   * new response lands (busy keeps the strip honest meanwhile).
   */
  promote: async (id) => {
    const cluster = get().clusters.find((c) => c.id === id);
    if (!cluster || get().busy) return;
    // Already-active and mounted: re-click is not re-expand — "deepen" is
    // that gesture and a double-expand would restart the layout.
    if (get().activeClusterId === id && get().graph) return;

    const switching = get().activeClusterId !== id;
    set({
      activeClusterId: id,
      // Deepening memory is per-cluster keyed (spec's record shape) so a
      // switch-back keeps other clusters' counts; the new cluster's own
      // round counter restarts at 0 below.
      graph: switching ? null : get().graph,
      busy: true,
      error: undefined,
      needsFilter: false,
    });
    set((s) => ({ deepenRounds: { ...s.deepenRounds, [id]: 0 } }));
    await runExpand(set, get, cluster, false);
  },

  /**
   * deepen - §4.5 step 4: the deliberate second gesture. max_nodes ascends
   * by 120 per round; the response merges incrementally.
   */
  deepen: async () => {
    const { activeClusterId, clusters, busy } = get();
    if (!activeClusterId || busy) return;
    const cluster = clusters.find((c) => c.id === activeClusterId);
    if (!cluster) return;
    set({ busy: true, error: undefined, needsFilter: false });
    // Pre-increment: runExpand reads the round count for its max_nodes.
    set((s) => ({
      deepenRounds: { ...s.deepenRounds, [activeClusterId]: (s.deepenRounds[activeClusterId] ?? 0) + 1 },
    }));
    await runExpand(set, get, cluster, true);
  },

  /**
   * applyExpansion - §4.5: incremental merge into the mounted subgraph.
   * Existing node objects keep their identity (the canvas maps over the same
   * refs so simulated positions survive); new nodes/edges are appended and
   * deduped; `expandedSeenCount` bumps; moreAvailable refreshes.
   */
  applyExpansion: (clusterId, subgraph) => {
    const previous = get().graph;
    if (!previous || previous.id !== clusterId) {
      // First expansion for this cluster: mount wholesale.
      const seen = get().expandedSeenCount;
      set({
        graph: subgraph,
        expandedSeenCount: {
          ...seen,
          [clusterId]: (seen[clusterId] ?? 0) + subgraph.nodes.length,
        },
        busy: false,
      });
      return;
    }

    const nodeById = new Map(previous.nodes.map((n) => [n.id, n]));
    for (const node of subgraph.nodes) {
      const prevNode = nodeById.get(node.id);
      nodeById.set(node.id, prevNode
        ? { ...prevNode, degree: node.degree, isSeed: node.isSeed }
        : node);
    }
    const edgeKey = (e: { source: string; target: string; kind: string }) =>
      `${e.source}|${e.target}|${e.kind}`;
    const edgeKeys = new Set(previous.edges.map(edgeKey));
    const edges = [...previous.edges, ...subgraph.edges.filter((e) => !edgeKeys.has(edgeKey(e)))];

    const seen = get().expandedSeenCount;
    const freshCount = nodeById.size - previous.nodes.length;
    set({
      graph: {
        ...previous,
        nodes: [...nodeById.values()],
        edges,
        totals: subgraph.totals ?? previous.totals,
        // §6 error-handling union: the fresh response refreshes the flag.
        moreAvailable: subgraph.moreAvailable,
      },
      expandedSeenCount: {
        ...seen,
        [clusterId]: (seen[clusterId] ?? 0) + Math.max(0, freshCount),
      },
      busy: false,
    });
  },

  /**
   * clearFocus - §4.3: "on view exit, NOT on message select." Un-promotes
   * the active cluster and unmounts the canvas but keeps the summary strip
   * so a re-entering user still sees the last decomposition.
   */
  clearFocus: () => {
    set({ activeClusterId: null, graph: null, expandedSeenCount: {}, busy: false });
  },

  /** agentJumpTo - "re-focus": promote + surface the agent panel. */
  agentJumpTo: (clusterId) => {
    set({ panelOpen: true });
    void get().promote(clusterId);
  },

  setPanel: (open) => {
    persistPanel(open);
    set({ panelOpen: open });
  },

  setSessionId: (id) => set({ sessionId: id }),

  setAttributeFilter: (filter) =>
    set((s) => ({ attributeFilter: { ...s.attributeFilter, ...filter } })),

  clearAttributeFilter: () => set({ attributeFilter: {} }),

  dismissError: () => set({ error: undefined, needsFilter: false }),
}));

/**
 * runExpand - Fires the expansion request and settles state; shared by
 * promote (rounds 0) and deepen (rounds n) so the two gestures cannot drift.
 * On success the subgraph flows through applyExpansion (incremental merge).
 */
const runExpand = async (
  set: (partial: Partial<MediaGraphState>) => void,
  get: () => MediaGraphState,
  cluster: ClusterSummary,
  deepen: boolean
): Promise<void> => {
  const state = get();
  const activeId = state.activeClusterId;
  const rounds = deepen ? state.deepenRounds[activeId ?? ''] ?? 0 : 0;
  const filter = state.attributeFilter;
  const attributeFilter = {
    ...(filter.contentTypeNot?.length ? { content_type_not: filter.contentTypeNot } : {}),
    ...(filter.isFavorite !== undefined ? { is_favorite: filter.isFavorite } : {}),
    ...(filter.dateRange?.length ? { date_range: filter.dateRange } : {}),
  };
  const outcome = await expandCluster({
    sessionId: state.sessionId ?? undefined,
    clusterId: cluster.id,
    seedIds: cluster.seedIds,
    active: true,
    attributeFilter,
    maxNodes: maxNodesFor(rounds),
  });

  if (!outcome.ok) {
    // §6: failures never clear an already-mounted graph; stale-tolerant.
    set({
      busy: false,
      error: outcome.error,
      needsFilter: outcome.needsFilter,
    });
    return;
  }

  const subgraph = graphClusterFromWire(outcome.data, cluster.label);
  if (!subgraph) {
    set({ busy: false, error: 'The graph service returned an unreadable response', needsFilter: false });
    return;
  }
  // A switch raced the flight: the response belongs to a cluster nobody
  // wants anymore — drop it silently.
  if (get().activeClusterId !== cluster.id) return;

  get().applyExpansion(cluster.id, subgraph);
};
