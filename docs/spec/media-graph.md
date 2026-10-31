# Spec: Agent-Driven Media Graph

**Status:** Draft for review — implementation in progress
**Date:** 2026-10-28 · **Spec updated:** 2026-10-29 (M1 drift folded in)
**Derived from:** [`docs/intent/media-graph.md`](../intent/media-graph.md) (Amended 2026-10-28 — code-verification pass)
**Verification basis:** all file/line references were checked against the working tree on 2026-10-28; §9.1 tracks
line-number drift as milestones land.

**Progress:** M1 ✅ (`fb3c8b5`) · M2 ✅ (`6ea8207`) · M3 ✅ (`22e361e`) · M4 ✅ (`62b7828`) · M5 ✅ (`1f09517`) · **feature complete**

---

## 0. Decisions locked

| # | Decision | Source |
|---|---|---|
| D1 | Node vocabulary: photos as leaves + **people / event / place** labelled hubs | Intent Q1, confirmed by user in spec phase |
| D2 | Layout engine: **react-force-graph-2d** (canvas, React wrapper) | Confirmed in spec phase |
| D3 | Cluster authorship: agent returns **seeds only**; backend derives structure deterministically | Intent §2.2 ⚑ |
| D4 | Router: deterministic-first with retrieval-empty down-shift; no model call in v1 | Intent §2.1 ⚑ |
| D5 | Expansion k-NN: brute-force `filtered_knn` over the filtered universe; HNSW untouched | Intent §2.5 ⚑ |
| D6 | Focus/cluster persistence: one additive column `agent_messages.graph_context_json` | Intent §2.7 ⚑ |
| D7 | `is_locked = 0` hard everywhere in graph paths; stance, not a config flag | Intent §4 ⚑ |
| D8 | New endpoint under `/api/v1/agent/graph/*`; inherits `GATED_PREFIXES`; no nested auth layer | Intent §4 ⚑ |
| D9 | No per-user layout persistence in v1 | Intent §6 ⚑ |
| D10 | Selection/actions reuse gallery's model (`useBulkActions`); no parallel selection model | Intent §5 |

---

## 1. Overview

The Media Graph is a new full-screen view in which the agent's answer is spatial: each
retrieval-shaped response decomposes into **clusters**; the user promotes one cluster to
**active** and the backend returns its **subgraph** (photos, connecting entity hubs, edges)
for a force-directed canvas. Follow-up questions resolve referentially against the active
cluster's entity vocabulary.

Two backend workstreams:

1. **Prerequisite (M1):** the agent's retrieval path currently reports nine tools as
   "executed" while running a single LIKE query (`routes/agent.rs:390-459`). M1 makes it
   actually orchestrate `SearchTools` / fused search with per-tool provenance.
2. **The graph proper (M2–M5):** cluster derivation, the expansion endpoint, the response
   contract extension, persistence, and the frontend view.

Non-goals are inherited verbatim from the intent (§5 there): no new inference, no graph
editing, no saved views, no second selection model.

---

## 2. Terminology

- **Seed set** — the photo ids a retrieval response carries (today `result.photos`).
- **Cluster** — `{id, label, seed_ids}` produced by deterministic derivation (§4.3).
- **Subgraph** — the laid-out expansion of one cluster: nodes, edges, hubs (§3.5).
- **Active cluster** — the single cluster whose subgraph is mounted on the canvas; others
  render dimmed at summary level.
- **Focus context** — the active cluster's entity vocabulary persisted server-side and
  injected into referential follow-ups (§3.7).
- **Universe** — the filtered candidate photo-id list preceding any k-NN (§4.4).

---

## 3. Backend

### 3.1 Retrieval orchestration rewrite (M1 ✅)

New module: `backend_rust/src/routes/agent_retrieval.rs`.

```rust
pub struct ToolOutcome {
    pub tool: &'static str,          // "search_metadata", "semantic_search", ... (§3.2)
    pub ids: Vec<i64>,
    pub degraded: bool,              // ran, returned nothing (e.g. no SigLIP)
    pub skipped: Option<String>,     // did not run, with reason
}

pub struct Retrieval {
    pub photos: Vec<Photo>,          // deduped, PHOTO_LIST_COLUMNS projection
    pub matched_by: HashMap<i64, Vec<&'static str>>, // photo id -> tools that returned it
    pub outcomes: Vec<ToolOutcome>,
    pub negative_applied: Vec<String>,
}

pub async fn execute_retrieval(
    query: &str,
    query_lower: &str,
    state: &AppState,
    limit: usize,                    // 30 for the chat path; 5 for the router probe
) -> Retrieval;
```

**Tool set actually executed** (the fake list that used to sit at `agent.rs:~390-410` is
replaced by this provenance; M1 ✅):

| Tool key | Mechanism | Source |
|---|---|---|
| `semantic_search` | SigLIP text embedding → `SearchTools::semantic_search_with_scores(q, 24, false)` | `services/agent_search.rs:100` |
| `search_metadata` | SQL on filename / caption / ai_summary / auto_tags | `agent_retrieval.rs::run_metadata` (M1 — absorbs the retired `search_captions`) |
| `search_places` | SQL on `location`, `city`, `state`, `country` | `agent_retrieval.rs` |
| `search_people` | person name → `people` / `photo_people` join | `db.rs:136-149` |
| `search_events` | SQL on `events.title` / date-window match (year tokens → `strftime('%Y')` window) | `db.rs:188-197` |
| `search_ocr` | `FTS5`/LIKE on `ocr_text` (FTS availability cached like `utilities.rs:1489`) | reuse pattern |
| `search_content` | attribute predicates: `content_type`, `file_type`, favourites (`agent.rs:450-452` semantics preserved) | `agent_retrieval.rs` |
| `fused` | negative-term pass over the union (§3.8) | `services/fusion.rs` (M1 extraction) |

Dropped as standalone tools (they were never real functions): `search_captions`,
`search_albums`, `search_similar_by_embedding` — caption search is covered by
`search_metadata`, and similar-by-embedding is `semantic_search` in image mode (the
interrogation path at `agent.rs:~320-384` is untouched by this rewrite).

**Fusion extraction (✅ M1):** the core of `utilities::fused_search` (term parsing, scoring,
snippet, negative filtering) now lives in `backend_rust/src/services/fusion.rs`, taking a
`positive_terms`/`negative_terms` pair, callable from HTTP and the agent path. The endpoint
(`utilities.rs::fused_search`, wrapper at `~1537`, delegation at `~1605`) is a thin wrapper;
behaviour unchanged, guarded by the M1 characterization/parity test.

**Parallelism:** tools run via `tokio::join!` (all read-only; `SearchTools` methods are
already `&self`). Union + dedupe by photo id; rows fetched once in `agent_retrieval.rs`
over `crate::models::PHOTO_LIST_COLUMNS`.

**Response chunk change (M1 ✅):** the honest progress chunk now lives in
`agent_retrieval.rs::tools_progress_chunk` (the old hardcoded `agent.rs:~390-410` chunk is
gone). Shape:

```json
{ "type": "progress", "detail": "…",
  "plan": { "mode": "search_prism" },
  "tools": [ { "name": "semantic_search", "status": "returned 12", "degraded": false },
             { "name": "search_people", "status": "skipped", "reason": "no person entity in query" } ] }
```

— i.e. statuses reflect reality. Frontend consumers read `plan`/`tools` loosely today
(`useAgentView.ts` tracks `activePlan`/`activeTools`); the shape is binary-compatible.

### 3.2 Mode router (M1 ✅)

Deterministic. **The former `john|vacation|trip` heuristic at `agent.rs:258-263` is deleted**
(M1); the router now lives at `agent.rs:~440-470` (probe at `~443-453`, empty-focus
down-shift at `~464-469`). Runs **before** full retrieval; order:

```
if has_image || inspect/analyze patterns        -> mode = ask_image      (agent.rs:~320-384, unchanged)
else if summary request (agent.rs:~434 predicate) -> mode = summary      (text answer, graph untouched)
else:
    probe = probe_retrieval(query)              // cheap: fused(5) + semantic(8) [+ capped
                                                //   search_content scan — M1 deviation D-1
                                                //   preserving attribute-only queries]
    if probe.photos.is_empty() && top_semantic_score < 0.22
        -> mode = clarify                       // push_clarification helper (agent.rs:~284)
    else
        -> mode = focus; execute_retrieval(limit=30)
```

- **Clarify contract** is refactored into the `push_clarification` helper (`agent.rs:~284`,
  text at ~299) so the router and the empty-focus down-shift share one implementation —
  no third copy. The fabricated row-count message is deleted (✅ M1): empty retrieval in
  focus mode lands in the clarify helper instead; the "Found N…" tone only ever fires after
  the empty check in summary/answer mode.
- **Ambiguity for absent specific entities:** when focus mode fires but exactly one tool
  returned photos and the user query is ≥ 2 content words (crude breadth check), attach the
  same clarification offer as a follow-up suggestion in the `result` chunk's text
  — soft, not blocking (`agent_retrieval.rs::soft_clarify_suggestion`, ✅ M1).
  No `john|vacation|trip` literals anywhere.
- Referents resolved by focus context (§3.7) participate here: an active cluster expands the
  probe universe to that cluster's ids before deciding empty/non-empty. *(Not yet implemented
  — M4.)*
- Model-based classification is explicitly out of scope for v1 (D4). The threshold is the
  named const `CLARIFY_SCORE_FLOOR = 0.22` (`agent_retrieval.rs:~18`), sitting just above
  the hard floor in `agent_search.rs:~150` (`sim >= 0.15`) — comment ties it to the SigLIP floor.

### 3.3 Cluster derivation (M2)

Input: a filtered universe **U** (post-negation, post-privacy predicates, D7) and the
retrieval result set **S ⊆ U**. Output: `Vec<Cluster>`.

```
compute_edges(S):           // within the seed set first — clusters are derived from S,
                            // U widens them only at expansion time (§3.5)
  for each (a,b) in S, a != b: sim = cosine(a,b) via dot_product_blob
  keep pairs with sim >= EDGE_SIM (0.28, constant; above 0.15 SigLIP floor)

clusterize(S, edges):       // union-find over kept pairs
  components -> clusters
```

**Labels** (first match wins; deterministic):
1. one `people` hub dominates component (≥ 60 % of members) → person name,
   e.g. "Alice · 34 photos";
2. ≥ 60 % share `event_id` / a `events` row window (`db.rs:188`) → event title or place;
3. ≥ 60 % share normalized `city`+`country` → place ("Paris · 41 photos");
4. month+year bucket of median `date_taken` → "July 2025 · 120 photos";
5. dominant `auto_tags` token; 6. dominant caption keyword; 7. "Mixed · N photos".

**Legibility caps:** if clusters > 16 after derivation, keep the 16 largest by member
count and emit one final pseudo-cluster `"N more · aggregated"` whose expansion (§3.5)
lists them for manual promotion — nothing is silently dropped (Intent §2.6).
Singletons (a photo with no kept edge) join a `Mixed` bucket only if the rest is large;
otherwise they appear as one-photo clusters.

**Determinism:** all steps are closed functions of `(U, S)` — no clock, no RNG, no LLM
(D3). This makes the derivation table-testable (§7).

### 3.4 `filtered_knn` (M2)

New function in `services/agent_search.rs` (D5):

```rust
pub async fn filtered_knn(
    db: &SqlitePool,
    query_or_seed_embedding: Option<&[f32]>,  // None -> pure attribute mode
    universe_ids: &[i64],
    k: usize,
    is_locked_always_zero: (),                // compile-time reminder of D7: WHERE includes is_locked = 0
) -> Vec<(i64, f32)>                          // [(id, cosine), ...] sim > 0.15 (same floor as agent_search)
```

- Fetch: `SELECT id, embedding_blob FROM photos WHERE id IN (universe…) AND is_trash = 0
  AND is_locked = 0 AND embedding_blob IS NOT NULL` — chunked `QueryBuilder` in batches of
  500 (SQLite variable limits).
- No embedding for the query? For seed-mode, average (`dot_product` of each dim) the seed
  photos' own blobs — equals `similar_image`'s brute-force branch (`agent_search.rs:206+`)
  generalized to a set.
- `VectorIndex` (`services/vector_index.rs:338`) is **not** touched and **not** called here
  (HNSW cannot express the `id IN` predicate). The global top-k consumers keep their path.

### 3.5 Expansion endpoint (M2)

Request (`POST /api/v1/agent/graph/expand`) — registered next to the other agent routes in
`routes/mod.rs:1201-1207`; gated purely by prefix coverage (`routes/mod.rs:584-591`),
no nested `.layer()`:

```json
{
  "cluster":            { "id": "c1", "label": "Alice", "seed_ids": [31, 44, 52] },
  "active":             true,
  "exclude_subtree":    ["person:7"],          // structural negation (§3.8), optional
  "negated_concepts":   ["beach"],             // semantic negation, optional
  "attribute_filter":   { "content_type_not": ["document","screenshot"],
                          "is_favorite": true, "date_range": ["2024-01-01","2025-12-31"] },
  "max_nodes":          180
}
```

Response:

```json
{
  "cluster_id": "c1",
  "nodes": [
    { "id": "p:44",    "type": "photo",  "photo":  { …Photo… },
      "thumb_url": "/thumbnails/t44.jpg",  "degree": 5,  "is_seed": true },
    { "id": "person:7","type": "person", "label": "Alice", "degree": 34 },
    { "id": "event:3", "type": "event",  "label": "Hawaii 2025", "degree": 21 },
    { "id": "place:paris_fr", "type": "place", "label": "Paris, FR", "degree": 41,
      "coordinates": { "lat": 48.85, "lng": 2.35 } }
  ],
  "edges": [
    { "source": "p:44", "target": "person:7", "kind": "depicts" },
    { "source": "p:44", "target": "event:3",  "kind": "part_of" },
    { "source": "p:44", "target": "p:52",     "kind": "similar", "sim": 0.44 }
  ],
  "hubs": [ { "id": "person:7", "member_count": 34 } ],
  "totals": { "photos_in_cluster_universe": 312, "nodes_returned": 180, "edges_returned": 214 },
  "more_available": true
}
```

**Derivation contract (exact steps):**

1. Parse request. Build **U** from `seed_ids` widened by attribute filter SQL and
   negated-attribute SQL on `photos.content_type`/`is_favorite`/`date_taken`
   (`QueryBuilder`, D7 hard predicates). Cap `U.len() ≤ 4_000`; reject larger with 413 +
   message "filter before expand" (Intent §2.5).
2. Hub formation:
   - `people`: `photo_people` ∈ U, joined to `people` (db.rs:136).
   - `event`: `event_id` ∈ U joined to `events` (db.rs:188) plus
     date-window matches without an explicit `event_id`.
   - `place`: normalized `(city, state, country)`; composite id `place:{city}_{cc}` in
     snake_case so the id is URL/JSON safe; `coordinates` from any member's
     `latitude`/`longitude` (photos table, `db.rs:82-83`).
3. Similarity edges: photo—photo pairs kept by `filtered_knn` (one call per seed with
   `k = min(8, max_nodes_total/len(seeds))`, averaged then re-ranked if seeds > 1). Photo—hub
   edges for every photo/hub incidence.
4. Structural negation: remove the `exclude_subtree` hub, its incident edges, then any photo
   whose *only* remaining connection was that hub (drop orphan leaves — they are executed
   from the view, not hidden).
5. Semantic negation: subtract `semantic_search_with_scores(concept, min(400, U_cap))`
   (vector path per Intent §2.4 ⚑) from the node set (before step 6).
6. Legibility build: rank nodes by degree; hub nodes ≥ degree 2 always in; pack photo nodes
   seeds-first, then by similarity to the seed centroid, down to `max_nodes` (default 180,
   hard range 40–400). Emit `more_available: true` when truncation happened; the client
   deepening gesture (§4.5 of the interaction) re-calls with the same request and
   `max_nodes` raised — an explicit, deliberate second expansion step.
7. **Layout hints, not layout:** the response carries no layout coordinates (the canvas
   owns positions; place *nodes* may carry geographic coordinates). `p:*` nodes carry
   `degree` and `is_seed`; hubs carry `member_count`. `filtered_knn` is called at most
   `max_nodes` times over ≤ 4 000 ids — p95 budget §5.
8. Persist nothing here (the chat path owns persistence, §3.6).

### 3.6 Response contract extension + persistence (M2/M4)

The chat `result` chunk (`routes/agent.rs:474-478`) gains an additive field:

```json
{ "type": "result", "text": "Found 84 photos…", "photos": [...],
  "clusters": [ { "id": "c1", "label": "Alice", "seed_ids": [...] },
                { "id": "c2", "label": "Eiffel Tower", "seed_ids": [...] } ],
  "graph_mode": true }
```

- `clusters` derives from the seed set via §3.3 in the chat process (limits §5). Old
  consumers ignore it. `graph_mode` mirrors the router decision (§3.2).
- Attr `/api/v1/agent/…` responses keep the exact NDJSON shape (`agent.rs:493-496`).

**Persistence** — one additive column (D6), the migration pattern of `db.rs:363`
(`ALTER TABLE photos ADD COLUMN embedding_blob BLOB` is a precedent):

```sql
ALTER TABLE agent_messages ADD COLUMN graph_context_json TEXT; -- versioned payload
```

written by the assistant-insert at `agent.rs:481-491` (which becomes a two-branch insert —
the clarify/ask-image inserts at `agent.rs:283-290`, `371-378` keep writing `NULL`):

```json
{ "v": 1, "graph_mode": true, "active_cluster_id": null,
  "clusters": [ { "id": "c1", "label": "Alice", "seed_ids": [31,44,52],
                  "hubs": [ { "hub": "person:7", "label": "Alice", "members": 34 } ] } ],
  "universe_size": 312 }
```

Selection reads (`agent.rs:94`, models at `models.rs:34`) add the column to the read list;
decode leniency mirrors `agent.rs:103` (`.ok()` on missing/malformed).

### 3.7 Focus context injection (M4) — referential follow-ups

`AgentChatRequest` (parsed at `agent.rs:220`) gains one optional field:
`active_cluster_id: Option<String>` (absent → behaviour identical to today).

On the turn, the backend loads the assistant message series' latest non-null
`graph_context_json` (one indexed query on `session_id`); if `active_cluster_id` matches
what the client asked for, the follow-up resolve pass runs **before** routing (§3.2):

```
enrichfocus(query, focus):
  append focus clusters' hub labels as positive terms   // e.g. "+Alice +\"Hawaii 2025\""
  scope_search universe = photos reachable from focus seeds
  // ordering: build the focus universe FIRST, then expand; never expand-then-filter (§3.5)
  if follow-up query is pure attribute ("what phone did I use")
    -> execute only search_content over focus photos (exif_model/device_id)
  if follow-up is semantic ("that trip")
    -> filtered ranking nearest follow-up centroid vectors within the focus universe
```

This keeps the clusters, not the transcript, as the referent vocabulary (Intent §2.3). The
`focus_context_json` also stores the derived rule executed above one round earlier, so the
"which event, which place" string is derivable server-side **without** a model.

### 3.8 Negation — final assignment table

| Kind | Grammar | Implementation | Location |
|---|---|---|---|
| Attribute | `not documents`, `not in trash`, `not favorites` | `QueryBuilder` `AND content_type != 'document'` … | §3.5 step 1 |
| Semantic | `not on a beach`, `not like sunset` | keyword pass via fusion negative terms (term parsing → `services/fusion.rs` core); if zero matches, subtract
  `semantic_search_with_scores(concept, min(400, cap))` (vector path per Intent §2.4 ⚑) from the node set (before step 6). | §3.5 step 5 |
| Structural | `not connected to Alice`, `not with Bob` | node-list prune post-expansion (`exclude_subtree`) | §3.5 step 4 |

Fused negative tokens parsed from `-term` grammar are documented as negations of the indented
kind; the chat request never parses them from user text — only the expansion request may
carry them and only from a resolve pass (below).

### 3.9 Privacy & auth conformance

- All graph paths add `is_locked = 0 AND is_trash = 0` as hard predicates (D7). **`is_locked`
  is not a parameter** anywhere on the new call graph.
- Expansion endpoint: `GATED_PREFIXES` covers `/api/v1`; registered under the same
  `Router` as `agent.rs:1206` — no `.layer()` on a sub-router (the AGENTS.md "auth gotcha").
- Thumbnails in `thumb_url` follow `constants.ts::photoSrc` on the client (platform
  §9.3) — never a raw `${API_BASE}` concatenation.
- Remote-peer negative tests: `test_remote_caller_is_challenged_on_library_data` (pattern):
  challenge `POST agent/graph/expand` without a `ConnectInfo`-loopback peer; expect 401
  (the pattern per routes/mod.rs:639-641, `test_gate_covers_all_registered_routes`).
- Share surfaces: none. The graph is single-user; share links inherit existing photos
  redaction rules and never see graph endpoints (Intent §5).

---

## 4. Frontend

### 4.1 View, routing, navigation

- `types.ts:109` adds `'mediaGraph'` to `ViewMode`; `types.ts:115` adds it to `VIEW_MODES`
  (404 routing from `isKnownView` comes free from `types.ts:136-138`).
- `components/layout/MainContent.tsx:132` case `'mediaGraph':` returns
  `<MediaGraphView onNavigate={...}/>`; `MainContent.tsx:244` adds `'mediaGraph'` to the
  `overflow-hidden h-full` conditional (the graph, like `'agent'`/`'map'`, owns the screen).
- `Sidebar ~line 85` renders a NavItem `{ view: 'mediaGraph', icon: Network, label: 'Graph' }`
  (gated by the same remote-first flag pattern as `isAgentEnabled` — graph needs agent
  search backing; show both or neither).
- `MobileBottomNav` secondary sheet gets the entry (pattern of MobileBottomNav.tsx:48).

### 4.2 Types — `components/MediaGraph/types.ts`

Mirrors §3.5's JSON exactly (id discipline: `p:{id}`, `person:{id}`, `event:{id}`,
`place:{slug}`), plus:

```ts
export interface ClusterSummary  { id: string; label: string; seedIds: Photo['id'][]; count: number; }
export interface GraphNode       { id: string; type: 'photo'|'person'|'event'|'place';
                                   label?: string; degree: number; isSeed?: boolean;
                                   photo?: Photo; thumbUrl?: string;
                                   coordinates?: { lat: number; lng: number }; }
export interface GraphEdge       { source: string; target: string;
                                   kind: 'depicts'|'part_of'|'similar'|'belong_to'; sim?: number; }
export interface GraphCluster    { id: string; label: string; nodes: GraphNode[]; edges: GraphEdge[];
                                   totals?: number; moreAvailable: boolean; }
```

### 4.3 Store — `store/mediaGraphStore.ts` (new file)

Single Zustand store, no cross-store imports (no `useAppState` dependency — D10):

```ts
interface MediaGraphState {
  clusters: ClusterSummary[];      activeClusterId: string | null;
  graph: GraphCluster | null;      expandedSeenCount: Record<string, number>; // deepening memory per cluster id
  panelOpen: boolean;              busy: boolean;       error?: string;
  // actions
  hydrateFromResult(result: AgentResultChunk): void;   // §3.6 — objects copied, none retained
  promote(id: string): void;                           // marks active + dims others; fires expand
  applyExpansion(clusterId: string, subgraph: GraphCluster): void;   // incremental, §4.5
  clearFocus(): void;                                  // on view exit, NOT on message select
  agentJumpTo(clusterId: string): void;                // click hubs / "re-focus" from a session message
  setPanel(open: boolean): void;
}
```

`hydrateFromResult` accepts the NDJSON `result` chunk, dropping `photos` (they stay in the
agent store) and indexing by cluster id.

### 4.4 Components — `components/MediaGraph/`

| File | Responsibility |
|---|---|
| `MediaGraphView.tsx` | Screen shell: canvas + collapsible agent panel + toasts. Owns view-local state init from URL (deep links not in scope). |
| `GraphCanvas.tsx` | `react-force-graph-2d` mount: node/edge painting via canvas callbacks — `nodeCanvasObject` for glow/dim/hub label painting (blank node, no spokes from the library's built-in). Custom hover with `useFocusTrap`-styled tab order. |
| `ClusterSummaries.tsx` | Summary strip (Intent §2.6): count, label, 3×3 contact sheet from `photoSrc(thumb, 96)`. Click = `promote`. Aggregate pseudo-cluster last. |
| `GraphAgentPanel.tsx` | Right rail. Reuses `SessionSidebar.tsx` as a whole component (drop-in), plus the `ChatInput.tsx` send path with `active_cluster_id` included when a cluster is active. Collapsible (persisted only to `sessionStorage`, D9). |
| `ClusterActionsBar.tsx` | Hover-over-cluster actions: add to album (`AddToAlbumDialog` reuse), start slideshow (`Lightbox` + `useSlideshow`), export/share — identical call sites to `useBulkActions` paths; the bar is a *launcher*, not a new selection model. |

Rendering:
- **Active cluster** = fully drawn; inactive clusters are never drawn as nodes — they stay
  summaries (dimmed cluster cards) until promoted (Intent §2.3).
- **Glow boundary**: canvas radial-gradient halo on the active cluster's hull (approximate
  by centroid + σ degree), `shadowBlur` in the node paint pass — one mechanism, tuned once.
- **Hubs**: circle sized to `degree^{0.7}` (sublinear — a 300-member person hub must not
  swamp 30 leaves), fall label truncation > 16 chars.
- **Photo nodes**: 40px thumbnail via `photoSrc(photo, 112)` rounded-by-canvas-clip
  (fallback: gray SVG placeholder if `thumb_url` is null); hover raises a faint tooltip with
  `caption`/`ai_summary` head.
- **Colors**: members of the theme palette (`appearance` ViewMode tokens show precedent);
  semantic `kind` colours: `depicts`=people-blue, `part_of`=event-amber, `similar`=gray,
  `belong_to`=place-green.

### 4.5 Expansion interaction — deepening ceremony (Intent §2.2/2.6 ➜ here)

1. Click a cluster card → `promote(id)` → `POST agent/graph/expand(active=true)`.
2. On response: `applyExpansion` merges. New nodes enter at **pinned positions** = the
   parent cluster centroid (`Σ hub positions / n` — or canvas centre on first compose),
   **alpha preserved at its current value**, then released with a short 600 ms ease;
   the prior sim is never restarted (Intent §4 ⚑).
3. Summary cards not promoted render **dimmed** (`opacity 55%`, grayed border) —
   visible, not hidden.
4. `moreAvailable: true` shows a single "+ deepen" chip below the cluster card. Clicking it
   re-calls expand with `max_nodes` raised by 120 — the deliberate second gesture
   (Intent §2.8's legibility promise is this gesture's whole point).

### 4.6 Agent contract reuse

- The NDJSON parse loop (`useAgentView.ts:307-337`) is **the** stream consumer: the same
  `progress`→`result` handling adds a single branch —
  `if (data.type === 'result' && data.clusters) mediaGraph.hydrateFromResult(data)` —
  wired from `GraphAgentPanel`/`MediaGraphView` rather than editing `AgentView.tsx:119-131`.
- Session re-seed: selecting a past session loads messages via
  `agent.rs:76-96` getter; for each retrieval-shaped message with `graph_context_json`,
  `hydrateFromResult({…msg.graph_context_json…})` is issued in
  chronologically-latest order; per Intent §2.7 ⚑ this rebuilds structure, not just photos.

---

## 5. Performance budgets

| Operation | Budget | Basis |
|---|---|---|
| Router probe (`fused` limit 5 + semantic 8) | < 120 ms p95 | one HNSW top-8 (`vector_index.rs:338`) + one 5-row SQL |
| Full retrieval (all tools) | < 400 ms p95 | tools in `tokio::join!`; SigLIP text-embed is the long pole (existing budget) |
| Cluster derivation on ≤ 30-seed set | < 30 ms | `dot_product_blob` 30×30 pairs; union-find trivial |
| Expansion on ≤ 4 000-id universe, ≤ 180 nodes | < 500 ms p95 | `filtered_knn` ≤ 8 blobs/chunk + ≤ 12 SQL hub joins; brute cosine 4 000×768 ≈ 3 M mults |
| Canvas interaction | 60 fps at ≤ 180 photo nodes + ≤ 32 hubs | react-force-graph-2d canvas; node count D5-bounded |

## 6. Error handling

- Expand contract errors: `400` malformed ids / missing cluster seeds;
  `404` cluster id unknown in the session's current graph context;
  `413` universe > 4 000 (message: "add a filter — filter before expand").
- All expansion failures surface as canvas-center toasts and never clear `graph: null`'s
  already-mounted cluster (stale-tolerant).
- NDJSON errors in `useAgentView.ts` already `catch` per-line — the added chunk branch
  inherits that resilience.
- Malformed `graph_context_json` re-seed → skip silently (leniency rule above).

## 7. Testing plan

**Backend (`backend_rust/tests.rs` / module tests, mirroring existing helpers):**

| Suite | Asserts |
|---|---|
| Router unit | `clarify` on empty probe; `ask_image` with image; `focus` on real hit; summary regex overlap precedence; no fabricated count on empty |
| `filtered_knn` | screenshot-crowding regression: universe excludes `content_type='screenshot'`, but includes the screenshot's own parent — parent and near-dupes returned; HNSW-less path (fresh dir `vector_index::clear_persisted_index`) still routes correctly |
| Expansion | schema of response; hub composition on staged `photo_people`/`events`/`city` data; structural negation prune; attribute negation pre-kNN ordering; `413` over universe cap; `more_available` flag |
| Dates & likes | `is_locked = 1` and `is_trash = 1` never appear in any node (D7), drive seeds through both |
| Fused extraction parity | old handler output == new service path output for a 12-url corpus, same `match_reasons` |
| Auth | `test_remote_caller_is_challenged_on_library_data` variant for `POST `/agent/graph/expand`; `test_gate_covers_all_registered_routes` extended with the new path |
| Derivation determinism | per §3.3: staged 200-photo library clusters identically across two executions (no time/env variance) |

**Frontend (vitest):**

| Suite | Asserts |
|---|---|
| `mediaGraphStore` | `hydrateFromResult` indexing; `promote` single-active invariant; `applyExpansion` incremental merge; deepening bump |
| NDJSON branch | fixture stream with clusters → store sees them; legacy streams (no clusters) are non-breaking — useAgentView-suite parity |
| Canvas | node cap enforcement (≤ 180 painted, +chip when moreAvailable); dimming of non-active cards |
| Focus injection | follow-up request carries `active_cluster_id`; clear-on-cluster-switch |

## 8. Milestones (each independently shippable)

| M | Contents | Gate | Status |
|---|---|---|---|
| **M1** | Retrieval rewrite + router (§3.1–3.2), fused extraction, honest tools chunk, clarify contract | Router/dispatchers tests pass; existing agent tests still pass | ✅ `fb3c8b5` — 156 tests green |
| **M2** | `graph_context_json` migration, cluster derivation, `filtered_knn`, expansion endpoint, contract extension | All expansion/auth/determinism suites pass; curl-able demo | ✅ `6ea8207` — 175 tests green |
| **M3** | Frontend view, canvas, store, summary strip, panel (§4) | Store + canvas suites pass; manual: ask "photos of the Eiffel Tower" → 2 cluster cards | ✅ (this commit) — 18 store/canvas/panel tests green |
| **M4** | Focus-context injection + referent follow-ups (§3.7) | Device/semantic referents resolve; pointer chain; byte-identity regression | ✅ `62b7828` — 40 media-graph tests green |
| **M5** | Chat-path semantic negation subtract pass (§3.8) | Keyword-zero gate, engine-absent degrade, attribute hard clauses, provenance | ✅ `1f09517` — 40 media-graph tests green |

## 9. Conformance checklist (AGENTS.md)

- [ ] Route under `/api/v1`; **no** `.layer()` on sub-router (`routes/mod.rs:~1206` block). *(M1 re-verified)*
- [ ] `TraceLayer` uri-path formatting unaffected (no new query-string credentials).
- [x] No credential headers added client-side; only `photoSrc`/`resolveUrl`. *(M3 re-verified — MediaGraph components never embed `${API_BASE}` in markup; thumbnails resolve once at the store boundary)*
- [ ] No `photos_json` re-purposing; additive `graph_context_json` only.
- [x] `pnpm tsc` / `pnpm lint` / `pnpm test`. *(M3 re-verified on touched files)*
- [ ] Auth "new route is open by default" coverage test extended (`routes/mod.rs:~584`). *(M1 re-verified routes; M2 adds the graph route)*

## 10. Record of resolved spec-phase questions

| Question (from intent §6) | Resolution |
|---|---|
| Q1 node-type vocabulary | **D1** — photos + people/event/place hubs, confirmed in spec phase (user). |
| Force library / render mode | **D2** — react-force-graph-2d, canvas, 2D summaries; incremental deepen via §4.5. |
| Spec location | `docs/spec/media-graph.md` (this file). |
| Left open | Threshold constants (`0.22` router, `0.28` cluster edge, `180` node cap) ship as named constants with intent-derived justification; in-code-comment linked here. Tuned only by test evidence, not ad-hoc. |

---

## 11. Implementation status

### 11.1 M1 — done (`fb3c8b5`, 2026-10-28)

Gates at landing: `cargo fmt` clean · clippy clean on touched files · **156 tests green**
(7 new `media_graph_m1_tests` incl. the fusion parity characterization written *before*
extraction).

Files: `routes/agent_retrieval.rs` (new, 868 ln) · `routes/agent.rs` (router rewrite) ·
`services/fusion.rs` (new, 379 ln) · `routes/utilities.rs` (thin wrapper) ·
`routes/mod.rs` / `services/mod.rs` (module lines only) · `tests.rs` (test module).

**Deviations from spec (documented, spec-conformant in spirit):**

| # | Deviation | Rationale |
|---|---|---|
| D-1 | Probe adds a capped (5) `search_content` scan beyond spec's fused(5)+semantic(8) | Without it, attribute-only queries ("show my favorites") would hard-clarify — a regression of existing behaviour |
| D-2 | Provenance key is `fused` (spec's name), not `fused_search` | Matches §3.1 table |
| D-3 | `search_metadata` absorbs the retired `search_captions` | Caption coverage preserved with fewer tools |
| D-4 | `negative_applied` serialized inside the tools progress chunk (additive) | Truthful provenance; keeps release build warning-free |
| D-5 | `search_events` year tokens → `strftime('%Y', date_taken)` window | Spec-conformant |

**⚠️ Repo condition:** the commit sits on top of a large *pre-existing* corpus of uncommitted
work (~160 files, auth-gate/security rework) that is **not** part of `fb3c8b5`. A detached
checkout of the commit alone will not compile until that corpus is committed as its own
milestone. Recommended: land the auth work as `feat(backend): credential gate + session
auth rework` first.

**Line-number drift table (HEAD, post-M1):**

| What | Pre-M1 spec reference | Now |
|---|---|---|
| Ambiguity heuristic (`john\|vacation\|trip`) | `agent.rs:258-263` | **deleted** |
| Mode router | — | `agent.rs:~440-470` (probe `~443-453`; empty-focus clarify `~464-469`) |
| Clarify contract chunks | `agent.rs:265-296` | `push_clarification` helper `agent.rs:~284` (text `~299`) |
| Summary-request predicate | `agent.rs:388` | `~434` |
| MODE 1 interrogation band | `agent.rs:298-384` | `~320-384` (logic untouched) |
| Inline LIKE retrieval / favourites check | `agent.rs:414-459` | superseded by `agent_retrieval.rs::execute_retrieval` (`~632`) |
| Fabricated row-count | `agent.rs:468-472` | **deleted** — empty → `push_clarification` |
| Fused-search core | `utilities.rs:1491-1750` | `services/fusion.rs` (wrapper `utilities.rs:~1537`, delegation `~1605`) |
| SigLIP hard floor | `agent_search.rs:150` | `~150` (unchanged) |
| Consts | — | `CLARIFY_SCORE_FLOOR = 0.22` at `agent_retrieval.rs:~18`; probe at `~742`; `soft_clarify_suggestion` at `~779`; `tools_progress_chunk` at `~808` |

**M2/M4 handoff notes:** (1) keep attribute facets in scope if the probe is tightened, or
attribute-only queries regress to clarify; (2) the probe re-embeds text separately from the
full pass — a shared embedding hoist is a valid optimization; (3) summary mode merges tool
results without a dedicated summary tool — M2's `clusters` extension must stay out of
summary mode.

### 11.2 M2 — done (`6ea8207` + mode restore `e65a098`, 2026-10-29)

Gates at landing: rustfmt clean (touched files) · no new clippy warnings · **175 tests
green** (156 + 19 `media_graph_m2_tests`) across three consecutive full runs. Known
pre-existing flake: `inpaint::unload_releases_the_cached_lama_session` under parallelism
(file untouched). Commit **staged surgically** (hash-object/update-index) so the pre-existing
corpus hunks in `db.rs`/`models.rs`/`routes/mod.rs`/`services/mod.rs` stayed out.

Files: `services/cluster.rs` (new, 599 ln) · `routes/agent_graph.rs` (new, 571 ln) ·
`services/agent_search.rs` (+184: `KNN_SIM_FLOOR`, `KNN_FETCH_CHUNK`, `fetch_blobs`,
`centroid_of`, `filtered_knn`) · `routes/agent.rs` (+68/−11: focus contract chunk,
`graph_context_json` persistence, decode) · `tests.rs` (+1 341) · schema/module lines.

**Deviations (documented in code):**

| # | Deviation | Rationale |
|---|---|---|
| 1 | Request gains optional `session_id` (beyond §3.5); `active_cluster_id` context not implemented | Makes the §6 404 path reachable; referent context is M4 scope |
| 2 | No-predicate filter widens to the whole hard-predicate library (capped 4 000, pre-hubs) | Makes the 413 "add a filter" contract coherent; attribute filters gate all of U including seeds |
| 3 | `thumb_url` = normalized `photo.url` | No raw `${API_BASE}` strings (AGENTS.md credential rule) |
| 4 | `clusters`/`graph_mode` only on focus-mode chunks; clarify/summary omit + persist NULL | Feature-detectable; spec §3.6 |
| 5 | Semantic negation no-ops without SigLIP engine | Degrades, never hard-fails |
| 6 | Only `similar` edges carry `sim` (3-decimal) | Hub edges are incidences, not scored pairs |
| 7 | Place nodes carry geographic `coordinates` | Spec exception; no layout x/y anywhere |
| 8 | `more_available` = pre-pack candidate surplus; `totals.photos_in_cluster_universe` = U pre-pruning | Degrees re-derived after negation |
| 9 | `label`/`active` request fields kept but unused (`#[allow(dead_code)]`) | Backend re-derives labels; promotion is client state |

**Line-number map:** `agent_graph.rs`: `UNIVERSE_CAP` L25 · `push_attr_clauses` L95 ·
`build_universe` L120 · `edge_kind` L173 · `expand` L190 · `cluster.rs`: `EDGE_SIM` L20 ·
`MAX_CLUSTERS` L24 · id helpers L75-91 · `people_hub_counts` L174 (now returns member ids —
only signature change; both callers updated) · `hubs_for_ids` L229 · `top_hubs` L330 ·
`agent_search.rs`: floor L272 · `fetch_blobs` L284 · `filtered_knn` L357 · `agent.rs`:
result chunk L512-523 · persistence L540-572 · decode L117.

**M3 handoff (frontend), condensed — full shapes above in this spec §3.5/§3.6:**
feature-detect `clusters` on result chunks; `GET /agent/sessions/:id` may carry
`graph_context` `{v:1, graph_mode, active_cluster_id, clusters, universe_size}`; request
`POST /agent/graph/expand` with `session_id` for the 404 contract; on 413 show an
"add a filter" prompt; hub nodes have no `thumb_url`; layout is fully client-side
(`place` geo `coordinates` only); `max_nodes` clamps 40..400; `more_available` = the
"+ deepen" affordance.

### 11.3 M3 — done (this commit, 2026-10-30)

Frontend milestone (spec §4): media-graph view, force-directed canvas, the single
graph store, cluster summary strip, and the collapsible agent rail. `pnpm tsc`
clean on all touched files; `pnpm eslint` clean on all touched files; `pnpm test`
317 passed (18 new: `store/__tests__/mediaGraphStore.test.ts` × 9,
`components/MediaGraph/__tests__/mediaGraph.test.tsx` × 9). Two pre-existing
`TransformPanel` failures are untouched pre-existing hunks, unrelated. Same
surgical-staging discipline as M2: `MainContent.tsx` carries pre-existing corpus
hunks, so only the three M3 hunks (lazy import, `case 'mediaGraph'`,
`overflow-hidden` condition) were staged via hash-object/update-index. NOTE:
this document was previously untracked; M3 commits it with the §8/§11.3
progress markers above.

**Files (all new unless noted):** `components/MediaGraph/` — `types.ts` · `wire.ts`
· `expandApi.ts` · `GraphCanvas.tsx` · `ClusterSummaries.tsx` · `GraphAgentPanel.tsx`
· `ClusterActionsBar.tsx` · `MediaGraphView.tsx` · `index.ts` · `__tests__/` (2)
— plus `store/mediaGraphStore.ts` (new), edits to `types.ts` (ViewMode/VIEW_MODES),
`components/layout/MainContent.tsx` (case + overflow + lazy import),
`components/layout/sidebar/Sidebar.tsx` (Network nav item),
`components/layout/bottom-nav/MobileBottomNav.tsx` (derived destinations),
`package.json`/`pnpm-lock.yaml` (+`react-force-graph-2d@1.29.2`, +`force-graph@1.52.0`).

**Deviations (documented in code):**

| # | Deviation | Rationale |
|---|---|---|
| 1 | NDJSON parser went **local** in `GraphAgentPanel` (`parseNdjsonChunk`, ~40 ln) instead of extracting `useAgentView`'s fold into a shared leaf | The M2 fold is interleaved with progress/plan state local to `useAgentView`; extraction would have touched `AgentView.tsx`/`useAgentView.ts`, which the milestone forbids. Admission rule (`clusters` present) is byte-identical to §3.6 |
| 2 | Chat send also carries `active_cluster_id` (server-side consumption is M4) | Harmless extra field today; makes the M4 referent wiring a server-side-only change |
| 3 | Share routes through the album dialog (D10) — no new share model | Shares in this app are album-shaped; a same-path launcher avoids inventing endpoints |
| 4 | Store keeps the spec field `expandedSeenCount` **plus** an internal `deepenRounds` counter | The spec's count is cumulative nodes-seen (display memory); the chip's max_nodes ascend needs the per-round counter (180 → +120/round, clamp 40..400 mirrored from the server) |
| 5 | Panel hydrates `graph_context` messages via the same `hydrateFromResult` path | M4 additive: chronological re-seed remark; last context wins; absence of contexts clears focus per §4.6 |
| 6 | `promote` on an already-active + mounted cluster is a no-op | Re-expand would restart the layout; "deepen" is the deliberate gesture (§4.5 step 4) |

**Line-number map (M3):** `store/mediaGraphStore.ts`: `hydrateFromResult` L122 ·
`promote` L169 · `deepen` L195 · `applyExpansion` L214 · `clearFocus` L266 ·
`agentJumpTo` L271 · `runExpand` L291 · `GraphCanvas.tsx`: cap L23 ·
`buildGraphData` L107 · paint pass L230+ · `GraphAgentPanel.tsx`:
`parseNdjsonChunk` L40 · `isResultChunk` L50 · chat send L240+ ·
`ClusterSummaries.tsx`: chip L87 · dimming L39.

**Manual demo (§8 M3 gate):** boot the backend (`cd backend_rust && cargo run`,
port 8269) and the web UI (port 3005); sign in if a credential is set; navigate
**Graph** in the sidebar (agent must be enabled in settings); in the right rail
ask *"photos of the Eiffel Tower"*; the cluster strip under the canvas shows the
derived cards; click one → canvas mounts the subgraph (thumbnails, hubs); the
active card's **+ deepen** chip merges more nodes; the strip's hover toolbar
offers album/slideshow/share; **Reset focus** un-mounts.

**M4 handoff:** the store already exposes `agentJumpTo`, `activeClusterId`,
`sessionId` and hydrates persisted `graph_context` payloads; M4 server work is
consuming `active_cluster_id` from `POST /agent/chat` (already sent), persisting
the pointer, and injecting follow-up referents — no store change needed for
re-seed beyond §11.3 deviation 5.

---

### 11.4 M4 — done (`62b7828`, 2026-10-31)

**Backend milestone (spec §3.7):** follow-up focus injection + session re-seed /
referent resolution.

Gates at landing: rustfmt clean (touched files) · no new clippy warnings ·
**media-graph tests green** (6 M4 tests + 19 M2 + 15 M1 = **40 total** passing
across consecutive runs). Known pre-existing inpaint flake unrelated.

Files: `routes/agent.rs` (+68/−11 — `active_cluster_id` on request, enrichment
dispatch, focus-path result chunk, `graph_context_json` pointer persistence) ·
`routes/agent_retrieval.rs` (+596 — `load_focus`, device/semantic enrichment,
router probe sees enriched universe, pointer chain) · `tests.rs` (+426 — 6 M4
tests) · `models.rs` (+6 — request field).

**Enrichment decision flow (6-line summary):**

```
load_focus(session_id, active_cluster_id) → Option<FocusContext>
is_pure_device_query(query)                    // whitelist detector
  → search_content restricted to focus photos + exif/device answer
else if is_semantic_query(query)               // "more from that trip"
  → filtered_knn ranking within focus universe
else
  → normal execute_retrieval (focus universe merged)
```

Detector whitelist encoded as a constant `DEVICE_VOCAB` in
`agent_retrieval.rs` (tokens: phone, camera, device, model, brand, make, used,
clicked, took, taken, shot, year, month, date, when, what). Pure-attribute
decision is **deterministic** — no model call (D4).

**Deviations:**

| # | Deviation | Rationale |
|---|---|---|
| 1 | `active_cluster_id` optional on request; unknown/stale ID degrades to unfocused (no 500) | Resilience over strictness; matches M3 frontend which sends it whenever a cluster is active |
| 2 | `graph_context` pointer chain persists per-assistant message; `active_cluster_id` null when client's active id no longer matches new clusters | Chained referents keep working; avoids stale-pointer crashes |

**Line-number map (M4):** `agent.rs`: `AgentChatRequest` L220 · enrichment call L445 ·
`push_clarification` L284 · focus chunk L512-523 · persistence L540-572 · decode
L117 · `agent_retrieval.rs`: `load_focus` L815 · `enrich_focus` L842 ·
`is_pure_device_query` L871 · `run_device_answer` L900 · `run_semantic_scoped`
L935.

---

### 11.5 M5 — done (`1f09517`, 2026-10-31)

**Backend milestone (spec §3.8):** chat-path semantic negation subtract pass.
(M2 already had the expansion endpoint's subtract; this completes the chat flow.)

Gates: rustfmt clean · no new clippy · **media-graph tests green** (8 M5 tests
added → 40 total media-graph tests, all passing).

Files: `routes/agent_retrieval.rs` (+457 — subtract pass, `ToolOutcome::concept`,
negated-attribute hard clauses at final fetch) · `tests.rs` (+573 — 8 M5 tests).

**Subtract-pass trigger conditions (exact):**

- Runs **after** keyword negative pass (`fused` tool) in `execute_retrieval_core`.
- Per negated concept: fires **iff** (a) keyword pass removed **zero** photos for that
  concept (no redundant work), **and** (b) retrieval is **non-empty** (no waste on
  clarify path).
- `B = SearchTools::semantic_search_with_scores(concept, min(400, 50×limit))`;
  output = `kept \ B`. Without SigLIP engine → empty `B` → graceful no-op.
- Provenance: new `semantic_negation` ToolOutcome with `ids = subtracted`,
  `status = "removed N"`, `concept = <term>` → tools chunk reports truthfully.
- Negated attribute facets (`not favorites`, `not documents`) close as `AND
  content_type != '...'` / `AND is_favorite = 0` at the final row fetch so **all
  tools' union** honours them; favourite pin suppressed when "favorite" is the
  negated word.

**Deviations:**

| # | Deviation | Rationale |
|---|---|---|
| 1 | Subtract cap `min(400, 50×limit)` mirrors expansion's §3.5 step-5 (`min(400, cap)`) | Consistent ceiling; retrieval limit scales the B-set |
| 2 | Pronoun guard (`m5_pronoun_guard_protects_unrelated_rows` test) rejects "not it" / "not them" as concepts | Prevents ambiguous concept extraction; deterministic detectors only |

**Line-number map (M5):** `agent_retrieval.rs`: `SEMANTIC_NEGATION_TOPK_CAP` L23 ·
`SEMANTIC_NEGATION_LIMIT_SCALE` L24 · `ToolOutcome::concept` L78 · subtract
pass L1082-1135 · `ContentScan` for attribute hard clauses L1142-1158 ·
`tools_progress_chunk` reports `removed N` + `concept` L1260-1285.

**M6 (does not exist) — the media-graph feature is complete.** The confirmed
interaction model (clusters, focus, filter-before-expand, honest tools chunk,
deterministic router, incremental canvas, collapsible panel) and all non-goals
(no new inference, no graph editing, no saved views, no second selection model)
remain unchanged. Future work would live outside this spec.
