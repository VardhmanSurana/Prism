# Review: `docs/intent/media-graph.md (removed)` (lines 1–205)

> **Citation refresh (2026-12-15):** file:line citations in this document were re-verified against the current tree (commit 99b1914, dirty working tree). Line numbers, paths and symbol names have been updated where they had drifted; citations into code that no longer exists are marked `(removed)`. The findings, conclusions and tone of this historical document are unchanged.

Reviewer role: writing quality, internal consistency, reference integrity. All source claims were
checked against the repository at `/home/vardhmans/Projects/Prism`.

---

## Summary

The most serious problem is that §1 (lines 16–19) asserts "Every input a graph needs is already
computed and stored" and "**No new inference is required.**", which the code does not support: the
semantic expansion path returns an empty result when the SigLIP engine is absent
(`backend_rust/src/services/agent_search.rs (removed)`) and the engine requires an ONNX model file that
is downloaded on demand (`backend_rust/src/services/siglip.rs:47-54`, `backend_rust/src/services/model_manager.rs:107-130`); there is
also no photo↔event join table and no `places` table in `backend_rust/src/db.rs`, so the "people,
places, events" edges the intent depends on are not stored today. Second, §2.7 (lines 112–113) cites
the wrong file for `SessionSidebar` — it is `frontend/components/AgentView/SessionSidebar.tsx (removed)`, not
`AgentView.tsx` — and this contradicts the correct path in the §3 table on line 148. Third, several
sections (§2.2, §2.3, §2.6, §2.7) describe new behaviour in the present indicative as though it
already exists, which contradicts §4 "What Is New" and makes the document ambiguous about what is
proposal and what is inventory. Of the 14 citation claims checked, 11 are confirmed, 2 are
confirmed-but-incomplete or contradicted in detail, and 1 (the GPU/model-pack availability
implied by "no new inference") does not hold.

---

## Citation Verification

| # | Claim (doc line) | Status | Note / correction |
|---|---|---|---|
| 1 | `agent_messages.photos_json` populated on the retrieval path with the photo set — `routes/agent.rs (removed)` (line 42, also lines 113–114) | CONFIRMED | Lines 482–488 are exactly `let photos_json = serde_json::to_string(&photos).ok();` and the `INSERT INTO agent_messages (session_id, role, content, photos_json)` statement, at the end of the `chat` handler (MODE 2 retrieval, `agent.rs:218`–`495`). `photos` is the retrieval result set (`agent.rs:414-459`). The clarification and ask-image paths insert **without** `photos_json` (`agent.rs:279-284`, `agent.rs:370-374`), so the doc's `photos: []` → "Untouched" distinction matches the code. |
| 2 | NDJSON result contract is `{ type: "result", text, photos }` (lines 35–37, 133) | CONFIRMED | Emitted at `agent.rs:275-278` (clarification), `agent.rs:364-368` (ask-image), `agent.rs:474-478` (retrieval). Content type is `application/x-ndjson` (`agent.rs:293`, `381`, `494`). |
| 3 | Hardcoded ambiguity heuristic: query contains "photo" AND contains one of "john"/"vacation"/"trip" (lines 44–46) | CONFIRMED — INCOMPLETE | Actual code (`agent.rs:255-261`) is `(query_lower.contains("photo") \|\| query_lower.contains("picture")) && (contains("john") \|\| contains("vacation") \|\| contains("trip")) && !contains("202") && !contains("201") && !contains("paris") && !contains("beach")`. The doc omits the `"picture"` alternative and all four negative guards, so as written the doc's version would classify "photos from my 2024 trip" as ambiguous when the code does not. Correct statement: the heuristic fires on *photo* or *picture* plus one of the three nouns, and is suppressed by a year, "paris", or "beach". |
| 4 | Negative keyword filtering at `backend_rust/src/routes/utilities.rs:401`, parsing `-term` into `negative_terms` matched against caption/ai_summary/auto_tags/ocr_text/filename (lines 81–83, 139) | CONFIRMED — LINE IMPRECISE | Line 1491 is the doc comment on `fused_search`; the function starts at 1492. The `-term` parsing is at `utilities.rs:1523-1531` and the `matches_negative` closure over caption / ai_summary / auto_tags / ocr_text / filename is at `utilities.rs:1540-1552`. Mechanism exists as described; the cited line points at the endpoint header, not at the mechanism. |
| 5 | `VectorIndex::search` is unfiltered global top-k, `hnsw.search(query, k, DEFAULT_EF)` with no predicate (`backend_rust/src/services/vector_index.rs:345-362`) (lines 97–98) | CONFIRMED | `pub fn search` is at line 338 and the body ends at line 355 — the cited range is exact. `hnsw.search(query, k.min(nb), DEFAULT_EF)` is at line 347; `DEFAULT_EF = 100` at line 17. No predicate parameter exists. |
| 6 | Embeddings stored as f32-LE, 3072 bytes, in `photos.embedding_blob` (lines 17, 135) | CONFIRMED | `photos.embedding_blob BLOB` at `backend_rust/src/db.rs:362`. Decoding is `f32::from_le_bytes` over 4-byte chunks (`services/agent_search.rs (removed)`). Dimension is 768 f32 (`backend_rust/src/services/vector_index.rs:18` `EMBEDDING_DIM = 768`; `backend_rust/src/services/siglip.rs:162`, `169`), so 768 × 4 = 3072 bytes. `services/models.rs:57` describes the column as "~3 KB f32". Note the model is SigLIP 2 (`backend_rust/src/services/model_manager.rs:107-125`), which the doc calls "SigLIP". |
| 7 | Zero-copy `dot_product_blob` path in `services/agent_search.rs (removed)` (lines 100–101) | CONFIRMED | `pub fn dot_product_blob(query: &[f32], blob: &[u8]) -> Option<f32>` at `services/agent_search.rs (removed)`; used by `PhotoCandidate::score` (`agent_search.rs:62`) and by the brute-force fallback over `photos.embedding_blob` (`agent_search.rs:130-157`). |
| 8 | Slideshow engine exists with fade/slide/ken-burns (`hooks/useSlideshow.ts`, `viewers/Lightbox.tsx` / `SlideshowControls`) (line 147) | CONFIRMED | `frontend/hooks/useSlideshow.ts:3` defines `SlideshowTransition = 'fade' | 'slide' | 'ken-burns'`; `frontend/components/viewers/Lightbox.tsx:45-57` defines the `fade`, `slide` and `ken-burns` variants and line 517 applies `ken-burns`. `SlideshowControls` is imported at `Lightbox.tsx:23` from `frontend/components/viewers/lightbox/SlideshowControls.tsx` — a subdirectory the doc omits. |
| 9 | Session sidebar with select/create/rename/delete (`components/AgentView/SessionSidebar.tsx (removed)`) (line 148) | CONFIRMED | `frontend/components/AgentView/SessionSidebar.tsx (removed)` exists with `onSelectSession`, `onCreateSession`, `onRenameSession`, `onDeleteSession` props, all wired to UI. **But line 112 says "SessionSidebar exists in `AgentView.tsx`" — that is the wrong file**: `AgentView.tsx:17` only imports it (`import { SessionSidebar } from './SessionSidebar';`). |
| 10 | Gallery bulk-selection model and add-to-album dialog (`hooks/useBulkActions.ts`, `components/albums/AddToAlbumDialog.tsx`) (line 149) | CONFIRMED | `frontend/hooks/useBulkActions.ts` (operational hook: favourite/delete/album/rate over `selectedIds`) and `frontend/components/albums/AddToAlbumDialog.tsx` both exist; the dialog is exported from `components/albums/index.ts` and consumed by `frontend/components/layout/bulk-actions-bar/BulkActionsBar.tsx`. Ambiguity: a second, different `useBulkActions.ts` exists at `frontend/components/layout/bulk-actions-bar/useBulkActions.ts` (visibility only). The doc does not disambiguate which one the graph should reuse. |
| 11 | Endpoint list in §3: albums add-photos, shares create/delete/download, photos/export, cull/status, utilities/batch-rename, stories/generate, cull/bursts, utilities/visual-duplicates, utilities/search/fused (lines 138, 141) | CONFIRMED | All nine exist in `backend_rust/src/routes/mod.rs`: `albums/:id/add-photos` (1042), `shares` POST (1208), `shares/:token` GET/DELETE (1210), `shares/:token/download` (1211), `photos/export` (1030), `cull/status` (1149), `utilities/batch-rename` (1153), `stories/generate` (1195), `cull/bursts` (1148), `utilities/visual-duplicates` (1140), `utilities/search/fused` (1155). Shares also carry EXIF/GPS redaction as claimed (`backend_rust/src/routes/shares.rs:28-29`, `125-126`, `92-104`, `183-187`). |
| 12 | `photos` columns usable as predicates: `content_type`, `is_trash`, `is_locked`, `is_favorite`, `file_type`, `date_taken`, `phash` (lines 77, 137, 140) | CONFIRMED (columns exist; one is inert) | All seven columns exist in `backend_rust/src/db.rs` (`phash` 77, `date_taken` 86, `is_favorite` 88, `is_locked` 89, `is_trash` 90, `file_type` 92, `content_type` 103). `content_type` is never written by any code path — it is only declared with `DEFAULT 'photo'` (`backend_rust/src/db.rs:367`) and read by a filter that nothing satisfies (`backend_rust/src/routes/utilities.rs:344`, `content_type = 'document'`). `file_type` is populated on insert (`backend_rust/src/routes/photos/upload.rs:446`). |
| 13 | `agent_messages.photos_json` column in the schema (lines 113, 134) | CONFIRMED | `backend_rust/src/db.rs:513` — `photos_json TEXT` in `CREATE TABLE agent_messages` (`db.rs:244-254 (removed)`); read back at `routes/agent.rs (removed)`, `103`. |
| 14 | GPU / model-pack state availability (`services/hardware.rs`) implied by "No new inference is required" (lines 18, 169) | NOT ESTABLISHED | The document never mentions GPU, and `services/hardware.rs` holds only runtime-detected state (`detect(gpu_mode)` at line 65, `resolve_gpu_mode` 110, `cuda_libs_available` 142) that is not persisted — nothing in the doc can rely on it. The real gap is model-pack presence: `backend_rust/src/services/siglip.rs:47-54` resolves `models/llm/siglip2_image.onnx`, which is fetched on demand (`backend_rust/src/services/model_manager.rs:107-130`); `services/agent_search.rs (removed)` returns an empty result when the engine is absent, and `agent_search.rs:110-118` returns an empty result when the vector index is not loaded. `models/` in this checkout contains only `packs/`, no `llm/`. |

---

## Findings

### 🔴 Blocker

**B1 — "No new inference is required" / "Every input a graph needs is already computed and stored" is not supported by the code (lines 16–19, reinforced by line 169).**

The claim is the document's central premise. Two things break it:
- The expansion path the intent depends on is semantic. `services/agent_search.rs (removed)` returns `vec![]` when `self.siglip` is `None`; `agent_search.rs:110-118` returns `vec![]` when the vector index is not loaded; and the SigLIP engine requires `models/llm/siglip2_image.onnx` (`backend_rust/src/services/siglip.rs:47-54`), which is a downloadable model pack (`backend_rust/src/services/model_manager.rs:107-130`), not a stored asset of the library. Expanding a cluster by k-NN over `embedding_blob` therefore needs the model installed, and the intent never says so.
- The edges the graph is meant to draw are not all stored. `db.rs` has `people`, `photo_people` and `faces` (136–161), so person↔photo links exist, but `events` (`backend_rust/src/db.rs:452-459`) has only `cover_photo_id` and no photo↔event join table, and there is no `places` table at all — location lives as free text on `photos` (`location`, `city`, `state`, `country`). "People, places, events connecting them" (line 21) is therefore partly derived at query time, which is exactly what §6 item 1 treats as an open assumption.

Fix: split the claim. Say that photo-level vectors, hashes, face clusters and persisted agent result sets are stored today, and that *deriving* place/event edges and embedding *new* query text require the SigLIP pack to be installed and the vector index to be built. Move the pack-availability precondition into §3 or §6 as an explicit assumption.

**B2 — Wrong file cited for `SessionSidebar` (lines 112–113), contradicting line 148.**

Line 112 states "`SessionSidebar` exists in `AgentView.tsx` (select / create / rename / delete)". `frontend/components/AgentView/SessionSidebar.tsx (removed)` is where the component is defined; `AgentView.tsx:17` only imports it. Line 148 of the same document gives the correct path, so the document contradicts itself. A reader who follows line 112 to `AgentView.tsx` will not find the component.

Fix: change line 112 to `frontend/components/AgentView/SessionSidebar.tsx (removed)` (or `components/AgentView/SessionSidebar.tsx (removed)` to match the convention used on line 148), and delete "in `AgentView.tsx`".

**B3 — §2.2, §2.3, §2.6 and §2.7 describe unbuilt behaviour in the present indicative (lines 50–53, 55–69, 103–108, 116).**

Line 50: "The agent returns a **list of clusters**, each with a label and a set of seed photo ids." The agent returns `{ type, text, photos }`; §4 line 158 lists the cluster list as new work. Line 116: "Clicking a past message re-seeds the graph from that JSON" — no such behaviour exists. §4 explicitly enumerates these as new (§4 lines 155–163), so the document states in one section as fact what another section lists as to-be-built.

Fix: mark the proposed state explicitly. Open §2 with one sentence — "Sections 2.2–2.8 describe the target behaviour. Section 3 lists what exists today." — and switch the specific unbuilt assertions to future/proposed wording ("the agent will return…", "clicking a past message would re-seed…").

### 🟡 Major

**M1 — The attribute-negation row over-claims exactness (line 77).**

The row marks `photos.content_type` as the mechanism for "not documents, not screenshots" with exactness "Exact". The column exists, but no code path ever writes it: it is declared `content_type TEXT DEFAULT 'photo'` (`backend_rust/src/db.rs:367`) and the only reader is `backend_rust/src/routes/utilities.rs:344`, which filters on `content_type = 'document'` — a value nothing produces. A predicate on that column today would be inert, not exact.

Fix: either state that `content_type` classification must be added (it is not an available predicate), or move it to §4 "What Is New" as a prerequisite, and drop "Exact" until a classifier writes the column.

**M2 — "No schema change is required" is unestablished and conflicts with §4 (line 117 vs lines 158–159).**

Re-seeding a past conversation from `photos_json` only works if the cluster list and seed ids are persisted with it. `agent_messages` has `photos_json`, `plan_json` and `tools_json` (`db.rs:249-251 (removed)`); the document does not say which field would carry the new cluster structure. §4 introduces "a list of clusters with labels and seed ids" in the response contract (line 158), and the response contract is not what gets stored.

Fix: name the storage mechanism (e.g. clusters serialised into `plan_json`, or a new column) or replace the absolute "**No schema change is required.**" with the condition under which it holds.

**M3 — Ambiguity heuristic described incompletely (lines 44–46).**

See citation table row 3. The doc's stated form omits `|| contains("picture")` and the four negative guards (`202`, `201`, `paris`, `beach`). This matters for the intent itself, because §1 line 20 uses "when have I gone to X" and §2.3 uses trip-framed follow-ups: the guard list is what stops year-bearing queries from being classified as ambiguous.

Fix: quote the actual condition from `agent.rs:255-261`, or state the rule and its exclusions in prose.

**M4 — "This is acceptable… is sufficient. No new index machinery is required." is an unmeasured performance claim (lines 99–101).**

The sentence asserts that brute-force cosine over surviving blobs is sufficient for "hundreds-to-low-thousands" candidates, with no measurement of blob size (3072 bytes each), no throughput figure, and no statement of the per-request budget. `dot_product_blob` (`services/agent_search.rs (removed)`) is a scalar loop; the existing parallel path (`agent_search.rs:143-152`, `par_iter`) shows the cost was previously considered significant enough to parallelise.

Fix: state the assumption as an assumption — "at N candidates, the existing blob path costs M ms per query (to be measured); if it exceeds the per-request budget, the expansion endpoint needs a filtered index." Move the decision into §6 as an open question rather than asserting sufficiency.

**M5 — The legibility bound is used inconsistently (lines 23–24 vs line 99 vs line 105).**

§1 sets the constraint as "Tens to low hundreds of nodes per focus". §2.5 relies on that bound to justify brute force over a candidate universe of "hundreds-to-low-thousands". §2.6 then gives the worked example of "3,000 filtered photos". Nodes per focus and candidate universe are different quantities, but the document uses one number for both without saying so, so §2.5's justification does not clearly cover §2.6's example.

Fix: separate the two numbers explicitly — "candidates in the filtered universe (thousands)" versus "nodes rendered per cluster (tens to low hundreds)" — and state whether the brute-force argument applies at the upper end of the candidate range.

**M6 — "Tools are already graph traversals" mischaracterises what exists (line 132).**

The nine tools (`agent.rs:399-407`: `search_metadata`, `search_people`, `search_captions`, `semantic_search`, `search_albums`, `search_ocr`, `search_similar_by_embedding`, `search_events`, `fused_search`) are multi-index SQL and HNSW searches. There is no graph structure in the database that any of them traverses — no photo↔event join table, no place table. The current retrieval path in `agent.rs:414-459` is a `LIKE` query over `caption`, `ai_summary`, `location`, `city`, `auto_tags`, `ocr_text` with `LIMIT 30`, not a semantic search.

Fix: replace with "the tools are multi-index searches over the same columns the graph would use" and note that the current agent retrieval path is keyword-based, not vector-based.

**M7 — File paths have no stated root, and the two front-end paths that differ only by directory are ambiguous (lines 35, 42, 81, 97, 101, 112, 132–141, 147–149).**

The document mixes `routes/agent.rs (removed)` (relative to `backend_rust/src/`), `hooks/useSlideshow.ts` (relative to `frontend/`), `components/AgentView/SessionSidebar.tsx (removed)` (relative to `frontend/`), `components/albums/AddToAlbumDialog.tsx` (relative to `frontend/components/`), and `services/hardware.rs`. No root is declared. Two problems follow: `hooks/useBulkActions.ts` is ambiguous because a second `useBulkActions.ts` lives at `components/layout/bulk-actions-bar/useBulkActions.ts`; and `viewers/Lightbox.tsx` omits that `SlideshowControls` is in `viewers/lightbox/`.

Fix: add one line under §3 stating the roots ("backend paths are relative to `backend_rust/src/`; frontend paths are relative to `frontend/` except where prefixed `components/`"), and write `hooks/useBulkActions.ts` as `frontend/hooks/useBulkActions.ts` to disambiguate it from the bulk-actions-bar hook.

### 🟢 Nit

**N1 — Jargon is used without definition or expansion (lines 17, 35, 98, 132, 135).**
"SigLIP", "NDJSON", "HNSW" and "ONNX" appear without a gloss. `k-nearest-neighbour` is expanded (line 87), which sets the expectation that the others should be too. The model in use is SigLIP 2 (`backend_rust/src/services/model_manager.rs:168`), and the dimension is 768 (`backend_rust/src/services/vector_index.rs:18`) — stating both would make the "3072 bytes" figure self-explanatory. Expand HNSW once (hierarchical navigable small world) at line 136.

**N2 — Duplicated content between §1 "Out of scope" (line 25–26) and §5 "Non-Goals" (lines 169–174).**
"No new AI models or inference", "editing the graph", "saved named graph views in v1" and "a new selection model" are each stated twice, and §5 adds four more bullets. Keep the scope list in §1 and make §5 a pointer, or drop §1's list.

**N3 — Advocacy and rhetorical asides (lines 46, 68–69, 108, 190).**
"It works for demos and will misfire on real questions" (line 46) asserts a judgement with no example; "The graph is therefore not merely a picture" (line 68) and "because that would hide what you were never shown" (line 108) are rhetorical closers that add no information. Replace with plain statements: name the query forms that misfire, and drop the rhetorical sentence at 68.

**N4 — "pure answer" is not a distinct path in the code (line 41).**
The table lists `photos: []` as covering "clarification, single-image interrogation, pure answer". The backend has two `photos: []` cases: the ambiguity clarification (`agent.rs:275-278`) and the ask-image interrogation (`agent.rs:364-368`). The summary request path still returns a populated photo set (`agent.rs:474-478`, `MODALITY: text_summary`), so there is no third "pure answer" case. Fix the row to name the two paths that exist.

**N5 — §3 "Location" column mixes four kinds of locator (lines 130–141).**
One column holds a source file, a table.column pair, an HTTP endpoint, and a bare column list. Split into "Location" (file) and "Symbol / route" (the specific item), so the table can be checked mechanically.

**N6 — §6 item 3 asks a question §4 has already answered (lines 188–189 vs 155).**
Line 188 asks "whether cluster summaries are 3D or 2D", while line 155 already specifies "a force-directed canvas" and line 156 specifies "a laid-out subgraph per cluster". Either the canvas decision is open, or §4 has pre-empted it. Resolve the two statements.

**N7 — Unqualified superlatives that state more than the document establishes (lines 16–19, 44, 78, 99).**
"Every input a graph needs is already computed and stored" (see B1), "The classifier … is currently a hardcoded string heuristic" (correct but the surrounding "will misfire on real questions" is unevidenced), "Approximate — removes beach-adjacent photos too" (a specific behavioural claim about semantic subtraction that is not established anywhere in the document), and "is sufficient" (see M4). Mark these as expectations to be verified rather than facts.

**N8 — §5's "No second selection model — the gallery's is reused" (line 172) and §3's "do not build a parallel selection model" (line 149) presuppose a decision the graph's needs may not match.**
The gallery selection model operates on a flat, already-loaded photo list (`frontend/hooks/useBulkActions.ts` takes `photos` and `selectedIds`); a graph cluster selection is a different shape. If the graph reuses it, say what "reuse" means concretely — selection over the active cluster's leaves only, or over the whole filtered universe — otherwise this reads as a settled point.

---

## Notes on scope and method

- All 14 citation claims were checked by opening the referenced files. Line numbers given above are from the current working tree.
- Where the document cites a line range, the range was checked for exactness (claim 5 is exact; claim 4 points at an endpoint header rather than the mechanism).
- No claim was found to be stale relative to another revision; the defects are wrong-file attribution, incomplete quotation of a condition, and unpopulated columns, not outdated line numbers.
- §6 item 1 references "the reference rendering supplied by the user", which is not present in the repository. That reference cannot be resolved from the repo and is listed as a residual unknown rather than a defect.
