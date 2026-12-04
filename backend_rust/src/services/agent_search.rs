use crate::services::siglip::SiglipEngine;
use crate::services::vector_index::VectorIndex;
use rayon::prelude::*;
use sqlx::{Row, SqlitePool};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Encodes an f32 slice into raw little-endian bytes.
#[allow(dead_code)]
pub fn encode_f32_slice_to_blob(floats: &[f32]) -> Vec<u8> {
    floats.iter().flat_map(|f| f.to_le_bytes()).collect()
}

/// Decodes raw little-endian bytes into a Vec<f32>.
pub fn decode_blob_to_f32_vec(blob: &[u8]) -> Vec<f32> {
    blob.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// Computes the dot product of two f32 slices using compiler auto-vectorized SIMD instructions.
#[inline]
pub fn dot_product_simd(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

/// Computes the dot product between a query vector and a raw binary embedding blob.
/// If the blob is 4-byte aligned and matches query length, it avoids all heap allocation
/// by directly casting to &[f32]. Otherwise, it decodes 4-byte chunks in-place.
#[inline]
pub fn dot_product_blob(query: &[f32], blob: &[u8]) -> Option<f32> {
    if blob.len() != query.len() * 4 {
        return None;
    }

    // If 4-byte aligned on little-endian architecture, we can view &[u8] as &[f32] directly without allocation
    if (blob.as_ptr() as usize) % std::mem::align_of::<f32>() == 0 {
        let floats: &[f32] =
            unsafe { std::slice::from_raw_parts(blob.as_ptr() as *const f32, query.len()) };
        Some(dot_product_simd(query, floats))
    } else {
        let mut sim = 0.0f32;
        for (q, chunk) in query.iter().zip(blob.chunks_exact(4)) {
            let val = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            sim += *q * val;
        }
        Some(sim)
    }
}

struct PhotoCandidate {
    id: i64,
    blob: Option<Vec<u8>>,
    json: Option<String>,
}

impl PhotoCandidate {
    #[inline]
    fn score(&self, query_emb: &[f32]) -> Option<f32> {
        if let Some(blob) = &self.blob {
            if !blob.is_empty() {
                return dot_product_blob(query_emb, blob);
            }
        }
        if let Some(json_str) = &self.json {
            if let Ok(vec) = serde_json::from_str::<Vec<f32>>(json_str) {
                if vec.len() == query_emb.len() {
                    return Some(dot_product_simd(query_emb, &vec));
                }
            }
        }
        None
    }
}

#[derive(Clone)]
pub struct SearchTools {
    db: SqlitePool,
    siglip: Option<Arc<SiglipEngine>>,
    vector_index: Option<Arc<VectorIndex>>,
}

impl SearchTools {
    /// new - Performs new.
    pub fn new(
        db: SqlitePool,
        siglip: Option<Arc<SiglipEngine>>,
        vector_index: Option<Arc<VectorIndex>>,
    ) -> Self {
        Self {
            db,
            siglip,
            vector_index,
        }
    }

    /// semantic_search - Performs semantic search returning photo IDs.
    #[allow(dead_code)]
    pub async fn semantic_search(
        &self,
        text_query: &str,
        top_k: usize,
        is_locked: bool,
        _ordered: bool,
    ) -> Vec<i64> {
        self.semantic_search_with_scores(text_query, top_k, is_locked)
            .await
            .into_iter()
            .map(|(pid, _)| pid)
            .collect()
    }

    /// Performs semantic search and returns photo IDs with their similarity scores.
    pub async fn semantic_search_with_scores(
        &self,
        text_query: &str,
        top_k: usize,
        is_locked: bool,
    ) -> Vec<(i64, f32)> {
        if text_query.is_empty() {
            return vec![];
        }

        let engine = match &self.siglip {
            Some(e) => e,
            None => return vec![],
        };

        let query_emb = match engine.embed_text(text_query) {
            Ok(emb) => emb,
            Err(e) => {
                tracing::error!("SigLIP embed_text error: {}", e);
                return vec![];
            }
        };

        if let Some(vi) = &self.vector_index {
            if vi.is_loaded() {
                let results = vi.search(&query_emb, top_k * 2);
                return results
                    .into_iter()
                    .map(|(id, dist)| (id, (1.0 - dist).max(0.0) as f32))
                    .take(top_k)
                    .collect();
            }
        }

        let rows = sqlx::query(
            "SELECT id, embedding_blob, embedding FROM photos WHERE is_trash = 0 AND is_locked = ? AND (embedding_blob IS NOT NULL OR embedding IS NOT NULL)"
        )
        .bind(is_locked)
        .fetch_all(&self.db)
        .await
        .unwrap_or_default();

        let candidates: Vec<PhotoCandidate> = rows
            .into_iter()
            .map(|r| PhotoCandidate {
                id: r.get("id"),
                blob: r.get("embedding_blob"),
                json: r.get("embedding"),
            })
            .collect();

        let mut scored: Vec<(i64, f32)> = candidates
            .par_iter()
            .filter_map(|c| {
                let sim = c.score(&query_emb)?;
                if sim >= 0.15 {
                    Some((c.id, sim))
                } else {
                    None
                }
            })
            .collect();

        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        scored.into_iter().take(top_k).collect()
    }

    #[allow(dead_code)]
    /// similar_image - Performs similar image.
    pub async fn similar_image(
        &self,
        photo_id: i64,
        top_k: usize,
        is_locked: bool,
        _ordered: bool,
    ) -> Vec<i64> {
        let row = sqlx::query(
            "SELECT embedding_blob, embedding FROM photos WHERE id = ? AND is_locked = ? AND is_trash = 0 AND (embedding_blob IS NOT NULL OR embedding IS NOT NULL)"
        )
        .bind(photo_id)
        .bind(is_locked)
        .fetch_optional(&self.db)
        .await
        .unwrap_or_default();

        let Some(r) = row else {
            return vec![];
        };

        let query_blob: Option<Vec<u8>> = r.get("embedding_blob");
        let query_json: Option<String> = r.get("embedding");

        let query_emb = if let Some(blob) = query_blob.filter(|b| !b.is_empty()) {
            decode_blob_to_f32_vec(&blob)
        } else if let Some(json) = query_json {
            serde_json::from_str::<Vec<f32>>(&json).unwrap_or_default()
        } else {
            return vec![];
        };

        if query_emb.is_empty() {
            return vec![];
        }

        // Try HNSW index first
        if let Some(vi) = &self.vector_index {
            if vi.is_loaded() {
                let results = vi.search(&query_emb, top_k * 2);
                return results
                    .into_iter()
                    .filter(|(id, _)| *id != photo_id)
                    .map(|(id, _)| id)
                    .take(top_k)
                    .collect();
            }
        }

        // Fallback to brute-force scan
        let rows = sqlx::query(
            "SELECT id, embedding_blob, embedding FROM photos WHERE is_trash = 0 AND id != ? AND is_locked = ? AND (embedding_blob IS NOT NULL OR embedding IS NOT NULL)"
        )
        .bind(photo_id)
        .bind(is_locked)
        .fetch_all(&self.db)
        .await
        .unwrap_or_default();

        let candidates: Vec<PhotoCandidate> = rows
            .into_iter()
            .map(|r| PhotoCandidate {
                id: r.get("id"),
                blob: r.get("embedding_blob"),
                json: r.get("embedding"),
            })
            .collect();

        let mut scored: Vec<(i64, f32)> = candidates
            .par_iter()
            .filter_map(|c| {
                let sim = c.score(&query_emb)?;
                if sim >= 0.15 {
                    Some((c.id, sim))
                } else {
                    None
                }
            })
            .collect();

        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        scored.into_iter().take(top_k).map(|(pid, _)| pid).collect()
    }
}

/// KNN_SIM_FLOOR — hard cosine cutoff for `filtered_knn` (media-graph M2,
/// spec §3.4): the same numeric floor the brute-force scans above apply
/// (`sim >= 0.15` in `semantic_search_with_scores` / `similar_image`), named
/// so the graph paths cannot silently drift from retrieval scoring.
pub const KNN_SIM_FLOOR: f32 = 0.15;

/// KNN_FETCH_CHUNK — ids per `id IN (…)` round-trip when loading a universe's
/// embedding blobs (spec §3.4: "chunked QueryBuilder in batches of 500";
/// stays far under every SQLite variable limit across builds).
const KNN_FETCH_CHUNK: usize = 500;

/// fetch_blobs - Loads and decodes the `embedding_blob` (M2 §3.4 fetch path)
/// for an id universe, with the D7 hard predicates baked in: `is_trash = 0`,
/// `is_locked = 0` (never a parameter) and `embedding_blob IS NOT NULL`. Both
/// the k-NN scorer and cluster derivation read through this one loader, so
/// they can never disagree about what a photos row says.
pub async fn fetch_blobs(db: &SqlitePool, universe_ids: &[i64]) -> BTreeMap<i64, Vec<f32>> {
    let mut out = BTreeMap::new();
    let mut all = universe_ids.to_vec();
    // Dedupe (a repeated id must not double-count) and sort for deterministic
    // chunking.
    all.sort_unstable();
    all.dedup();
    let mut i = 0;
    while i < all.len() {
        let end = (i + KNN_FETCH_CHUNK).min(all.len());
        let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT id, embedding_blob FROM photos WHERE is_trash = 0 AND is_locked = 0 \
             AND embedding_blob IS NOT NULL AND id IN (",
        );
        let mut sep = qb.separated(", ");
        for id in &all[i..end] {
            sep.push_bind(*id);
        }
        qb.push(")");
        let rows = qb
            .build_query_as::<(i64, Vec<u8>)>()
            .fetch_all(db)
            .await
            .unwrap_or_default();
        for (id, blob) in rows {
            out.insert(id, decode_blob_to_f32_vec(&blob));
        }
        i = end;
    }
    out
}

/// centroid_of - The seed-set query of `filtered_knn` when the caller passes
/// `None`: `dot_product` of each dim over the universe's first min(4, len)
/// blobs, i.e. `similar_image`'s brute-force branch generalized to a set
/// (spec §3.4). The BTreeMap order keeps this deterministic.
fn centroid_of(blobs: &BTreeMap<i64, Vec<f32>>) -> Option<Vec<f32>> {
    let take = blobs.values().take(4).collect::<Vec<_>>();
    if take.is_empty() {
        return None;
    }
    let len = take[0].len();
    if len == 0 {
        return None;
    }
    let mut acc = vec![0.0f32; len];
    for v in &take {
        if v.len() != len {
            return None;
        }
        for (a, x) in acc.iter_mut().zip(v.iter()) {
            *a += *x;
        }
    }
    let n = take.len() as f32;
    for a in acc.iter_mut() {
        *a /= n;
    }
    Some(acc)
}

/// rank_blobs_knn - In-memory brute-force cosine ranking of pre-loaded blobs.
/// Score-first sort (sim desc, id asc), cutoff at KNN_SIM_FLOOR.
pub fn rank_blobs_knn(blobs: &BTreeMap<i64, Vec<f32>>, query: &[f32], k: usize) -> Vec<(i64, f32)> {
    if k == 0 || query.is_empty() {
        return vec![];
    }
    let mut scored: Vec<(i64, f32)> = blobs
        .iter()
        .filter_map(|(id, blob)| {
            // Same scored-path contract as `dot_product_blob`: SigLIP vectors
            // are L2-normalized, so the SIMD dot product IS the cosine; a
            // length mismatch can never score.
            if blob.len() != query.len() {
                return None;
            }
            let score = dot_product_simd(query, blob);
            (score > KNN_SIM_FLOOR).then_some((*id, score))
        })
        .collect();
    // Score-first sort (ties resolved by smaller id, never insertion order).
    scored.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    scored.truncate(k);
    scored
}

/// filtered_knn - Brute-force cosine k-NN restricted to a filtered universe
/// (media-graph M2, spec §3.4 / D5). HNSW cannot express `id IN (universe)`,
/// so `VectorIndex` is deliberately NOT consulted here — and
/// `services/vector_index.rs` stays untouched; global top-k consumers keep
/// their index path.
///
/// `query_or_seed_embedding = None` selects seed-set mode: the query becomes
/// the centroid of the universe's first min(4, len) blobs. Scores use
/// `dot_product_blob` (SigLIP embeddings are L2-normalized, so the dot
/// product IS the cosine), everything below `KNN_SIM_FLOOR` is discarded,
/// and the result is ordered by similarity desc, id asc — fully
/// deterministic, no clock, no RNG.
pub async fn filtered_knn(
    db: &SqlitePool,
    query_or_seed_embedding: Option<&[f32]>,
    universe_ids: &[i64],
    k: usize,
) -> Vec<(i64, f32)> {
    if k == 0 {
        return vec![];
    }
    let blobs = fetch_blobs(db, universe_ids).await;
    if blobs.is_empty() {
        return vec![];
    }

    let query: Vec<f32> = match query_or_seed_embedding {
        Some(q) => q.to_vec(),
        None => match centroid_of(&blobs) {
            Some(c) => c,
            None => return vec![],
        },
    };
    rank_blobs_knn(&blobs, &query, k)
}
