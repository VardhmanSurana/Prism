# Structural Review — `docs/intent/media-graph.md (removed)`

> **Citation refresh (2026-12-15):** file:line citations in this document were re-verified against the current tree (commit 99b1914, dirty working tree). Line numbers, paths and symbol names have been updated where they had drifted; citations into code that no longer exists are marked `(removed)`. The findings, conclusions and tone of this historical document are unchanged.

Scope: structural conformance only (section coverage, ordering, heading hierarchy, content-under-heading fidelity, open-question quality, cross-reference consistency). Design quality is not assessed.

Template: `.commandcode/skills/egm-draft/references/design_doc.md (removed)`
Target: `docs/intent/media-graph.md (removed)` (lines 1–205, whole file)

## Summary

The largest structural gap is the absence of a Critical User Journeys section: the document describes interaction mechanisms as prose across §2.1–§2.8 but never assembles them into Given/When/Then journeys, so the four user-visible flows (ask → focus, follow-up → referent resolution, act on selection → album, revisit past conversation → re-seed) have no preconditions, no postconditions, and no verification criteria. The second gap is that the template's technical spine is absent as a set of sections: there is no Technical Plan / Architecture section (no components, no data flow, no diagram), no Alternatives Considered section (rejection reasoning exists only inline), and no Non-Functional Requirements section (the legibility bound and the brute-force cosine decision are both unquantified). The third gap is that the document contains no explicit Goals or The Problem statement — the outcome, rationale, and success criteria are collapsed into a single "Statement of Intent" block, so the criteria for success are qualitative and cannot be checked. Two smaller but real issues: several "open questions" in §6 are already decided or lean heavily to a decision, and the load-bearing "reference rendering supplied by the user" that §6 question 1 depends on is never named or located anywhere in the document, so that question cannot be closed by a later reader. Heading hierarchy (h1 → h2 → h3, no skips), section numbering (1–7, 2.1–2.8), and table formatting are all internally consistent; the problems are omissions and thin sections, not broken markup.

## Section Coverage

| Template section | Status | Note |
|---|---|---|
| Overview | PRESENT | Mapped to §1 "Statement of Intent" (lines 10–27). Carries outcome, user, rationale, success, constraint, out-of-scope. Problem and goals are folded in rather than separate; see those rows. |
| The Problem | PARTIAL | Problem is only implicit: lines 12–14 ("instead of a list you have to read back") and 20–22 (the example). No dedicated statement of the problem or of the proposed solution in the template's sense. Risk of omission: a spec author must infer the problem from a sentence fragment. |
| Goals | PARTIAL | Lines 12–22 give Outcome and Success, but there is no goal list and no measurable criterion — "you *see* the structure" is not checkable. Template treats goals as the absolute criteria for success; with no Verification Plan either, the document has no definition of done. |
| Non-Goals | PRESENT | §5 (lines 167–174), consistent with the in-scope exclusions at lines 25–26. Only issue: line 171 excludes saved/named graph views while §6 question 6 reopens per-session layout persistence (see finding on §6). |
| Open Questions | PRESENT | §6 (lines 178–194), six items, each with a named decision. Content-fidelity caveats in findings below: two items embed a working assumption or a leaning, and one item conflicts with a Non-Goal. |
| Critical User Journeys (CUJs) | MISSING | No CUJ section, no Given/When/Then anywhere in the file. Journey content exists only as fragments: ask → focus (lines 20–22, 41–42), follow-up → referent resolution (lines 60–66), act on selection → album (line 22, 141), revisit → re-seed (lines 110–117). Highest-cost omission in the document; see finding 1. |
| Technical Plan (Architecture) | MISSING | No architecture section, no component map, no data flow, and no ASCII/Mermaid diagram (template explicitly asks for one). §2 describes behaviour; §4 "What Is New" (lines 153–163) lists six new components in prose without interfaces, data shapes, or interaction ordering. |
| Alternatives Considered | MISSING | Rejection reasoning is scattered and unlabelled: expand-then-filter vs filter-then-expand (lines 85–101), summary-then-expand vs silent narrowing (lines 103–108), reuse-vs-build encoded only in the "Status" column of §3 (lines 130–149). No section records pros/cons or the reason for rejection, so spec-phase re-litigation risk is high. |
| Non-Functional Requirements | MISSING | No NFR section. Nearest content: the legibility constraint (lines 23–24, "tens to low hundreds of nodes per focus") and the perf rationale (lines 97–101, brute-force cosine over hundreds-to-low-thousands candidates). No numeric budget, no latency target, no memory bound, no rollout/rollback statement. |
| Additional Resources | MISSING | No external docs cited anywhere, so a strict N-A would be defensible — but line 184 depends on a "reference rendering supplied by the user" that is never named, located, or listed. That artifact is load-bearing for open question 1 and for §3's node model, so the omission is a real gap, not a clean N-A. |
| Future Improvements | MISSING | No section. Deferred work is scattered: "saved named graph views in v1" (line 26, line 171), per-session layout state (line 194). With no dedicated section these will be re-proposed in spec phase as if new. |
| Detailed Implementation Plan → Target Files to Create/Modify | PARTIAL | No explicit section. §3's Location column (lines 130–149) and §4 (lines 153–163) together constitute a partial file map, but no Create/Modify verdicts, no proposed changes per file, and no scope statement. Line 6 explicitly disclaims being a plan, which is a legitimate reason to defer; the partial content already present is then inconsistent with the disclaimer. |
| Verification Plan | MISSING | No section and no testable acceptance criteria anywhere in the document. Legitimate to defer for an intent document, but combined with the qualitative "Success" line (20–22) it leaves the intent with no measurable exit condition. |

## Findings

### 🔴 Blocker 1 — Critical User Journeys section is absent; the four real journeys exist only as scattered prose

**Lines:** 30–123 (all of §2), plus 20–22, 141.

**Issue:** The template requires CUJs with explicit Given / When / Then. The document has no such section and no such structure anywhere. The interaction model is written as mechanism description (two response modes, clusters, focus, negation, filter-before-expand, summary-then-expand, past conversations, layout), which is a different shape from journeys: it explains *how the system behaves* but never states, for a single end-to-end user action, what must be true beforehand, what the user does, and what must be true afterwards.

The four journeys that the interaction model actually implies are all present only in fragments:

- ask a question → graph focuses a cluster: lines 20–22 and 41–42 (a table row describing the response mode, not a journey);
- follow-up → referent resolved against the active cluster: lines 60–66 (prose bullet with two example questions);
- act on a selection → album/slideshow/share: line 22 and line 141 (a capability in the §3 inventory; no journey, and no statement of what the selection model hands off);
- revisit a past conversation → graph re-seeds: lines 110–117 (§2.7, closest to a journey but phrased as a mechanism note).

**Cost of absence:** no journey has a postcondition, so nothing in the document can later be tested or verified against; the spec phase has to re-derive preconditions and expected outcomes from mechanism prose, and the "act on selection → album" journey — the one that crosses the boundary into the reused bulk-selection model the document insists must not be duplicated (line 149) — is the least specified of the four and the most likely to be mis-implemented.

**What would close it:** add a `## Critical User Journeys (CUJs)` section, placed after the interaction model and before "What Is New", with one `###` subsection per journey in the template's Given / When / Then form. The fragments above already contain the material for each; the journeys need to be lifted into that shape, with the "Then" clauses written as checkable postconditions (e.g. exactly one cluster is active; the expanded subgraph's node count is within the legibility bound; `agent_messages.photos_json` is unchanged by a re-seed).

---

### 🟡 Major 2 — No Technical Plan / Architecture section and no diagram

**Lines:** 153–163 (§4 "What Is New"); §2 as a whole.

**Issue:** The template's Technical Plan (Architecture) asks for architectural choices, data structures, system data flows, component interactions, and a diagram. §4 lists six new items — full-screen view, cluster-expansion endpoint, extended response contract, mode router, focus-context injection, collapsible agent panel — but each is one line, with no interface shape, no data structure, no data flow, and no diagram anywhere in the file. The graph shape is described only through behaviour (§2.1–§2.8).

**What would close it:** add a `## Technical Plan (Architecture)` section that (a) states the new endpoint's request/response contract — seeds plus filter predicate in, per-cluster laid-out subgraph out — and the extension to the NDJSON result contract (the `photos` array plus a cluster list), (b) names the node/edge data model that §6 question 1 is still open about, marked explicitly as provisional, and (c) includes one text diagram showing agent → router → cluster expansion → layout → canvas, with the focus-context path drawn back into the agent turn.

---

### 🟡 Major 3 — Alternatives Considered section is missing; rejection reasoning is buried in mechanism prose and in a table column

**Lines:** 85–101 (§2.5), 103–108 (§2.6), 130–149 (§3 "Status" column).

**Issue:** the document does contain real architectural rejections — expand-then-filter versus filter-then-expand (lines 90–95), summary-then-expand versus silent narrowing (line 108), reuse versus build for the selection model (line 149) and for the slideshow engine (line 147). None is presented as an alternative with pros, cons, and a stated reason for rejection. A reader (or a later session) cannot tell that a decision was made and why, only that a decision is described in the present tense.

**What would close it:** add `## Alternatives Considered` with the template's Alternative/pros/cons/reason-for-rejection shape, drawing the rejections already written in §2.5, §2.6 and §3, and adding the two live ones that §6 questions 2 and 5 are still open about (seed + expand versus agent-authored structure; model-based versus rule-based router).

---

### 🟡 Major 4 — Non-Functional Requirements section is missing; the two real constraints are unquantified

**Lines:** 23–24 (legibility constraint), 97–101 (performance rationale).

**Issue:** the document names a hard constraint ("Tens to low hundreds of nodes per focus, one active cluster at a time") and a performance judgement ("brute-force cosine over the surviving `embedding_blob` values — the existing zero-copy `dot_product_blob` path — is sufficient"), but neither is expressed as a requirement with a threshold, and there is no NFR section for latency, memory footprint, render cost, or rollout/rollback. The performance claim is the load-bearing one: it is what justifies *not* adding a filtered HNSW variant to `services/vector_index.rs` (line 97–98, and the "Reuse, needs filtered variant" status at line 136).

**What would close it:** add `## Non-Functional Requirements` with the legibility bound as a numeric node/edge budget, the brute-force-cosine decision as a stated candidate-universe size ceiling with the cost that implies, and an explicit statement of which NFR categories are non-critical for v1.

---

### 🟡 Major 5 — Goals and The Problem are not separated out; success criteria are not measurable

**Lines:** 10–27 (§1), specifically 12–22.

**Issue:** "Outcome", "User", "Why now", "Success", "Constraint" and "Out of scope" are one flat bullet list under a single heading. The template requires The Problem and Goals as their own sections, with goals described as the absolute criteria for success. The Success bullet (lines 20–22) reads "you *see* the structure" — not checkable by anyone, and with no Verification Plan in the document there is nothing to check it against.

**What would close it:** split §1 into `## The Problem` (what the user cannot do today with a list answer) and `## Goals` (a short list, each goal phrased so that a later verification step could pass or fail it — for example, a focus response is rendered as a single active cluster, and a referential follow-up resolves against the active cluster's vocabulary rather than the transcript).

---

### 🟡 Major 6 — §6 "Open Questions" contains items that are already decided, and one item reopens a closed Non-Goal

**Lines:** 178–194.

**Issue, item by item:**

- **Item 1 (node-type vocabulary), lines 182–184:** states a working assumption (photos as leaves plus people/places/events as labelled hubs) and then asks for confirmation against the reference rendering. That is closer to "assumption pending visual check" than an open question, and it depends on an artifact the document never identifies (see finding 8).
- **Item 2 (agent authors structure vs seeds + intent), lines 185–187:** the text itself argues the position ("The seed + expand split is simpler and keeps structure derivation deterministic in SQL; the agent-authoring split is more flexible"). As written this is a decision with a rationale, not an open unknown — a reader could reasonably conclude the split is already chosen.
- **Item 5 (router implementation), lines 192–193:** model-based versus rule-based is genuinely open, but §2.1 lines 44–46 has already settled the requirement ("the graph feature needs a real router"), which is a different decision from the one being asked and is easy to conflate with it.
- **Item 6 (per-user layout state between sessions), line 194:** this conflicts with §1 line 25–26 and §5 line 171, which exclude "saved named graph views in v1". Persisted layout state is arguably a different thing from a saved named view, but the document does not say so, so §6 reopens a decision §5 has already closed.

**What would close it:** restate §6 so that each item is (a) a decision still to be made, with the options named and a decision owner, or (b) an assumption recorded for later falsification, labelled as such; and either drop item 6 or explicitly distinguish persisted layout state from saved named views so it does not contradict §5.

---

### 🟡 Major 7 — Detailed Implementation Plan: the document both disclaims a plan and contains a partial one

**Lines:** 6 ("Scope of this document: Intent only. It is not a spec, a plan, or a task list."), 130–149 (§3 Location column), 153–163 (§4).

**Issue:** deferring the implementation plan is a legitimate position for an intent document, and line 6 states it explicitly. The inconsistency is that the document then supplies file-level location data (§3) and a list of new components with implied file homes (§4) without ever saying which are create versus modify. A later reader gets the impression of a partial plan that the document has disclaimed.

**What would close it:** either keep the disclaimer and strip the file-level detail down to capability names, or state in §4 that each item is a proposed target area and that create/modify status is deliberately deferred. If a `## Detailed Implementation Plan` section is added later, it should also carry the template's Verification Plan, which is currently missing entirely.

---

### 🟢 Nit 8 — The "reference rendering supplied by the user" is load-bearing but never identified

**Lines:** 184 (and implicitly 133, 153).

**Issue:** open question 1 requires confirmation "against that reference", and the node model in §4 depends on it, but the document gives no file path, no description, and no listing of it. There is no Additional Resources section to hold it.

**What would close it:** name the reference (path or attachment), or add an `### Additional Resources` entry for it.

---

### 🟢 Nit 9 — Deferred work has no home; "Future Improvements" is absent

**Lines:** 26, 171, 194.

**Issue:** "saved named graph views in v1" (lines 26, 171) and per-session layout state (line 194) are deferred items without a section to record them, so they will reappear as new proposals in the spec phase.

**What would close it:** add `## Future Improvements` with those two entries, or state that deferred scope lives in §5 and cross-reference it from §6 item 6.

---

### 🟢 Nit 10 — Front matter drops the template's Author field and uses a non-template Status value

**Lines:** 3–6.

**Issue:** the template header requires Author, Status, Date. The target has Status and Date, plus Method and Scope (useful additions), but no Author. Status is "Confirmed", which is outside the template's enum (Draft | Proposed | In Review | Approved).

**What would close it:** add an Author line and map "Confirmed" onto an allowed value.

---

### 🟢 Nit 11 — Section numbering departs from the template's heading names without a mapping

**Lines:** 10, 30, 126, 153, 167, 178, 198.

**Issue:** the document renames the template sections ("1. Statement of Intent", "2. The Interaction Model", "3. What Already Exists", "4. What Is New") and does not say which template section each maps to. For a document whose purpose is to hand intent to a later spec-writing session, an explicit mapping makes the gaps self-evident rather than requiring this review to infer them. Numbering itself is internally consistent (1–7, 2.1–2.8 continuous, no gaps), heading hierarchy has no h-level skips, and all four Markdown tables use consistent three-or-fewer-column header/separator formats — those are fine.

**What would close it:** add a one-line mapping table near the top, or align the section names to the template names.

---

### 🟢 Nit 12 — Ordering: §2 makes code-level claims before §3 establishes what exists

**Lines:** 32–46, 81–101, 110–117 (§2) versus 126–149 (§3).

**Issue:** §2 opens by asserting that a mode distinction "is **already present in the backend contract**" and cites `routes/agent.rs (removed)`; §2.5 cites `backend_rust/src/services/vector_index.rs:343-360`; §2.7 cites `SessionSidebar` and `agent_messages.photos_json`. The reader meets three file-and-line claims about the existing system before §3, the inventory that establishes what the existing system contains, arrives.

**What would close it:** move §3 "What Already Exists" above §2, or add a forward pointer at the top of §2 ("existing capabilities are inventoried in §3").

---

## What Is Sound

Recorded so the next pass does not re-litigate it: heading hierarchy is h1 → h2 → h3 with no skipped levels; section numbering 1–7 and subsection numbering 2.1–2.8 are continuous with no duplicates; all four tables have consistent header and separator rows; §3 "What Already Exists" is a genuine inventory (capability, location, status) rather than a list of claims; §5 Non-Goals is present, complete, and consistent with the in-scope exclusions at lines 25–26; there are no broken or dangling cross-references within the document, because the document uses no internal cross-references.
