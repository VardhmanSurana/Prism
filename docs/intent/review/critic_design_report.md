# Design Critique: `docs/intent/media-graph.md (removed)`

> **Citation refresh (2026-12-15):** file:line citations in this document were re-verified against the current tree (commit 99b1914, dirty working tree). Line numbers, paths and symbol names have been updated where they had drifted; citations into code that no longer exists are marked `(removed)`. The findings, conclusions and tone of this historical document are unchanged.

## Summary

The document's entire premise — "Every input a graph needs is already computed and stored… No new inference is required" — is not true of this repository. The "nine search tools" the design plans to build on are nine hardcoded strings in a progress-chunk payload (`routes/agent.rs (removed)`) that report `"status": "executed"` for tools that are never called; the actual text retrieval path is a single `LIKE` query capped at `LIMIT 30` (`routes/agent.rs (removed)`) that never touches the vector index, the face index, or the events table. Two further premise failures compound this: `photos.content_type` and `photos.phash` are never written by any code in the repo, and the `events` table is never populated — so the flagship example ("when have I gone to X" resolving "that trip") has no data behind it. Beyond the premise, the legibility constraint is contradicted by the doc's own backend description: §2.2 and §4 say the backend expands *every* cluster into a laid-out subgraph, while §1, §2.3 and §2.6 require one cluster at a time, deliberate expansion, and summaries-first. Finally, the interaction model as written cannot express three of the four cases it must handle — a question whose answer is a photo set, a follow-up that should re-focus rather than answer, and a retrieval that matches nothing. The doc also records zero rejected alternatives, so no design decision here can be evaluated.

## Findings

Ordered by severity.

---

### 🔴 F1 — The "nine search tools" do not exist as tools, and the reuse inventory is wrong
**Lines 16-19, 44-46, 132**

**Claim:** "the agent's nine search tools… Tools are already graph traversals" (§1, §3).

**Evidence:** `routes/agent.rs (removed)` emits a hardcoded `detail` string and two hardcoded arrays — `tools_used: ["search_metadata", "search_people", "search_captions", "semantic_search", "search_albums", "search_ocr", "search_similar_by_embedding", "search_events", "fused_search"]` and `tools: [{name, status:"executed"} × 9]`. These are emitted unconditionally, before any query runs. The actual retrieval is `routes/agent.rs (removed)`: a single `QueryBuilder` doing `LIKE '%term%'` across `caption, ai_summary, location, city, auto_tags, ocr_text`, `ORDER BY date_taken DESC LIMIT 30`. `semantic_search`, `search_people`, `search_events`, `search_albums`, `fused_search` are **never invoked** from `routes/agent.rs (removed)`. `SearchTools` (`services/agent_search.rs (removed)`) is instantiated only by `routes/utilities.rs:1554 (removed)` (`fused_search`), which the agent never calls. `services/agent_planner.rs (removed)` (which has `extract_search_parameters`, `verify_photos_match`, `generate_chat_response`) is dead code — `Planner` is never constructed anywhere in the repo.

**Why it matters:** §3 is the reuse table that justifies the whole approach and §1's "no new inference" conclusion depends on it. The true state is the opposite: the agent today cannot retrieve by meaning, cannot search by person, cannot search by event, and cannot search semantically at all. Building the graph on this inventory means building the retrieval layer first — which is a much larger project than "a new view over data that already exists", and requires deciding whether retrieval becomes LLM-planned (new inference) or stays deterministic.

**Suggested direction:** Correct §3 to state what the agent actually does today (one keyword `LIKE` query, 30 rows, no embeddings). Then state explicitly that graph seeding requires either (a) wiring `SearchTools`/`fused_search` into the agent path, or (b) a new deterministic retrieval layer, and treat that as part of "What Is New" rather than as reuse. Do not keep the "nine tools" wording anywhere.

---

### 🔴 F2 — "The agent returns a list of clusters with labels" requires an LLM turn that does not exist, contradicting "no new inference"
**Lines 18, 50-53, 158-159, 169**

**Claim:** §2.2 "The agent returns a **list of clusters**, each with a label and a set of seed photo ids." §4 lists as new: "An extension to the agent's response contract: a list of clusters with labels and seed ids." §5/§1: "No new ONNX models, no new inference."

**Evidence:** The retrieval path produces canned text, not generated text: `routes/agent.rs (removed)` formats `"### Prism AI Library Summary & Timeline…"` / `"Found {} photos matching…"` from `format!` strings. The only LLM calls in `routes/agent.rs (removed)` are `preload_agent` (line 208) and `run_interrogate` for single-image analysis (line 312). `services/llm_client.rs` exposes exactly two public methods — `preload_agent()` and `vision()`; there is no text-completion method used by the agent. A cluster *label* is generated text. If clusters are derived deterministically in SQL instead, then labels must come from existing rows — and §6 Q2 leaves this open while §2.2/§4 assume it is decided.

**Why it matters:** "No new inference" and "the agent authors cluster labels" cannot both hold. If the agent is LLM-driven, the doc's central constraint is violated and the local model becomes a runtime dependency of graph focus. If clusters are SQL-derived, the doc must say so and must identify the source of the label.

**Suggested direction:** Pick one explicitly in §2.2 and remove the other. If deterministic: specify that clusters are produced by the new expansion endpoint (not the agent), labels are formed from `people.name` / `events.title` / place fields, and the agent's only job is to supply seeds. Delete the phrase "the agent returns a list of clusters" from §2.2 and §4 and replace with "the expansion endpoint returns a list of clusters". If LLM-authored: move it out of scope for v1 and drop the label from the contract.

---

### 🔴 F3 — The legibility constraint is contradicted by the doc's own backend design
**Lines 23-24, 51-53, 58, 105-108, 156-157**

**Claim:** §1 "Legibility. Tens to low hundreds of nodes per focus, one active cluster at a time, expansion is a deliberate gesture." §2.3 "Exactly one cluster is active. It gets the glow boundary; **the others render visible but dimmed**." §2.6 "the graph shows **cluster summaries first**… and expands one in place on click."

**Evidence:** §2.2 "The backend expands **each cluster** into a subgraph and lays them out separately." §4 "A cluster-expansion backend endpoint that takes seeds plus a filter predicate and returns a laid-out subgraph **per cluster** (nodes, edges, labels, hub sizes)."

**Why it matters:** If the server expands and lays out every cluster in one response, then for §2.6's own example (3,000 filtered photos → 20 clusters) the response materialises and lays out ~3,000 nodes, and §2.3 requires 19 of those clusters to be *visible but dimmed* on screen. That is neither "tens to low hundreds of nodes per focus" nor "one active cluster at a time" nor "expansion is a deliberate gesture". The doc describes three mutually exclusive expansion models (expand-all server-side, summaries-first, click-to-expand) without choosing between them. A force-directed layout of 20 separate subgraphs also has no stated behaviour — how are 20 layouts positioned relative to each other, and does the camera show all 20 or only the active one?

**Suggested direction:** Choose one model in §2.6 and make §2.2/§3/§4 match it. The cheapest consistent choice: the expansion endpoint takes **one cluster id** and returns that cluster's subgraph only; the query-time response returns cluster summaries (id, label, count, thumbnail) and nothing else. Then "expand one in place on click" is literally one request, "one active cluster at a time" holds, and the visible-node count stays inside the bound. Say what the 20 dimmed clusters look like (summary chips at the edge of the canvas?) or drop the dimmed-cluster requirement.

---

### 🟡 F4 — `content_type` is never populated, so the "Attribute — Exact" negation example cannot run
**Lines 77, 140**

**Claim:** §2.4 negation table, "Attribute | 'not documents, not screenshots' | SQL predicate (`photos.content_type`, `is_trash`, `is_locked`, `is_favorite`) | **Exact**". §3 lists `photos.content_type` among "Attribute columns for predicates — Reuse."

**Evidence:** `photos.content_type` is declared `TEXT DEFAULT 'photo'` (`backend_rust/src/db.rs:367`). No `INSERT INTO photos` in the repo names the column (`backend_rust/src/routes/photos/upload.rs:446,675`, `backend_rust/src/services/importer.rs:250`, `backend_rust/src/services/worker.rs:1465,1798`, `backend_rust/src/routes/google_import.rs:104`) and no `UPDATE` sets it. The only read is `backend_rust/src/routes/utilities.rs:344` (`content_type = 'document'`), which therefore matches nothing. There is no `screenshot` value anywhere in the codebase.

**Why it matters:** The doc's flagship negation example is unimplementable against current data, and it is listed as the *exact* (as opposed to approximate) case. It also shows the reuse inventory was not checked against how columns are populated — the same failure mode as F1.

**Suggested direction:** Either specify where `content_type` values come from (an existing classifier, a new one, or user tagging) and mark that as new work, or replace the example with attributes that *are* populated (`file_type`, `is_favorite`, `is_locked`, `date_taken` are written). Drop the word "Exact" until the data exists.

---

### 🟡 F5 — `phash` is never computed, so "perceptual hashes" is not "already computed and stored"
**Lines 17, 137**

**Claim:** §1 "Every input a graph needs is already computed and stored — … perceptual hashes …" §3 "Perceptual hash / visual duplicates | `photos.phash`, `routes/utilities.rs` | Reuse."

**Evidence:** `photos.phash` is declared (`backend_rust/src/db.rs:337`) and read by `backend_rust/src/routes/utilities.rs:1221-1340` (`get_visual_duplicates`) and `routes/cull.rs (removed)` (burst grouping). **Nothing writes it** — there is no `SET phash` or `INSERT … phash` anywhere in `backend_rust/src`, `frontend`, `cli`, `scripts`, or `plugins`. `photos.hash` *is* written (`backend_rust/src/routes/photos_ai.rs:240,325,357`) but that is an exact-file hash, not a perceptual one. `get_visual_duplicates` therefore operates on `WHERE phash IS NOT NULL` — an empty set.

**Why it matters:** Same as F4: the reuse table asserts a populated column that is empty. It also means the "visual duplicate" capability the doc claims to reuse returns nothing today.

**Suggested direction:** State that `phash` is a schema-present, data-absent column. If duplicate detection matters to the graph (e.g. a screenshot-of-a-photo collapsing into one node — which §2.5 explicitly relies on), then computing pHash is new inference and must be named as such, with the cost stated.

---

### 🟡 F6 — The `events` table is never written, so the flagship example and the "trips" node type have no data
**Lines 16-19, 64-66, 105-106, 183-184**

**Claim:** §1 Success: "You ask 'when have I gone to X'… the graph focuses a cluster — photos plus the people/places/events connecting them." §2.3: "'that trip' is only resolvable from the cluster's **structure** (which event node, which place, which people)." §6 Q1 lists "events" as a working assumption for node vocabulary.

**Evidence:** The `events` table exists (`backend_rust/src/db.rs:452-460`) with `event_type TEXT DEFAULT 'trip'`, and is **read** by `backend_rust/src/routes/explore.rs:310,432,495,529` and `backend_rust/src/routes/stories.rs:62,82`. There is no `INSERT INTO events` anywhere in the repository — in Rust, TypeScript, or Python. `photos.event_id` is never set. `event_photos` does not exist as a table; `routes/explore.rs:444 (removed)` comments "event_photos table doesn't exist yet". The `people`/`photo_people` side, by contrast, *is* populated (`backend_rust/src/services/face_clustering.rs:246,302`, `backend_rust/src/routes/people.rs:556,471`).

**Why it matters:** The doc's single worked example of the whole feature depends on trip nodes that no pipeline produces. §3's reuse table does not mention events, places, or people at all — only §6 mentions events — so the reuse inventory is silent about a node type the design depends on. A graph whose "events" hub layer is always empty cannot resolve "that trip".

**Suggested direction:** Add events and people to §3 with an honest status column ("schema present, no writer" vs "populated by face clustering"). Then either specify what creates events (a date+location grouping pass over `photos.date_taken`/`city`/`country` — that is new work and new code, not inference) or restate the flagship example using the data that exists: people (`photo_people`), place strings (`photos.city/state/country/location`), and time (`date_taken`).

---

### 🟡 F7 — `photos_json` cannot restore focus context or cluster structure, and re-seeding it resurrects deleted photos
**Lines 110-117, 134, 158-159**

**Claim:** §2.7 "agent_messages.photos_json is populated on retrieval responses with the exact photo set that answer returned. Clicking a past message re-seeds the graph from that JSON and restores the focus context. **No schema change is required.**"

**Evidence:** `photos_json` is written once, at `routes/agent.rs (removed)`, containing `serde_json::to_string(&photos)` where `photos: Vec<Photo>` is the flat list of up to 30 `Photo` rows (all columns of `PHOTO_LIST_COLUMNS`). It contains no cluster id, no cluster label, no seed list, and no indication of which cluster was active. The read path `routes/agent.rs (removed)` deserialises it straight into `Option<Vec<Photo>>` with no re-validation against the `photos` table. Two consequences follow: (a) "restores the focus context" is impossible from this column; (b) a photo that has since been trashed or purged is still present in the stored JSON and would be re-seeded into the graph.

**Why it matters:** §2.7 and §4 are in direct conflict: §4 introduces clusters (labels + seed ids) into the response, and §2.7 claims the existing single column suffices to re-seed "the graph". The schema already contains unused `plan_json` and `tools_json` columns (`db.rs:250-251 (removed)`, read at `routes/agent.rs (removed)`, never written) which are the natural home for a cluster payload — so "no schema change" is arguably true, but only if the cluster payload is written into one of them, which the doc never says.

**Suggested direction:** Decide where cluster structure is persisted. Recommend writing the cluster payload into the already-present `plan_json` column (no migration), say so explicitly, and remove the "restores the focus context" claim unless active-cluster identity is persisted too. Separately, specify that re-seeding filters the restored ids against the live `photos` table (`is_trash = 0`), or that the JSON stores ids only and is re-resolved on read.

---

### 🟡 F8 — The brute-force justification misuses the legibility bound
**Lines 85-101**

**Claim:** §2.5 "This is acceptable: **the legibility bound keeps candidate universes in the hundreds-to-low-thousands**, where brute-force cosine over the surviving `embedding_blob` values … is sufficient."

**Evidence:** The legibility bound (§1) constrains how many *nodes are displayed per focus*. It says nothing about how many rows the filter produces. §2.6's own example is "3,000 filtered photos". A query like "all my photos except screenshots" (§2.4's own attribute-negation example) over a 50,000-photo library yields a candidate universe of ~50,000 rows, not "hundreds-to-low-thousands". Brute-force cosine over 50k × 768 f32 is ~38M multiply-adds and ~150 MB of blob reads per keystroke-triggered query.

**Why it matters:** The design uses a display constraint to discharge a scan-cost constraint, then concludes "No new index machinery is required". That conclusion may still be right, but the argument presented does not support it, and a reader cannot tell whether the scan cost was actually estimated.

**Suggested direction:** Separate the two bounds explicitly: a *scan* bound (max rows the filter may return before the endpoint must degrade) and a *display* bound. State a concrete scan budget, state the measured cost of brute-force at that budget, and specify what happens above it (cap, sample, or refuse). If the answer is "the filtered universe is whatever survives, and we accept O(n) per query at this library scale", say that and give the n.

---

### 🟡 F9 — The two-mode contract cannot express three required cases
**Lines 32-46, 55-69**

**Claim:** §2.1 — `photos: []` → untouched/text-only; populated photo set → focus. §2.3 — follow-ups resolve against the active cluster's vocabulary.

**Evidence of the gap:**
- *Question whose answer is a photo set, phrased as a question.* The mode rule keys on whether the response carries photos, so "which photos are from Rome?" and "how many photos are from Rome?" are indistinguishable by contract. The current backend already distinguishes them — `routes/agent.rs (removed)` (`is_summary_request`: `summarize|summary|timeline|how many|count`) changes the text but still emits a populated `photos` array at line 456-479. So the existing summary path already violates the doc's proposed rule, and the doc never mentions it.
- *Follow-up that should re-focus rather than answer.* §2.3 says a follow-up resolves against the active cluster's vocabulary. If the user means "the Eiffel Tower one", not the active cluster, the contract has no way to express "replace the active cluster" as a third state — §2.1 has exactly two outcomes (untouched, focus) and no "re-focus".
- *Retrieval that matches nothing.* An empty result also yields `photos: []` → "untouched, text only" → the graph stays on the previous focus. "I searched and found nothing" is indistinguishable from "here is an answer", and the user is left staring at a stale cluster with no indication it is stale.
- *Follow-up that is a question but must re-focus.* Same as the second case: no state transition defined.

**Why it matters:** These are not edge cases; they are the everyday operation of the feature. The current contract has two states and the domain needs at least four: answer, focus, re-focus (switch cluster), and empty-result (explicitly clear or explicitly retain).

**Suggested direction:** Redefine the contract as a small enum in the response, e.g. `{ "graph_action": "answer" | "focus" | "refocus" | "no_results" }` plus, for focus/refocus, the cluster ids. Decide what `no_results` does to the current focus (clear it, or keep it with an explicit "no new matches" indicator). Handle the existing summary path explicitly: summary requests must set `graph_action: "answer"` and must not carry photos, or the router must be given the summary signal.

---

### 🟡 F10 — "Reuse the gallery's selection model" is asserted without checking that the model can hold graph nodes
**Lines 149, 172**

**Claim:** §3 "Bulk-selection model | `hooks/useBulkActions.ts`, `components/albums/AddToAlbumDialog.tsx` | Reuse — **do not build a parallel selection model**." §5 "No second selection model — the gallery's is reused."

**Evidence:** The gallery selection primitive is `hooks/useSelection.ts` — a `Set<string>` of photo ids, consumed by `frontend/hooks/useAppState.ts:73`. `hooks/useBulkActions.ts` takes `photos: Photo[]` and `setPhotos` and operates on `selectedIds` mapped through that photo array. Every action it exposes (favourite, trash, add-to-album) is defined over photo ids. `components/albums/AddToAlbumDialog.tsx` and `backend_rust/src/routes/albums.rs:418-445` (`add_photos_to_album`) both take photo ids.

**Why it matters:** §1's success criterion is "you can turn what you found into an album" — but "what you found" in a graph includes a person hub (a `people` row) and an event hub, not just photo leaves. There is no representation of "the person Alice" in a photo-id set, and `add_photos_to_album` cannot accept one. Either selection is photos-only (and hubs are not selectable, which weakens the graph) or hub selection is new — which is precisely the "second selection model" the doc forbids. This is a design decision, not an implementation detail, and it is unresolved.

**Suggested direction:** Decide explicitly whether hubs are selectable. If yes, define the selection item as `{kind: "photo"|"person"|"event", id}` and say which existing endpoints need a new payload — that is a change to `add_photos_to_album` and `useBulkActions`, i.e. not "reuse". If no, state that hubs are navigation-only and that actions apply to the photos currently in focus, and adjust §1's success wording accordingly.

---

### 🟡 F11 — Structural negation is neither a tree nor exact
**Lines 79**

**Claim:** §2.4 "Structural | 'not connected to Alice' | Graph traversal exclusion — **drop the subtree** | **Exact**."

**Evidence:** The person↔photo relation is many-to-many: `photo_people (photo_id, person_id)` (`backend_rust/src/db.rs:408-414`), plus a parallel `faces` table with nullable `person_id` (`backend_rust/src/db.rs:416-425`) and a `pending_faces` table (`backend_rust/src/db.rs:477-486`) holding face embeddings that have not yet been assigned to a person. `services/face_clustering.rs` puts low-confidence matches into `pending_faces`.

**Why it matters:** Two independent problems. (1) The relation is a bipartite graph, not a tree, so "drop the subtree" has no defined meaning for a photo connected to both Alice and Bob: is the photo removed, or is only the Alice edge cut? (2) "Exact" is wrong because a photo whose face matched Alice but landed in `pending_faces` is *not* connected to Alice in the database — so "not connected to Alice" retains photos that visibly contain Alice. The same applies to `faces` rows whose `person_id` is null.

**Suggested direction:** Replace "drop the subtree / Exact" with a precise rule: exclude photos having a `photo_people` row for the named person, and state the `pending_faces` limitation explicitly (approximate, pending faces are not excluded). If the intent is "photos where this person appears", say which table is authoritative.

---

### 🟡 F12 — The `is_locked` privacy invariant is absent from the expansion design
**Lines 77, 140, 156-157**

**Claim:** §3 lists `is_locked` among reusable attribute columns; §2.4 lists it as a user-facing predicate; §4 describes a new endpoint that "takes seeds plus a filter predicate" and returns photos.

**Evidence:** The backend treats `is_locked` as a hard invariant, not a preference — `routes/agent.rs (removed)` comments "Enforce strictly: `is_locked = 0` (Zero-Trust Privacy Protocol)", and the query at 415 is `WHERE is_trash = 0 AND is_locked = 0`. The persisted HNSW index has **no** lock filter: `backend_rust/src/services/vector_index.rs:345,172,215` all select `WHERE is_trash = 0 AND embedding_blob IS NOT NULL`, and `is_locked` appears nowhere in that file. `VectorIndex::search` (`backend_rust/src/services/vector_index.rs:345-362`) can therefore return locked photo ids.

**Why it matters:** A new expansion endpoint that scans or searches the photo table can surface locked photos — and, worse, can leak them indirectly through a person's face clustering or an event's membership. The doc never mentions the invariant, and the reuse table presents `is_locked` as a *filterable attribute*, which reads as "locked photos are queryable".

**Suggested direction:** State the invariant as a hard constraint on the new endpoint ("every photo id leaving the backend is `is_trash = 0 AND is_locked = 0`, including all k-NN neighbours and all people/event membership"), and remove `is_locked` from the user-facing negation list — it is not a user attribute, it is a privacy rule.

---

### 🟡 F13 — The open questions are partly already decided elsewhere in the same document, and the router question is deferred while the contract is claimed present
**Lines 44-46, 178-194**

**Claim:** §6 "These were not resolved by the interview and are deferred to spec-writing", listing (2) "Whether the agent authors cluster structure directly or returns seeds + intent for the backend to expand" and (4) "How attribute-driven queries … seed the expansion".

**Evidence:** §2.2 already states the answer to (2) — "The agent returns a list of clusters, each with a label and a set of seed photo ids" — and §4 states the answer again ("an extension to the agent's response contract: a list of clusters with labels and seed ids"). §6(4)'s "similarity-connected-components within the filtered universe" is already asserted in §2.2/§4's "seeds + intent for the backend to expand". §2.1 says the mode distinction "is already present in the backend contract" and then §4 says "A mode router that decides focus-vs-answer reliably (the current heuristic is not enough)" — so the contract is claimed both present and insufficient.

**Why it matters:** An open-questions section that restates decisions is worse than no open-questions section: it hides which choices are actually open and gives a spec writer false confidence that some are settled. F1, F2 and F9 all show that several "settled" decisions are not settled, or are settled wrongly.

**Suggested direction:** Reconcile. Remove from §6 anything §2/§4 already answers (or, better, move the substance of those §2/§4 passages into §6 and let §2 describe only the interaction). Genuinely open and worth listing: how clusters are derived, how labels are formed, whether the router is model-based or rule-based, node vocabulary, layout algorithm, whether focus state persists across sessions.

---

### 🟡 F14 — Success is not measurable, and "node" is undefined
**Lines 20-22, 23-24**

**Claim:** §1 Success: "You ask 'when have I gone to X' … the graph focuses a cluster, you see the structure — photos plus the people/places/events connecting them — and you can turn what you found into an album, slideshow, or share." Constraint: "tens to low hundreds of nodes per focus."

**Evidence:** The template's Goals section requires goals that are "specific, measurable, and clear". "Success" here restates the outcome. No criterion is observable: nothing states how many photos a focus must contain, what the correct cluster is for a given query, what latency is acceptable, what fraction of queries must produce a non-empty focus, or what "the structure" must show. "Node" is not defined — with photos plus people plus events plus places, a "cluster" of 150 photos may carry 40 hub nodes, and 150 + 40 is not obviously "tens to low hundreds".

**Why it matters:** Without measurable criteria the design cannot be judged done, and §7's claim that "success criteria" were confirmed at interview is misleading — nothing in the document can be confirmed as a success criterion.

**Suggested direction:** Define "node" (photo leaf, entity hub, or both, and whether hubs count toward the bound). State two or three concrete, observable criteria, e.g. "a focus contains between 20 and 200 rendered nodes including hubs", "focus latency ≤ X ms at Y photos", "for the seed set of N curated queries, the focused cluster contains the labelled ground-truth photos". Mark which are measurable now and which need instrumentation.

---

### 🟡 F15 — "A sibling view to Gallery/Map/Explore" and "the graph owns the screen with a collapsible agent panel" are two different architectures
**Lines 121-122, 155, 163**

**Claim:** §4 "A new full-screen view (**sibling to Gallery / Map / Explore**)". §2.8 "**The graph owns the screen.** The agent panel is collapsible, so the user can dismiss it entirely."

**Evidence:** Views in this frontend are routes: `frontend/hooks/appState/useFilters.ts:14` derives `currentView` from `location.pathname` (`'gallery' | 'map' | 'explore' | 'agent'`). The agent is currently a *view* in that list, and `components/AgentView/AgentView.tsx (removed)` is a full-screen view with its own `SessionSidebar` and its own NDJSON reader (`components/AgentView/useAgentView.ts (removed)`).

**Why it matters:** If the graph is a peer of Gallery, the agent is not on screen at all and the §2.3 follow-up vocabulary ("the active cluster's entity vocabulary passed into the agent's turn") has no place to live; if the graph contains the agent as a collapsible panel, the graph is not a sibling of Gallery but a new host for the agent view. The doc asserts both. §3 also lists `components/AgentView/SessionSidebar.tsx (removed)` as reuse, implying the agent UI sits inside the graph view.

**Suggested direction:** Pick the containment model: either "graph is a new route `/graph` that embeds the agent panel component" (and say the agent route still exists for chat-only use), or "graph is a mode inside the agent view" (and drop 'sibling to Gallery/Map/Explore'). Then fix §4's wording.

---

### 🟡 F16 — No validation or failure behaviour is specified for the new cluster payload
**Lines 158-159, 186-187**

**Claim:** §4 "An extension to the agent's response contract: a list of clusters with labels and seed ids." §6 Q2 leaves open whether the agent or the backend authors the structure.

**Why it matters:** The doc never says what a well-formed cluster looks like, who validates it, or what the graph does with a malformed one. Concretely unspecified: a cluster with zero seed ids; a seed id that names a deleted or locked photo (see F12); duplicate seed ids across clusters; the same seed in two clusters; more clusters than the display bound; a label that is empty or absurdly long; a cluster count of 500. §2.6 assumes well-formed input ("3,000 filtered photos decomposing into 20 clusters") with no stated maximum, and §2.2 assumes a decomposition that nothing guarantees.

**Suggested direction:** Give the payload a schema and a validation point (recommend: validate at the backend boundary and drop invalid clusters rather than shipping them to the canvas). State a maximum cluster count and a maximum seed count per cluster, and state what the graph renders when the list is empty or every cluster is invalid. Specify that seed ids are re-resolved against live photo rows with the trash/lock filters applied.

---

### 🟡 F17 — No alternatives are recorded, so none of these decisions can be evaluated
**Lines 153-163, 178-194**

**Claim:** §4 "What Is New" lists six items; §6 lists six open questions. Nothing states what was considered and rejected.

**Evidence:** The template's "Alternatives Considered" section is absent entirely, and §4 contains no justification for any choice. For at least four decisions the alternatives are non-obvious and consequential: expanding server-side per cluster vs per-cluster-on-demand (F3); agent-authored clusters vs SQL-derived clusters (F2); brute-force over `embedding_blob` vs adding a filtered variant to the HNSW index vs a category-partitioned index (F8); a full graph view vs augmenting the existing Gallery/Map/Explore views with a spatial lens.

**Why it matters:** A document that records only the chosen path is not a decision record — it cannot be reviewed, and a later reader cannot tell which parts were hard-won and which were defaults. Given F1 shows the reuse inventory was not verified, the absence of alternatives suggests the choices were not pressure-tested either.

**Suggested direction:** Add an "Alternatives Considered" section with at least the four decisions above, each with pros, cons, and the reason for the current choice — including the reason for choosing the option the doc currently reaches by default.

---

### 🟢 F18 — Two line citations point at the wrong construct
**Lines 42, 81**

- §2.1 cites `routes/agent.rs (removed)` for "Populated photo set (retrieval path)". Lines 482-488 are the `INSERT INTO agent_messages … photos_json` statement. The populated result chunk is at 474-479; the retrieval query is 412-459.
- §2.4 cites `backend_rust/src/routes/utilities.rs:401` for "negative keyword filtering". Line 1491 is the doc comment on `fused_search`; the `-term` parsing is at 1522-1535, the matcher at 1540-1552, and its application at 1581 and 1690.

**Why it matters:** These are the doc's only verifiable anchors and they are off, which is itself evidence that the citations were not re-read after editing.

**Suggested direction:** Re-cite both precisely, and re-check the `backend_rust/src/services/vector_index.rs:343-360` citation, which *is* correct.

---

### 🟢 F19 — The quoted classifier heuristic is incomplete
**Lines 44-46**

**Claim:** "`query_lower.contains("photo") && contains("john" | "vacation" | "trip")` → ambiguous".

**Evidence:** `routes/agent.rs (removed)` is `(contains("photo") || contains("picture")) && (contains("john") || contains("vacation") || contains("trip")) && !contains("202") && !contains("201") && !contains("paris") && !contains("beach")`. The doc omits the `picture` alternative and all four negative exclusions, which are what stop the heuristic firing on the demo queries.

**Why it matters:** Minor, but the doc uses this as the baseline the new router must beat; quoting it inaccurately makes the current behaviour look simpler and less broken than it is.

**Suggested direction:** Quote it accurately or paraphrase it in prose without pseudo-code.

---

### 🟢 F20 — Undefined magnitudes: where 20 comes from, and what a hub is
**Lines 105-108, 157**

**Claim:** §2.6 "3,000 filtered photos decomposing into 20 clusters"; §4 the endpoint returns "hub sizes".

**Why it matters:** The 20 is unattributed — no method is named for producing 20 clusters from 3,000 photos, and the reader cannot tell whether it is a target, an observation, or an invention. "Hub" is never defined: the endpoint reports hub sizes but the doc never says what makes a node a hub (degree threshold? entity type? photo count?), so §2.4's "drop the subtree" (F11) has no referent either.

**Suggested direction:** Name the clustering method or state that it is unspecified and defer it; define "hub" concretely (e.g. an entity node with ≥ N member photos) and use that definition consistently in §2.3, §2.4 and §4.

---

### 🟢 F21 — Photos without embeddings vanish from expansion silently
**Lines 85-101, 133, 135**

**Claim:** §2.5 expansion is k-NN over `embedding_blob`; §3 "SigLIP embeddings | `photos.embedding_blob` … Reuse."

**Evidence:** `photos.embedding_blob` is nullable and written only by the SigLIP analyser (`services/analyzers/siglip.rs:60 (removed)`). The persisted HNSW index contains only rows where `embedding_blob IS NOT NULL` (`backend_rust/src/services/vector_index.rs:134,172,215`). Photos that have not been through the analyser — including any not yet processed by the worker — have no vector.

**Why it matters:** A photo with no embedding can never be expanded into and can never be found by a semantic seed, so it is invisible to the graph's main mechanism. If the graph's leaf set is supposed to be "the photos", that set is silently the subset with embeddings. The doc does not say this, and "no new inference" (F5) means the missing vectors are not coming.

**Suggested direction:** State which photos are eligible to appear as leaves (embedded only, or any photo reachable through a person/event edge), and note the coverage assumption explicitly.

---

## Counter-Arguments

The strongest case *for* this design, and where it is justified:

1. **The filter-before-expand argument is sound and worth keeping.** §2.5's reasoning — that a screenshot of a photo is a near neighbour of the photo, so a post-hoc filter removes the wrong items and returns fewer than k results — is a correct characterisation of how top-k-then-filter behaves, and the prescribed order (filter → candidate universe → k-NN → expand) is the right one. This is the most technically substantive paragraph in the document and it survives every check above.

2. **Reusing session persistence is the right instinct, even if the column is insufficient.** The idea that a past conversation's result set can re-seed a view is genuinely valuable and mostly achievable with the schema that already exists (`plan_json`/`tools_json` are present and unused). F7 is about the payload being incomplete, not about the approach being wrong. This is close to a solved problem with a different serialisation.

3. **The legibility constraint is a real and non-obvious design discipline.** Choosing to cap what a human is asked to look at, and to make expansion deliberate, is the kind of decision most "graph view" designs skip. The problem is not the constraint; it is that the backend description ignores it (F3). Once the expansion endpoint is per-cluster, the constraint becomes enforceable.

4. **The negation decomposition into attribute / semantic / structural with differing exactness is a good framework.** Naming that "not documents" and "not on a beach" and "not with Alice" are three different problems, and being explicit that only the first and third are exact, is exactly the right level of care. It only needs its "Exact" claims corrected against the actual data (F4, F11).

5. **This is an intent document, and it says so.** §6 explicitly defers mechanism questions to spec-writing, and §1 says the document is "Intent only. It is not a spec, a plan, or a task list." A reviewer could reasonably argue that findings F13, F16, F17 and F20 belong in the spec, not here. That defence is only partly available to this document, however: §3 is not deferred — it is presented as settled fact and is the load-bearing justification for the whole approach, so F1, F4, F5 and F6 are errors of fact, not deferrals. And §2 does commit to specific mechanisms (filter-then-expand ordering, cluster list shape, focus semantics), so it cannot be treated as purely motivational.

6. **The strongest single objection the author would raise to F1** is that the nine tool names are the *intended* contract of the agent and that the graph design is being written against that intended contract rather than the current string list. That is a fair response to "the nine tools do not exist" — but it does not rescue the sentence "Every input a graph needs is already computed and stored… No new inference is required", which is a claim about the present state of the repository, and which F1, F4, F5 and F6 each falsify independently.
