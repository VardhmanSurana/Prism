//! Agent retrieval orchestration (media-graph M1, docs/spec/media-graph.md
//! §3.1). Replaces MODE 2's single-LIKE query in `routes/agent.rs` with a real
//! per-tool provenance pipeline: every tool in §3.1's table runs and reports
//! ids / degraded / skipped truthfully, then the union is fetched once via the
//! PHOTO_LIST_COLUMNS projection and narrowed by the fused negative-term pass.

use sqlx::QueryBuilder;
use std::collections::HashMap;

use crate::models::{Photo, PHOTO_LIST_COLUMNS};
use crate::services::agent_search::SearchTools;
use crate::AppState;

/// CLARIFY_SCORE_FLOOR — router probe threshold (spec §3.2). Sits just above
/// the hard similarity floor `sim >= 0.15` in `services/agent_search.rs`
/// (brute-force cosine cutoff, `semantic_search_with_scores`); anything weaker
/// is semantic noise and cannot justify focus mode on its own.
pub const CLARIFY_SCORE_FLOOR: f32 = 0.22;

/// Semantic top-k for the full retrieval pass (spec §3.1 table).
const SEMANTIC_TOP_K: usize = 24;

/// M5 (§3.8) subtract-pass caps, named so the chat path cannot drift from the
/// expansion endpoint's §3.5 step-5 shape: B = concept semantic hits
/// `min(TOPK_CAP, LIMIT_SCALE × limit)` — 400 hard ceiling, scaled by the
/// retrieval limit below it.
const SEMANTIC_NEGATION_TOPK_CAP: usize = 400;
const SEMANTIC_NEGATION_LIMIT_SCALE: usize = 50;

/// STOPWORDS - The filler-word list the old MODE-2 LIKE query dropped from
/// matched terms (agent.rs:421). Attribute/tool queries treat them as noise.
const STOPWORDS: &[&str] = &[
    "show", "find", "get", "photos", "photo", "images", "pictures", "me", "my", "all", "the", "of",
    "not", "in", "at",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Noun {
    Document,
    Screenshot,
    Video,
}

/// attribute_noun - Maps an attribute token to a photos column predicate.
/// Only file/content kinds are attribute facets (favorites are handled through
/// the `is_favorite` pin copied from the old inline check).
fn attribute_noun(token: &str) -> Option<Noun> {
    match token {
        "document" | "documents" | "doc" | "docs" => Some(Noun::Document),
        "screenshot" | "screenshots" | "screen" | "screens" => Some(Noun::Screenshot),
        "video" | "videos" | "movie" | "movies" => Some(Noun::Video),
        _ => None,
    }
}

/// is_favorite_word - The favorite/starred facet, mirroring the substring check
/// the old inline query used on `agent.rs:450-452`.
fn is_favorite_word(token: &str) -> bool {
    let trimmed = token.trim_end_matches('s');
    trimmed == "favorite" || trimmed == "favourite" || trimmed == "starred"
}

/// like_pattern - `%term%` with LIKE wildcard escaping (agent.rs:432-445 shape).
fn like_pattern(term: &str) -> String {
    format!(
        "%{}%",
        term.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

#[derive(Debug)]
pub struct ToolOutcome {
    pub tool: &'static str,
    pub ids: Vec<i64>,
    /// Ran but was crippled — e.g. no SigLIP engine, so semantic returned nothing.
    pub degraded: bool,
    /// Did not run at all, plus a human-readable reason.
    pub skipped: Option<String>,
    /// M5 (§3.8): for `semantic_negation` rows, the subtracted concept.
    /// ToolOutcome::None for every other tool (§3.1 provenance rows).
    pub concept: Option<String>,
}

#[derive(Debug)]
pub struct Retrieval {
    /// Full Photo rows for the deduped survivors, capped at `limit`
    /// (PHOTO_LIST_COLUMNS projection, hard `is_trash = 0 AND is_locked = 0`).
    pub photos: Vec<Photo>,
    /// photo id → every tool that returned it (survivors of the negative pass).
    pub matched_by: HashMap<i64, Vec<&'static str>>,
    pub outcomes: Vec<ToolOutcome>,
    /// Negative keyword terms the fused pass examined.
    pub negative_applied: Vec<String>,
}

impl Retrieval {
    /// total_candidates - Unique ids surviving the negative pass, before the
    /// final row limit. Replaces the old hard-coded `"total_candidates": 50`.
    pub fn total_candidates(&self) -> usize {
        self.matched_by.len()
    }
}

/// probe - Cheap router pre-query (spec §3.2): one fused keyword scan (limit 5,
/// negative-filtered) plus one semantic probe (k=8). Deliberately does NOT run
/// the people/events/ocr SQL tools.
#[derive(Debug, Default)]
pub struct Probe {
    pub photos: Vec<i64>,
    pub top_semantic_score: f32,
}

/// like_group - One OR-group of `col LIKE ?` predicates per column, then the
/// terms OR'd together. Hard predicates `is_trash = 0 AND is_locked = 0` are
/// always in the base WHERE (D7: is_locked is never parameterized).
fn like_group(qb: &mut QueryBuilder<'_, sqlx::Sqlite>, columns: &[&str], terms: &[String]) {
    qb.push(" AND (");
    let mut first_term = true;
    for t in terms {
        if !first_term {
            qb.push(" OR ");
        }
        first_term = false;
        let escaped = like_pattern(t);
        qb.push("(");
        let mut first_col = true;
        for col in columns {
            if !first_col {
                qb.push(" OR ");
            }
            first_col = false;
            qb.push(format!("{col} LIKE "))
                .push_bind(escaped.clone())
                .push(" ESCAPE '\\'");
        }
        qb.push(")");
    }
    qb.push(")");
}

/// push_universe - Threads an explicit photo-id universe into a WHERE builder
/// (media-graph M4 §3.7: focus-scoped tool legs). The universe filter is
/// applied in-SQL BEFORE ordering/limit, so cap-truncation can never drop
/// in-scope hits. The caller's hard `is_trash = 0 AND is_locked = 0`
/// predicates are set before this call (D7: never parameterized).
fn push_universe(qb: &mut QueryBuilder<'_, sqlx::Sqlite>, scope: Option<&[i64]>) {
    if let Some(scope) = scope {
        qb.push(" AND id IN (");
        let mut sep = qb.separated(", ");
        for id in scope {
            sep.push_bind(*id);
        }
        qb.push(")");
    }
}

/// like_ids - ids matching the LIKE group, capped and ordered deterministically.
/// `scope` (M4 §3.7) restricts the universe FIRST — the ids are hard-predicated
/// rows verified by the caller.
async fn like_ids(
    state: &AppState,
    columns: &[&str],
    terms: &[String],
    cap: usize,
    scope: Option<&[i64]>,
) -> Vec<i64> {
    let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT id FROM photos WHERE is_trash = 0 AND is_locked = 0",
    );
    push_universe(&mut qb, scope);
    like_group(&mut qb, columns, terms);
    qb.push(" ORDER BY date_taken DESC, id ASC LIMIT ");
    qb.push_bind(cap as i64);
    qb.build_query_scalar::<i64>()
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
}

/// run_semantic - SigLIP text search (k=24, §3.1 table). Degraded when no
/// SigLIP engine is up; skipped when the query is empty (per the spec table).
async fn run_semantic(
    tools: &SearchTools,
    positive_query: &str,
    engine_present: bool,
    raw_query: &str,
) -> ToolOutcome {
    let tool = "semantic_search";
    if raw_query.trim().is_empty() {
        return ToolOutcome {
            concept: None,
            tool,
            ids: vec![],
            degraded: false,
            skipped: Some("no semantic content in query".to_string()),
        };
    }
    if !engine_present {
        // Semantic ran against no engine: nothing can be returned.
        return ToolOutcome {
            concept: None,
            tool,
            ids: vec![],
            degraded: true,
            skipped: None,
        };
    }
    let ids = tools
        .semantic_search_with_scores(positive_query, SEMANTIC_TOP_K, false)
        .await
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    ToolOutcome {
        concept: None,
        tool,
        ids,
        degraded: false,
        skipped: None,
    }
}

/// run_semantic_scoped - M4 (§3.7): the semantic leg restricted to a focus
/// universe. Ranking never widens the universe (filter FIRST, spec §2.5):
/// engine present → cosine k-NN against the follow-up query embedding over
/// the scope (`filtered_knn`, the D5 brute-force channel); engine absent (or
/// an `embed_text` failure, e.g. staged-fixture dimension mismatch) →
/// deterministic seed-centroid ordering over the same scope. Marked degraded
/// when no engine contributed similarity so the tools chunk stays honest.
async fn run_semantic_scoped(
    state: &AppState,
    positive_query: &str,
    engine_present: bool,
    raw_query: &str,
    scope: &[i64],
    k: usize,
) -> ToolOutcome {
    let tool = "semantic_search";
    if raw_query.trim().is_empty() {
        return ToolOutcome {
            concept: None,
            tool,
            ids: vec![],
            degraded: false,
            skipped: Some("no semantic content in query".to_string()),
        };
    }
    if !engine_present {
        let ids = crate::services::agent_search::filtered_knn(&state.db, None, scope, k)
            .await
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        return ToolOutcome {
            concept: None,
            tool,
            ids,
            degraded: true,
            skipped: None,
        };
    }
    let qemb = crate::services::siglip::get_engine()
        .ok()
        .and_then(|e| e.embed_text(positive_query).ok());
    let ids = match &qemb {
        Some(q) => crate::services::agent_search::filtered_knn(&state.db, Some(q), scope, k)
            .await
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
        None => crate::services::agent_search::filtered_knn(&state.db, None, scope, k)
            .await
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
    };
    ToolOutcome {
        concept: None,
        tool,
        ids,
        degraded: false,
        skipped: None,
    }
}

/// run_metadata - filename / caption / ai_summary / auto_tags (agent.rs:432-445
/// shape, compiled-escaped). Covers the retired `search_captions` entry.
async fn run_metadata(
    state: &AppState,
    terms: &[String],
    cap: usize,
    scope: Option<&[i64]>,
) -> ToolOutcome {
    let tool = "search_metadata";
    if terms.is_empty() {
        return ToolOutcome {
            concept: None,
            tool,
            ids: vec![],
            degraded: false,
            skipped: Some("no searchable term in query".to_string()),
        };
    }
    ToolOutcome {
        concept: None,
        tool,
        ids: like_ids(
            state,
            &["filename", "caption", "ai_summary", "auto_tags"],
            terms,
            cap,
            scope,
        )
        .await,
        degraded: false,
        skipped: None,
    }
}

/// run_places - location / city / state / country.
async fn run_places(
    state: &AppState,
    terms: &[String],
    cap: usize,
    scope: Option<&[i64]>,
) -> ToolOutcome {
    let tool = "search_places";
    if terms.is_empty() {
        return ToolOutcome {
            concept: None,
            tool,
            ids: vec![],
            degraded: false,
            skipped: Some("no searchable term in query".to_string()),
        };
    }
    ToolOutcome {
        concept: None,
        tool,
        ids: like_ids(
            state,
            &["location", "city", "state", "country"],
            terms,
            cap,
            scope,
        )
        .await,
        degraded: false,
        skipped: None,
    }
}

/// run_people - tries every query token against `people` names, then gathers
/// tagged photos through `photo_people`.
async fn run_people(
    state: &AppState,
    terms: &[String],
    cap: usize,
    scope: Option<&[i64]>,
) -> ToolOutcome {
    let tool = "search_people";
    if terms.is_empty() {
        return ToolOutcome {
            concept: None,
            tool,
            ids: vec![],
            degraded: false,
            skipped: Some("no person entity in query".to_string()),
        };
    }

    let people: Vec<(i64, String)> = sqlx::query_as("SELECT id, name FROM people")
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();
    let matched: Vec<i64> = people
        .iter()
        .filter(|(_, name)| {
            terms
                .iter()
                .any(|t| name.to_lowercase().contains(&t.to_lowercase()))
        })
        .map(|(id, _)| *id)
        .collect();
    if matched.is_empty() {
        return ToolOutcome {
            concept: None,
            tool,
            ids: vec![],
            degraded: false,
            skipped: Some("no person entity in query".to_string()),
        };
    }

    let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT pp.photo_id FROM photo_people pp JOIN photos p ON p.id = pp.photo_id \
         WHERE p.is_trash = 0 AND p.is_locked = 0 AND pp.person_id IN (",
    );
    let mut sep = qb.separated(", ");
    for id in &matched {
        sep.push_bind(*id);
    }
    qb.push(")");
    if let Some(scope) = scope {
        qb.push(" AND pp.photo_id IN (");
        let mut sep = qb.separated(", ");
        for id in scope {
            sep.push_bind(*id);
        }
        qb.push(")");
    }
    qb.push(" ORDER BY p.date_taken DESC, pp.photo_id ASC LIMIT ");
    qb.push_bind(cap as i64);
    let ids = qb
        .build_query_scalar::<i64>()
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();
    ToolOutcome {
        concept: None,
        tool,
        ids,
        degraded: false,
        skipped: None,
    }
}

/// run_events - `events.title` match (photos by `event_id`) + date-window match
/// (a bare 4-digit year token hits the photos' own `date_taken` year).
async fn run_events(
    state: &AppState,
    terms: &[String],
    cap: usize,
    scope: Option<&[i64]>,
) -> ToolOutcome {
    let tool = "search_events";
    if terms.is_empty() {
        return ToolOutcome {
            concept: None,
            tool,
            ids: vec![],
            degraded: false,
            skipped: Some("no event or time hint in query".to_string()),
        };
    }

    // 1) Event-title matches.
    let mut event_ids: Vec<i64> = Vec::new();
    let mut qb = QueryBuilder::<sqlx::Sqlite>::new("SELECT id FROM events WHERE (");
    let mut first = true;
    for t in terms {
        if !first {
            qb.push(" OR ");
        }
        first = false;
        qb.push("title LIKE ")
            .push_bind(like_pattern(t))
            .push(" ESCAPE '\\'");
    }
    qb.push(")");
    event_ids.extend(
        qb.build_query_scalar::<i64>()
            .fetch_all(&state.db)
            .await
            .unwrap_or_default(),
    );

    // 2) A literal year in the query is a date-window hint.
    let years: Vec<String> = terms
        .iter()
        .filter(|t| t.len() == 4 && t.chars().all(|c| c.is_ascii_digit()))
        .cloned()
        .collect();

    if event_ids.is_empty() && years.is_empty() {
        return ToolOutcome {
            concept: None,
            tool,
            ids: vec![],
            degraded: false,
            skipped: Some("no event or time hint in query".to_string()),
        };
    }

    let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT id FROM photos WHERE is_trash = 0 AND is_locked = 0 AND (",
    );
    let mut first = true;
    if !event_ids.is_empty() {
        qb.push("event_id IN (");
        let mut sep = qb.separated(", ");
        for id in &event_ids {
            sep.push_bind(*id);
        }
        qb.push(")");
        first = false;
    }
    for y in &years {
        if !first {
            qb.push(" OR ");
        }
        first = false;
        qb.push("STRFTIME('%Y', date_taken) = ")
            .push_bind(y.clone());
    }
    qb.push(")");
    push_universe(&mut qb, scope);
    qb.push(" ORDER BY date_taken DESC, id ASC LIMIT ");
    qb.push_bind(cap as i64);
    let ids = qb
        .build_query_scalar::<i64>()
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();
    ToolOutcome {
        concept: None,
        tool,
        ids,
        degraded: false,
        skipped: None,
    }
}

/// run_ocr - ocr_text matching, trigram-index aware (FTS5 availability cached
/// like the pre-extraction fused handler did).
async fn run_ocr(
    state: &AppState,
    terms: &[String],
    cap: usize,
    scope: Option<&[i64]>,
) -> ToolOutcome {
    let tool = "search_ocr";
    if terms.is_empty() {
        return ToolOutcome {
            concept: None,
            tool,
            ids: vec![],
            degraded: false,
            skipped: Some("no searchable term in query".to_string()),
        };
    }
    let use_fts = crate::services::fusion::fts_available(&state.db).await;
    let ids = if use_fts {
        let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT id FROM photos WHERE is_trash = 0 AND is_locked = 0 AND id IN (SELECT rowid FROM photos_fts WHERE (",
        );
        let mut first = true;
        for t in terms {
            if !first {
                qb.push(" OR ");
            }
            first = false;
            qb.push("photos_fts.ocr_text LIKE ")
                .push_bind(like_pattern(t))
                .push(" ESCAPE '\\'");
        }
        qb.push("))");
        push_universe(&mut qb, scope);
        qb.push(" ORDER BY date_taken DESC, id ASC LIMIT ");
        qb.push_bind(cap as i64);
        qb.build_query_scalar::<i64>()
            .fetch_all(&state.db)
            .await
            .unwrap_or_default()
    } else {
        like_ids(state, &["ocr_text"], terms, cap, scope).await
    };
    ToolOutcome {
        concept: None,
        tool,
        ids,
        degraded: false,
        skipped: None,
    }
}

/// NEG_BRIDGES - Function/bridge tokens the §3.8 grammar skips (bounded) after
/// a negation trigger, so "not on a beach" lands on the concept `beach`, not
/// the preposition.
const NEG_BRIDGES: &[&str] = &[
    "a", "an", "the", "on", "at", "in", "to", "with", "like", "of", "for", "about", "nor", "s",
];

/// NEG_TRIGGERS - English negation triggers (spec §3.8), beyond the M1
/// `-term` grammar handled by `fusion::parse_terms`.
const NEG_TRIGGERS: &[&str] = &["not", "no", "without", "except", "non"];

/// NEG_QUANTIFIER_GUARDS - Pronoun/quantifier tokens that ABORT a trigger:
/// "not one of my favorites" must not flip the semantics of the turn. After a
/// guard hits, the following bounded window is swallowed without
/// interpretation (it is possessive/function filler, not content).
const NEG_QUANTIFIER_GUARDS: &[&str] = &[
    "one", "it", "its", "this", "that", "all", "some", "any", "them", "they", "us",
];

/// ContentScan - The deterministic §3.8 query scan: attribute facets (both
/// polarities), the favorite facet, and the keyword negatives the fused pass
/// applies. Attribute nouns and favorites are OWNED by this scan — they are
/// never pushed as bare keyword concepts for the semantic subtract pass.
#[derive(Debug, Default)]
pub(crate) struct ContentScan {
    pub pos_nouns: Vec<Noun>,
    pub neg_nouns: Vec<Noun>,
    pub pos_fav: bool,
    pub neg_fav: bool,
    /// Keyword negatives: bare words after natural-language triggers
    /// ("not purple" → "purple") and favorites ("not favorites"), plus the
    /// `-term` grammar is merged by the caller (`agent_terms`).
    pub negatives: Vec<String>,
}

/// negation_scan - Parses the query's negation grammar (spec §3.8).
/// Deterministic, bounded: per trigger, bridges are skipped (≤ 3 hops) before
/// the concept word is picked; a quantifier guard aborts the trigger (and
/// swallows a 3-token window) so "not one of my favorites" stays honest;
/// `or`/`and`/`nor` after the concept adds a second concept. `-word` tokens
/// from the M1 grammar are re-read here for the attribute/favorite columns,
/// and every other word is ignored (the LIKE tools own positives).
/// apply_neg_word - One negated word through the scan's categories:
/// favorites flip `neg_fav` (and keep their M1 keyword push), attribute
/// nouns become hard exclusion clauses (never keyword negatives), everything
/// else is a keyword negative for the fused pass.
fn apply_neg_word(w: &str, scan: &mut ContentScan) {
    if w.is_empty() {
        return;
    }
    if is_favorite_word(w) {
        scan.neg_fav = true;
        // Keep the M1 keyword push, singularized so captions carrying the
        // singular form match too ("favorites" → "favorite").
        scan.negatives.push(w.trim_end_matches('s').to_string());
    } else if let Some(noun) = attribute_noun(w) {
        if !scan.neg_nouns.contains(&noun) {
            scan.neg_nouns.push(noun);
        }
    } else {
        scan.negatives.push(w.to_string());
    }
}

pub(crate) fn negation_scan(query_lower: &str) -> ContentScan {
    // Raw whitespace tokens — the leading `-` of the M1 grammar must survive
    // tokenization ("harbor -evening" negates `evening`). Every read site
    // trims surrounding punctuation via `clean` AFTER the dash decision.
    let raw_toks: Vec<&str> = query_lower.split_whitespace().collect();
    fn clean(w: &str) -> &str {
        w.trim_matches(|c: char| !c.is_alphanumeric())
    }
    let toks: Vec<String> = raw_toks
        .iter()
        .filter(|w| !clean(w).is_empty())
        .map(|w| w.to_string())
        .collect();
    let mut scan = ContentScan::default();

    let mut i = 0;
    while i < toks.len() {
        let raw = toks[i].as_str();
        // ── `-word` (the M1 grammar) — single negated word.
        if let Some(w0) = raw.strip_prefix('-') {
            i += 1;
            apply_neg_word(clean(w0), &mut scan);
            continue;
        }
        // ── Trigger word? Otherwise it is a positive token: only the
        // attribute/favorite facets are owned here; other words are left to
        // the LIKE tools.
        let word = clean(raw).to_string();
        if !NEG_TRIGGERS.contains(&word.as_str()) {
            if is_favorite_word(&word) {
                scan.pos_fav = true;
            } else if let Some(noun) = attribute_noun(&word) {
                if !scan.pos_nouns.contains(&noun) {
                    scan.pos_nouns.push(noun);
                }
            }
            i += 1;
            continue;
        }

        // ── Trigger: skip bridge tokens, bounded at 3 hops.
        let mut j = i + 1;
        let mut hops = 0;
        while j < toks.len() && NEG_BRIDGES.contains(&clean(&toks[j])) && hops < 3 {
            j += 1;
            hops += 1;
        }
        if j >= toks.len() {
            break; // dangling trigger ("and then no…") — nothing to negate
        }
        // ── Quantifier guard: "not one of my favorites". Abort the trigger,
        // swallow the bounded 3-token window without interpretation (it holds
        // possessive/function filler, not content), so nothing after the
        // guard is misread as a positive facet either.
        if NEG_QUANTIFIER_GUARDS.contains(&clean(&toks[j])) {
            i = (j + 4).min(toks.len());
            continue;
        }

        // ── Landing concept (plus an optional second over `or`/`and`/`nor`).
        let mut k = j;
        loop {
            let w = clean(&toks[k]).to_string();
            apply_neg_word(&w, &mut scan);
            let is_conjunction = toks
                .get(k + 1)
                .map(|t| ["or", "and", "nor"].contains(&clean(t)))
                .unwrap_or(false);
            match toks.get(k + 2) {
                Some(next_word) if is_conjunction => {
                    let next = clean(next_word).to_string();
                    if NEG_BRIDGES.contains(&next.as_str())
                        || NEG_TRIGGERS.contains(&next.as_str())
                        || next.is_empty()
                    {
                        break;
                    }
                    k += 2;
                }
                _ => break,
            }
        }
        i = k + 1;
    }
    scan
}

async fn run_content(
    state: &AppState,
    query_lower: &str,
    keyword_terms: &[String],
    cap: usize,
    scope: Option<&[i64]>,
) -> (ToolOutcome, ContentScan) {
    let tool = "search_content";
    let scan = negation_scan(query_lower);

    let keyword_positive = keyword_terms
        .iter()
        .filter(|t| attribute_noun(t).is_none())
        .count()
        > 0;
    let other_terms = keyword_positive
        || scan.pos_nouns.contains(&Noun::Document)
        || scan.pos_nouns.contains(&Noun::Screenshot)
        || scan.pos_nouns.contains(&Noun::Video);

    // The §3.8 refinement: a NEGATED "favorite(s)" owns the token ("not
    // favorites"), so it must not count as pinning the positive facet here.
    let pinned_favorite =
        !scan.neg_fav && (query_lower.contains("favorite") || query_lower.contains("starred"));
    let contribute_favorites = scan.pos_fav && !(pinned_favorite && other_terms);

    if scan.pos_nouns.is_empty()
        && scan.neg_nouns.is_empty()
        && !contribute_favorites
        && scan.neg_fav == false
    {
        return (
            ToolOutcome {
                tool,
                ids: vec![],
                degraded: false,
                skipped: Some("no content attribute in query".to_string()),
                concept: None,
            },
            scan,
        );
    }

    let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT id FROM photos WHERE is_trash = 0 AND is_locked = 0",
    );
    push_universe(&mut qb, scope);
    let has_positive = !scan.pos_nouns.is_empty() || contribute_favorites;
    if has_positive {
        qb.push(" AND (");
        let mut first = true;
        if contribute_favorites {
            first = false;
            qb.push("is_favorite = 1");
        }
        for noun in &scan.pos_nouns {
            if !first {
                qb.push(" OR ");
            }
            first = false;
            match noun {
                Noun::Document => qb.push("content_type = 'document'"),
                Noun::Screenshot => qb.push("content_type = 'screenshot'"),
                Noun::Video => qb.push("file_type = 'video'"),
            };
        }
        qb.push(")");
    }
    // Negative favorites apply as a hard exclusion in the tool's own SQL too;
    // the negative-pass keyword term covers the union.
    if scan.neg_fav {
        qb.push(" AND is_favorite = 0");
    }
    for noun in &scan.neg_nouns {
        match noun {
            Noun::Document => qb.push(" AND content_type != 'document'"),
            Noun::Screenshot => qb.push(" AND content_type != 'screenshot'"),
            Noun::Video => qb.push(" AND file_type != 'video'"),
        };
    }
    qb.push(" ORDER BY date_taken DESC, id ASC LIMIT ");
    qb.push_bind(cap as i64);
    let ids = qb
        .build_query_scalar::<i64>()
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();

    (
        ToolOutcome {
            tool,
            ids,
            degraded: false,
            skipped: None,
            concept: None,
        },
        scan,
    )
}

/// negative_pass - The `fused` tool (§3.1): removes union ids whose text fields
/// carry a negative keyword (fusion::matches_negative), with per-term removal
/// attribution for the M5 semantic subtract pass (§3.8): a concept whose
/// keyword coverage is EMPTY gets the vector fallback.
async fn negative_pass(
    state: &AppState,
    union_ids: Vec<i64>,
    negatives: &[String],
) -> (
    Vec<i64>,
    Vec<i64>,
    std::collections::HashMap<String, Vec<i64>>,
) {
    if negatives.is_empty() {
        return (union_ids, vec![], std::collections::HashMap::new());
    }

    let rows: Vec<(
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
    )> = {
        let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT id, caption, ai_summary, auto_tags, ocr_text, filename FROM photos WHERE is_trash = 0 AND is_locked = 0 AND id IN (",
        );
        let mut sep = qb.separated(", ");
        for id in &union_ids {
            sep.push_bind(*id);
        }
        qb.push(")");
        qb.build_query_as()
            .fetch_all(&state.db)
            .await
            .unwrap_or_default()
    };
    // Per-term removal: a row is removed by every term whose substring it
    // carries — a row matching two terms is attributed to each in turn, and
    // survives only if NOT a single term matches (same set semantics as the
    // pre-M5 all-terms call). Every examined term is a key, even when its
    // removal list is EMPTY — a zero-coverage concept is exactly the §3.8
    // vector-subtract trigger.
    let mut per_term: std::collections::HashMap<String, Vec<i64>> =
        negatives.iter().map(|t| (t.clone(), Vec::new())).collect();
    let mut removed: Vec<i64> = Vec::new();
    let kept: Vec<i64> = rows
        .iter()
        .filter_map(|(id, caption, ai_summary, auto_tags, ocr_text, filename)| {
            let matched_any = negatives.iter().any(|term| {
                crate::services::fusion::matches_negative(
                    caption.as_deref().unwrap_or(""),
                    ai_summary.as_deref().unwrap_or(""),
                    auto_tags.as_deref().unwrap_or(""),
                    ocr_text.as_deref().unwrap_or(""),
                    filename,
                    std::slice::from_ref(term),
                )
            });
            for term in negatives {
                if crate::services::fusion::matches_negative(
                    caption.as_deref().unwrap_or(""),
                    ai_summary.as_deref().unwrap_or(""),
                    auto_tags.as_deref().unwrap_or(""),
                    ocr_text.as_deref().unwrap_or(""),
                    filename,
                    std::slice::from_ref(term),
                ) {
                    per_term.entry(term.clone()).or_default().push(*id);
                }
            }
            if matched_any {
                removed.push(*id);
                None
            } else {
                Some(*id)
            }
        })
        .collect();
    (kept, removed, per_term)
}

/// agent_terms - Shared term prep: fused parsing plus the old clean-term
/// stopword trim, applied identically by the probe and the full retrieval.
fn agent_terms(query: &str) -> (Vec<String>, Vec<String>) {
    let (parsed_positive, mut negative) = crate::services::fusion::parse_terms(query);
    // M5 (§3.8): merge the natural-language negatives ("not on a beach").
    // Deduped against the `-term` grammar so a concept the `-term` tokens
    // already named is only examined once.
    let scan = negation_scan(&query.to_lowercase());
    for term in scan.negatives {
        if !negative.contains(&term) {
            negative.push(term);
        }
    }
    let positives: Vec<String> = parsed_positive
        .iter()
        .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|t| !t.is_empty() && !STOPWORDS.contains(&t.to_lowercase().as_str()))
        .collect();
    (positives, negative)
}

/// execute_retrieval - Runs every §3.1 tool, unions and dedupes the ids, then
/// fetches full rows via the PHOTO_LIST_COLUMNS projection and applies the
/// fused negative-term pass. Called with `limit = 30` on the chat path and
/// `limit = 5` for the router probe.
pub async fn execute_retrieval(
    query: &str,
    query_lower: &str,
    state: &AppState,
    limit: usize,
) -> Retrieval {
    execute_retrieval_core(query, query_lower, state, limit, None, &[]).await
}

/// execute_retrieval_in_scope - Media-graph M4 (§3.7): the focus-scoped
/// variant. `scope` must contain hard-predicated ids (`is_trash = 0 AND
/// is_locked = 0` — verified rows); the universe is applied FIRST, in-SQL per
/// tool (spec §2.5: filter before ranking; cap-truncation can never
/// drop in-scope hits). `extra_positive_terms` (focus hub labels, §3.7) are
/// appended to the keyword scan terms — deduplicated, lowercase.
pub async fn execute_retrieval_in_scope(
    query: &str,
    query_lower: &str,
    state: &AppState,
    limit: usize,
    scope: &[i64],
    extra_positive_terms: &[String],
) -> Retrieval {
    execute_retrieval_core(
        query,
        query_lower,
        state,
        limit,
        Some(scope),
        extra_positive_terms,
    )
    .await
}

async fn execute_retrieval_core(
    query: &str,
    query_lower: &str,
    state: &AppState,
    limit: usize,
    scope: Option<&[i64]>,
    extra_positive_terms: &[String],
) -> Retrieval {
    // An empty universe has no candidates by definition (the tool legs would
    // each see `id IN ()`); callers never rely on this branch being reached.
    if scope.map(|s| s.is_empty()).unwrap_or(false) {
        return Retrieval {
            photos: vec![],
            matched_by: HashMap::new(),
            outcomes: vec![],
            negative_applied: vec![],
        };
    }

    // is_locked semantics: the old inline query pinned favorites whenever the
    // text contained "favorite"/"starred" (agent.rs:450-452). That AND-predicate
    // is reproduced centrally at the final row fetch — except when the SAME
    // "favorite(s)" token is NEGATED (§3.8): "not favorites" owns the word,
    // so the positive pin must not fire and create a contradiction.
    let (mut positives, negatives) = agent_terms(query);
    for term in extra_positive_terms {
        if !positives.contains(term) {
            positives.push(term.clone());
        }
    }
    let positive_query = positives.join(" ");

    let engine = crate::services::siglip::get_engine().ok();
    let tools = SearchTools::new(
        state.db.clone(),
        engine.clone(),
        crate::services::vector_index::get_vector_index(),
    );
    let cap = limit;

    // Tools are independent read-only queries — join! them (§3.1 parallelism).
    let (semantic, metadata, places, people, events, ocr, content) = tokio::join!(
        async {
            match scope {
                // M4 §3.7: universe-first scoped semantic leg (filter before
                // ranking); k = limit so the ranked list can fill the response.
                Some(scope) => {
                    run_semantic_scoped(
                        state,
                        &positive_query,
                        engine.is_some(),
                        query,
                        scope,
                        limit.max(SEMANTIC_TOP_K),
                    )
                    .await
                }
                None => run_semantic(&tools, &positive_query, engine.is_some(), query).await,
            }
        },
        run_metadata(state, &positives, cap, scope),
        run_places(state, &positives, cap, scope),
        run_people(state, &positives, cap, scope),
        run_events(state, &positives, cap, scope),
        run_ocr(state, &positives, cap, scope),
        run_content(state, query_lower, &positives, cap, scope),
    );
    let (content_outcome, content_scan): (ToolOutcome, ContentScan) = content;
    // Note: `agent_terms` already merged `negation_scan(query_lower)`'s
    // keyword negatives; `content_scan` here only supplies the hard attribute
    // exclusions (§3.8) for the final row fetch, plus the favorite facet.
    // The legacy favorite pin (agent.rs:450-452 semantics) only applies when
    // "favorite" is NOT the negated word itself.
    let pinned_favorite = !content_scan.neg_fav
        && (query_lower.contains("favorite") || query_lower.contains("starred"));

    let mut outcomes = vec![
        semantic,
        metadata,
        places,
        people,
        events,
        ocr,
        content_outcome,
    ];

    // Provenance bookkeeping over the union (fused annotated separately).
    let mut matched_by: HashMap<i64, Vec<&'static str>> = HashMap::new();
    let mut union: Vec<i64> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for outcome in &outcomes {
        for id in &outcome.ids {
            if seen.insert(*id) {
                union.push(*id);
            }
            matched_by.entry(*id).or_default().push(outcome.tool);
        }
    }

    // fused tool: subtract text-field negatives over the union (per-term
    // attribution feeds the §3.8 semantic subtract pass).
    let (mut kept, removed, per_term) = negative_pass(state, union, &negatives).await;
    matched_by.retain(|id, _| kept.contains(id));
    let applied_negatives = negatives.clone();
    outcomes.push(ToolOutcome {
        tool: "fused",
        ids: removed,
        degraded: false,
        skipped: if negatives.is_empty() {
            Some("no negative terms".to_string())
        } else {
            None
        },
        concept: None,
    });

    // ── M5 (§3.8) semantic subtract pass ──
    // Fires per negated concept ONLY when the keyword pass produced ZERO
    // removals for it (no waste) and the retrieval is non-empty (no waste on
    // the clarify path). Each concept's `min(400, 50×limit)` semantic hits
    // come from the global concept look-up and are subtracted from the
    // (possibly scoped) candidates; without the SigLIP engine the look-up is
    // empty and the pass is a graceful no-op — never a hard fail.
    if !kept.is_empty() {
        let subtract_cap = SEMANTIC_NEGATION_TOPK_CAP.min(SEMANTIC_NEGATION_LIMIT_SCALE * limit);
        for (term, keyword_removed) in &per_term {
            if !keyword_removed.is_empty() {
                continue; // keyword coverage exists — set A already narrowed
            }
            let b_ids = tools
                .semantic_search_with_scores(term, subtract_cap, false)
                .await
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<i64>>();
            if b_ids.is_empty() {
                continue; // no engine / concept empty → honest no-op
            }
            let subtracted: Vec<i64> = kept
                .iter()
                .copied()
                .filter(|id| b_ids.contains(id))
                .collect();
            if subtracted.is_empty() {
                continue;
            }
            let subtracted_set: std::collections::HashSet<i64> =
                subtracted.iter().copied().collect();
            kept.retain(|id| !subtracted_set.contains(id));
            matched_by.retain(|id, _| !subtracted_set.contains(id));
            outcomes.push(ToolOutcome {
                tool: "semantic_negation",
                ids: subtracted,
                degraded: false,
                skipped: None,
                concept: Some(term.clone()),
            });
        }
    }

    // Fetch full rows once with the list projection, hard predicates intact.
    // M5: negated attribute facets (§3.8 ATTRIBUTE kind) close as hard
    // AND-clauses here so EVERY tool's union members honour them, not just
    // `search_content`'s own ids.
    let mut photos: Vec<Photo> = Vec::new();
    if !kept.is_empty() {
        let mut qb = QueryBuilder::<sqlx::Sqlite>::new(&format!(
            "SELECT {} FROM photos WHERE is_trash = 0 AND is_locked = 0",
            PHOTO_LIST_COLUMNS
        ));
        if pinned_favorite {
            qb.push(" AND is_favorite = 1");
        }
        if content_scan.neg_fav {
            qb.push(" AND is_favorite = 0");
        }
        for noun in &content_scan.neg_nouns {
            match noun {
                Noun::Document => qb.push(" AND content_type != 'document'"),
                Noun::Screenshot => qb.push(" AND content_type != 'screenshot'"),
                Noun::Video => qb.push(" AND file_type != 'video'"),
            };
        }
        qb.push(" AND id IN (");
        let mut sep = qb.separated(", ");
        for id in &kept {
            sep.push_bind(*id);
        }
        qb.push(")");
        qb.push(" ORDER BY date_taken DESC, id ASC LIMIT ");
        qb.push_bind(limit as i64);
        photos = qb
            .build_query_as::<Photo>()
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();
    }

    Retrieval {
        photos,
        matched_by,
        outcomes,
        negative_applied: applied_negatives,
    }
}

/// probe_retrieval - Router probe (§3.2): "fused, limit 5 + semantic 8", plus
/// the attribute scan because attribute-only requests ("show my favorites")
/// would otherwise clarify even though the old retrieval answered them. Each
/// leg is one cheap SQL; no people/events/places tools run.
pub async fn probe_retrieval(state: &AppState, query: &str) -> Probe {
    if query.trim().is_empty() {
        return Probe::default();
    }

    let (positives, negatives) = agent_terms(query);
    let positive_query = positives.join(" ");
    let engine = crate::services::siglip::get_engine().ok();
    let tools = SearchTools::new(
        state.db.clone(),
        engine.clone(),
        crate::services::vector_index::get_vector_index(),
    );

    let mut scored = tools
        .semantic_search_with_scores(&positive_query, 8, false)
        .await;
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let top_semantic_score = scored.first().map(|(_, s)| *s).unwrap_or(0.0);

    let keyword_ids =
        crate::services::fusion::keyword_ids(&state.db, &positives, &negatives, 5).await;
    // Attribute scan: only fires for content facets ("show my favorites" etc.).
    let (content, _) = run_content(state, &query.to_lowercase(), &positives, 5, None).await;

    let mut photos = keyword_ids;
    photos.extend(content.ids);

    Probe {
        photos,
        top_semantic_score,
    }
}

/// soft_clarify_suggestion - §3.2: when exactly one tool produced everything
/// and the user query is broad (≥ 2 content words), offer narrowing as a
/// non-blocking suggestion appended to the result text.
pub fn soft_clarify_suggestion(retrieval: &Retrieval, query: &str) -> Option<String> {
    let productive = retrieval
        .outcomes
        .iter()
        // `fused` is a filter, not a source: it never seeds photos.
        .filter(|o| o.tool != "fused" && o.skipped.is_none() && !o.ids.is_empty())
        .count();
    if productive != 1 {
        return None;
    }
    let query_lower = query.to_lowercase();
    let content_words: Vec<&str> = query_lower
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty() && !STOPWORDS.contains(w))
        .collect();
    if content_words.len() < 2 {
        return None;
    }
    Some(
        "\n\nWant to narrow this? Try adding a person, place, event, or year to the query."
            .to_string(),
    )
}

/// tools_progress_chunk - The honest §3.1 progress chunk: one entry per tool
/// with `status` = "returned N" | "skipped" | "degraded" describing what
/// actually happened. No fabricated "executed" statuses; `plan.tools_used` lists
/// only tools that ran.
pub fn tools_progress_chunk(retrieval: &Retrieval, is_summary_request: bool) -> serde_json::Value {
    let ran = retrieval
        .outcomes
        .iter()
        .filter(|o| o.skipped.is_none())
        .count();
    let degraded_note = if retrieval.outcomes.iter().any(|o| o.degraded) {
        " (some engines degraded)"
    } else {
        ""
    };

    let tools: Vec<serde_json::Value> = retrieval
        .outcomes
        .iter()
        .map(|o| {
            let status = if o.tool == "semantic_negation" {
                // §3.8: a subtract result reports how many candidates it
                // removed, never "returned".
                format!("removed {}", o.ids.len())
            } else if o.skipped.is_some() {
                "skipped".to_string()
            } else if o.degraded {
                "degraded".to_string()
            } else {
                format!("returned {}", o.ids.len())
            };
            let mut entry = serde_json::json!({
                "name": o.tool,
                "status": status,
                "degraded": o.degraded,
            });
            if let Some(reason) = &o.skipped {
                entry["skipped"] = serde_json::json!(reason);
            }
            if let Some(concept) = &o.concept {
                entry["concept"] = serde_json::json!(concept);
            }
            entry
        })
        .collect();

    let tools_used: Vec<&str> = retrieval
        .outcomes
        .iter()
        .filter(|o| o.skipped.is_none())
        .map(|o| o.tool)
        .collect();

    serde_json::json!({
        "type": "progress",
        "detail": format!(
            "Fused retrieval complete: {} unique candidates from {} tools{}",
            retrieval.total_candidates(),
            ran,
            degraded_note
        ),
        "plan": {
            "mode": "search_prism",
            "modality": if is_summary_request { "text_summary" } else { "visual_grid" },
            "tools_used": tools_used
        },
        "tools": tools,
        "total_candidates": retrieval.total_candidates(),
        // Honest negative-filter provenance: the terms the fused pass applied.
        "negative_applied": retrieval.negative_applied.clone(),
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// Focus context injection (media-graph M4, docs/spec/media-graph.md §3.7)
// ─────────────────────────────────────────────────────────────────────────────
//
// Follow-up turns ("what phone did I use in that trip", "more from that
// trip") resolve against the CLUSTERS, not the transcript (spec Intent §2.3).
// The resolution is fully deterministic: no LLM/model calls in the enrichment
// path (D4) — SigLIP `embed_text` is used only for the semantic ranking leg,
// exactly like every other retrieval consumer.

#[derive(Debug, Clone)]
pub struct FocusContext {
    pub label: String,
    /// Photo ids the cluster was derived from (the focus universe core).
    pub seed_ids: Vec<i64>,
    /// Hub labels of the persisted cluster (persistence `hubs[].label`,
    /// top-3 in write order) — the referent vocabulary appended as positive
    /// terms (§3.7 hub-label enrichment).
    pub hubs: Vec<String>,
}

/// load_focus - Resolves the client's active cluster id (§3.7) against the
/// session's latest non-NULL `graph_context_json` (one indexed query on
/// `session_id`). Tolerant decode; unknown/stale id → None and the turn simply
/// runs unfocused — a stale focus can never abort a chat turn. The match is
/// against the persisted `clusters[].id` array (the pointer the client echoes
/// derives from that same array), NOT against the stored pointer, which is
/// written for the FOLLOWING turn.
pub async fn load_focus(
    state: &AppState,
    session_id: &str,
    active_cluster_id: Option<&str>,
) -> Option<FocusContext> {
    let wanted = active_cluster_id?.trim();
    if wanted.is_empty() {
        return None;
    }
    let stored = sqlx::query_scalar::<_, Option<String>>(
        "SELECT graph_context_json FROM agent_messages \
         WHERE session_id = ? AND graph_context_json IS NOT NULL ORDER BY id DESC LIMIT 1",
    )
    .bind(session_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()
    .flatten();
    let text = stored?;
    let ctx: serde_json::Value = serde_json::from_str(&text).ok()?;
    for cluster in ctx
        .get("clusters")
        .and_then(|c| c.as_array())
        .into_iter()
        .flatten()
    {
        if cluster.get("id").and_then(|v| v.as_str()) != Some(wanted) {
            continue;
        }
        let seed_ids: Vec<i64> = cluster
            .get("seed_ids")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_i64()).collect())
            .unwrap_or_default();
        if seed_ids.is_empty() {
            break; // seeds decode empty → unusable focus, degrade unfocused
        }
        let hubs: Vec<String> = cluster
            .get("hubs")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|h| h.get("label").and_then(|v| v.as_str()))
                    .map(|s| s.to_string())
                    .collect()
            })
            .unwrap_or_default();
        return Some(FocusContext {
            label: cluster
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            seed_ids,
            hubs,
        });
    }
    tracing::debug!(
        session_id,
        "active_cluster_id `{}` not found in the stored graph context; running unfocused",
        wanted
    );
    None
}

/// hub_positive_terms - The focus clusters' hub labels as positive keyword
/// terms (§3.7 "append focus clusters' hub labels as positive terms"). Lowercase
/// alphanumeric fragments, ≥ 3 chars, deduplicated, insertion order —
/// deterministic.
pub fn hub_positive_terms(focus: &FocusContext) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for label in &focus.hubs {
        let mut token = String::new();
        for c in label.chars() {
            if c.is_alphanumeric() {
                token.push(c.to_ascii_lowercase());
            } else if !token.is_empty() {
                if token.chars().count() >= 3
                    && !out.contains(&token)
                    && !STOPWORDS.contains(&token.as_str())
                {
                    out.push(token.clone());
                }
                token.clear();
            }
        }
        if token.chars().count() >= 3
            && !out.contains(&token)
            && !STOPWORDS.contains(&token.as_str())
        {
            out.push(token);
        }
    }
    out.truncate(8);
    out
}

/// Focus-context device vocabulary (§3.7 pure-attribute detector): query
/// tokens that survive the referent-trim below and all name the capture
/// device chain — the turn asks "what phone / camera / model", so the answer
/// is an aggregation over the focus scope's EXIF columns, not a search.
const DEVICE_NOUNS: &[&str] = &[
    "phone", "phones", "camera", "cameras", "device", "devices", "model", "brand", "make", "lens",
    "gear",
];

/// is_device_attribute_followup - The §3.7 pure-attribute detector.
/// Deterministic: after stripping STOPWORDS and the referent/function words,
/// the query must be NON-empty and entirely ⊆ DEVICE_NOUNS.
/// "what phone did I use in that trip" → {phone} → device path;
/// "more from that trip" → {} (semantic path);
/// "not screenshots in that trip" → {screenshots} ∉ DEVICE_NOUNS → semantic.
pub fn is_device_attribute_followup(query_lower: &str) -> bool {
    let aux: &[&str] = &[
        "what", "when", "which", "how", "was", "were", "is", "did", "do", "does", "i", "my",
        "this", "that", "these", "those", "it", "its", "use", "used", "using", "in", "for", "from",
        "trip", "day", "days", "event", "place", "time", "vacation", "holiday", "weekend", "more",
        "there", "year", "date", "month", "take", "takes", "taken", "to", "a", "an", "the", "of",
        "on", "at", "with", "and", "or", "here", "not", "no", "any", "all", "of",
    ];
    let mut leftover = false;
    for raw in query_lower.split_whitespace() {
        let w: String = raw.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
        if w.is_empty() || STOPWORDS.contains(&w.as_str()) || aux.contains(&w.as_str()) {
            continue;
        }
        if !DEVICE_NOUNS.contains(&w.as_str()) {
            return false;
        }
        leftover = true;
    }
    leftover
}

/// device_answer - The §3.7 pure-attribute turn: aggregate
/// `exif_model` / `exif_make` over the focus scope (hard-predicated rows only)
/// and answer with the dominant device. Returns the retrieval (synthetic
/// `search_content` outcome, so the tools chunk stays an honest transcript)
/// plus the answer text. Never clarifies: an empty device facet gets an
/// honest "nothing recorded" text with no photos.
pub async fn device_answer(
    state: &AppState,
    focus: &FocusContext,
    _query: &str,
) -> (Retrieval, String) {
    // V₁ = seed ids ∩ hard-predicated rows (universe first, spec §2.5/§3.7).
    let scope_ids: Vec<i64> = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM photos WHERE is_trash = 0 AND is_locked = 0 AND id IN (SELECT value FROM json_each(?)) ORDER BY date_taken DESC, id ASC",
    )
    .bind(serde_json::to_string(&focus.seed_ids).unwrap_or_else(|_| "[]".to_string()))
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let rows: Vec<(i64, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT id, exif_model, exif_make FROM photos \
         WHERE is_trash = 0 AND is_locked = 0 AND id IN (SELECT value FROM json_each(?)) \
         ORDER BY date_taken DESC, id ASC",
    )
    .bind(serde_json::to_string(&scope_ids).unwrap_or_else(|_| "[]".to_string()))
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    // Aggregate (model, make) pairs: count desc, then label asc — deterministic.
    // COUNT happens in one pass; ties break alphabetically on the display label.
    let mut counts: Vec<(String, Vec<i64>)> = Vec::new();
    for (id, model, make) in &rows {
        let model = model.clone().unwrap_or_default();
        let make = make.clone().unwrap_or_default();
        if model.is_empty() && make.is_empty() {
            continue;
        }
        let label = if model.is_empty() {
            make.clone()
        } else if make.is_empty() || model.to_lowercase().contains(&make.to_lowercase()) {
            model.clone()
        } else {
            format!("{} {}", make, model)
        };
        match counts.iter_mut().find(|(l, _)| *l == label) {
            Some((_, ids)) => ids.push(*id),
            None => counts.push((label, vec![*id])),
        }
    }
    counts.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));

    let total = rows.len();
    let device_ids: Vec<i64> = counts
        .first()
        .map(|(_, ids)| ids.clone())
        .unwrap_or_default()
        .into_iter()
        .take(30)
        .collect();
    let mut photos: Vec<Photo> = Vec::new();
    if !device_ids.is_empty() {
        let mut qb = QueryBuilder::<sqlx::Sqlite>::new(&format!(
            "SELECT {} FROM photos WHERE is_trash = 0 AND is_locked = 0",
            PHOTO_LIST_COLUMNS
        ));
        qb.push(" AND id IN (");
        let mut sep = qb.separated(", ");
        for id in &device_ids {
            sep.push_bind(*id);
        }
        qb.push(") ORDER BY date_taken DESC, id ASC");
        photos = qb
            .build_query_as::<Photo>()
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();
    }

    let text = match counts.first() {
        Some((label, ids)) => format!(
            "Shot on {} · {} of {} photos in {}.",
            label,
            ids.len(),
            total,
            focus.label
        ),
        None => format!(
            "I couldn't find any camera make or model recorded across the {} photos in {}.",
            total, focus.label
        ),
    };

    let matched_by: HashMap<i64, Vec<&'static str>> = device_ids
        .iter()
        .map(|id| (*id, vec!["search_content"]))
        .collect();
    let outcome = ToolOutcome {
        concept: None,
        tool: "search_content",
        ids: device_ids.clone(),
        degraded: false,
        skipped: if device_ids.is_empty() {
            Some("no camera make/model recorded in scope".to_string())
        } else {
            None
        },
    };
    (
        Retrieval {
            photos,
            matched_by,
            outcomes: vec![outcome],
            negative_applied: vec![],
        },
        text,
    )
}

/// focused_retrieval - The §3.7 semantic turn: rank within the focus universe
/// FIRST (filter before ranking, §2.5), then run the §3.1 tools restricted to
/// that universe (`execute_retrieval_in_scope`), union and return. Returns
/// None (caller falls through to the global pass) when the scope yields
/// nothing at all after one gated widening of the universe to the seeds'
/// centroid k-NN — a follow-up can never dead-end into a fabricated clarify.
pub async fn focused_retrieval(
    state: &AppState,
    query: &str,
    query_lower: &str,
    focus: &FocusContext,
    limit: usize,
) -> Option<Retrieval> {
    // V₁: seed ids ∩ hard-predicated rows (verified via SQL, D7).
    let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT id FROM photos WHERE is_trash = 0 AND is_locked = 0 AND id IN (",
    );
    let mut sep = qb.separated(", ");
    for id in &focus.seed_ids {
        sep.push_bind(*id);
    }
    qb.push(")");
    let v1: Vec<i64> = qb
        .build_query_scalar::<i64>()
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();
    if v1.is_empty() {
        return None;
    }

    let extra = hub_positive_terms(focus);
    let mut retrieval =
        execute_retrieval_in_scope(query, query_lower, state, limit, &v1, &extra).await;
    if retrieval.photos.is_empty() {
        // Gated widening (§3.5 repeats the rule): V₂ = the seeds' centroid
        // k-NN (≤128) within the cluster's reachable hub universe — the universe is computed
        // BEFORE any ranking below floor thresholds. `filtered_knn` seeds
        // centroid-mode, so its own hard predicates keep D7 intact.
        let hubs = crate::services::cluster::hubs_for_ids(state, &focus.seed_ids).await;
        let mut cluster_universe: Vec<i64> = hubs.into_iter().flat_map(|h| h.member_ids).collect();
        cluster_universe.extend(&focus.seed_ids);
        cluster_universe.sort_unstable();
        cluster_universe.dedup();
        let widened: Vec<i64> =
            crate::services::agent_search::filtered_knn(&state.db, None, &cluster_universe, 128)
                .await
                .into_iter()
                .map(|(id, _)| id)
                .collect();
        if !widened.is_empty() && widened != v1 {
            retrieval =
                execute_retrieval_in_scope(query, query_lower, state, limit, &widened, &extra)
                    .await;
        }
        if retrieval.photos.is_empty() {
            return None;
        }
    }

    // Semantic rank first, then the unscored remainder in date order (the SQL
    // default) — a deterministic final order for a referential follow-up.
    let ranked: Vec<i64> = retrieval
        .outcomes
        .iter()
        .find(|o| o.tool == "semantic_search")
        .map(|o| o.ids.clone())
        .unwrap_or_default();
    if !ranked.is_empty() {
        retrieval.photos.sort_by_key(|p| {
            let rank = ranked
                .iter()
                .position(|id| *id == p.id)
                .unwrap_or(usize::MAX);
            (rank, p.id)
        });
    }
    Some(retrieval)
}
