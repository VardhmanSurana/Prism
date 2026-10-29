//! Graph expansion endpoint (media-graph M2, docs/spec/media-graph.md §3.5).
//!
//! `POST /api/v1/agent/graph/expand`: the frontend hands the backend a cluster
//! (seeds only, D3) and the backend widens it deterministically — hubs, similar
//! edges, structural and semantic negation, then the legibility pack. Gated by
//! the outer `GATED_PREFIXES` (`/api/v1`); no nested `.layer()` (AGENTS.md auth
//! gotcha). Nothing here mutates database state, so every error path (400 /
//! 404 / 413) leaves the session untouched.

use axum::{extract::State, http::StatusCode, response::Json};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::QueryBuilder;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::models::{Photo, PHOTO_LIST_COLUMNS};
use crate::services::agent_search::{dot_product_simd, fetch_blobs, filtered_knn, SearchTools};
use crate::services::cluster::{hubs_for_ids, photo_node_id};
use crate::AppState;

/// UNIVERSE_CAP — the hard legibility cap on the expansion universe (spec
/// §3.5 step 1: reject larger with 413; the request must be narrowed first,
/// "add a filter — filter before expand").
const UNIVERSE_CAP: usize = 4_000;

/// MAX_NODES_DEFAULT / bounds (spec §3.5 step 6: default 180, hard range
/// 40–400, clamped — a caller cannot push the response over 400 nodes).
const MAX_NODES_DEFAULT: usize = 180;
const MAX_NODES_MIN: usize = 40;
const MAX_NODES_MAX: usize = 400;

/// Attribute filters (§3.5 request): negated content types, favorite flag,
/// and an inclusive date window on `date_taken` (`["2024-01-01","2025-12-31"]`).
#[derive(Deserialize, Default, Debug, Clone)]
pub struct AttributeFilter {
    /// Attribute negations, SQL-side: `content_type NOT IN (…)` — applied to
    /// the whole universe, seeds included, BEFORE any k-NN call (§8 test:
    /// filter before expand).
    #[serde(default)]
    pub content_type_not: Vec<String>,
    #[serde(default)]
    pub is_favorite: Option<bool>,
    /// `[start, end]` inclusive on `substr(date_taken, 1, 10)`.
    #[serde(default)]
    pub date_range: Vec<String>,
}

impl AttributeFilter {
    fn has_any(&self) -> bool {
        !self.content_type_not.is_empty()
            || self.is_favorite.is_some()
            || !self.date_range.is_empty()
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct ExpansionCluster {
    pub id: String,
    /// Contract field (§3.5 `cluster.label`); the backend re-derives labels,
    /// so it rides along un-read — kept for request-contract completeness.
    #[allow(dead_code)]
    #[serde(default)]
    pub label: String,
    pub seed_ids: Vec<i64>,
}

/// §3.5 request body. `session_id` is a documented addition beyond the §3.5
/// shape: with it, the §6 404 path ("unknown cluster in the session's current
/// graph context") becomes reachable; without it the request is stateless and
/// always 404-free.
#[derive(Deserialize, Debug)]
pub struct ExpansionRequest {
    pub cluster: ExpansionCluster,
    /// Contract field (§3.5 `active`); cluster promotion is client state.
    #[allow(dead_code)]
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub exclude_subtree: Vec<String>,
    #[serde(default)]
    pub negated_concepts: Vec<String>,
    #[serde(default)]
    pub attribute_filter: AttributeFilter,
    pub max_nodes: Option<usize>,
    #[serde(default)]
    pub session_id: Option<String>,
}

/// push_attr_clauses - The shared attribute SQL of the universe query: every
/// clause is AND-ed twice — inside the widening branch (what the filter can
/// add) and on the outer query (what every row — seeds included — must pass).
/// `substr(date_taken,1,10)` comparisons keep the ISO text date semantics
/// locale-free.
fn push_attr_clauses(qb: &mut QueryBuilder<'_, sqlx::Sqlite>, filter: &AttributeFilter) {
    if !filter.content_type_not.is_empty() {
        qb.push(" AND content_type NOT IN (");
        let mut sep = qb.separated(", ");
        for ct in &filter.content_type_not {
            sep.push_bind(ct.clone());
        }
        qb.push(")");
    }
    if filter.is_favorite == Some(true) {
        qb.push(" AND is_favorite = 1");
    }
    if filter.date_range.len() >= 2 {
        qb.push(" AND substr(date_taken, 1, 10) >= ");
        qb.push_bind(filter.date_range[0].clone());
        qb.push(" AND substr(date_taken, 1, 10) <= ");
        qb.push_bind(filter.date_range[1].clone());
    }
}

/// build_universe - §3.5 step 1: `U = (seed ids ∪ filter-matched rows) ∩ hard
/// predicates (is_trash = 0, is_locked = 0) ∩ attribute filters`, ascending.
/// No-predicate requests widen nothing (U = surviving seeds); the widened
/// branch is bounded by `UNIVERSE_CAP + 1` so the 413 check never scans an
/// unbounded library. Fully read-only: no state mutated on any path.
async fn build_universe(
    db: &sqlx::SqlitePool,
    req: &ExpansionRequest,
) -> Result<Vec<i64>, (StatusCode, String)> {
    let mut seeds = req.cluster.seed_ids.clone();
    seeds.sort_unstable();
    seeds.dedup();

    let filter = &req.attribute_filter;
    let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT id FROM photos WHERE is_trash = 0 AND is_locked = 0 AND (id IN (",
    );
    {
        let mut sep = qb.separated(", ");
        for id in &seeds {
            sep.push_bind(*id);
        }
    }
    qb.push(")");
    // Widening branch (§3.5 step 1): "seed_ids widened by attribute filter
    // SQL". With no predicates this branch is the tautology — the whole
    // hard-predicate library up to the LIMIT — which is exactly the shape the
    // 413 guard exists for: an unfiltered expand of a 4 000+ photo library
    // answers 413 "add a filter — filter before expand".
    qb.push(" OR (1=1");
    if filter.has_any() {
        push_attr_clauses(&mut qb, filter);
    }
    // Close the widening branch, then close the outer parentheses that
    // wrapped `id IN (…) OR (…)` — any clauses pushed after this gate every
    // row of U, seeds included.
    qb.push("))");
    if filter.has_any() {
        // Attribute filters gate every row of U, seeds included (§8: filter
        // before expand — excluded screenshots never reach the k-NN legs).
        push_attr_clauses(&mut qb, filter);
    }
    qb.push(" ORDER BY id ASC LIMIT ");
    qb.push_bind((UNIVERSE_CAP + 1) as i64);

    let ids: Vec<i64> = qb
        .build_query_as::<(i64,)>()
        .fetch_all(db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(id,)| id)
        .collect();
    Ok(ids)
}

/// edge_kind - Photo→hub incidence vocabulary (§3.5):
/// person = `depicts`, event = `part_of`, place = `belong_to`.
fn edge_kind(hub_id: &str) -> Option<&'static str> {
    if hub_id.starts_with("person:") {
        Some("depicts")
    } else if hub_id.starts_with("event:") {
        Some("part_of")
    } else if hub_id.starts_with("place:") {
        Some("belong_to")
    } else {
        None
    }
}

/// expand - The §3.5 pipeline, steps 1–8, as pure DB reads + an in-memory
/// assembly. Determinism: ids visited ascending everywhere, every sort key is
/// (count/sim desc, id asc), no clock, no RNG, no LLM, no layout coordinates
/// anywhere (place hubs may carry geographic `coordinates` as the one
/// spec-blessed exception).
pub async fn expand(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ExpansionRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    // ── 1. Parse + validate (errors mutate nothing, §6). ──
    if payload.cluster.seed_ids.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "cluster.seed_ids is empty — nothing to expand".to_string(),
        ));
    }
    let max_nodes = payload
        .max_nodes
        .unwrap_or(MAX_NODES_DEFAULT)
        .clamp(MAX_NODES_MIN, MAX_NODES_MAX);

    // Documented §3.5 addition (session_id): the 404 path of §6 needs stored
    // context to verify against. Only the latest graph row is consulted.
    if let Some(session_id) = &payload.session_id {
        let stored = sqlx::query_scalar::<_, Option<String>>(
            "SELECT graph_context_json FROM agent_messages \
             WHERE session_id = ? AND graph_context_json IS NOT NULL ORDER BY id DESC LIMIT 1",
        )
        .bind(session_id)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None)
        .flatten();
        if let Some(text) = stored {
            if let Ok(ctx) = serde_json::from_str::<Value>(&text) {
                let known = ctx["clusters"]
                    .as_array()
                    .map(|clusters| {
                        clusters
                            .iter()
                            .any(|c| c["id"].as_str() == Some(payload.cluster.id.as_str()))
                    })
                    .unwrap_or(false);
                if !known {
                    return Err((
                        StatusCode::NOT_FOUND,
                        format!(
                            "unknown cluster '{}' in the session's graph context",
                            payload.cluster.id
                        ),
                    ));
                }
            }
            // Unparseable stored context: decode leniency — proceed (§3.6).
        }
    }

    // ── 2. Universe U: filter before expand. ──
    let universe = build_universe(&state.db, &payload).await?;
    if universe.len() > UNIVERSE_CAP {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            "add a filter — filter before expand".to_string(),
        ));
    }
    let seed_set: BTreeSet<i64> = payload
        .cluster
        .seed_ids
        .iter()
        .copied()
        .filter(|id| universe.binary_search(id).is_ok())
        .collect();
    if seed_set.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "no cluster seeds pass the universe predicates".to_string(),
        ));
    }
    let seeds: Vec<i64> = seed_set.iter().copied().collect();

    // ── 3. Hub formation (people / event id + window / place) over the whole
    // universe U (§3.5 step 2) — seeds are only the entry point. ──
    let mut hubs = hubs_for_ids(&state, &universe).await;

    // ── 4. Similarity edges: one `filtered_knn` call per seed, k =
    // min(8, max_nodes/len(seeds)); sims averaged then re-ranked when the
    // cluster carries more than one seed (§3.5 step 3). Seeds never score
    // against themselves — derivation (§3.3) already owns those edges.
    let per_seed_k = (max_nodes / seeds.len()).clamp(1, 8);
    let seed_blobs = fetch_blobs(&state.db, &seeds).await;
    let mut sum: BTreeMap<i64, (f32, usize)> = BTreeMap::new();
    let mut best_source: BTreeMap<i64, (i64, f32)> = BTreeMap::new();
    for (seed_id, blob) in &seed_blobs {
        let results = filtered_knn(&state.db, Some(blob), &universe, per_seed_k).await;
        for (target, sim) in results {
            if seed_set.contains(&target) {
                continue;
            }
            let entry = sum.entry(target).or_insert((0.0, 0));
            entry.0 += sim;
            entry.1 += 1;
            let src = best_source.entry(target).or_insert((*seed_id, sim));
            if sim > src.1 || (sim == src.1 && *seed_id < src.0) {
                *src = (*seed_id, sim);
            }
        }
    }
    let mut ranked: Vec<(i64, f32)> = sum
        .into_iter()
        .map(|(target, (s, c))| (target, s / c as f32))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });

    // Centroid of the seeds (the §3.5 step 6 pack order: seeds first, then
    // similarity-to-seed-centroid). Missing blobs skip scoring gracefully.
    let centroid: Option<Vec<f32>> = {
        let blobs: Vec<&Vec<f32>> = seed_blobs.values().collect();
        if blobs.is_empty() {
            None
        } else {
            let len = blobs[0].len();
            if len == 0 || blobs.iter().any(|b| b.len() != len) {
                None
            } else {
                let mut acc = vec![0.0f32; len];
                for b in &blobs {
                    for (a, x) in acc.iter_mut().zip(b.iter()) {
                        *a += x;
                    }
                }
                let n = blobs.len() as f32;
                for a in acc.iter_mut() {
                    *a /= n;
                }
                Some(acc)
            }
        }
    };

    // ── 5. Structural negation (§3.5 step 4): drop excluded hubs, their
    // incident edges, then photos whose only remaining connection was one of
    // them (orphan leaves). Seeds survive: a cluster renders its roots.
    let excluded: BTreeSet<String> = payload.exclude_subtree.iter().cloned().collect();
    hubs.retain(|h| !excluded.contains(&h.hub));
    let connected_via_hub: BTreeSet<i64> = hubs
        .iter()
        .flat_map(|h| h.member_ids.iter().copied())
        .collect();
    let connected_via_sim: BTreeSet<i64> = ranked.iter().map(|(id, _)| *id).collect();
    let mut photo_pool: BTreeSet<i64> = universe
        .iter()
        .copied()
        .filter(|id| {
            seed_set.contains(id)
                || connected_via_hub.contains(id)
                || connected_via_sim.contains(id)
        })
        .collect();

    // ── 6. Semantic negation (§3.5 step 5): subtract each concept's
    // `min(400, universe)` semantic hits from the node set. Without the
    // SigLIP engine this returns empty and is a no-op (honest degradation).
    if !payload.negated_concepts.is_empty() {
        let tools = SearchTools::new(
            state.db.clone(),
            crate::services::siglip::get_engine().ok(),
            crate::services::vector_index::get_vector_index(),
        );
        let cap = 400.min(universe.len());
        for concept in &payload.negated_concepts {
            let trimmed = concept.trim();
            if trimmed.is_empty() {
                continue;
            }
            for (id, _) in tools.semantic_search_with_scores(trimmed, cap, false).await {
                photo_pool.remove(&id);
            }
        }
    }

    // Hubs re-derive their memberships against the surviving pool; empty
    // hubs disappear (a hub nobody depicts is not part of the story).
    for h in &mut hubs {
        h.member_ids.retain(|m| photo_pool.contains(m));
        h.members = h.member_ids.len();
    }
    hubs.retain(|h| !h.member_ids.is_empty());

    // ── 7. Legibility pack (§3.5 step 6). Reserved: hubs with degree ≥ 2
    // always in; then photos seeds-first then similarity-to-centroid; then
    // degree-1 hubs while capacity remains. more_available reports whether
    // any candidate was cut.
    hubs.sort_by(|a, b| b.members.cmp(&a.members).then_with(|| a.hub.cmp(&b.hub)));
    let total_hub_candidates = hubs.len();
    let mut kept_hub_ids: BTreeSet<String> = BTreeSet::new();
    let mut node_count = 0usize;
    for h in hubs.iter().filter(|h| h.members >= 2) {
        if node_count >= max_nodes {
            break;
        }
        kept_hub_ids.insert(h.hub.clone());
        node_count += 1;
    }

    // Photo pack order: seeds (id asc) first, then similarity-to-centroid.
    // With a centroid every pool photo scores; without embeddings the pack
    // degenerates to seeds only (honest: no similarity to rank by).
    let mut pack_candidates: Vec<(i64, Option<f32>)> = seeds
        .iter()
        .map(|id| (*id, Some(1.0))) // seeds first, ahead of any scored photo
        .collect();
    if let Some(centroid) = &centroid {
        let blobs = fetch_blobs(&state.db, &universe).await;
        let mut scored: Vec<(i64, f32)> = blobs
            .iter()
            .filter(|(id, blob)| !seed_set.contains(id) && blob.len() == centroid.len())
            .map(|(id, blob)| (*id, dot_product_simd(centroid, blob)))
            .filter(|(_, sim)| *sim > crate::services::agent_search::KNN_SIM_FLOOR)
            .collect();
        scored.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        pack_candidates.extend(scored.iter().map(|(id, sim)| (*id, Some(*sim))));
    }
    // Hub-connected photos without embeddings (never sim-rankable) still
    // belong to the story: pack them last, id ascending, so the legibility
    // cap is the only thing that can drop them.
    let present: BTreeSet<i64> = pack_candidates.iter().map(|(id, _)| *id).collect();
    for id in photo_pool
        .iter()
        .filter(|id| !present.contains(id) && !seed_set.contains(id))
    {
        pack_candidates.push((*id, None));
    }

    let mut kept_photos: Vec<i64> = Vec::new();
    let mut kept_set: BTreeSet<i64> = BTreeSet::new();
    for (id, _) in &pack_candidates {
        if node_count >= max_nodes {
            break;
        }
        if kept_set.insert(*id) {
            kept_photos.push(*id);
            node_count += 1;
        }
    }
    for h in hubs.iter().filter(|h| h.members < 2) {
        if node_count >= max_nodes {
            break;
        }
        if kept_hub_ids.insert(h.hub.clone()) {
            node_count += 1;
        }
    }
    let photo_candidates_for_more = pack_candidates.len();
    let more_available = photo_candidates_for_more + total_hub_candidates > node_count;

    // Full rows for the kept photos only (≤ max_nodes) — the node payload.
    let mut photo_rows: HashMap<i64, Photo> = HashMap::new();
    if !kept_photos.is_empty() {
        let mut qb = QueryBuilder::<sqlx::Sqlite>::new(&format!(
            "SELECT {} FROM photos WHERE is_trash = 0 AND is_locked = 0 AND id IN (",
            PHOTO_LIST_COLUMNS
        ));
        let mut sep = qb.separated(", ");
        for id in &kept_photos {
            sep.push_bind(*id);
        }
        qb.push(")");
        let rows = qb
            .build_query_as::<Photo>()
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();
        for p in rows {
            photo_rows.insert(p.id, p);
        }
    }

    // ── 8. Assemble §3.5 response. ──
    let kept_hub_list: Vec<&crate::services::cluster::HubSummary> = hubs
        .iter()
        .filter(|h| kept_hub_ids.contains(&h.hub))
        .collect();

    // Photo degrees first: hub incidences + similar-edge incidences among
    // the returned nodes.
    let mut photo_degree: HashMap<i64, usize> = HashMap::new();
    for h in &kept_hub_list {
        for member in &h.member_ids {
            if kept_set.contains(member) {
                *photo_degree.entry(*member).or_insert(0) += 1;
            }
        }
    }
    let mut edges: Vec<Value> = Vec::new();
    for (target, sim) in &ranked {
        if !kept_set.contains(target) {
            continue;
        }
        // Source = the best-scoring seed for this target (per-seed sim, ties
        // by smaller seed id, fixed during aggregation — deterministic).
        let Some((source, _)) = best_source.get(target) else {
            continue;
        };
        if !kept_set.contains(source) {
            continue;
        }
        *photo_degree.entry(*source).or_insert(0) += 1;
        *photo_degree.entry(*target).or_insert(0) += 1;
        edges.push(json!({
            "source": photo_node_id(*source),
            "target": photo_node_id(*target),
            "kind": "similar",
            "sim": (sim * 1000.0).round() / 1000.0,
        }));
    }

    // Hub edges for every photo/hub incidence among the returned nodes.
    let mut hub_summaries: Vec<Value> = Vec::new();
    for h in &kept_hub_list {
        for member in &h.member_ids {
            if !kept_set.contains(member) {
                continue;
            }
            if let Some(kind) = edge_kind(&h.hub) {
                edges.push(json!({
                    "source": photo_node_id(*member),
                    "target": h.hub,
                    "kind": kind,
                }));
            }
        }
        let mut node = json!({
            "id": h.hub,
            "type": h.hub.split(':').next().unwrap_or("place"),
            "label": h.label,
            "degree": h.members,
            "member_count": h.members,
        });
        if h.hub.starts_with("place:") {
            if let (Some(lat), Some(lng)) = (h.lat, h.lng) {
                node["coordinates"] = json!({"lat": lat, "lng": lng});
            }
        }
        hub_summaries.push(node);
    }

    let mut nodes: Vec<Value> = Vec::new();
    for id in &kept_photos {
        let Some(photo) = photo_rows.get(id) else {
            continue;
        };
        nodes.push(json!({
            "id": photo_node_id(*id),
            "type": "photo",
            "photo": photo,
            "thumb_url": photo.url,
            "degree": photo_degree.get(id).copied().unwrap_or(0),
            "is_seed": seed_set.contains(id),
        }));
    }
    nodes.extend(hub_summaries);

    let response = json!({
        "cluster_id": payload.cluster.id,
        "nodes": nodes,
        "edges": edges,
        "hubs": kept_hub_list
            .iter()
            .map(|h| json!({"id": h.hub, "member_count": h.members}))
            .collect::<Vec<_>>(),
        "totals": {
            "photos_in_cluster_universe": universe.len(),
            "nodes_returned": nodes.len(),
            "edges_returned": edges.len(),
        },
        "more_available": more_available,
    });
    Ok(Json(response))
}
