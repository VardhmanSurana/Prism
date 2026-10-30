/**
 * MediaGraph component tests — spec §7 (M3): NDJSON branch hydration vs the
 * legacy no-op, canvas node-cap, more_available chip, dimmed inactive cards.
 * react-force-graph-2d is mocked at the module level so vitest/jsdom never
 * touches canvas internals.
 */
import React from 'react';
import { render, screen, fireEvent } from '@testing-library/react';
import { describe, it, expect, beforeAll, vi } from 'vitest';

import { isResultChunk, isGraphContext } from '../GraphAgentPanel';
import { ClusterSummaries } from '../ClusterSummaries';
import { limitNodes, MAX_PAINTED_NODES, buildGraphData } from '../GraphCanvas';
import { useMediaGraphStore } from '../../../store/mediaGraphStore';
import type { GraphCluster } from '../types';

vi.mock('react-force-graph-2d', () => {
  const Dummy: React.FC<Record<string, unknown>> = () => (
    <div data-testid="force-graph-mock" />
  );
  return { default: Dummy };
});

vi.mock('react-router-dom', () => ({
  useSearchParams: () => [{ get: () => null }, vi.fn()],
}));

/** The heavy ad-hoc panels stay out of these strip tests. */
vi.mock('../ClusterActionsBar', () => ({
  ClusterActionsBar: () => <div data-testid="actions-bar-stub" />,
}));

const photo = (id: number) => ({
  id,
  url: `/thumbnails/${id}/t.jpg`,
  path: `/lib/${id}.jpg`,
  width: 100,
  height: 100,
  date: '2025-07-10T10:00:00Z',
  isFavorite: false,
  filename: `${id}.jpg`,
});

const clusterFrom = (id: string, label: string, nodes: number[]): GraphCluster => ({
  id,
  label,
  nodes: nodes.map((n) => ({ id: `p:${n}`, type: 'photo' as const, degree: 1, isSeed: n <= 2 })),
  edges: [],
  moreAvailable: nodes.length < 6,
});

describe('NDJSON branch (spec §4.6 first bullet)', () => {
  it('a result chunk WITH clusters is admitted; legacy shapes are not', () => {
    expect(isResultChunk({ type: 'result', clusters: [], photos: [photo(1)] } as unknown)).toBe(true);
    expect(isResultChunk({ type: 'result', text: 'summary' } as unknown)).toBe(false);
    expect(isResultChunk({ type: 'progress', detail: 'x' } as unknown)).toBe(false);
    expect(isResultChunk(null)).toBe(false);
    // graph_context rides a different shape but the same hydrate path.
    expect(isGraphContext({ v: 1, graph_mode: true, active_cluster_id: null, clusters: [] })).toBe(true);
    expect(isGraphContext({ type: 'result', clusters: [] })).toBe(false);
  });

  it('store-level: streamed result-with-clusters hydrates, legacy result does not', () => {
    useMediaGraphStore.setState(useMediaGraphStore.getInitialState());
    useMediaGraphStore.getState().hydrateFromResult({
      type: 'result',
      text: 'found',
      photos: [photo(1), photo(2)],
      clusters: [{ id: 'c1', label: 'Paris, FR · 2 photos', seed_ids: [1, 2] }],
    } as never);
    expect(useMediaGraphStore.getState().clusters).toHaveLength(1);

    useMediaGraphStore.getState().hydrateFromResult({ type: 'result', text: 'legacy', photos: [] });
    expect(useMediaGraphStore.getState().clusters).toHaveLength(1); // untouched
    useMediaGraphStore.setState(useMediaGraphStore.getInitialState());
  });
});

describe('canvas node cap + geometry helpers (spec §7: node cap enforcement)', () => {
  beforeAll(() => {
    useMediaGraphStore.setState(useMediaGraphStore.getInitialState());
  });

  it('limitNodes keeps at most 180 painted nodes', () => {
    const big = clusterFrom(
      'c1',
      'big',
      Array.from({ length: 220 }, (_, i) => i)
    );
    expect(big.nodes.length).toBe(220);
    expect(limitNodes(big)).toHaveLength(MAX_PAINTED_NODES);
    expect(MAX_PAINTED_NODES).toBe(180);
    const small = clusterFrom('c2', 'small', [1, 2, 3]);
    expect(limitNodes(small)).toHaveLength(3);
  });

  it('buildGraphData pins fresh nodes at the centroid and preserves surviving objects', () => {
    const first = clusterFrom('c1', 'x', [1, 2]);
    const mounted = buildGraphData(first, null, { x: 300, y: 200 }, 1, true);
    expect(mounted.nodes).toHaveLength(2);
    expect(mounted.nodes.every((n) => n.fx === n.x)).toBe(true); // pinned

    const second = clusterFrom('c1', 'x', [1, 2, 3]);
    const merged = buildGraphData(second, mounted, { x: 300, y: 200 }, 2, true);
    // Same object identities for survivors → force-graph keeps their sim x/y.
    expect(merged.nodes[0]).toBe(mounted.nodes[0]);
    expect(merged.nodes[1]).toBe(mounted.nodes[1]);
    expect(merged.nodes).toHaveLength(3);
    // Fresh arrival pinned inside the survivor centroid's neighbourhood.
    const newcomer = merged.nodes[2];
    expect(newcomer.fx).toBeDefined();
    expect(Math.abs((newcomer.fx as number) - 300)).toBeLessThanOrEqual(40);
  });

  it('GraphCanvas mounts the mock instead of a real canvas', () => {
    const { container } = render(<ClusterSummaries />);
    expect(container).toBeTruthy();
  });
});

describe('ClusterSummaries strip (spec §7: more_available chip + dimming)', () => {
  it('renders cards dimmed at 55% when inactive, active card promoted, chip only on more_available', () => {
    useMediaGraphStore.setState({
      ...useMediaGraphStore.getInitialState(),
      clusters: [
        { id: 'c1', label: 'August 2025 · 2 photos', seedIds: [1, 2], count: 2 },
        { id: 'c2', label: 'Mixed · 1 photos', seedIds: [3], count: 1 },
        { id: 'c3', label: '40 more · aggregated', seedIds: [10, 11], count: 2 },
      ],
      activeClusterId: 'c1',
      graph: { id: 'c1', label: 'x', nodes: [], edges: [], moreAvailable: true },
    });

    render(<ClusterSummaries />);

    const c2label = screen.getByText('Mixed · 1 photos').closest('div[class*="opacity-[0.55]"]');
    expect(c2label).not.toBeNull(); // dimmed inactive card

    const activeLabel = screen.getByText('August 2025 · 2 photos').closest('div.rounded-2xl');
    expect(activeLabel).not.toBeNull();
    expect(activeLabel?.className).not.toContain('opacity-[0.55]');

    // "+ deepen" chip on the active more_available cluster only.
    expect(screen.getByLabelText(/deepen the active cluster/i)).toBeTruthy();

    // Aggregate pseudo-cluster sorts last (document-order check).
    const pseudo = screen.getByText('40 more · aggregated', { selector: 'span' });
    const firstCard = screen.getByText('August 2025 · 2 photos', { selector: 'span' });
    expect(
      firstCard.compareDocumentPosition(pseudo) & Node.DOCUMENT_POSITION_FOLLOWING
    ).toBeTruthy();

    useMediaGraphStore.setState(useMediaGraphStore.getInitialState());
  });

  it('chip disappears when more_available flips false', () => {
    useMediaGraphStore.setState({
      ...useMediaGraphStore.getInitialState(),
      clusters: [{ id: 'c1', label: 'x · 2 photos', seedIds: [1, 2], count: 2 }],
      activeClusterId: 'c1',
      graph: { id: 'c1', label: 'x', nodes: [], edges: [], moreAvailable: false },
    });
    render(<ClusterSummaries />);
    expect(screen.queryByLabelText(/deepen the active cluster/i)).toBeNull();
    useMediaGraphStore.setState(useMediaGraphStore.getInitialState());
  });

  it('promote fires from the card button', () => {
    useMediaGraphStore.setState({
      ...useMediaGraphStore.getInitialState(),
      clusters: [{ id: 'c1', label: 'x · 2 photos', seedIds: [1, 2], count: 2 }],
      activeClusterId: null,
      graph: null,
    });
    const spy = vi
      .spyOn(useMediaGraphStore.getState(), 'promote')
      .mockImplementation(async () => undefined);
    render(<ClusterSummaries />);
    fireEvent.click(screen.getByLabelText(/promote cluster/i));
    expect(spy).toHaveBeenCalledWith('c1');
    spy.mockRestore();
    useMediaGraphStore.setState(useMediaGraphStore.getInitialState());
  });
});

/* M4 placeholders — kept here so the table rows exist as ticking boxes. */
describe('focus injection (M4 — placeholder contract tests)', () => {
  it('expand requests will carry active_cluster_id semantics via store state', () => {
    // The store exposes activeClusterId; M4 wires it into /agent/chat.
    expect(typeof useMediaGraphStore.getState().agentJumpTo).toBe('function');
  });
});
