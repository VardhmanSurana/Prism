# Comprehension Test Review: `docs/intent/media-graph.md (removed)`

> **Citation refresh (2026-12-15):** file:line citations in this document were re-verified against the current tree (commit 99b1914, dirty working tree). Line numbers, paths and symbol names have been updated where they had drifted; citations into code that no longer exists are marked `(removed)`. The findings, conclusions and tone of this historical document are unchanged.

**Reviewed file:** `docs/intent/media-graph.md (removed)` (lines 1–205, full file)
**Test:** Could a competent engineer with no prior conversation, and no knowledge of this project's history, read this document and correctly explain what the system does and how it works?
**Result:** **Fail.** The document describes a coherent and mostly well-argued design, but it does not supply enough definition for a cold reader to reconstruct the mechanism. Six load-bearing concepts are left undefined, and two of the document's own confirmed decisions (the "two response modes" and the "cluster list") cannot both be understood from the text as written.

---

## What this document describes

This is an intent statement, not a spec, for a new feature in Prism: a full-screen, force-directed graph view over the user's own local media library. The stated outcome is that instead of answering a question with a list of photos, the AI agent turns the question into a *spatial* answer — the graph zooms to and highlights a focused cluster of relevant media, together with the people, places and events that connect them, and the user can then turn that cluster into an album, a slideshow, or a share. The user is a single owner of a local library; nothing is shared. The document's central economic argument is that this is a *view over data that already exists*: SigLIP embeddings, perceptual hashes, face clusters, the nine agent search tools, and persisted agent sessions are all already computed and stored, so no new model or inference is required.

The scope is deliberately bounded: tens to low hundreds of nodes per focus, one active cluster at a time, expansion only as a deliberate gesture. Editing the graph, saving named graph views, new collection primitives, and a second selection model are out of scope for v1. The document closes by listing six questions it deliberately did not answer (node vocabulary, who authors cluster structure, layout algorithm, how attribute-only queries seed expansion, router implementation, whether layout state persists).

## How the described system works

The agent streams NDJSON result chunks shaped `{ type: "result", text, photos }`, and the document claims the backend contract already contains the distinction the graph depends on: a result with an empty photo array is a plain-text answer and the graph is left untouched, while a result carrying photos is a retrieval hit and the graph zooms to the matches and glows a boundary. A hardcoded string heuristic currently decides between the two, and the document says that heuristic is inadequate and needs a real router.

On top of that, the agent is to return a *list of clusters*, each a label plus a set of seed photo ids. The backend expands each cluster into a subgraph and lays clusters out separately, so one question can legitimately produce several disconnected answers ("photos of my dog" and "photos of the Eiffel Tower") and all of them are shown. Exactly one cluster is *active* — it gets the glow, the others are visible but dimmed, and clicking a cluster promotes it. Follow-up questions then resolve their referents against the *active cluster's entity vocabulary* rather than the chat transcript, so that "what phone did I use in that trip" can be answered from the cluster's internal structure (which event node, which place, which people). The document argues this is what makes the graph a vocabulary rather than a picture.

Negation is handled by three different mechanisms depending on the kind of "not": attribute negation is a SQL predicate on columns like `content_type`/`is_trash`/`is_locked`/`is_favorite` (exact); semantic negation is set subtraction of a negated-concept set from a positive set (approximate, and the existing `-term` keyword filtering is reusable as-is); structural negation is a graph traversal that drops the relevant subtree (exact). Expansion is by k-nearest-neighbour, and the order matters: the filter must be applied before the k-NN, because a screenshot of a photo is a near-neighbour of the photo and would otherwise crowd out the real results — so the order is filter → candidate universe → k-NN within that universe → expand. The current vector index is unfiltered global top-k, and the document argues brute-force cosine over the surviving embedding blobs is sufficient given the legibility bound. When a query yields too many clusters to read, the graph shows cluster summaries first (label, count, thumbnail) and expands one in place on click. Past conversations are re-seedable because `agent_messages.photos_json` already stores the exact photo set a prior answer returned. The new work is: the graph view itself, a cluster-expansion endpoint, clusters added to the response contract, the mode router, focus-context injection into the agent's turn, and a collapsible agent panel so the graph can own the screen.

---

## Findings

### 🔴 Blocker 1 — The scope of "the graph" is never stated: one whole-library graph, or per-cluster subgraphs?

**Lines:** 12–14, 20–24, 50–53, 57–58, 63, 79, 105–108, 155–157

**What a reader experiences:** §1 promises "a full-screen graph of your media" (one graph of the whole library). §2.2 says the backend "expands each cluster into a subgraph and lays them out separately" (each cluster is its own graph, laid out on its own). §2.3 says the non-active clusters "render visible but dimmed" (so they share one canvas). §2.4's structural negation drops "the subtree" of the whole library graph. §2.6 shows cluster summaries first and expands one "in place". §4 describes a new endpoint returning "a laid-out subgraph per cluster". These five statements pull in different directions and the document never says which is true.

The reader also cannot reconcile the legibility constraint with the ambition. §1 caps "tens to low hundreds of nodes per focus", but §2.6 contemplates 3,000 filtered photos and §2.2 a single query yielding several clusters — so is the screen ever showing thousands of nodes, and if so, in what arrangement? If there is one persistent whole-library graph, then the layout of a library of any size is a live problem the document claims is solved by "tens to low hundreds of nodes". If there is no whole-library graph, then §2.4's structural negation ("drop the subtree") and §2.3's "the cluster's structure" have no substrate.

**What it should say:** one paragraph stating explicitly what exists at each moment — e.g. "there is no persistent whole-library graph; each cluster is expanded and laid out independently, and 'the graph' on screen is the active cluster's subgraph plus summary cards for the others." Then say what a "subtree" means if there is no global tree, or specify the global entity graph that the subgraphs are cut from, and reconcile it with the node-count bound.

### 🔴 Blocker 2 — "Cluster" is used before it is defined and never defined rigorously; four overlapping terms compete for the same idea

**Lines:** 13, 50–53, 57–63, 105–108

**What a reader experiences:** "cluster" first appears in the headline outcome (line 13, "a focused cluster you can see and act on") with no definition. §2.2 gives the only definition, and it is a *result grouping* — "a label and a set of seed photo ids" — which describes a set of photos, not a graph object. But every later use treats a cluster as a structured thing: §2.3 says the cluster has internal structure ("which event node, which place, which people") and that "the focus set spans several trips"; §2.5 expands a cluster by k-NN; §2.6 says 3,000 photos decompose into 20 clusters.

Then the vocabulary multiplies. "Cluster", "active cluster", "focus", "focus set", "focus context", and "focused cluster" all appear, and the document never says which are synonyms. §2.3 asserts "Exactly one cluster is active" and then, two lines later, "focus set spans several trips" — which reads as a contradiction unless one cluster may legitimately contain several trips, which is never stated. §1 (line 20) says "the graph focuses a cluster" in the singular, which contradicts §2.2's multi-cluster outcome.

The word also collides with a different, existing concept in this codebase: §1 lists "face clusters" as an input that already exists. A reader who has seen the repo (or who reads §1 closely) will reasonably wonder whether a graph cluster is a face cluster.

**What it should say:** define cluster once, up front, in the exact form the rest of the document uses: "a labelled grouping of photos plus the entity hubs that connect them, produced by the agent from a query, expanded to include visually similar photos, and rendered as its own layout." Then pick one term for the active cluster and use it everywhere; state explicitly whether one cluster can span multiple events/trips; and state that "cluster" here is unrelated to face clusters.

### 🔴 Blocker 3 — "Entity vocabulary" is the load-bearing term of the whole design and is never defined

**Lines:** 55–69, 161–162

**What a reader experiences:** §2.3's central claim is that follow-ups resolve "against the active cluster's entity vocabulary, not against the chat transcript and not against a flat photo list", and closes with "its clusters are the vocabulary the agent uses to understand referential language". §4 lists "focus-context injection: the active cluster's entity vocabulary passed into the agent's turn". Nothing in the document says what the vocabulary *is*.

A reader must guess: is it a list of entity names (people, place labels, event names)? A set of entity node ids? A structured map from label → node → member photos? Where is it built — from the expanded subgraph, from the faces/events tables, from the agent's cluster labels? What happens to a follow-up whose referent is not in the vocabulary — fall back to the transcript, or fail? The "not against a flat photo list" contrast implies the vocabulary is more than a name list, but the document does not say how.

Without this, the single differentiating mechanism of the feature (referential follow-ups answered from structure rather than from a list) cannot be explained, specified, or built.

**What it should say:** one or two sentences defining the vocabulary concretely — its contents, its unit (name? id?), its construction point, its size, and its fallback behaviour — with one worked example showing a question and the resolution.

### 🔴 Blocker 4 — How a set of photos becomes clusters is missing, and §2.2 asserts as settled what §6.2 lists as open

**Lines:** 50–53, 105–108, 182–191

**What a reader experiences:** §2.2 states flatly that "the agent returns a list of clusters, each with a label and a set of seed photo ids". §2.6 then uses an unexplained decomposition — "3,000 filtered photos decomposing into 20 clusters". No algorithm, threshold, or cluster-count rule is given, and the number 20 is never justified (why 20 and not 3, or 300?). §6.4 offers "similarity-connected-components within the filtered universe" as a "likely" answer, but only for the narrow case of attribute-only queries with no semantic seed — which suggests it is *not* the mechanism for the normal case, without saying what is.

Then the contradiction: §6.2 explicitly lists as unresolved "whether the agent authors cluster structure directly or returns seeds + intent for the backend to expand", and §6.1 lists the node vocabulary as a working assumption "to be confirmed". Yet §2.2 states the agent-authored-cluster-list mechanism as a fact and §2.3 uses "event node, place, people" as established structure. A careful reader cannot tell which of §2's mechanism statements are decisions and which are the open questions from §6.

**What it should say:** say plainly in §2.2 whether the agent authors clusters in v1 or returns seeds (and if the latter, say that §2.2's "list of clusters" is a plan to be made concrete), and in §6.2 cross-reference §2 rather than restating it as open. If cluster count is currently undecided, say that the count is whatever the agent returns and that legibility is enforced by the summary-first display, not by a fixed count.

### 🔴 Blocker 5 — §2.7's past-conversation re-seeding contradicts the cluster/entity model that the rest of the document builds

**Lines:** 110–117, 60–69

**What a reader experiences:** §2.7 says `agent_messages.photos_json` "is populated on retrieval responses with the exact photo set that answer returned", and that "clicking a past message re-seeds the graph from that JSON and restores the focus context. No schema change is required." But the JSON is a flat list of photo ids. §2.3's own argument is that "a flat list of 400 photos cannot answer" referential questions, because the referent must come from the cluster's structure and its entity vocabulary — and neither the cluster labels, the cluster structure, nor the entity vocabulary is stored in `photos_json`.

So "restores the focus context" cannot mean what §2.3 requires it to mean. At best, a restored past message yields a flat set of seeds with no clusters, no entity vocabulary, and therefore no referential follow-ups — which is a different, weaker behaviour from what §2.3 promises. The flat-photo-list argument in §2.3 applies to the re-seed case too, and the document does not acknowledge it. The claim "no schema change is required" is also in tension with needing persisted cluster structure for §2.7 to work.

**What it should say:** state plainly that re-seeding restores *seeds only* and that clusters and the entity vocabulary are recomputed from those seeds on re-seed (so no schema change is needed for that), or say that cluster structure must be persisted and drop the "no schema change" claim. Either way, say what a referential follow-up after a re-seed can and cannot resolve.

### 🔴 Blocker 6 — The "two response modes" distinction does not survive careful reading

**Lines:** 32–46, 50–53, 158–159

**What a reader experiences:** §2.1 defines the modes by the shape of the payload: `photos: []` → untouched; "populated photo set" → focus. But §2.2 and §4 change the contract's unit of output: the agent returns "a list of clusters with labels and seed ids, alongside the existing `photos` array". So a future response can carry clusters and an empty `photos` array. The table in §2.1 gives no rule for that case. Does a cluster-bearing response with no photos focus the graph, or is it a "pure answer"? The document does not say, and the modes are presented as the load-bearing distinction of the whole feature.

Two further problems in the same subsection. First, "single-image interrogation" (line 41) appears in the table as one of the `photos: []` cases but is never defined anywhere; a reader can guess it means "ask about one attached image", but cannot tell whether an attached-image question returns one photo (populated → focus, i.e. the graph zooms to a single image?) or zero photos. Under a literal reading of the table, interrogating one image would put the graph into focus mode on a one-node cluster. Second, the pointer to the backend is misleading: the table cites `routes/agent.rs (removed)` for the populated-photo-set path, but that range is the `INSERT INTO agent_messages ... photos_json` statement; the `{type:"result", text, photos}` chunk is emitted just above it, around 474–478. The reader who follows the citation to verify the claim finds a different thing.

**What it should say:** state the mode rule in terms of the new contract — e.g. "a response with no clusters is a text answer; a response with one or more clusters focuses, regardless of whether the legacy `photos` array is populated" — define "single-image interrogation" or drop it, and correct the code pointer.

### 🟡 Major 1 — "Seed" and "expansion" are never defined

**Lines:** 50, 85–101, 156–157

**What a reader experiences:** "seed photo ids" appears once, parenthetically, in §2.2 with no definition of what a seed is or how it differs from an ordinary photo id (does it differ in that it is the exact match rather than a neighbour?). "Expansion" is then used as the central mechanism — §2.5 asserts "Expansion is by k-nearest-neighbour" — without ever stating what is expanded or from what. "Expand" plausibly means (a) adding visually similar photos to the seed set, or (b) laying out more of the graph. §4's new endpoint "takes seeds plus a filter predicate and returns a laid-out subgraph per cluster", and §6.4 uses "no semantic seed at all" for attribute-driven queries, implying seeds have a semantic character that the reader has to infer. §2.5's expansion also silently changes cluster membership, which §2.3's entity vocabulary then depends on — but the order of expansion relative to cluster construction is never stated.

**What it should say:** one sentence defining a seed and one defining expansion ("expansion adds the k nearest surviving neighbours of the seeds, in the filtered universe, to the cluster's photo set"), and a statement of whether expansion happens before or after cluster labels and entity vocabulary are computed.

### 🟡 Major 2 — The three kinds of negation have examples but no membership rule

**Lines:** 71–83

**What a reader experiences:** the table classifies negation as attribute / semantic / structural with one example each and three different mechanisms. A reader can apply the examples but not the rule: given "not photos of my sister", is that attribute (a photo of a person is a property), semantic (a concept), or structural (a connection to a person node)? The table gives no test for which bucket a phrase falls into, and the three mechanisms differ in exactness, so choosing wrongly changes the answer's precision. §2.4 also says the semantic mechanism "removes beach-adjacent photos too", i.e. it is lossy, without saying when lossy is acceptable.

**What it should say:** state the classification rule explicitly (e.g. "if the negation names a column in the predicate list, it is attribute; if it names a concept or topic, it is semantic; if it names a relation to an entity, it is structural"), and give one ambiguous phrase with the chosen answer.

### 🟡 Major 3 — The brute-force justification conflates the legibility bound with the candidate universe

**Lines:** 23–24, 97–101

**What a reader experiences:** §2.5 argues that brute-force cosine over the surviving embedding blobs is sufficient "because the legibility bound keeps candidate universes in the hundreds-to-low-thousands". But the legibility bound (line 23) is about *nodes per focus* — "tens to low hundreds of nodes per focus". The candidate universe is a different quantity: it is every photo surviving the filter, before the k-NN cuts it down, and the example in §2.6 has 3,000 filtered photos. Nothing in the document bounds the candidate universe, and a filtered library could have 100,000 survivors. So the stated reason does not support the stated conclusion, and the reader is left with an unsupported performance claim — or a belief that the universe really is small, which the document never says.

**What it should say:** bound the candidate universe explicitly (or state that it is bounded by the filter's selectivity), and state the cost argument honestly: "brute force over N surviving embeddings is acceptable up to N ≈ X, beyond which a filtered HNSW variant is needed."

### 🟡 Major 4 — The "act on it" half of the outcome is unspecified against the reused selection model

**Lines:** 21–22, 141, 149, 172

**What a reader experiences:** the success criterion is "you can turn what you found into an album, slideshow, or share", and §5 forbids "a second selection model — the gallery's is reused", and §3 says "do not build a parallel selection model". But nothing says how a graph cluster maps onto the gallery's bulk-selection model. Are the seeds selected? The whole expanded cluster? Only the photos the user picked? Does expanding a cluster change the selection? What happens to a selection when the user expands a different cluster? §3's "Reuse — do not build a parallel selection model" is a constraint, not a design, and the reuse points (`hooks/useBulkActions.ts`, `AddToAlbumDialog.tsx`) are gallery-scoped.

**What it should say:** state the mapping — e.g. "activating a cluster selects its expanded photo set in the shared bulk-selection model; the album/share/slideshow actions operate on that selection exactly as in the gallery" — and say what expansion does to it.

### 🟡 Major 5 — The claim that makes the whole design cheap is asserted in a table cell and never demonstrated

**Lines:** 16–19, 130–141

**What a reader experiences:** §1's "Why now" and §3's table both rest on "the agent's nine search tools" and the single status cell "Reuse. Tools are already graph traversals." The nine tools are never named, and the claim that they are *already graph traversals* is the strongest and most consequential statement in the document: it is what makes a graph view cheap instead of a research project. The reader is expected to accept it, or to go read nine tool implementations. Several other "Reuse" rows have the same character — "face clusters", "burst clustering" (`GET /api/v1/cull/bursts`), "perceptual hash / visual duplicates" — each doing quiet load-bearing work, none explained. The reader is also left without the list of the nine tools, which are the vocabulary of the whole feature.

**What it should say:** list the nine tools by name in one line, and give one sentence of evidence for "already graph traversals" (e.g. "`search_people` walks face→photo, `search_events` walks event→photo — these are the graph edges the view renders").

### 🟡 Major 6 — "Media" in the title and outcome, "photos" everywhere else; whether videos are in the graph is never stated

**Lines:** 12, 41, 50, 58, 66, 74, 106, 135

**What a reader experiences:** the document is titled "Media Graph" and promises "a full-screen graph of your media", but every mechanism, example, column list and filter is about photos. The library plainly contains videos (the schema has `file_type` with 'video', durations, codecs, and a video face-scan flag). The reader cannot tell whether videos are nodes, whether "photos" is shorthand for "media items", or whether v1 is photos-only. §2.4's attribute-negation row lists `photos.content_type` but not `file_type`, even though `file_type` appears in §3's attribute column list.

**What it should say:** state the item scope in §1 ("the graph covers photos only in v1; videos are out of scope" or "media items, with video handling noted") and use one noun consistently.

### 🟡 Major 7 — Order-of-reading: §1 and §2.3 use terms and structures that the document introduces later, or leaves open

**Lines:** 12–14, 63–66, 182–184

**What a reader experiences:** the very first bullet of §1 uses "cluster" and "focus" before either is introduced (§2.2 and §2.3). §2.3 uses "event node, place, people" as concrete structure — and §1's success criterion depends on the reader believing those nodes exist — while §6.1 says the node-type vocabulary is a working assumption still to be confirmed against a reference rendering the reader is not shown. §2.3's argument for why the graph is not "merely a picture" rests on a structure that §6 has not yet fixed. The reader must hold a mechanism narrative whose data model is admittedly provisional.

**What it should say:** a one-line definition of cluster and focus in §1, and in §2.3 mark the entity nodes explicitly as the working assumption ("on the assumed node vocabulary of §6.1"), so the reader does not have to notice the open question to know the mechanism is provisional.

### 🟡 Major 8 — "The others render visible but dimmed" and "the graph shows cluster summaries first" describe different screens

**Lines:** 57–58, 105–108

**What a reader experiences:** §2.3 says exactly one cluster is active and "the others render visible but dimmed", which implies the other clusters' contents are drawn. §2.6 says that when a query yields many clusters, "the graph shows cluster summaries first — label, count, thumbnail — and expands one in place on click". The reader cannot tell whether the non-active clusters are shown as dimmed *graphs* or as *summary cards*, whether both happen at different scales, or how a click on a summary card differs from a click on a dimmed cluster (which §2.3 says promotes it). §2.6 also says "expands one in place", which implies the cluster was already occupying space — so "in place" of what?

**What it should say:** say whether non-active clusters are drawn as dimmed subgraphs, as summary cards, or both, and describe the transition from summary to expanded.

### 🟡 Major 9 — "Referents" and "referential language" are used as terms without being defined

**Lines:** 55, 60, 68–69

**What a reader experiences:** §2.3's heading is "Focus and referents" and its closing claim is that "its clusters are the vocabulary the agent uses to understand referential language". A reader with no linguistics background will infer roughly what this means from the examples ("that trip", "X"), but "referent" is used as a technical term ("resolve their referents against…") with no statement of what resolution looks like or fails to look like. The examples are also inconsistent in register: "when have I gone to X" is treated as resolvable against the cluster, but X is undefined — is X a place the user has visited, a person, a device?

**What it should say:** plain wording — "the things a follow-up question points at, like 'that trip' or 'the phone' — are resolved against the active cluster's contents rather than against what was said earlier" — and make "X" concrete.

### 🟢 Nit 1 — `SessionSidebar` is placed in the wrong file in §2.7

**Lines:** 112, 148

§2.7 says "`SessionSidebar` exists in `AgentView.tsx`"; §3 correctly lists `components/AgentView/SessionSidebar.tsx (removed)`. §2.7 should cite the file §3 cites.

### 🟢 Nit 2 — The code pointer for the "populated photo set" row does not show what the row claims

**Lines:** 42

`routes/agent.rs (removed)` is the `INSERT INTO agent_messages (... photos_json)` statement. The `{type:"result", text, photos}` chunk that the table is describing is emitted immediately above, around 474–478. Either cite that range or say "the result chunk emitted at the end of the retrieval handler".

### 🟢 Nit 3 — The quoted heuristic does not match the code it describes

**Lines:** 45

The document paraphrases the classifier as `query_lower.contains("photo") && contains("john" | "vacation" | "trip")`. The actual condition is `(contains("photo") || contains("picture")) && (contains("john") || contains("vacation") || contains("trip"))`, plus four negative guards (`!contains("202")`, `"201"`, `"paris"`, `"beach"`), and it fires only when no image is attached. The document also never says what the heuristic *does* when it fires (it appears to trigger a clarification). Since the point of the paragraph is "this heuristic will misfire", giving it precisely would strengthen the argument.

### 🟢 Nit 4 — §7 confirms decisions by name that the document never defines

**Lines:** 200–205

The confirmation list includes "cluster list" and "focus semantics". A reader who has just read the document cannot locate "focus semantics" as a distinct thing (§2.3 is titled "Focus and referents" and never states the semantics in one sentence), and "cluster list" is only defined as a payload shape. Either add a one-line summary of each, or reference the section numbers.

### 🟢 Nit 5 — §1's singular cluster contradicts the multi-cluster model

**Lines:** 13, 20–21

"a focused cluster you can see and act on" and "the graph focuses a cluster" (singular) read against §2.2's explicit "one query can legitimately produce several disconnected results… both are shown". "a cluster" is defensible only if it means "the active one", which the text never says at that point.

### 🟢 Nit 6 — "hub sizes" is used without definition

**Line:** 157

The new endpoint returns "nodes, edges, labels, hub sizes". "Hub" appears nowhere else in the document; a reader cannot tell whether hub size is node degree, an entity's photo count, or a rendering radius input.

### 🟢 Nit 7 — §2.5 and §3 disagree on whether the vector index needs work

**Lines:** 97–101, 136

§2.5: "No new index machinery is required." §3: "Vector index — Reuse, needs filtered variant." The reader can reconcile these only by guessing that "no new index machinery" means "no new index type", while the filtered variant is a filter added to the existing one. Say so.

### 🟢 Nit 8 — §1's out-of-scope and §6.6's open question overlap without being distinguished

**Lines**: 25, 194

§1 excludes "saved named graph views in v1"; §6.6 asks "Whether the graph persists any per-user layout state between sessions". These are close but distinct (a saved named view is a user-authored artifact; layout state is automatic). A reader will merge them and cannot tell whether session-persistent layout is in or out.

---

## Summary

| Severity | Count |
|---|---|
| 🔴 Blocker | 6 |
| 🟡 Major | 9 |
| 🟢 Nit | 8 |
| **Total** | **23** |

**What a cold reader *can* say after one careful read:** the intent (a spatial answer over a local media library, no new inference), the two-mode/populated-photos rule, the cluster-list idea, filter-before-expand ordering, the three negation mechanisms, the summary-first scaling behaviour, and the list of what is new versus reused. These are stated clearly and are the document's real contribution.

**What a cold reader cannot do:** say what a cluster is, what the entity vocabulary is, what is on screen at a given moment, how a set of photos becomes clusters, or what a referential follow-up actually resolves against. Those are the mechanism, not the periphery, and they are the gaps that stop a competent engineer from explaining how this system works.
