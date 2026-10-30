/**
 * MediaGraph types — docs/spec/media-graph.md §4.2.
 *
 * These mirror the M2 backend contract (spec §3.5/§3.6) after normalization:
 * the wire is snake_case (`seed_ids`, `more_available`); `wire.ts` performs the
 * case fold at the store boundary and nothing downstream sees snake_case.
 *
 * Node id discipline (D1): photos are leaves (`p:{id}`), hubs are
 * `person:{id}` | `event:{id}` | `place:{slug}`.
 */
import type { Photo } from '../../types';
// Re-exported so consumers of this module can reference the underlying user
// type without a second import path (store/types local convention).
export type { Photo };

/** Per-cluster summary derived from a focus-mode result chunk (spec §3.6). */
export interface ClusterSummary {
  id: string;
  label: string;
  seedIds: Photo['id'][];
  count: number;
}

/**
 * One canvas node. Photo nodes carry the full `Photo` payload + `thumbUrl`
 * (already resolved through `resolveUrl`, NOT a raw `${API_BASE}` string —
 * AGENTS.md credential rule). Hub nodes carry `label` + `degree`; place hubs
 * additionally carry geographic `coordinates`. No layout x/y anywhere — the
 * canvas computes layout client-side (D2).
 */
export interface GraphNode {
  id: string;
  type: 'photo' | 'person' | 'event' | 'place';
  label?: string;
  degree: number;
  isSeed?: boolean;
  photo?: Photo;
  thumbUrl?: string;
  coordinates?: { lat: number; lng: number };
}

/** One canvas edge. Only `kind: 'similar'` carries a 3-decimal `sim`. */
export interface GraphEdge {
  source: string;
  target: string;
  kind: 'depicts' | 'part_of' | 'similar' | 'belong_to';
  sim?: number;
}

/** The mounted subgraph of the active cluster (spec §3.5 response). */
export interface GraphCluster {
  /** Server cluster id, echoed back. */
  id: string;
  label: string;
  nodes: GraphNode[];
  edges: GraphEdge[];
  /** Photos in the cluster universe before legibility pruning (totals). */
  totals?: number;
  /** Server `more_available` — the "+ deepen" affordance (spec §4.5). */
  moreAvailable: boolean;
}

/* ─────────────────────────── wire shapes (snake_case) ────────────────────── */

/** Cluster summary as it appears on the focus-mode result chunk (§3.6). */
export interface WireClusterSummary {
  id: string;
  label: string;
  seed_ids: Array<Photo['id']>;
  hubs?: Array<{ hub: string; label: string; members: number }>;
}

/** One graph node from `POST /agent/graph/expand` (§3.5). */
export interface WireNode {
  id: string;
  type: string;
  label?: string;
  degree: number;
  member_count?: number;
  is_seed?: boolean;
  photo?: Photo;
  thumb_url?: string;
  coordinates?: { lat: number; lng: number };
}

/** One edge from the expansion response (§3.5). */
export interface WireEdge {
  source: string;
  target: string;
  kind: string;
  sim?: number;
}

/** The full 200 body of `POST /agent/graph/expand`. */
export interface WireExpandResponse {
  cluster_id: string;
  nodes: WireNode[];
  edges: WireEdge[];
  hubs: Array<{ id: string; member_count: number }>;
  totals: {
    photos_in_cluster_universe: number;
    nodes_returned: number;
    edges_returned: number;
  };
  more_available: boolean;
}

/**
 * The focus-mode result chunk the NDJSON stream carries (spec §3.6). Only
 * focus turns include `clusters`/`graph_mode` — admission is by feature
 * detection (`clusters` present and non-empty), never by position.
 */
export interface AgentResultChunk {
  type: 'result';
  text?: string;
  photos?: Photo[];
  graph_mode?: boolean;
  clusters?: WireClusterSummary[];
}

/**
 * Persisted graph context (§3.6, D6) — returned by
 * `GET /agent/sessions/:id` as a decoded `graph_context` message field.
 * Kept here so M4's session re-seed is purely additive (M3 hydrates these
 * through the same store path).
 */
export interface WireGraphContext {
  v: 1;
  graph_mode: boolean;
  active_cluster_id: string | null;
  clusters: WireClusterSummary[];
  universe_size?: number;
}
