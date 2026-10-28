//! Fused search core (media-graph M1, docs/spec/media-graph.md §3.1
//! "Fusion extraction"). The scoring / term-parsing / negative-filtering body of
//! `routes/utilities.rs::fused_search` was lifted here verbatim so both the HTTP
//! handler (now a thin `q`/`limit` wrapper) and the agent retrieval path
//! (`routes/agent_retrieval.rs`) can call it without HTTP. Behaviour is pinned
//! by the `fused_search_characterization` test in `tests.rs`.

use serde_json::{json, Value};
use sqlx::QueryBuilder;
use sqlx::SqlitePool;

use crate::services::agent_search::SearchTools;

/// thin wrapper - Cached availability of the FTS5 trigram index (created in
/// `db::create_search_index`). Once false/true is observed it is sticky.
static FTS_AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// fts_available - Answers true when the `photos_fts` trigram table exists,
/// caching the probe exactly like the pre-extraction handler did.
pub async fn fts_available(db: &SqlitePool) -> bool {
    if FTS_AVAILABLE.get().is_none() {
        let exists: i64 = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'photos_fts')",
        )
        .fetch_one(db)
        .await
        .unwrap_or(0);
        let _ = FTS_AVAILABLE.set(exists == 1);
    }
    FTS_AVAILABLE.get().copied().unwrap_or(false)
}

/// parse_terms - Splits a raw query into (positive_tokens, negative_tokens);
/// `-term` tokens become lowercase negatives, everything else stays verbatim.
pub fn parse_terms(raw_query: &str) -> (Vec<String>, Vec<String>) {
    let all_tokens: Vec<&str> = raw_query.split_whitespace().collect();
    let mut positive_terms: Vec<String> = Vec::new();
    let mut negative_terms: Vec<String> = Vec::new();

    for token in all_tokens {
        if let Some(neg) = token.strip_prefix('-') {
            if !neg.is_empty() {
                negative_terms.push(neg.to_lowercase());
            }
        } else {
            positive_terms.push(token.to_string());
        }
    }

    (positive_terms, negative_terms)
}

/// snippet - Builds an excerpt around `term`, or the text head when absent.
/// (Moved verbatim from `utilities.rs::extract_search_snippet`.)
pub fn snippet(text: &str, term: &str) -> String {
    let lower = text.to_lowercase();
    let term_lower = term.to_lowercase();
    if let Some(idx) = lower.find(&term_lower) {
        let start = idx.saturating_sub(25);
        let end = (idx + term.len() + 25).min(text.len());
        let prefix = if start > 0 { "..." } else { "" };
        let suffix = if end < text.len() { "..." } else { "" };
        format!("{}{}{}", prefix, text[start..end].trim(), suffix)
    } else {
        text.chars().take(60).collect()
    }
}

/// matches_negative - Checks whether any photo text field matches one of the
/// negative keywords. (Moved verbatim from the `matches_negative` closure.)
pub fn matches_negative(
    caption: &str,
    ai_summary: &str,
    auto_tags: &str,
    ocr_text: &str,
    filename: &str,
    negative_terms: &[String],
) -> bool {
    for neg in negative_terms {
        if caption.to_lowercase().contains(neg)
            || ai_summary.to_lowercase().contains(neg)
            || auto_tags.to_lowercase().contains(neg)
            || ocr_text.to_lowercase().contains(neg)
            || filename.to_lowercase().contains(neg)
        {
            return true;
        }
    }
    false
}

/// push_term_group - Writes the shared keyword OR-group (one group per term,
/// FTS5-backed via `photos_fts` when available, plain LIKE otherwise) onto the
/// builder. SQL is byte-identical to the pre-extraction handler.
fn push_term_group(qb: &mut QueryBuilder<'_, sqlx::Sqlite>, terms: &[String], use_fts: bool) {
    qb.push(" AND (");
    let mut first_term = true;
    for t in terms {
        if !first_term {
            qb.push(" OR ");
        }
        first_term = false;
        let escaped = format!(
            "%{}%",
            t.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        if use_fts {
            // Trigram-backed: LIKE on an FTS5 trigram table is served from
            // the index instead of scanning every row.
            qb.push("(id IN (SELECT rowid FROM photos_fts WHERE photos_fts.filename LIKE ")
                .push_bind(escaped.clone())
                .push(" ESCAPE '\\' OR photos_fts.caption LIKE ")
                .push_bind(escaped.clone())
                .push(" ESCAPE '\\' OR photos_fts.ai_summary LIKE ")
                .push_bind(escaped.clone())
                .push(" ESCAPE '\\' OR photos_fts.auto_tags LIKE ")
                .push_bind(escaped.clone())
                .push(" ESCAPE '\\' OR photos_fts.ocr_text LIKE ")
                .push_bind(escaped)
                .push(" ESCAPE '\\'))");
        } else {
            qb.push("(ai_summary LIKE ")
                .push_bind(escaped.clone())
                .push(" ESCAPE '\\' OR caption LIKE ")
                .push_bind(escaped.clone())
                .push(" ESCAPE '\\' OR auto_tags LIKE ")
                .push_bind(escaped.clone())
                .push(" ESCAPE '\\' OR ocr_text LIKE ")
                .push_bind(escaped.clone())
                .push(" ESCAPE '\\' OR filename LIKE ")
                .push_bind(escaped)
                .push(" ESCAPE '\\')");
        }
    }
    qb.push(")");
}

type FullPhotoRow = (
    i64,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Builds the matched-photo JSON exactly as the old handler's keyword phase did.
fn keyword_row_json(row: &FullPhotoRow, positive_terms: &[String]) -> Value {
    let ocr_str = row.11.as_deref().unwrap_or("");
    let summary_str = row.9.as_deref().unwrap_or("");
    let caption_str = row.8.as_deref().unwrap_or("");
    let tags_str = row.10.as_deref().unwrap_or("");

    let mut match_reasons = Vec::new();
    for term in positive_terms {
        if !ocr_str.is_empty() && ocr_str.to_lowercase().contains(&term.to_lowercase()) {
            match_reasons.push(json!({
                "type": "ocr",
                "label": "Matched text in image",
                "snippet": snippet(ocr_str, term)
            }));
            break;
        }
        if !summary_str.is_empty() && summary_str.to_lowercase().contains(&term.to_lowercase()) {
            match_reasons.push(json!({
                "type": "text",
                "label": "Matched visual summary",
                "snippet": snippet(summary_str, term)
            }));
            break;
        }
        if !caption_str.is_empty() && caption_str.to_lowercase().contains(&term.to_lowercase()) {
            match_reasons.push(json!({
                "type": "text",
                "label": "Matched caption",
                "snippet": snippet(caption_str, term)
            }));
            break;
        }
        if !tags_str.is_empty() && tags_str.to_lowercase().contains(&term.to_lowercase()) {
            match_reasons.push(json!({
                "type": "tag",
                "label": format!("Matched tag: {}", term)
            }));
            break;
        }
    }

    if match_reasons.is_empty() {
        match_reasons.push(json!({
            "type": "keyword",
            "label": "Matched filename or keyword"
        }));
    }

    json!({
        "id": row.0, "uuid": row.1, "filename": row.2, "path": row.3,
        "date_taken": row.4, "city": row.5, "state": row.6,
        "country": row.7, "caption": row.8, "ai_summary": row.9,
        "match_reasons": match_reasons
    })
}

/// fused - The fused-selection core: semantic matches (SigLIP) followed by a
/// keyword fallback that supplements whatever the semantic phase missed.
/// Term parsing happens before this call: pass `positive_terms`/`negative_terms`
/// (NOT a query string). Positional columns of the keyword rows are
/// `id, uuid, filename, path, date_taken, city, state, country, caption,
/// ai_summary, auto_tags, ocr_text`.
pub async fn fused(
    db: &SqlitePool,
    search_tools: &SearchTools,
    positive_terms: &[String],
    negative_terms: &[String],
    limit: usize,
) -> Vec<Value> {
    let positive_query = positive_terms.join(" ");

    let mut results = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    // 1. Semantic search if positive query exists
    if !positive_query.is_empty() {
        let scored_matches = search_tools
            .semantic_search_with_scores(&positive_query, limit, false)
            .await;

        for (id, score) in scored_matches {
            if let Ok(row) = sqlx::query_as::<_, FullPhotoRow>(
                "SELECT id, uuid, filename, path, date_taken, city, state, country, caption, ai_summary, auto_tags, ocr_text \
                 FROM photos WHERE id = ? AND is_trash = 0 AND is_locked = 0",
            )
            .bind(id)
            .fetch_one(db)
            .await {
                let caption_str = row.8.as_deref().unwrap_or("");
                let summary_str = row.9.as_deref().unwrap_or("");
                let tags_str = row.10.as_deref().unwrap_or("");
                let ocr_str = row.11.as_deref().unwrap_or("");

                // Negative keyword exclusion check
                if matches_negative(caption_str, summary_str, tags_str, ocr_str, &row.2, negative_terms) {
                    continue;
                }

                let mut match_reasons = Vec::new();
                match_reasons.push(json!({
                    "type": "semantic",
                    "label": format!("Matched concept: {}", positive_query),
                    "score": ((score * 100.0).round() / 100.0)
                }));

                for term in positive_terms {
                    if !ocr_str.is_empty() && ocr_str.to_lowercase().contains(&term.to_lowercase()) {
                        match_reasons.push(json!({
                            "type": "ocr",
                            "label": "Matched text in image",
                            "snippet": snippet(ocr_str, term)
                        }));
                        break;
                    }
                }

                seen_ids.insert(row.0);
                results.push(json!({
                    "id": row.0, "uuid": row.1, "filename": row.2, "path": row.3,
                    "date_taken": row.4, "city": row.5, "state": row.6,
                    "country": row.7, "caption": row.8, "ai_summary": row.9,
                    "match_reasons": match_reasons
                }));
            }
        }
    }

    // 2. Keyword fallback / supplement
    if results.len() < limit && !positive_terms.is_empty() {
        let use_fts = fts_available(db).await;
        let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT id, uuid, filename, path, date_taken, city, state, country, caption, ai_summary, auto_tags, ocr_text \
             FROM photos WHERE is_trash = 0 AND is_locked = 0",
        );

        push_term_group(&mut qb, positive_terms, use_fts);

        if !seen_ids.is_empty() {
            qb.push(" AND id NOT IN (");
            let mut sep = qb.separated(", ");
            for id in &seen_ids {
                sep.push_bind(*id);
            }
            qb.push(")");
        }

        qb.push(" ORDER BY date_taken DESC LIMIT ");
        qb.push_bind((limit - results.len()) as i64);

        if let Ok(text_rows) = qb.build_query_as::<FullPhotoRow>().fetch_all(db).await {
            for row in text_rows {
                let caption_str = row.8.as_deref().unwrap_or("");
                let summary_str = row.9.as_deref().unwrap_or("");
                let tags_str = row.10.as_deref().unwrap_or("");
                let ocr_str = row.11.as_deref().unwrap_or("");

                if matches_negative(
                    caption_str,
                    summary_str,
                    tags_str,
                    ocr_str,
                    &row.2,
                    negative_terms,
                ) {
                    continue;
                }

                let row_json = keyword_row_json(&row, positive_terms);
                results.push(row_json);
            }
        }
    }

    results
}

/// keyword_ids - Cheap Like-scan ids used by the router probe (spec §3.2:
/// "fused, limit 5 + semantic 8"): FTS/LIKE matching, negative-term filtered,
/// no semantic work and no match-reason construction.
pub async fn keyword_ids(
    db: &SqlitePool,
    positive_terms: &[String],
    negative_terms: &[String],
    limit: usize,
) -> Vec<i64> {
    if positive_terms.is_empty() {
        return vec![];
    }

    let use_fts = fts_available(db).await;
    let mut qb = QueryBuilder::<sqlx::Sqlite>::new("SELECT id, caption, ai_summary, auto_tags, ocr_text, filename FROM photos WHERE is_trash = 0 AND is_locked = 0");

    push_term_group(&mut qb, positive_terms, use_fts);

    qb.push(" ORDER BY date_taken DESC LIMIT ");
    qb.push_bind(limit as i64);

    let rows = qb
        .build_query_as::<(
            i64,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            String,
        )>()
        .fetch_all(db)
        .await
        .unwrap_or_default();

    rows.into_iter()
        .filter(|(_, caption, ai_summary, auto_tags, ocr_text, filename)| {
            !matches_negative(
                caption.as_deref().unwrap_or(""),
                ai_summary.as_deref().unwrap_or(""),
                auto_tags.as_deref().unwrap_or(""),
                ocr_text.as_deref().unwrap_or(""),
                filename,
                negative_terms,
            )
        })
        .map(|(id, ..)| id)
        .collect()
}
