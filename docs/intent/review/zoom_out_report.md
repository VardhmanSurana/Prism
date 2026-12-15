# Zoom-Out Review: `docs/intent/media-graph.md (removed)`

> **Citation refresh (2026-12-15):** file:line citations in this document were re-verified against the current tree (commit 99b1914, dirty working tree). Line numbers, paths and symbol names have been updated where they had drifted; citations into code that no longer exists are marked `(removed)`. The findings, conclusions and tone of this historical document are unchanged.

Reviewed: lines 1–205 (full file). Altitude: architectural shape only.

Sources checked: `backend_rust/src/routes/agent.rs (removed)`, `backend_rust/src/routes/utilities.rs`,
`backend_rust/src/services/vector_index.rs`, `backend_rust/src/services/agent_search.rs (removed)`,
`backend_rust/src/services/llm_client.rs`, `backend_rust/src/db.rs`,
`backend_rust/src/routes/explore.rs`, `backend_rust/src/routes/stories.rs`,
`backend_rust/src/routes/mod.rs`, `frontend/App.tsx`,
`frontend/components/layout/MainContent.tsx`, `frontend/components/AgentView/*` (removed),
`frontend/hooks/useBulkActions.ts`, `frontend/hooks/useSlideshow.ts`,
`frontend/components/viewers/Lightbox.tsx`, `frontend/package.json`.

## Summary

The document has a clear shape — a view over existing data, with a legibility constraint, a
focus/cluster model, and a stated non-goal list — and it is internally readable. But its
foundation is wrong in a way that undermines most of what follows: the "agent" it builds on
does not exist in the code. `routes/agent.rs (removed)` contains no tool-calling loop and no LLM call in
the retrieval path; the nine "search tools" named in §1 and §3 are a hardcoded literal array
inside a progress chunk that reports them as `"executed"` regardless of what happened, while
the actual retrieval is a `LIKE`-based SQL scan capped at 30 rows. On top of that, the
document's own §2.2 and §2.7 statements contradict §4 and §6, and the data layer does not
contain the event/place entities that the promised success criterion depends on. The weakest
part is therefore not the interaction model (which is coherent and mostly well-reasoned) but
§1's "Why now" and §3's "What Already Exists", which the rest of the document treats as
settled ground.

## Findings

### 🔴 Blocker

**1. The "nine search tools" do not exist; the agent is a rule-based dispatcher, not an LLM
agent. Lines 16–19, 132, 42.**
§1 claims "the agent's nine search tools" as a reason no new inference is needed, and §3 lists
"Agent + nine search tools | `routes/agent.rs (removed)` | Reuse. Tools are already graph traversals."
In `routes/agent.rs (removed)` the nine tool names appear only inside a hardcoded progress chunk
(`agent.rs:396–407`), each emitted with `"status": "executed"`. No tool is dispatched, no
tool-calling loop exists, and `llm_client.rs` exposes only `vision()` and an internal
`chat_completions()` used for tagging and image interrogation — neither is reachable from the
retrieval path. The real retrieval path (`agent.rs:413–459`) is a `QueryBuilder` doing
`LIKE` matching over caption/ai_summary/location/city/auto_tags/ocr_text with `LIMIT 30`.
**Why it matters:** this is the load-bearing premise of §1, §2.2, §2.3 and §3. §2.3's
referent resolution ("what phone did I use in that trip") requires an LLM turn that receives
the cluster vocabulary; §4's "focus-context injection" assumes an agent that consumes a turn.
Neither has a substrate today. Everything downstream of §1 is a redesign of the agent, not a
view over it, and the document presents it as the latter.

**2. §2.7 "No schema change is required" is incompatible with §4's new cluster contract.
Lines 112–117 vs 156–159.**
§2.7 says clicking a past message re-seeds the graph from `agent_messages.photos_json` and
"restores the focus context", with no schema change. `photos_json` is written in exactly one
place (`agent.rs:482–488`) and stores `serde_json::to_string(&photos)` — a flat array of
photo records. It carries no cluster decomposition, no cluster labels, no seed ids, and no
"active cluster" identity. §4 states the response contract is being extended with "a list of
clusters with labels and seed ids". So the information §2.7 needs to restore a focus context
is precisely the information the new contract introduces and the old storage does not hold.
**Why it matters:** either the persisted payload changes (contradicting the explicit
"No schema change is required"), or past sessions can only re-seed a photo list and the graph
must re-derive clusters from scratch — which is a different, slower behaviour the document
never describes. This is a scope boundary that the two sections draw differently.

**3. The entity hubs the success criterion depends on are not in the database. Lines 16–19,
21–22, 60–66, 182–184.**
§1 says "Every input a graph needs is already computed and stored" and promises "photos plus
the people/places/events connecting them". The `events` table exists (`backend_rust/src/db.rs:452`) but nothing
in the backend ever inserts into it — there is no `INSERT INTO events` anywhere in
`backend_rust/src`. The photo↔event join table does not exist: `explore.rs:444` and `:507`
both carry the comment "event_photos table doesn't exist yet", while `stories.rs:36` queries
`event_photos` unconditionally. There is no `places` table at all; location is free-text
columns on `photos`. Only people/faces are genuinely populated (`photo_people`,
`people`, `face_clustering`). §2.3's "when have I gone to X" → "focus set spans several
trips" and §6 Q1's "people, places, events" vocabulary therefore assume a graph that the
data layer does not contain. **Why it matters:** the headline success criterion is
unreachable from stored data, and §1's central reassurance is false. This is exactly the
"missing dimension" case — a whole class of entity (events, places) has no derivation plan
anywhere in the document, and §6 does not list it as an open question.

**4. §2.4 proposes treating the privacy boundary as a user-facing filter predicate. Line 77.**
The attribute-negation row lists `photos.content_type, is_trash, is_locked, is_favorite` as
the SQL predicate surface. `is_locked` is not a content attribute — it is the encrypted-vault
flag, and the codebase treats it as a zero-trust boundary that every query filters on
(`agent.rs:387` "Enforce strictly: is_locked = 0 (Zero-Trust Privacy Protocol)";
`agent.rs:415`). Worse, the search path the graph is built on inherits a gap: the HNSW
rebuild query filters only `is_trash = 0 AND embedding_blob IS NOT NULL`
(`vector_index.rs:129`) with no `is_locked` predicate, and `agent_search.rs:118–125` returns
index hits without re-checking the flag. **Why it matters:** offering "not locked" as a
filter dimension makes an existing privacy leak user-visible and queryable, and the document
contains no statement of the graph's privacy boundary at all — locked photos as graph nodes,
locked photos in cluster labels, locked photos in a persisted `photos_json` are all
unaddressed.

### 🟡 Major

**5. §2.2 pre-decides the question §6 Q2 says is unresolved. Lines 48–53 vs 185–187.**
§2.2 asserts in the present tense: "The agent returns a list of clusters, each with a label
and a set of seed photo ids. The backend expands each cluster into a subgraph and lays them
out separately." §6 Q2 asks "Whether the agent authors cluster structure directly or returns
seeds + intent for the backend to expand", noting the agent-authoring split "is more
flexible". §4 simultaneously lists "An extension to the agent's response contract: a list
of clusters with labels and seed ids" as new. **Why it matters:** the document presents one
option as decided in one section and open in another. The two are architecturally different
— agent-authored structure means the agent must emit graph topology, backend-expanded means
structure is derived deterministically in SQL — and the choice determines where §2.5's
filter-before-expand ordering has to live.

**6. §2.5 uses the legibility constraint as a computational bound, and contradicts §3 on the
vector index. Lines 85–101, 136.**
§2.5 argues filter-then-k-NN is affordable because "the legibility bound keeps candidate
universes in the hundreds-to-low-thousands". Legibility bounds *displayed nodes per focus*
(§1's "tens to low hundreds"), not the *search universe*; a library of 80k photos filtered by
"not screenshots" yields a candidate universe of ~60k, not a few hundred. The document's own
§2.6 example ("3,000 filtered photos") already exceeds the stated band. Separately, §3 marks
the vector index "Reuse, needs filtered variant" while §2.5 concludes "No new index
machinery is required" — the two sections give different answers about whether the existing
index must change. **Why it matters:** the whole performance story of the feature rests on a
category error, and no library-size assumption appears anywhere in the document. At realistic
library sizes the §2.5 mechanism is a full scan per query and the §1 legibility promise
(snap to a focused cluster in a usable time) fails.

**7. The two-mode response contract has no third state, so a zero-hit query silently fails
the §1 outcome. Lines 33–46.**
§2.1's table keys the graph's behaviour off `photos: []` vs a populated set. In the actual
backend, the clarification branch (`agent.rs:275–279`), the single-image branch
(`agent.rs:364–368`) and a *search that matched nothing* (`agent.rs:468–472`, "no confident
matches were found") all produce `photos: []`. A legitimate query that returns zero results
is therefore indistinguishable from a pure answer, and the graph stays untouched — the
opposite of §1's promise that a question becomes a spatial answer. **Why it matters:** the
empty-result path is the most common failure a user will hit, and the document has no
notion of it. §4's "mode router" is named but never specified as producing a third mode.

**8. The success criteria are narrative, not verifiable. Lines 20–22.**
§1 "Success" reads "You ask … the graph focuses a cluster, you see the structure … and you
can turn what you found into an album, slideshow, or share". Two people can disagree about
whether this was met: there is no stated threshold for "focuses a cluster" (correct
cluster? right granularity?), no legibility criterion (what makes a cluster readable?), and
no acceptance criterion for the derived actions. The one quantitative statement in §1 — the
node-count bound — is filed as a Constraint, not as a success measure. **Why it matters:** an
intent document's success criteria are the contract the spec is later measured against; as
written they cannot be failed.

**9. The relationship between the new graph view and the existing agent view is never
stated. Lines 119–122, 141, 155, 163.**
§4 calls the graph "a new full-screen view (sibling to Gallery / Map / Explore)" and adds "a
collapsible agent panel over the canvas". §2.8 says "the graph owns the screen. The agent
panel is collapsible". But the agent panel is not a reusable panel — it is the body of the
existing `AgentView` (chat + `SessionSidebar` + inline photo grid), and §3 lists
`SessionSidebar.tsx` as "Reuse", which means it must be extracted and re-hosted. §2.7
additionally requires the graph to reach into session history, while §2.3 requires the active
cluster's vocabulary to reach into the agent turn — state that has to cross the new view
boundary. **Why it matters:** there is an implied navigation/lifecycle model here (is the
graph a new route replacing `agent`? a sibling? an overlay? what happens to the active
cluster when the panel is collapsed, the view is switched, or a session is reopened?) that
the document assumes rather than states, and the spec will otherwise inherit the ambiguity.

**10. Layout ownership is split ambiguously across three sections. Lines 51–53, 155–157,
188–189.**
§2.2 says "The backend expands each cluster into a subgraph and lays them out separately";
§4 says the endpoint "returns a laid-out subgraph per cluster (nodes, edges, labels, hub
sizes)"; §2.6 says the client "expands one in place on click"; §6 Q3 asks whether "cluster
summaries are 3D or 2D, and how the layout is stabilised when a cluster expands in place".
Force-directed layout is an iterative computation; if the server computes positions, the
client's in-place expansion is a second round-trip and a second stabilisation problem, and
"3D or 2D" becomes a rendering question on top of a positioning question. **Why it matters:**
server-computed layout plus client-side force-directed canvas is an unusual split that needs
an explicit decision, because it determines whether expansion is a network call (visible
latency, per §6's legibility goal) or a local computation.

**11. §1's constraint "one active cluster at a time" conflicts with §2.3's focus-set
semantics. Lines 23–24, 55–66.**
§2.3 states "Exactly one cluster is active", then gives the example "*When have I gone to X* →
focus set spans several trips". If trips are clusters, spanning several trips means several
clusters, and the focus set is not the active cluster. The document never says whether a
multi-trip answer is one cluster containing trip hubs, or several clusters of which one is
active. **Why it matters:** this is the flagship example in §1 and it determines whether the
cluster→node-count legibility budget is per-cluster or per-answer — a different number for
the same query.

### 🟢 Nit

**12. A cited line range points at the wrong construct. Line 42.**
"Populated photo set (retrieval path, `routes/agent.rs (removed)`)" — lines 482–488 are the
`INSERT INTO agent_messages … photos_json` block. The populated-photo result chunk is at
`agent.rs:474–479`. The citation range was not checked against the file it names, which is
worth knowing given how much else in §3 rests on line-level claims.

**13. §1's out-of-scope list and §5's non-goals are different sets. Lines 25–26 vs 167–174.**
§1 omits "no shared or collaborative graphs" and "no new collection/curation primitives";
§5 omits the "new selection model" wording that §1 uses. §7 records a single restated
non-goal set as confirmed, so the two lists should be identical or one should point to the
other. Minor, but scope boundaries are exactly the thing a reviewer should be able to check
against a single list.

**14. §2.1–§2.2 mix present and future tense for the same design. Lines 34–37, 50.**
"The agent's response determines whether the graph moves. This distinction is **already
present in the backend contract**" and "The agent returns a **list of clusters**" sit in the
same section as §4's statement that the cluster list is a contract extension. Where the
document is describing existing behaviour and where it is describing the target, the tense
should be unambiguous — especially since §3 is explicitly an inventory of what exists.

## What Holds Up

- **The two-mode/response-shape idea is sound and correctly diagnosed.** The observation that
  a clarification and a retrieval are already distinguishable in the response body, and that
  the current string heuristic misfires, matches the code: `agent.rs:258–263` is exactly the
  hardcoded `(photo||picture) ∧ (john|vacation|trip)` heuristic the document describes.
- **The filter-before-expand argument is correct in substance.** §2.5's reasoning — that
  excluding visually near-duplicates (a screenshot of a photo) after a top-k retrieval lets
  the excluded items crowd out the wanted ones — is a real property of global top-k search,
  and the diagnosis that `VectorIndex::search` (`vector_index.rs:338–355`) takes no predicate
  is accurate. The ordering conclusion survives even though the cost argument does not.
- **The reuse inventory is largely correct where it is about endpoints.** `fused_search`
  genuinely parses `-term` into negative terms matched against caption/summary/tags/ocr/
  filename (`utilities.rs:1527–1552`); `/utilities/visual-duplicates`,
  `/cull/bursts`, `/cull/status`, `/utilities/batch-rename`, `/photos/export`,
  `/albums/:id/add-photos`, `/stories/generate`, `/shares` all exist as routes;
  `SessionSidebar.tsx`, `useBulkActions.ts`, `useSlideshow.ts` and
  `viewers/lightbox/SlideshowControls.tsx` all exist; `photos.embedding_blob` is a 3072-byte
  f32 blob (768 dims) and `dot_product_blob` is the existing zero-copy path.
- **Negation's three-way split (attribute / semantic / structural) is a genuinely useful
  abstraction** and correctly marks semantic negation as approximate while attribute negation
  is exact. The reuse of the existing negative-term mechanism for the attribute case is
  sound.
- **The summary-then-expand decision (§2.6) is well-argued** — showing cluster summaries
  rather than silently narrowing to one cluster is the right call for a legibility-constrained
  view, and it is the kind of thing that is expensive to retrofit later.
- **The open-questions list (§6) is mostly the right set of questions** — node vocabulary,
  agent-vs-backend structure authoring, layout algorithm, attribute-query seeding, router
  implementation, and layout persistence are all genuinely spec-phase decisions. The
  problems above are that two of them (§6 Q1, Q2) are already answered elsewhere in the
  document, and that the most consequential one — where events and places come from — is
  absent.
