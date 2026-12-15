use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use uuid::Uuid;

use crate::db::DbPool;

/// Cosine similarity threshold to consider two faces the same identity (ArcFace 512-d).
pub const FACE_MATCH_THRESHOLD: f32 = 0.45;
/// Lower threshold for ambiguous/uncertain matches to be placed in human triage queue.
pub const FACE_UNCERTAIN_MATCH_THRESHOLD: f32 = 0.33;
/// Minimum detection confidence for an unmatched face to mint a person
/// identity entirely on its own. Unmatched weak detections (fruit bunches,
/// outlets, shadows) stay unassigned and are re-evaluated on every clustering
/// run instead of immediately becoming a junk person in the People tab. Junk
/// that survives the geometric filter scores 0.6–0.8 — a banana bunch was
/// observed at ~0.8 — so the singleton bar sits above that band. Weaker real
/// subjects still get minted through corroboration (see
/// MIN_CORROBORATING_PHOTOS), so nothing real is lost, just delayed until it
/// is seen again.
pub const PERSON_SEED_MIN_CONFIDENCE: f32 = 0.85;

/// Distinct photos an unmatched face must appear in — corroborated by a
/// mutually-matching detection — to mint a person identity regardless of
/// individual detection confidence. Cross-photo agreement is what separates a
/// real subject from one-off junk: two crops of the same banana bunch share a
/// photo_id and cannot corroborate each other, while a person photographed
/// twice meets the bar even when every detection is mediocre.
pub const MIN_CORROBORATING_PHOTOS: usize = 2;

/// Key under the `settings` table holding the user-tunable people configuration.
const PEOPLE_CONFIG_KEY: &str = "people_config";

/// User-tunable clustering parameters, persisted in the `settings` table and
/// editable from the People section of the Settings page. Takes effect on the
/// next clustering run (manual scan or scheduled pass).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeopleConfig {
    /// Cosine similarity above which an unassigned face is auto-linked to an
    /// existing person. Lower values group more aggressively (fewer, larger
    /// identities); higher values split identities apart and push more
    /// ambiguous faces into the human triage queue instead.
    #[serde(default = "default_match_threshold")]
    pub match_threshold: f32,
    /// Minimum detection confidence (0.30..=0.95) required for a face to be
    /// considered during clustering.
    #[serde(default = "default_min_face_confidence")]
    pub min_face_confidence: f32,
    /// Minimum bounding-box dimension in pixels (20..=200) for face detection
    /// quality filtering.
    #[serde(default = "default_min_face_size_px")]
    pub min_face_size_px: i32,
    /// How a person's automatic cover portrait is chosen when no manual cover
    /// is set: "most_recent", "highest_confidence", or "sharpest".
    #[serde(default = "default_auto_cover_mode")]
    pub auto_cover_mode: String,
}

fn default_match_threshold() -> f32 {
    FACE_MATCH_THRESHOLD
}

fn default_min_face_confidence() -> f32 {
    0.5
}

fn default_min_face_size_px() -> i32 {
    40
}

fn default_auto_cover_mode() -> String {
    "most_recent".to_string()
}

impl Default for PeopleConfig {
    fn default() -> Self {
        Self {
            match_threshold: FACE_MATCH_THRESHOLD,
            min_face_confidence: 0.5,
            min_face_size_px: 40,
            auto_cover_mode: "most_recent".to_string(),
        }
    }
}

impl PeopleConfig {
    /// Clamps user-provided values into the sane operating band.
    pub fn clamped(mut self) -> Self {
        self.match_threshold = self.match_threshold.clamp(0.2, 0.8);
        self.min_face_confidence = self.min_face_confidence.clamp(0.3, 0.95);
        self.min_face_size_px = self.min_face_size_px.clamp(20, 200);
        if !matches!(
            self.auto_cover_mode.as_str(),
            "most_recent" | "highest_confidence" | "sharpest"
        ) {
            self.auto_cover_mode = "most_recent".to_string();
        }
        self
    }
}

/// load_people_config - Reads the persisted people config, falling back to
/// built-in defaults when absent or malformed.
pub async fn load_people_config(pool: &DbPool) -> PeopleConfig {
    let stored: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(PEOPLE_CONFIG_KEY)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    stored
        .and_then(|json| serde_json::from_str::<PeopleConfig>(&json).ok())
        .unwrap_or_default()
        .clamped()
}

/// save_people_config - Persists the people config (upsert into `settings`).
pub async fn save_people_config(pool: &DbPool, config: &PeopleConfig) -> Result<(), String> {
    let clamped = config.clone().clamped();
    let json = serde_json::to_string(&clamped)
        .map_err(|e| format!("people config serialize failed: {e}"))?;
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(PEOPLE_CONFIG_KEY)
    .bind(json)
    .execute(pool)
    .await
    .map_err(|e| format!("people config write failed: {e}"))?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClusterResult {
    pub people_created: usize,
    pub faces_matched: usize,
    pub pending_created: usize,
}

/// Computes cosine similarity between two 512-d ArcFace vectors.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut norm_a = 0.0f32;
    let mut norm_b = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    if norm_a <= 1e-8 || norm_b <= 1e-8 {
        return 0.0;
    }
    dot / (norm_a.sqrt() * norm_b.sqrt())
}

/// Updates running centroid vector with a new face vector using quality weights.
pub fn update_centroid(current: &mut [f32], current_weight: f32, new_emb: &[f32], new_weight: f32) {
    if current.len() != new_emb.len() || current.is_empty() {
        return;
    }
    let total_weight = current_weight + new_weight;
    if total_weight <= 0.0 {
        return;
    }
    let mut norm_sq = 0.0f32;
    for (c, n) in current.iter_mut().zip(new_emb.iter()) {
        *c = (current_weight * *c + new_weight * *n) / total_weight;
        norm_sq += *c * *c;
    }
    let norm = norm_sq.sqrt();
    if norm > 1e-8 {
        for c in current.iter_mut() {
            *c /= norm;
        }
    }
}

/// Parses a 512-dimensional embedding array from JSON string.
pub fn parse_embedding(json_str: &str) -> Option<Vec<f32>> {
    serde_json::from_str::<Vec<f32>>(json_str)
        .ok()
        .and_then(|v| if v.len() == 512 { Some(v) } else { None })
}

#[derive(sqlx::FromRow)]
struct ExistingPersonRow {
    id: i64,
    face_embedding: Option<String>,
}

#[derive(sqlx::FromRow)]
struct RawFaceRow {
    id: i64,
    photo_id: i64,
    confidence: f64,
    box_json: Option<String>,
    embedding_json: Option<String>,
    photo_ref: Option<String>,
}

struct PersonCluster {
    id: i64,
    centroid: Vec<f32>,
    weight: f32,
    modified: bool,
}

struct UnassignedFace {
    id: i64,
    photo_id: i64,
    confidence: f32,
    box_json: Option<String>,
    embedding: Vec<f32>,
    photo_ref: String,
}

/// Serializes clustering passes so concurrent post-scan triggers never mint
/// duplicate people from the same unassigned face set.
static CLUSTER_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Helper to build a padded face-crop URL when a bounding box is available,
/// falling back to the full photo thumbnail otherwise.
pub fn build_face_crop_url(photo_ref: &str, box_json: Option<&str>) -> String {
    if let Some(raw) = box_json {
        if let Ok(arr) = serde_json::from_str::<[i64; 4]>(raw) {
            if arr[2] > 0 && arr[3] > 0 {
                return format!(
                    "/api/v1/photos/{}/face-crop?box={},{},{},{}",
                    photo_ref, arr[0], arr[1], arr[2], arr[3]
                );
            }
        }
    }
    format!("/api/v1/photos/{}/thumbnail", photo_ref)
}

/// Scans and clusters unassigned faces in the database into people and pending triage.
pub async fn cluster_unassigned_faces(pool: &DbPool) -> Result<ClusterResult, String> {
    let _cluster_guard = CLUSTER_LOCK.lock().await;
    // User-tunable strictness from the Settings page; falls back to the
    // built-in threshold when never customized.
    let config = load_people_config(pool).await;

    // 1. Load existing people who have a valid centroid face_embedding
    let existing_people: Vec<ExistingPersonRow> = sqlx::query_as::<_, ExistingPersonRow>(
        "SELECT id, face_embedding FROM people WHERE face_embedding IS NOT NULL AND face_embedding <> ''"
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("Failed to load existing people: {}", e))?;

    let mut clusters: Vec<PersonCluster> = Vec::with_capacity(existing_people.len());
    for p in existing_people {
        if let Some(ref json_str) = p.face_embedding {
            if let Some(emb) = parse_embedding(json_str) {
                // Get cumulative association count as weight
                let count: i64 =
                    sqlx::query_scalar("SELECT COUNT(*) FROM photo_people WHERE person_id = ?")
                        .bind(p.id)
                        .fetch_one(pool)
                        .await
                        .unwrap_or(1);

                clusters.push(PersonCluster {
                    id: p.id,
                    centroid: emb,
                    weight: count.max(1) as f32,
                    modified: false,
                });
            }
        }
    }

    // 2. Fetch unassigned faces (where person_id IS NULL)
    let raw_faces: Vec<RawFaceRow> = sqlx::query_as::<_, RawFaceRow>(
        r#"
        SELECT f.id, f.photo_id, f.confidence, f.box_json, f.embedding_json,
               COALESCE(ph.uuid, CAST(ph.id AS TEXT)) AS photo_ref
        FROM faces f
        JOIN photos ph ON ph.id = f.photo_id
        WHERE f.person_id IS NULL
          AND f.rejected = 0
          AND f.embedding_json IS NOT NULL
          AND f.embedding_json <> ''
        ORDER BY f.confidence DESC, f.id ASC
        "#,
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("Failed to query unassigned faces: {}", e))?;

    if raw_faces.is_empty() {
        return Ok(ClusterResult {
            people_created: 0,
            faces_matched: 0,
            pending_created: 0,
        });
    }

    let raw_faces_count = raw_faces.len();
    let mut unassigned: Vec<UnassignedFace> = Vec::with_capacity(raw_faces.len());
    for rf in raw_faces {
        if (rf.confidence as f32) < config.min_face_confidence {
            continue;
        }
        if let Some(ref emb_json) = rf.embedding_json {
            if let Some(embedding) = parse_embedding(emb_json) {
                unassigned.push(UnassignedFace {
                    id: rf.id,
                    photo_id: rf.photo_id,
                    confidence: rf.confidence as f32,
                    box_json: rf.box_json,
                    embedding,
                    photo_ref: rf.photo_ref.unwrap_or_else(|| rf.photo_id.to_string()),
                });
            }
        }
    }

    info!(
        "[FaceClustering] Query returned {} raw faces, successfully parsed {} embeddings",
        raw_faces_count,
        unassigned.len()
    );

    let mut people_created = 0usize;
    let mut faces_matched = 0usize;
    let mut pending_created = 0usize;
    // Faces that matched no existing cluster — held for the corroboration
    // pass instead of minting a person on the spot.
    let mut orphans: Vec<UnassignedFace> = Vec::new();

    // Track next person count for naming (e.g., Person 1, Person 2, ...)
    let mut total_people_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM people")
        .fetch_one(pool)
        .await
        .unwrap_or(0);

    for face in unassigned {
        let mut best_sim = -1.0f32;
        let mut best_idx = None;

        for (idx, cluster) in clusters.iter().enumerate() {
            let sim = cosine_similarity(&face.embedding, &cluster.centroid);
            if sim > best_sim {
                best_sim = sim;
                best_idx = Some(idx);
            }
        }

        if let Some(idx) = best_idx {
            if best_sim >= config.match_threshold {
                // High confidence match -> Auto-link to existing person
                let target_person_id = clusters[idx].id;
                let conf = (best_sim * 100.0).round() / 100.0;

                // Update centroid with quality weight
                let curr_weight = clusters[idx].weight;
                update_centroid(
                    &mut clusters[idx].centroid,
                    curr_weight,
                    &face.embedding,
                    face.confidence.max(0.5),
                );
                clusters[idx].weight += face.confidence.max(0.5);
                clusters[idx].modified = true;

                // Insert photo_people association
                sqlx::query(&crate::db::insert_ignore(
                    "INSERT OR IGNORE INTO photo_people (photo_id, person_id, confidence, face_box_json) VALUES (?, ?, ?, ?)"
                ))
                .bind(face.photo_id)
                .bind(target_person_id)
                .bind(conf)
                .bind(&face.box_json)
                .execute(pool)
                .await
                .ok();

                // Mark face as assigned
                sqlx::query("UPDATE faces SET person_id = ? WHERE id = ?")
                    .bind(target_person_id)
                    .bind(face.id)
                    .execute(pool)
                    .await
                    .ok();

                faces_matched += 1;
                continue;
            } else if best_sim >= FACE_UNCERTAIN_MATCH_THRESHOLD {
                // Ambiguous match -> Queue in pending_faces for human triage
                let target_person_id = clusters[idx].id;
                let score = ((best_sim * 100.0) * 10.0).round() / 10.0;

                // Check if this photo is already linked to this person or already queued for triage
                let already_linked: Option<i64> = sqlx::query_scalar(
                    "SELECT 1 FROM photo_people WHERE photo_id = ? AND person_id = ?",
                )
                .bind(face.photo_id)
                .bind(target_person_id)
                .fetch_optional(pool)
                .await
                .unwrap_or(None);

                let already_pending: Option<i64> = if already_linked.is_none() {
                    sqlx::query_scalar(
                        "SELECT 1 FROM pending_faces WHERE photo_id = ? AND person_id = ?",
                    )
                    .bind(face.photo_id)
                    .bind(target_person_id)
                    .fetch_optional(pool)
                    .await
                    .unwrap_or(None)
                } else {
                    None
                };

                if already_linked.is_none() && already_pending.is_none() {
                    let emb_json = serde_json::to_string(&face.embedding).unwrap_or_default();
                    sqlx::query(
                        "INSERT INTO pending_faces (photo_id, person_id, face_embedding, match_score) VALUES (?, ?, ?, ?)"
                    )
                    .bind(face.photo_id)
                    .bind(target_person_id)
                    .bind(emb_json)
                    .bind(score)
                    .execute(pool)
                    .await
                    .ok();

                    pending_created += 1;
                }
                continue;
            }
        }

        // Below uncertain threshold: matched nobody. Held for the
        // corroboration pass below — a single marginal detection must not
        // mint an identity; faces stay unassigned (person_id NULL) and are
        // re-clustered on every run until they match someone or enough
        // cross-photo evidence accumulates.
        orphans.push(face);
    }

    // Corroboration pass. Orphans are grouped among themselves: the same
    // subject detected in MIN_CORROBORATING_PHOTOS distinct photos is a person
    // even when every individual detection is weak, while a face standing
    // alone must clear PERSON_SEED_MIN_CONFIDENCE to mint anything. Faces are
    // visited in confidence order (the source query sorts DESC), so each
    // group's centroid starts from its strongest member.
    struct OrphanGroup {
        members: Vec<UnassignedFace>,
        centroid: Vec<f32>,
        weight: f32,
    }

    let mut groups: Vec<OrphanGroup> = Vec::new();
    for face in orphans {
        let mut best: Option<(usize, f32)> = None;
        for (idx, group) in groups.iter().enumerate() {
            let sim = cosine_similarity(&face.embedding, &group.centroid);
            if sim >= config.match_threshold && best.is_none_or(|(_, best_sim)| sim > best_sim) {
                best = Some((idx, sim));
            }
        }
        match best {
            Some((idx, _)) => {
                let group = &mut groups[idx];
                update_centroid(
                    &mut group.centroid,
                    group.weight,
                    &face.embedding,
                    face.confidence.max(0.5),
                );
                group.weight += face.confidence.max(0.5);
                group.members.push(face);
            }
            None => groups.push(OrphanGroup {
                centroid: face.embedding.clone(),
                weight: face.confidence.max(1.0),
                members: vec![face],
            }),
        }
    }

    for group in groups {
        let distinct_photos = group
            .members
            .iter()
            .map(|m| m.photo_id)
            .collect::<HashSet<_>>()
            .len();
        let max_confidence = group
            .members
            .iter()
            .fold(0.0f32, |acc, m| acc.max(m.confidence));
        if distinct_photos < MIN_CORROBORATING_PHOTOS && max_confidence < PERSON_SEED_MIN_CONFIDENCE
        {
            // One-off and not strong enough to stand alone: stays unassigned,
            // re-evaluated on every clustering run.
            continue;
        }

        let cover = group
            .members
            .iter()
            .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
            .expect("orphan group always has at least one member");

        total_people_count += 1;
        let person_name = format!("Person {}", total_people_count);
        let person_uuid = Uuid::new_v4().to_string();
        let cover_thumb = build_face_crop_url(&cover.photo_ref, cover.box_json.as_deref());
        let emb_json = serde_json::to_string(&group.centroid).unwrap_or_default();

        let insert_res = sqlx::query(
            "INSERT INTO people (uuid, name, cover_face_thumbnail, face_embedding) VALUES (?, ?, ?, ?)"
        )
        .bind(&person_uuid)
        .bind(&person_name)
        .bind(&cover_thumb)
        .bind(&emb_json)
        .execute(pool)
        .await;

        match insert_res {
            Ok(res) => {
                let new_person_id = crate::db::last_insert_id(&res);

                for member in &group.members {
                    // Link photo to new person
                    if let Err(e) = sqlx::query(&crate::db::insert_ignore(
                        "INSERT OR IGNORE INTO photo_people (photo_id, person_id, confidence, face_box_json) VALUES (?, ?, ?, ?)"
                    ))
                    .bind(member.photo_id)
                    .bind(new_person_id)
                    .bind(member.confidence)
                    .bind(&member.box_json)
                    .execute(pool)
                    .await
                    {
                        warn!("[FaceClustering] INSERT photo_people failed: {}", e);
                    }

                    // Mark face as assigned
                    if let Err(e) = sqlx::query("UPDATE faces SET person_id = ? WHERE id = ?")
                        .bind(new_person_id)
                        .bind(member.id)
                        .execute(pool)
                        .await
                    {
                        warn!("[FaceClustering] UPDATE faces failed: {}", e);
                    }
                }

                people_created += 1;
            }
            Err(e) => {
                warn!("[FaceClustering] INSERT person failed: {}", e);
            }
        }
    }

    // 3. Persist modified centroid vectors for updated people
    for cluster in clusters {
        if cluster.modified {
            if let Ok(emb_json) = serde_json::to_string(&cluster.centroid) {
                sqlx::query("UPDATE people SET face_embedding = ? WHERE id = ?")
                    .bind(emb_json)
                    .bind(cluster.id)
                    .execute(pool)
                    .await
                    .ok();
            }
        }
    }

    info!(
        "[FaceClustering] Completed clustering: {} people created, {} faces matched, {} pending triage",
        people_created, faces_matched, pending_created
    );

    Ok(ClusterResult {
        people_created,
        faces_matched,
        pending_created,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cosine_similarity() {
        let mut a = vec![0.0f32; 512];
        let mut b = vec![0.0f32; 512];
        a[0] = 1.0;
        b[0] = 1.0;
        assert!((cosine_similarity(&a, &b) - 1.0).abs() < 1e-5);

        b[0] = 0.0;
        b[1] = 1.0;
        assert!(cosine_similarity(&a, &b).abs() < 1e-5);
    }

    #[test]
    fn test_update_centroid() {
        let mut centroid = vec![0.0f32; 512];
        let mut new_face = vec![0.0f32; 512];
        centroid[0] = 1.0;
        new_face[1] = 1.0;

        update_centroid(&mut centroid, 1.0, &new_face, 1.0);
        assert!((centroid[0] - centroid[1]).abs() < 1e-5);
        let norm = (centroid[0] * centroid[0] + centroid[1] * centroid[1]).sqrt();
        assert!((norm - 1.0).abs() < 1e-5);
    }
}
