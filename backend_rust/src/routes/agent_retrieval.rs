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

/// STOPWORDS - The filler-word list the old MODE-2 LIKE query dropped from
/// matched terms (agent.rs:421). Attribute/tool queries treat them as noise.
const STOPWORDS: &[&str] = &[
    "show", "find", "get", "photos", "photo", "images", "pictures", "me", "my", "all", "the", "of",
    "not", "in", "at",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Noun {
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
            tool,
            ids: vec![],
            degraded: false,
            skipped: Some("no semantic content in query".to_string()),
        };
    }
    if !engine_present {
        // Semantic ran against no engine: nothing can be returned.
        return ToolOutcome {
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
            tool,
            ids: vec![],
            degraded: false,
            skipped: Some("no searchable term in query".to_string()),
        };
    }
    ToolOutcome {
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
            tool,
            ids: vec![],
            degraded: false,
            skipped: Some("no searchable term in query".to_string()),
        };
    }
    ToolOutcome {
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
        tool,
        ids,
        degraded: false,
        skipped: None,
    }
}

/// run_content - attribute predicates: content_type/file_type nouns and the
/// favorite facet. `not X` / `-X` tokens become negation terms — exact
/// attribute exclusions here (`content_type != ...`), keyword negatives
/// delegated to the fused negative pass over the union. When the favorite
/// facet is pinned harder elsewhere (the old `is_favorite = 1` check), the
/// tool declines to add a bare favorites list — that would flood the union
/// with unrelated favorites and crowd out the actual matches.
async fn run_content(
    state: &AppState,
    query_lower: &str,
    keyword_terms: &[String],
    cap: usize,
    scope: Option<&[i64]>,
) -> (ToolOutcome, Vec<String>) {
    let tool = "search_content";
    let tokens: Vec<&str> = query_lower.split_whitespace().collect();

    let mut pos_nouns: Vec<Noun> = Vec::new();
    let mut neg_nouns: Vec<Noun> = Vec::new();
    let mut pos_fav = false;
    let mut negative_terms: Vec<String> = Vec::new();

    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i];
        let (is_neg, word) = if let Some(w) = t.strip_prefix('-') {
            (true, w)
        } else if t == "not" && i + 1 < tokens.len() {
            i += 1;
            (true, tokens[i])
        } else {
            (false, t)
        };
        i += 1;

        let w = word
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_string();
        if w.is_empty() {
            continue;
        }
        if is_favorite_word(&w) {
            if is_neg {
                negative_terms.push(w.clone());
            } else {
                pos_fav = true;
            }
            continue;
        }
        match attribute_noun(&w) {
            Some(noun) => {
                if is_neg {
                    neg_nouns.push(noun);
                    negative_terms.push(w.clone());
                } else if !pos_nouns.contains(&noun) {
                    pos_nouns.push(noun);
                }
            }
            None => {
                if is_neg {
                    negative_terms.push(w.clone());
                }
            }
        }
    }

    let keyword_positive = keyword_terms
        .iter()
        .filter(|t| attribute_noun(t).is_none())
        .count()
        > 0;
    let other_terms = keyword_positive
        || pos_nouns.contains(&Noun::Document)
        || pos_nouns.contains(&Noun::Screenshot)
        || pos_nouns.contains(&Noun::Video);

    let pinned_favorite = query_lower.contains("favorite") || query_lower.contains("starred");
    let contribute_favorites = pos_fav && !(pinned_favorite && other_terms);

    if pos_nouns.is_empty() && neg_nouns.is_empty() && !contribute_favorites {
        return (
            ToolOutcome {
                tool,
                ids: vec![],
                degraded: false,
                skipped: Some("no content attribute in query".to_string()),
            },
            negative_terms,
        );
    }

    let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT id FROM photos WHERE is_trash = 0 AND is_locked = 0",
    );
    push_universe(&mut qb, scope);
    let has_positive = !pos_nouns.is_empty() || contribute_favorites;
    if has_positive {
        qb.push(" AND (");
        let mut first = true;
        if contribute_favorites {
            first = false;
            qb.push("is_favorite = 1");
        }
        for noun in &pos_nouns {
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
    for noun in &neg_nouns {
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
        },
        negative_terms,
    )
}

/// negative_pass - The `fused` tool (§3.1): removes union ids whose text fields
/// carry a negative keyword (fusion::matches_negative), returned ids are the
/// ones removed by negation.
async fn negative_pass(
    state: &AppState,
    union_ids: Vec<i64>,
    negatives: &[String],
) -> (Vec<i64>, Vec<i64>, Vec<String>) {
    if negatives.is_empty() {
        return (union_ids, vec![], vec![]);
    }

    let kept: Vec<i64> = {
        let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT id, caption, ai_summary, auto_tags, ocr_text, filename FROM photos WHERE is_trash = 0 AND is_locked = 0 AND id IN (",
        );
        let mut sep = qb.separated(", ");
        for id in &union_ids {
            sep.push_bind(*id);
        }
        qb.push(")");
        let rows = qb
            .build_query_as::<(
                i64,
                Option<String>,
                Option<String>,
                Option<String>,
                Option<String>,
                String,
            )>()
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();
        rows.into_iter()
            .filter(|(_, caption, ai_summary, auto_tags, ocr_text, filename)| {
                !crate::services::fusion::matches_negative(
                    caption.as_deref().unwrap_or(""),
                    ai_summary.as_deref().unwrap_or(""),
                    auto_tags.as_deref().unwrap_or(""),
                    ocr_text.as_deref().unwrap_or(""),
                    filename,
                    negatives,
                )
            })
            .map(|(id, ..)| id)
            .collect()
    };
    let removed: Vec<i64> = union_ids
        .iter()
        .filter(|id| !kept.contains(id))
        .cloned()
        .collect();
    (kept, removed, negatives.to_vec())
}

/// agent_terms - Shared term prep: fused parsing plus the old clean-term
/// stopword trim, applied identically by the probe and the full retrieval.
fn agent_terms(query: &str) -> (Vec<String>, Vec<String>) {
    let (parsed_positive, negative) = crate::services::fusion::parse_terms(query);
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
    // is reproduced centrally at the final row fetch.
    let pinned_favorite = query_lower.contains("favorite") || query_lower.contains("starred");

    let (mut positives, mut negatives) = agent_terms(query);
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
    let (content_outcome, content_negatives): (ToolOutcome, Vec<String>) = content;
    negatives.extend(content_negatives);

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

    // fused tool: subtract text-field negatives over the union.
    let (kept, removed, applied) = negative_pass(state, union, &negatives).await;
    matched_by.retain(|id, _| kept.contains(id));
    let applied_negatives = applied.clone();
    outcomes.push(ToolOutcome {
        tool: "fused",
        ids: removed,
        degraded: false,
        skipped: if negatives.is_empty() {
            Some("no negative terms".to_string())
        } else {
            None
        },
    });

    // Fetch full rows once with the list projection, hard predicates intact.
    let mut photos: Vec<Photo> = Vec::new();
    if !kept.is_empty() {
        let mut qb = QueryBuilder::<sqlx::Sqlite>::new(&format!(
            "SELECT {} FROM photos WHERE is_trash = 0 AND is_locked = 0",
            PHOTO_LIST_COLUMNS
        ));
        if pinned_favorite {
            qb.push(" AND is_favorite = 1");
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
            let status = if o.skipped.is_some() {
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
        // k-NN (≤128) within the session's library — the universe is computed
        // BEFORE any ranking below floor thresholds. `filtered_knn` seeds
        // centroid-mode, so its own hard predicates keep D7 intact.
        let widened: Vec<i64> =
            crate::services::agent_search::filtered_knn(&state.db, None, &focus.seed_ids, 128)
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
