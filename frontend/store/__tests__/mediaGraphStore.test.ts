/**
 * mediaGraphStore tests — spec §7 frontend table (M3): hydrateFromResult
 * indexing, promote single-active invariant, applyExpansion incremental
 * merge + deepening bump, clearFocus, expand error mapping (413 verbatim).
 */
import { describe, it, expect, beforeEach, vi, afterEach } from 'vitest';

import { useMediaGraphStore } from '../../store/mediaGraphStore';
import type { AgentResultChunk, GraphCluster } from '../../components/MediaGraph/types';
import type { ExpandRequest } from '../../components/MediaGraph/expandApi';

vi.mock('../../components/MediaGraph/expandApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../components/MediaGraph/expandApi')>();
  return {
    ...actual,
    expandCluster: vi.fn(),
  };
});

import { expandCluster, clampMaxNodes, DEFAULT_MAX_NODES } from '../../components/MediaGraph/expandApi';

const expandClusterMock = vi.mocked(expandCluster);

const photo = (id: number, url = `/thumbnails/${id}/t.jpg`) => ({
  id,
  url,
  path: `/lib/${id}.jpg`,
  width: 100,
  height: 100,
  date: '2025-07-10T10:00:00Z',
  isFavorite: false,
  filename: `${id}.jpg`,
});

const resultChunkWithClusters: AgentResultChunk = {
  type: 'result',
  text: 'found some',
  photos: [photo(1), photo(2), photo(3)],
  graph_mode: true,
  clusters: [
    { id: 'c1', label: 'August 2025 · 2 photos', seed_ids: [1, 2] },
    { id: 'c2', label: 'Mixed · 1 photos', seed_ids: [3] },
  ],
};

const expansionOk = (clusterId: string, nodes: number[], moreAvailable = false) => ({
  ok: true as const,
  data: {
    cluster_id: clusterId,
    nodes: nodes.map((id) => ({
      id: `p:${id}`,
      type: 'photo',
      degree: 1,
      is_seed: id <= 2,
      photo: photo(id),
      thumb_url: `/thumbnails/${id}/t.jpg`,
    })),
    edges: nodes.slice(1).map((id) => ({ source: `p:${nodes[0]}`, target: `p:${id}`, kind: 'similar', sim: 0.9 })),
    hubs: [],
    totals: { photos_in_cluster_universe: nodes.length, nodes_returned: nodes.length, edges_returned: nodes.length - 1 },
    more_available: moreAvailable,
  },
});

const resetStore = () => {
  useMediaGraphStore.setState({
    clusters: [],
    activeClusterId: null,
    graph: null,
    expandedSeenCount: {},
    deepenRounds: {},
    photosById: {},
    thumbByPhotoId: {},
    panelOpen: true,
    busy: false,
    error: undefined,
    needsFilter: false,
    sessionId: null,
  });
};

describe('mediaGraphStore', () => {
  beforeEach(() => {
    resetStore();
    expandClusterMock.mockReset();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('hydrateFromResult indexes clusters by id and copies photos to the local index', () => {
    const { hydrateFromResult } = useMediaGraphStore.getState();
    hydrateFromResult(resultChunkWithClusters);

    const state = useMediaGraphStore.getState();
    expect(state.clusters).toHaveLength(2);
    expect(state.clusters[0].id).toBe('c1');
    expect(state.clusters[0].seedIds).toEqual([1, 2]);
    expect(state.clusters[0].count).toBe(2);
    // Photos copied, and thumbnail URLs resolved through photoSrc (never raw).
    expect(Object.keys(state.photosById)).toEqual(['1', '2', '3']);
    expect(state.thumbByPhotoId['1']).toContain('http');
    expect(state.activeClusterId).toBeNull(); // no auto-promote
  });

  it('hydrateFromResult is a no-op on legacy chunks without clusters', () => {
    const { hydrateFromResult } = useMediaGraphStore.getState();
    hydrateFromResult({ type: 'result', text: 'ok', photos: [photo(9)] });

    const state = useMediaGraphStore.getState();
    expect(state.clusters).toHaveLength(0);
    expect(state.photosById['9']).toBeUndefined(); // untouched
  });

  it('promote switches the single active cluster and clears the previous graph', async () => {
    expandClusterMock.mockResolvedValue(expansionOk('c1', [1, 2, 3]));
    useMediaGraphStore.getState().hydrateFromResult(resultChunkWithClusters);

    await useMediaGraphStore.getState().promote('c1');
    expect(useMediaGraphStore.getState().activeClusterId).toBe('c1');
    expect(useMediaGraphStore.getState().graph?.id).toBe('c1');
    expect(expandClusterMock).toHaveBeenCalledTimes(1);
    const firstRequest: ExpandRequest = expandClusterMock.mock.calls[0][0];
    expect(firstRequest.clusterId).toBe('c1');
    expect(firstRequest.maxNodes).toBe(DEFAULT_MAX_NODES);
    expect(firstRequest.active).toBe(true);

    // Switching to c2 un-promotes c1 and unmounts its graph (invariant).
    expandClusterMock.mockResolvedValue(expansionOk('c2', [3]));
    await useMediaGraphStore.getState().promote('c2');
    const switched = useMediaGraphStore.getState();
    expect(switched.activeClusterId).toBe('c2');
    expect(switched.graph?.id).toBe('c2');
  });

  it('applyExpansion merges incrementally and bumps the deepening count', () => {
    const { hydrateFromResult, applyExpansion } = useMediaGraphStore.getState();
    hydrateFromResult(resultChunkWithClusters);

    const mount: GraphCluster = {
      id: 'c1',
      label: 'x',
      nodes: [
        { id: 'p:1', type: 'photo', degree: 2, isSeed: true },
        { id: 'p:2', type: 'photo', degree: 1, isSeed: true },
      ],
      edges: [{ source: 'p:1', target: 'p:2', kind: 'depicts' }],
      moreAvailable: true,
    };
    useMediaGraphStore.setState({
      activeClusterId: 'c1',
      graph: mount,
      expandedSeenCount: { c1: 2 },
    });

    // Deepen response: one fresh node + one known node + the old edge.
    applyExpansion('c1', {
      id: 'c1',
      label: 'x',
      nodes: [
        { id: 'p:1', type: 'photo', degree: 3, isSeed: true },
        { id: 'p:4', type: 'photo', degree: 1, isSeed: false },
      ],
      edges: [{ source: 'p:2', target: 'p:4', kind: 'similar', sim: 0.8333 }],
      moreAvailable: false,
    });

    const graph = useMediaGraphStore.getState().graph;
    expect(graph?.nodes.map((n) => n.id).sort()).toEqual(['p:1', 'p:2', 'p:4']);
    expect(graph?.edges).toHaveLength(2); // old + new, deduped
    expect(graph?.moreAvailable).toBe(false); // refreshed by the response
    expect(useMediaGraphStore.getState().expandedSeenCount.c1).toBe(3);
    // Known node keeps identity but degree refreshed.
    expect(graph?.nodes.find((n) => n.id === 'p:1')?.degree).toBe(3);
  });

  it('deepen raises max_nodes by 120 and stacks toward the 400 clamp', async () => {
    expandClusterMock.mockResolvedValue(expansionOk('c1', [1, 2], true));
    useMediaGraphStore.getState().hydrateFromResult(resultChunkWithClusters);
    await useMediaGraphStore.getState().promote('c1');

    expandClusterMock.mockClear();
    expandClusterMock.mockResolvedValue(expansionOk('c1', [1, 2, 3], false));
    await useMediaGraphStore.getState().deepen();
    let request = expandClusterMock.mock.calls[0][0] as ExpandRequest;
    expect(request.maxNodes).toBe(clampMaxNodes(DEFAULT_MAX_NODES + 120));

    expandClusterMock.mockClear();
    expandClusterMock.mockResolvedValue(expansionOk('c1', [1, 2, 3], true));
    await useMediaGraphStore.getState().deepen();
    request = expandClusterMock.mock.calls[0][0] as ExpandRequest;
    expect(request.maxNodes).toBe(clampMaxNodes(DEFAULT_MAX_NODES + 240));
    expect(request.maxNodes).toBe(400); // clamped
  });

  it('surfaces the 413 filter prompt verbatim into error and never clears the mounted graph', async () => {
    expandClusterMock.mockResolvedValue(expansionOk('c1', [1, 2]));
    useMediaGraphStore.getState().hydrateFromResult(resultChunkWithClusters);
    await useMediaGraphStore.getState().promote('c1');
    expect(useMediaGraphStore.getState().graph).not.toBeNull();

    // Subsequent refine fails with the §6 universe-cap contract.
    expandClusterMock.mockClear();
    expandClusterMock.mockResolvedValue({
      ok: false,
      status: 413,
      error: 'add a filter — filter before expand',
      needsFilter: true,
    });
    await useMediaGraphStore.getState().deepen();
    const state = useMediaGraphStore.getState();
    expect(state.error).toBe('add a filter — filter before expand');
    expect(state.needsFilter).toBe(true);
    expect(state.busy).toBe(false);
    // Stale-tolerant: the already-mounted cluster survives (spec §6).
    expect(state.graph).not.toBeNull();
  });

  it('graph_context payloads hydrate through the same path (M4 reseed additive)', () => {
    useMediaGraphStore.getState().hydrateFromResult({
      v: 1,
      graph_mode: true,
      active_cluster_id: null,
      clusters: [{ id: 'cK', label: 'Paris, FR · 2 photos', seed_ids: [7, 8] }],
      universe_size: 2,
    });
    const state = useMediaGraphStore.getState();
    expect(state.clusters).toHaveLength(1);
    expect(state.clusters[0].id).toBe('cK');
  });

  it('clearFocus un-promotes but keeps the summary strip', () => {
    useMediaGraphStore.setState({
      clusters: [{ id: 'c1', label: 'x', seedIds: [1], count: 1 }],
      activeClusterId: 'c1',
      graph: { id: 'c1', label: 'x', nodes: [], edges: [], moreAvailable: false },
      expandedSeenCount: { c1: 5 },
    });
    useMediaGraphStore.getState().clearFocus();
    const state = useMediaGraphStore.getState();
    expect(state.activeClusterId).toBeNull();
    expect(state.graph).toBeNull();
    expect(state.clusters).toHaveLength(1); // strip retained
    expect(state.expandedSeenCount.c1).toBeUndefined();
  });

  it('legacy rehydrate (no clusters) leaves an active graph untouched', () => {
    useMediaGraphStore.setState({
      clusters: [{ id: 'c1', label: 'x', seedIds: [1], count: 1 }],
      activeClusterId: 'c1',
    });
    useMediaGraphStore.getState().hydrateFromResult({ type: 'result', text: 'summary turn' });
    expect(useMediaGraphStore.getState().activeClusterId).toBe('c1');
  });

  it('setAttributeFilter updates filter and passes it to expandCluster', async () => {
    useMediaGraphStore.getState().hydrateFromResult(resultChunkWithClusters);
    useMediaGraphStore.getState().setAttributeFilter({ isFavorite: true, contentTypeNot: ['screenshot'] });
    expect(useMediaGraphStore.getState().attributeFilter).toEqual({
      isFavorite: true,
      contentTypeNot: ['screenshot'],
    });

    expandClusterMock.mockResolvedValue(expansionOk('c1', [1, 2]));
    await useMediaGraphStore.getState().promote('c1');
    expect(expandClusterMock).toHaveBeenCalledWith(
      expect.objectContaining({
        attributeFilter: {
          is_favorite: true,
          content_type_not: ['screenshot'],
        },
      })
    );

    useMediaGraphStore.getState().clearAttributeFilter();
    expect(useMediaGraphStore.getState().attributeFilter).toEqual({});
  });
});
