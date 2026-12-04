# Intent: Agent-Driven Media Graph

**Status:** Confirmed (Amended 2026-10-28 — code-verification pass)
**Date:** 2026-10-28
**Method:** `/interview-me` — intent extraction completed with explicit user confirmation
**Scope of this document:** Intent only. It is not a spec, a plan, or a task list.
**Amendment note:** Every file/line claim in this document was verified against the working
tree. One load-bearing claim was corrected (the agent's nine search tools are *not*
currently executing in the agent path — see §1 and §3), and the open questions in §6 were
resolved with evidence-grounded mechanism decisions (Amendment sections marked **⚑**).

---

## 1. Statement of Intent

- **Outcome:** A full-screen graph of your media where the agent turns any question into a
  *spatial* answer — a focused cluster you can see and act on — instead of a list you have to
  read back.
- **User:** The owner of their own local library. Single user, no sharing.
- **Why now:** Every input a graph needs is already computed and stored — SigLIP embeddings
  in `photos.embedding_blob`, perceptual hashes, face clusters, and agent sessions with
  persisted result sets. **No new inference is required.** This is a new view over data that
  already exists. One correction from the verification pass: the *retrieval machinery* the
  graph needs (`services/agent_search.rs::SearchTools`, `fused_search`) exists but is
  **not yet executed by the agent path** — `routes/agent.rs` MODE 2 currently reports the
  nine tools as "executed" in a hardcoded progress chunk while actually running a single
  LIKE query (`agent.rs:414-459`). Wiring real retrieval into the agent response is a
  **prerequisite**, not new inference.
- **Success:** You ask "when have I gone to X" or "what phone did I use in that trip", the
  graph focuses a cluster, you *see* the structure — photos plus the people/places/events
  connecting them — and you can turn what you found into an album, slideshow, or share.
- **Constraint:** Legibility. Tens to low hundreds of nodes per focus, one active cluster at
  a time, expansion is a deliberate gesture.
- **Out of scope:** New AI models or inference · editing the graph · saved named graph views
  in v1 · a new selection model.
- **⚑ Clarity on effort (Amendment):** the largest line item is not the rendering — it is a
  *retrieval-layer orchestration rewrite* of `routes/agent.rs` so the agent actually runs
  SearchTools / fused search. It is called out here so scoping does not hide it inside
  "clusters + expand endpoint".

---

## 2. The Interaction Model

### 2.1 Two response modes

The agent's response determines whether the graph moves. This distinction is **already
present in the backend contract** — `routes/agent.rs` returns NDJSON chunks of the shape
`{ type: "result", text, photos }`, and the existing code paths already differ exactly this
way:

| Response | Graph behaviour |
|---|---|
| `photos: []` (clarification, single-image interrogation, pure answer) | Untouched. Text only. |
| Populated photo set (retrieval path, `routes/agent.rs:482-488`) | Focus: zoom to the matches, glow the boundary. |

The classifier that decides between them is currently a hardcoded string heuristic
(`query_lower.contains("photo") && contains("john" | "vacation" | "trip")` → ambiguous). It
works for demos and will misfire on real questions; the graph feature needs a real router.

**⚑ Router resolution (Amendment):** deterministic-first, graded by evidence — not a string
litmus test, and not (initially) a model call:

1. **Answer mode** when there is an attached image (`has_image`) or the query is
   interrogative/formless ("what/how/why", no plausibly indexable entity).
2. **Focus mode** when retrieval is *demonstrably non-empty*: a cheap pre-query
   (`fused_search`, `limit: 5`) plus a semantic probe must return something. **An empty
   retrieval is the only hard down-shift signal** — today the code fabricates a row count
   (`agent.rs:468-472`); that must become a clarification instead of a hallucinated summary.
3. A model-based classifier via the existing `state.ml_client.llm` is deliberate deferred
   scope — the pre-query gate covers the common cases without latency or model dependence.

The wire-level mode distinction is genuinely present in the NDJSON contract; what must be
fixed is *retrieval quality feeding it* (keyword-LIKE today), which the router inherits.

### 2.2 Clusters, not one graph

The agent returns a **list of clusters**, each with a label and a set of seed photo ids. The
backend expands each cluster into a subgraph and lays them out separately. One query can
therefore legitimately produce several disconnected results ("photos of my dog" *and* "photos
of the Eiffel Tower"), and both are shown rather than one being silently chosen.

**⚑ Cluster authorship resolved (Amendment):** the agent does **not** author cluster
structure. It returns seeds; the backend derives structure deterministically in SQL and
vector space:

- **Temporal/spatial grouping:** extends the existing burst logic (`GET /api/v1/cull/bursts`)
  and the `events` table (`db.rs:188`).
- **People hubs:** joins on `people` / `photo_people` / `faces` (`db.rs:136-161`).
- **Semantic grouping:** connected components within the filtered universe, where nearby
  pairs are found by brute-force `dot_product_blob` cosine — no LLM in the structure path,
  keeping cluster derivation reproducible and testable.

### 2.3 Focus and referents

Exactly one cluster is **active**. It gets the glow boundary; the others render visible but
dimmed. Clicking a cluster promotes it to active.

Follow-up questions resolve their referents against the **active cluster's entity
vocabulary**, not against the chat transcript and not against a flat photo list. Concretely:

- *"When have I gone to X"* → focus set spans several trips.
- *"What phone did I use to click the picture in that trip?"* → "that trip" is only resolvable
  from the cluster's **structure** (which event node, which place, which people). A flat list
  of 400 photos cannot answer it.

The graph is therefore not merely a picture — its clusters are the vocabulary the agent uses
to understand referential language.

**⚑ Focus-context persistence resolved (Amendment):** the active cluster's entity vocabulary
lives **server-side** for the session, not only in client state. Persist it as a
`focus_context_json`-style extension on the assistant message (the route already writes a
JSON column at `agent.rs:482-491`; the persisted `photos_json` alone cannot rebuild cluster
structure — see §2.7). On the next turn, the retrieval path (`agent.rs:386`+) reads the
previous focus context and enriches the query with the active cluster's entity labels
*before* retrieval, so "that trip" resolves against structure rather than raw transcript.

### 2.4 Negation

Three kinds of "not", with three different mechanisms:

| Kind | Example | Mechanism | Exactness |
|---|---|---|---|
| **Attribute** | "not documents, not screenshots" | SQL predicate (`photos.content_type`, `is_trash`, `is_locked`, `is_favorite`) | Exact |
| **Semantic** | "not on a beach" | Search by subtraction: positive set A, negated-concept set B, return A \ B | Approximate — removes beach-adjacent photos too |
| **Structural** | "not connected to Alice" | Graph traversal exclusion — drop the subtree | Exact |

`fused_search` already implements negative keyword filtering (`routes/utilities.rs:1491`),
parsing `-term` into `negative_terms` matched against caption / ai_summary / auto_tags /
ocr_text / filename. That mechanism is reusable as-is.

**⚑ Mechanism notes (Amendment):**

- **Attribute negation is a `QueryBuilder` `AND` predicate** — the exactness-bearing path,
  and therefore the one that must be implemented error-free. `is_locked = 0` and
  `is_trash = 0` are always hard predicates (see is_locked stance in §4).
- **Structural negation** ("not connected to Alice") is a *prune of the returned node list*:
  expansion produces an explicit node/edge inventory, and exclusion drops the subtree after
  inference — no dedicated backend traversal endpoint is needed.
- **Semantic negation without a tag** ("not on a beach" where beach has no tag): keyword
  subtraction first; if nothing matched, subtract vectorially — one
  `SearchTools::semantic_search_with_scores("beach", k)` (exists at
  `services/agent_search.rs:100`, text embedding at `agent_search.rs:110`) yields set B,
  output is `A \ B`. No new inference; reuses the existing text-embedding call.
- When the negated concept has **no tag and no embedded-lexeme coverage**, the mechanism
  degrades to approximate — that is accepted and in-spec (never claimed otherwise).

### 2.5 Filter before expand

Expansion is by k-nearest-neighbour, so the filter **must** be applied before the k-NN, not
after.

Expand-then-filter fails in a specific and damaging way: a screenshot of a photo is
visually near-identical to the photo, so excluded screenshots are among the *nearest
neighbours* of the seeds and crowd out the real photos. A global top-k search filtered
afterwards returns far fewer than k results, or none.

The correct order is: **filter → candidate universe → k-NN within that universe → expand.**

`VectorIndex::search` today is unfiltered global top-k
(`services/vector_index.rs:338-355`, `hnsw.search(query, k, DEFAULT_EF)` with no predicate).
This is acceptable: the legibility bound keeps candidate universes in the hundreds-to-low-
thousands, where brute-force cosine over the surviving `embedding_blob` values — the existing
zero-copy `dot_product_blob` path (`services/agent_search.rs:30`) — is sufficient. No new
index machinery is required.

**⚑ Implementation resolved (Amendment):** do **not** build a filtered HNSW query, and leave
`VectorIndex::search` untouched (it keeps serving global top-k elsewhere). The expansion
endpoint gets a dedicated `filtered_knn(db, query_emb, universe_ids, k)` in
`services/agent_search.rs`: one `WHERE id IN (...) AND is_trash = 0` fetch of
`embedding_blob` rows, mapped through `dot_product_blob`, sorted — millisecond-scale for
thousands of 768-dim f32 blobs, and the only structure that kills the screenshot-crowding
failure mode (§2.5's motivating case).

### 2.6 Too much to read

When a query yields more than one legible cluster (e.g. 3,000 filtered photos decomposing
into 20 clusters), the graph shows **cluster summaries first** — label, count, thumbnail —
and expands one in place on click, at which point it becomes the active cluster. The agent
does not silently narrow to one cluster, because that would hide what you were never shown.

### 2.7 Past conversations

Past sessions and their photo results are already persisted. `SessionSidebar` exists in
`AgentView.tsx` (select / create / rename / delete), and `agent_messages.photos_json` is
populated on retrieval responses with the exact photo set that answer returned.

Clicking a past message re-seeds the graph from that JSON and restores the focus context.
**No schema change is required** for the photo set itself.

**⚑ Amended precision (Amendment):** the *photo set* re-seeds with zero schema change;
**cluster structure and focus context do not round-trip in `photos_json`** (it holds photos
only). Rebuilding the graph after a session reload therefore serializes clusters + entity
hubs alongside the photo set — a small additive extension on the existing JSON column
pattern (`db.rs:249`, `models.rs:34`), not a redesign. This is the same persistence that
§2.3's focus-context injection reads from.

### 2.8 Layout

The graph owns the screen. The agent panel is collapsible, so the user can dismiss it
entirely when they want to read the graph undisturbed.

---

## 3. What Already Exists

### Backend

| Capability | Location | Status |
|---|---|---|
| Agent route + NDJSON contract | `routes/agent.rs` | Reuse — wire-level mode distinction is real. |
| Nine search tools | `services/agent_search.rs::SearchTools`, `routes/utilities.rs::fused_search` | **Partially built — corrected (Amendment).** The tools exist (semantic search with scores, similar-image, fusion with negative terms) but the agent path does *not* execute them: `agent.rs:390-410` hardcodes a `tools: ["…executed"]` progress chunk while actual retrieval is a single LIKE query (`agent.rs:414-459`). Wiring real retrieval into `agent.rs` is a prerequisite. Only `semantic_search`, `semantic_search_with_scores`, and `similar_image` exist as distinct functions; the other seven "tools" are fusion-internal, not standalone. |
| Fused search machinery | `routes/utilities.rs:1491-1750` | Reuse, after extraction — lift the fusion core into a service module so the endpoint becomes a thin wrapper and the agent path can call it without HTTP. |
| Retrieval zero-copy scoring | `services/agent_search.rs::dot_product_blob` | Reuse — powers both fused search and the new filtered expansion. |
| Result-set persistence | `agent_messages.photos_json` | Reuse — powers past-conversation re-seeding (photo set); cluster/focus persistence is an additive extension (§2.7 ⚑). |
| SigLIP embeddings | `photos.embedding_blob` (f32-LE, 3072 bytes) | Reuse. |
| Vector index | `services/vector_index.rs` (persisted HNSW, `search()`) | Reuse — **stays unfiltered global top-k**; expansion uses a dedicated `filtered_knn` over the universe instead (§2.5 ⚑). |
| Perceptual hash / visual duplicates | `photos.phash`, `routes/utilities.rs` | Reuse. |
| Burst clustering | `GET /api/v1/cull/bursts` | Reuse — extends into temporal cluster grouping. |
| Entity tables for hubs | `people`, `photo_people`, `faces`, `events`, `location`/`city` columns | Reuse — **verified at `db.rs:136-161, 188`**; edge derivation is pure joins on these, no new inference. |
| Negative keyword filtering | `routes/utilities.rs:1491` | Reuse. |
| Attribute columns for predicates | `photos.content_type`, `is_trash`, `is_locked`, `is_favorite`, `file_type`, `date_taken` | Reuse. |
| Action endpoints | albums (`add-photos`), shares (EXIF/GPS redaction), `photos/export`, `cull/status`, `utilities/batch-rename`, `stories/generate` | Reuse. |

### Frontend

| Capability | Location | Status |
|---|---|---|
| NDJSON result parsing (mode distinction, per-message photos) | `components/AgentView/useAgentView.ts:307-337` | Reuse — the graph view replays this contract. |
| Slideshow engine | `hooks/useSlideshow.ts`, `viewers/Lightbox.tsx` (`SlideshowControls`) | Reuse — fade / slide / ken-burns. |
| Session history UI | `components/AgentView/SessionSidebar.tsx` | Reuse. |
| Bulk-selection model | `hooks/useBulkActions.ts`, `components/albums/AddToAlbumDialog.tsx` | Reuse — do not build a parallel selection model. |
| View routing | `types.ts:109-138` (`ViewMode`, `VIEW_MODES`, `isKnownView`) | Reuse — new view is one `ViewMode` variant + `VIEW_MODES` entry, getting 404-routing for free. |
| Media URL resolution for gated media | `constants.ts` (`resolveUrl` / `photoSrc`) | Reuse — graph media `<img>` sources must go through these; raw `${API_BASE}` strings 401 off-loopback (per `AGENTS.md`). |

---

## 4. What Is New

- **Retrieval orchestration rewrite of the agent's search path** (the largest item —
  Amendment). `routes/agent.rs` currently reports tools as executed without running them;
  making the mode router and cluster seeds meaningful requires actually orchestrating
  `SearchTools` / fused search inside the agent response, with per-tool provenance in the
  progress chunk and retrieval-empty down-shifting to clarification.
- A new full-screen view (sibling to Gallery / Map / Explore) with a force-directed canvas —
  one new `ViewMode` variant plus a self-contained Zustand store (`store/`) for active
  cluster / expansion / summary state, sharing no state with the gallery selection model.
- A cluster-expansion backend endpoint that takes seeds plus a filter predicate and returns
  a laid-out subgraph per cluster (nodes, edges, labels, hub sizes). Mounted under
  `/api/v1/agent/…`, so the existing deny-by-prefix auth gate (`GATED_PREFIXES`) covers it;
  **no nested auth layer on a sub-router** (per `AGENTS.md` auth gotchas), plus remote-peer
  negative tests mirroring `test_remote_caller_is_challenged_on_library_data`.
- An extension to the agent's response contract: a list of clusters with labels and seed ids,
  alongside the existing `photos` array. Additive — existing consumers ignore the new field.
- Cluster + focus-context persistence: an additive JSON extension on the existing
  `agent_messages` JSON column pattern so the active cluster's entity vocabulary and cluster
  structure survive reload and feed referential follow-ups (§2.3, §2.7 ⚑).
- A mode router that decides focus-vs-answer reliably (the current heuristic is not enough) —
  deterministic-first per §2.1 ⚑.
- A filtered brute-force k-NN (`filtered_knn`) in `services/agent_search.rs` — expansion
  never queries the HNSW globally (§2.5 ⚑).
- A collapsible agent panel over the canvas.

**Privacy / consistency stances decided (Amendment):**

- **is_locked:** the agent enforces `is_locked = 0` (`agent.rs:387, 415`) while `SearchTools`
  parameterizes it. Standardization: all new graph paths hardcode `is_locked = 0`; locked
  photos are absent from the graph — a stance, not a config flag.
- **Semantic negation** reuses the existing SigLIP text embedding (`agent_search.rs:110`) —
  subtraction without new inference (§2.4 ⚑).
- **Layout stability on in-place expansion** is incremental: new nodes enter pinned at the
  parent cluster's centroid while the simulation keeps its current alpha (no restart, no
  jump), decaying over a short animation. Resolves the "how is layout stabilised" part of
  the former open question 3 (§6 ⚑).

---

## 5. Non-Goals

- No new ONNX models, no new inference, no re-embedding.
- No editing or annotating of the graph.
- No saving or naming of graph views in v1.
- No second selection model — the gallery's is reused.
- No shared or collaborative graphs.
- No new collection/curation primitives beyond existing albums, shares, and exports.

---

## 6. Open Questions for the Spec Phase

**Resolved by the 2026-10-28 code-verification amendment:**

- ~~2. Cluster authorship~~ — **Resolved: seeds + expand.** The agent returns seeds/intent
  only; structure derivation is deterministic in SQL and vector space (§2.2 ⚑). The
  agent-authoring variant is dropped — it would put a non-deterministic LLM in the
  structure path.
- ~~3. Layout stabilisation~~ — **Resolved:** incremental expansion with pinned entry
  positions and a non-restarted simulation (§4 ⚑). Only the concrete layout engine
  parameters (choice of force library, summary-render detail, 2D) remain for the spec.
- ~~4. Attribute-driven seeding~~ — **Resolved:** no semantic seed needed — the filtered
  universe is scanned directly and similarity-connected-components are computed via
  brute-force `dot_product_blob` (§2.5 ⚑).
- ~~5. Router implementation~~ — **Resolved:** deterministic-first scoring router with a
  retrieval-empty down-shift gate; model-based classification deliberately deferred
  (§2.1 ⚑).
- ~~6. Per-user layout persistence~~ — **Resolved: none.** Graph layout state is not saved
  between sessions in v1 (consistent with §5's "no saved named graph views"); only the
  cluster/focus context that follow-ups need is persisted (§2.3, §2.7 ⚑).

**Remaining for spec-writing:**

1. Final node-type vocabulary — the working assumption is photos (leaves) plus the entities
   that connect them (people, places, events) as labelled hubs, matching the reference
   rendering supplied by the user. **Feasibility is confirmed** — the schema backing exists
   (`db.rs:136-161, 188`); what remains is confirming the hub taxonomy against the
   reference rendering and pinning the edge-derivation rules.

---

## 7. Confirmation

This statement of intent was confirmed by the user on 2026-10-28 with an explicit "yes",
following a full restate of outcome, user, rationale, success criteria, constraint, and
non-goals. Mechanism decisions (two response modes, cluster list, focus semantics,
filter-then-expand ordering, negation handling, summary-then-expand scaling, past-conversation
re-seeding, action reuse, collapsible panel) were confirmed individually during the
interview.

### Amendment 2026-10-28 — code-verification pass

All file/line claims were checked against the working tree before spec-writing. Outcomes:

1. **Corrected:** "the agent's nine search tools are already executing" (§1, §3) — they are
   not; the agent route hardcodes an executed-tools progress chunk while retrieving via a
   single LIKE query (`agent.rs:390-410`, `agent.rs:414-459`). This makes the retrieval
   orchestration rewrite an explicit §4 item and the largest line item.
2. **Amended:** §2.7's "no schema change" now reads photo-set-only; cluster + focus-context
   persistence is an additive JSON extension.
3. **Resolved:** former open questions 2, 3, 4, 5, 6 (cluster authorship, layout
   stabilisation, attribute-driven seeding, router implementation, layout persistence) with
   code-grounded mechanisms, marked **⚑** throughout.
4. **Added:** privacy stances (`is_locked = 0` standardization), auth-gate placement for the
   expansion endpoint, and frontend reuse rows surfaced by verification.

The confirmed interaction model, constraint (legibility), scope, and non-goals are unchanged
by this amendment.
