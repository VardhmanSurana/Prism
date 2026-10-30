/**
 * expandApi.ts — the single call site for `POST /api/v1/agent/graph/expand`
 * (media-graph M2 contract). Goes through the app's global fetch (wrapped at
 * boot by `services/apiFetch.ts`, which attaches credentials on our own URLs)
 * — never hand-added credential headers, never raw `${API_BASE}` in markup.
 *
 * Errors are REPORTED, not thrown: `{ ok:false, status, error }` with the
 * server's message round-tripped verbatim (the §6 413 prompt
 * "add a filter — filter before expand" must land in the store's `error`
 * byte-identical so the UI can render the add-a-filter affordance).
 */
import { API_BASE } from '../../constants';
import { WireExpandResponse } from './types';

/** mirrors store DEFAULT_MAX_NODES — the legibility default of spec §3.5. */
export const DEFAULT_MAX_NODES = 180;
/** spec §4.5 step 4: ascend with this stroke, stop at the server clamp 400. */
export const DEEPEN_STEP = 120;
export const MAX_NODES_CEILING = 400;
export const MIN_NODES_FLOOR = 40;

export interface ExpandRequest {
  sessionId?: string | null;
  clusterId: string;
  seedIds: Array<string | number>;
  active?: boolean;
  excludeSubtree?: string[];
  negatedConcepts?: string[];
  attributeFilter?: {
    content_type_not?: string[];
    is_favorite?: boolean;
    date_range?: string[];
  };
  maxNodes: number;
}

export type ExpandOutcome =
  | { ok: true; data: WireExpandResponse }
  | { ok: false; status: number; error: string; /** 413 ⇒ the add-a-filter prompt. */ needsFilter: boolean };

/** spec §6: 413 universe > 4 000. */
const FILTER_PROMPT = 'add a filter — filter before expand';

/**
 * clampMaxNodes - Client-side mirror of the server's 40..400 clamp (§3.5
 * step 6): the store never builds a request outside this range.
 */
export const clampMaxNodes = (value: number): number =>
  Math.max(MIN_NODES_FLOOR, Math.min(MAX_NODES_CEILING, Math.round(value)));

/**
 * expandCluster - Performs the authenticated expansion call. Network-level
 * failures (offline, CORS, 500+) surface as status 0 with a stable message.
 */
export async function expandCluster(request: ExpandRequest): Promise<ExpandOutcome> {
  try {
    const response = await fetch(`${API_BASE}/api/v1/agent/graph/expand`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        cluster: {
          id: request.clusterId,
          seed_ids: request.seedIds,
        },
        active: request.active ?? true,
        exclude_subtree: request.excludeSubtree ?? [],
        negated_concepts: request.negatedConcepts ?? [],
        attribute_filter: request.attributeFilter ?? {},
        max_nodes: clampMaxNodes(request.maxNodes),
        // §11.2 deviation 1: optional session id keeps the §6 404 contract
        // reachable; omitted entirely when the caller has none.
        ...(request.sessionId ? { session_id: request.sessionId } : {}),
      }),
    });

    if (response.ok) {
      const data = (await response.json()) as WireExpandResponse;
      return { ok: true, data };
    }

    let message = '';
    try {
      message = await response.text();
    } catch {
      message = '';
    }
    const status = response.status;
    if (message.includes(FILTER_PROMPT) || (status === 413 && !message)) {
      return { ok: false, status, error: FILTER_PROMPT, needsFilter: true };
    }
    return {
      ok: false,
      status,
      // Round-trip the server text verbatim (§6: errors are the contract's).
      error: message || `expand failed with status ${status}`,
      needsFilter: false,
    };
  } catch (err) {
    return {
      ok: false,
      status: 0,
      error: err instanceof Error ? err.message : 'Network error contacting the graph service',
      needsFilter: false,
    };
  }
}
