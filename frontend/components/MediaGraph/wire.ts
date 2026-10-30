/**
 * wire.ts — snake_case ➜ camelCase normalization at the store boundary
 * (docs/spec/media-graph.md §4.2 prompt: "normalize to camelCase at the store
 * boundary"). Every helper is total: malformed/absent fields degrade to empty
 * rather than throwing (spec §6 leniency rule).
 */
import {
  AgentResultChunk,
  ClusterSummary,
  GraphCluster,
  GraphEdge,
  GraphNode,
  Photo,
  WireClusterSummary,
  WireEdge,
  WireExpandResponse,
  WireGraphContext,
  WireNode,
} from './types';

/** Photo-node ids are `p:{id}`; hub ids arrive from the server verbatim. */
export const photoNodeId = (photoId: Photo['id']): string => `p:${photoId}`;

const isGraphNodeIdLeaf = (id: string): boolean => id.startsWith('p:');

const nodeTypeFallback = (node: WireNode): GraphNode['type'] =>
  isGraphNodeIdLeaf(node.id) ? 'photo' : 'place';

/** One wire node ➜ camelCase GraphNode. Malformed rows are dropped. */
export const nodeFromWire = (node: WireNode): GraphNode | null => {
  if (!node || typeof node.id !== 'string') return null;
  return {
    id: node.id,
    type: nodeTypeFallback(node),
    label: node.label,
    degree: typeof node.degree === 'number' ? node.degree : 0,
    isSeed: node.is_seed === true,
    photo: node.photo,
    thumbUrl: node.thumb_url,
    coordinates: node.coordinates,
  };
};

const EDGE_KINDS: GraphEdge['kind'][] = ['depicts', 'part_of', 'similar', 'belong_to'];

/** One wire edge ➜ GraphEdge; unknown kinds are dropped (leniency). */
export const edgeFromWire = (edge: WireEdge): GraphEdge | null => {
  if (!edge || typeof edge.source !== 'string' || typeof edge.target !== 'string') return null;
  if (!(EDGE_KINDS as string[]).includes(edge.kind)) return null;
  return {
    source: edge.source,
    target: edge.target,
    kind: edge.kind as GraphEdge['kind'],
    sim: typeof edge.sim === 'number' ? Math.round(edge.sim * 1000) / 1000 : undefined,
  };
};

/** Wire cluster summary ➜ camelCase summary (seed order preserved). */
export const clusterSummaryFromWire = (c: WireClusterSummary): ClusterSummary | null => {
  if (!c || typeof c.id !== 'string') return null;
  const seedIds = Array.isArray(c.seed_ids) ? c.seed_ids.filter((id) => id != null) : [];
  return {
    id: c.id,
    label: typeof c.label === 'string' && c.label.length > 0 ? c.label : 'Untitled cluster',
    seedIds,
    count: seedIds.length,
  };
};

/** The 200 body of `POST /agent/graph/expand` ➜ GraphCluster. */
export const graphClusterFromWire = (
  response: WireExpandResponse,
  fallbackLabel: string
): GraphCluster | null => {
  if (!response) return null;
  const nodes = (response.nodes ?? [])
    .map(nodeFromWire)
    .filter((n): n is GraphNode => n !== null);
  const edges = (response.edges ?? [])
    .map(edgeFromWire)
    .filter((e): e is GraphEdge => e !== null);
  return {
    id: response.cluster_id,
    label: fallbackLabel,
    nodes,
    edges,
    totals: response.totals?.photos_in_cluster_universe ?? undefined,
    moreAvailable: response.more_available === true,
  };
};

/**
 * hydrateClusters — Normalizes a focus-mode result chunk OR a persisted
 * graph_context (spec §3.6) into the store's cluster list. `clusters` absent/
 * empty → null so callers can skip hydration entirely (legacy no-op rule).
 */
export const hydrateClusters = (
  chunk: AgentResultChunk | WireGraphContext | null | undefined
): ClusterSummary[] | null => {
  const raw = chunk?.clusters;
  if (!Array.isArray(raw) || raw.length === 0) return null;
  const clusters = raw
    .map(clusterSummaryFromWire)
    .filter((c): c is ClusterSummary => c !== null);
  return clusters.length > 0 ? clusters : null;
};

/**
 * summaryPhotoIds — All photo ids a summary card should show, capped at the
 * 3×3 contact sheet (top-9 seeds).
 */
export const contactSheetPhotoIds = (cluster: ClusterSummary, cap = 9): Photo['id'][] =>
  cluster.seedIds.slice(0, cap);
