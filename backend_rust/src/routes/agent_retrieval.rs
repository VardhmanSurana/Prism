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

/// like_ids - ids matching the LIKE group, capped and ordered deterministically.
async fn like_ids(state: &AppState, columns: &[&str], terms: &[String], cap: usize) -> Vec<i64> {
    let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT id FROM photos WHERE is_trash = 0 AND is_locked = 0",
    );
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

/// run_metadata - filename / caption / ai_summary / auto_tags (agent.rs:432-445
/// shape, compiled-escaped). Covers the retired `search_captions` entry.
async fn run_metadata(state: &AppState, terms: &[String], cap: usize) -> ToolOutcome {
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
        )
        .await,
        degraded: false,
        skipped: None,
    }
}

/// run_places - location / city / state / country.
async fn run_places(state: &AppState, terms: &[String], cap: usize) -> ToolOutcome {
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
        ids: like_ids(state, &["location", "city", "state", "country"], terms, cap).await,
        degraded: false,
        skipped: None,
    }
}

/// run_people - tries every query token against `people` names, then gathers
/// tagged photos through `photo_people`.
async fn run_people(state: &AppState, terms: &[String], cap: usize) -> ToolOutcome {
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
async fn run_events(state: &AppState, terms: &[String], cap: usize) -> ToolOutcome {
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
    qb.push(") ORDER BY date_taken DESC, id ASC LIMIT ");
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
async fn run_ocr(state: &AppState, terms: &[String], cap: usize) -> ToolOutcome {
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
        qb.push(")) ORDER BY date_taken DESC, id ASC LIMIT ");
        qb.push_bind(cap as i64);
        qb.build_query_scalar::<i64>()
            .fetch_all(&state.db)
            .await
            .unwrap_or_default()
    } else {
        like_ids(state, &["ocr_text"], terms, cap).await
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
    // is_locked semantics: the old inline query pinned favorites whenever the
    // text contained "favorite"/"starred" (agent.rs:450-452). That AND-predicate
    // is reproduced centrally at the final row fetch.
    let pinned_favorite = query_lower.contains("favorite") || query_lower.contains("starred");

    let (positives, mut negatives) = agent_terms(query);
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
        run_semantic(&tools, &positive_query, engine.is_some(), query),
        run_metadata(state, &positives, cap),
        run_places(state, &positives, cap),
        run_people(state, &positives, cap),
        run_events(state, &positives, cap),
        run_ocr(state, &positives, cap),
        run_content(state, query_lower, &positives, cap),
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
    let (content, _) = run_content(state, &query.to_lowercase(), &positives, 5).await;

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
