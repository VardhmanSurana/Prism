use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::models::{Person, Photo};
use crate::routes::auth::OptPrincipal;
use crate::services::library_scope::PhotoScope;
use crate::AppState;

/// find_person_by_id_or_uuid - Performs find person by id or uuid.
pub async fn find_person_by_id_or_uuid(
    db: &sqlx::SqlitePool,
    id_or_uuid: &str,
) -> Result<Person, (StatusCode, String)> {
    if let Ok(id) = id_or_uuid.parse::<i64>() {
        if let Ok(Some(person)) = sqlx::query_as::<_, Person>("SELECT * FROM people WHERE id = ?")
            .bind(id)
            .fetch_optional(db)
            .await
        {
            return Ok(person);
        }
    }

    if let Ok(Some(person)) = sqlx::query_as::<_, Person>("SELECT * FROM people WHERE uuid = ?")
        .bind(id_or_uuid)
        .fetch_optional(db)
        .await
    {
        return Ok(person);
    }

    Err((StatusCode::NOT_FOUND, "Person not found".to_string()))
}

/// PersonSummary - A person row enriched with live photo statistics.
#[derive(Debug, serde::Serialize, sqlx::FromRow)]
pub struct PersonSummary {
    pub id: i64,
    pub uuid: Option<String>,
    pub name: String,
    pub cover_face_thumbnail: Option<String>,
    pub photo_count: i64,
    pub video_count: i64,
    pub first_year: Option<String>,
    pub last_year: Option<String>,
    pub primary_location: Option<String>,
}

/// list_people - Lists people with computed asset counts, date span and location.
pub async fn list_people(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
) -> Result<Json<Vec<Value>>, (StatusCode, String)> {
    let start_time = std::time::Instant::now();
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;
    let owner_pred = scope.sql_filter_for("ph").unwrap_or_default();
    let config = crate::services::face_clustering::load_people_config(&state.db).await;
    let cover_order_clause = match config.auto_cover_mode.as_str() {
        "highest_confidence" => {
            "pp2.confidence DESC NULLS LAST, ph.date_taken DESC NULLS LAST, ph.id DESC"
        }
        "sharpest" => "COALESCE(ph.blur_score, 0) DESC, pp2.confidence DESC NULLS LAST, ph.id DESC",
        _ => "ph.date_taken DESC NULLS LAST, ph.id DESC",
    };
    let query_sql = format!(
        r#"
        SELECT
            p.id,
            p.uuid,
            p.name,
            COALESCE(
                NULLIF(
                    CASE
                        WHEN p.cover_face_thumbnail {like} '%/thumbnail' THEN NULL
                        ELSE p.cover_face_thumbnail
                    END,
                    ''
                ),
                (
                    SELECT
                        CASE
                            WHEN COALESCE(
                                NULLIF(pp2.face_box_json, ''),
                                (SELECT f.box_json FROM faces f WHERE f.photo_id = ph.id AND f.person_id = p.id AND f.rejected = 0 ORDER BY f.confidence DESC LIMIT 1)
                            ) IS NOT NULL
                            THEN '/api/v1/photos/' || COALESCE(NULLIF(ph.uuid, ''), CAST(ph.id AS TEXT)) || '/face-crop?box=' ||
                                REPLACE(REPLACE(REPLACE(
                                    COALESCE(
                                        NULLIF(pp2.face_box_json, ''),
                                        (SELECT f.box_json FROM faces f WHERE f.photo_id = ph.id AND f.person_id = p.id AND f.rejected = 0 ORDER BY f.confidence DESC LIMIT 1)
                                    ),
                                    '[', ''), ']', ''), ' ', '')
                            ELSE '/api/v1/photos/' || COALESCE(NULLIF(ph.uuid, ''), CAST(ph.id AS TEXT)) || '/thumbnail'
                        END
                    FROM photo_people pp2
                    JOIN photos ph ON ph.id = pp2.photo_id
                    WHERE pp2.person_id = p.id AND ph.is_trash = 0{owner_pred}
                    ORDER BY {cover_order_clause}
                    LIMIT 1
                )
            ) AS cover_face_thumbnail,
            (
                SELECT COUNT(*) FROM photo_people pp
                JOIN photos ph ON ph.id = pp.photo_id
                WHERE pp.person_id = p.id AND ph.is_trash = 0
                  AND ph.mime_type NOT {like} 'video/%'{owner_pred}
            ) AS photo_count,
            (
                SELECT COUNT(*) FROM photo_people pp
                JOIN photos ph ON ph.id = pp.photo_id
                WHERE pp.person_id = p.id AND ph.is_trash = 0
                  AND ph.mime_type {like} 'video/%'{owner_pred}
            ) AS video_count,
            (
                SELECT MIN(strftime('%Y', ph.date_taken)) FROM photo_people pp
                JOIN photos ph ON ph.id = pp.photo_id
                WHERE pp.person_id = p.id AND ph.date_taken IS NOT NULL{owner_pred}
            ) AS first_year,
            (
                SELECT MAX(strftime('%Y', ph.date_taken)) FROM photo_people pp
                JOIN photos ph ON ph.id = pp.photo_id
                WHERE pp.person_id = p.id AND ph.date_taken IS NOT NULL{owner_pred}
            ) AS last_year,
            (
                SELECT ph.city FROM photo_people pp
                JOIN photos ph ON ph.id = pp.photo_id
                WHERE pp.person_id = p.id AND ph.city IS NOT NULL AND ph.city <> ''{owner_pred}
                GROUP BY ph.city
                ORDER BY COUNT(*) DESC
                LIMIT 1
            ) AS primary_location
        FROM people p
        ORDER BY photo_count DESC, p.name ASC
        "#,
        like = crate::db::like(),
        owner_pred = owner_pred
    );
    let mut query = sqlx::query_as::<_, PersonSummary>(&query_sql);
    if let Some(uid) = scope.owner_filter {
        for _ in 0..6 {
            query = query.bind(uid);
        }
    }
    let people = query
        .fetch_all(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let payload: Vec<Value> = people
        .iter()
        .filter(|p| !scope.is_filtered() || p.photo_count > 0 || p.video_count > 0)
        .map(|p| {
            let years_span = match (&p.first_year, &p.last_year) {
                (Some(first), Some(last)) if first == last => Some(first.clone()),
                (Some(first), Some(last)) => Some(format!("{} – {}", first, last)),
                _ => None,
            };
            json!({
                "id": p.id,
                "uuid": p.uuid,
                "name": p.name,
                "cover_face_thumbnail": p.cover_face_thumbnail,
                "photo_count": p.photo_count,
                "video_count": p.video_count,
                "years_span": years_span,
                "primary_location": p.primary_location,
            })
        })
        .collect();

    let duration_ms = start_time.elapsed().as_secs_f64() * 1000.0;
    let meta = json!({
        "model_name": "CenterFace + DBSCAN",
        "people_count": payload.len()
    })
    .to_string();

    let _ = state
        .telemetry
        .log_event(
            "backend",
            None,
            "face_clustering",
            Some("people"),
            Some("list"),
            Some(&meta),
            Some("ok"),
            Some(duration_ms),
        )
        .await;

    Ok(Json(payload))
}

/// get_person_photos - Retrieves get person photos.
pub async fn get_person_photos(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    OptPrincipal(principal): OptPrincipal,
) -> Result<Json<Value>, (StatusCode, String)> {
    let person = find_person_by_id_or_uuid(&state.db, &id).await?;
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;

    let photos = if let Some(uid) = scope.owner_filter {
        sqlx::query_as::<_, Photo>(
            r#"
            SELECT p.* FROM photos p
            JOIN photo_people pp ON p.id = pp.photo_id
            WHERE pp.person_id = ? AND p.is_trash = 0
              AND (p.owner_id IS NULL OR p.owner_id = ?)
            ORDER BY p.date DESC, p.id DESC
            "#,
        )
        .bind(person.id)
        .bind(uid)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
    } else {
        sqlx::query_as::<_, Photo>(
            r#"
            SELECT p.* FROM photos p
            JOIN photo_people pp ON p.id = pp.photo_id
            WHERE pp.person_id = ? AND p.is_trash = 0
            ORDER BY p.date DESC, p.id DESC
            "#,
        )
        .bind(person.id)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
    };

    Ok(Json(json!({
        "person": person,
        "photos": photos
    })))
}

#[derive(Deserialize)]
pub struct RenamePersonRequest {
    pub name: String,
}

/// rename_person - Performs rename person.
pub async fn rename_person(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<RenamePersonRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let person = find_person_by_id_or_uuid(&state.db, &id).await?;
    let new_name = payload.name.trim().to_string();

    sqlx::query("UPDATE people SET name = ? WHERE id = ?")
        .bind(&new_name)
        .bind(person.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    // The display label of every linked photo changed, so phone sync must
    // see those photos as dirty.
    sqlx::query(
        "UPDATE photos SET updated_at = ? \
         WHERE id IN (SELECT photo_id FROM photo_people WHERE person_id = ?)",
    )
    .bind(chrono::Utc::now())
    .bind(person.id)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "status": "success",
        "person_id": person.id,
        "uuid": person.uuid,
        "name": new_name
    })))
}

/// delete_person - Removes a person and every face/association tied to them.
/// Face rows are tombstoned (`rejected = 1`), not deleted: the surviving row
/// keeps `has_faces` true so the worker never re-scans the photo — a re-scan
/// would re-detect the same junk (a fruit bunch reads as a face at ~0.8
/// confidence) and clustering would re-mint the identity.
pub async fn delete_person(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let person = find_person_by_id_or_uuid(&state.db, &id).await?;

    let mut tx = crate::db::begin_write(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    // The photos keep existing with one label fewer: stamp them so phone sync
    // sees the removal (a purged photo needs no stamp; it disappears entirely).
    sqlx::query(
        "UPDATE photos SET updated_at = ? \
         WHERE id IN (SELECT photo_id FROM photo_people WHERE person_id = ?)",
    )
    .bind(chrono::Utc::now())
    .bind(person.id)
    .execute(&mut *tx)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    for statement in [
        "DELETE FROM photo_people WHERE person_id = ?",
        "DELETE FROM pending_faces WHERE person_id = ?",
        "UPDATE faces SET rejected = 1 WHERE person_id = ?",
        "DELETE FROM people WHERE id = ?",
    ] {
        sqlx::query(statement)
            .bind(person.id)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Failed to delete person {}: {}", person.id, e),
                )
            })?;
    }

    tx.commit()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "status": "success",
        "person_id": person.id,
        "uuid": person.uuid,
    })))
}

/// RejectableFaceRow - Face row considered for tombstoning on "not a face" feedback.
#[derive(sqlx::FromRow)]
struct RejectableFaceRow {
    id: i64,
    embedding_json: Option<String>,
}

/// PendingFaceRow - Raw row backing the face triage queue.
#[derive(sqlx::FromRow)]
struct PendingFaceRow {
    id: i64,
    photo_id: i64,
    person_id: Option<i64>,
    match_score: Option<f64>,
    face_embedding: Option<String>,
    person_name: Option<String>,
    person_cover: Option<String>,
    photo_uuid: Option<String>,
    filename: Option<String>,
    city: Option<String>,
    shot_count: i64,
}

#[derive(sqlx::FromRow)]
struct PhotoFaceBoxRow {
    box_json: Option<String>,
    embedding_json: Option<String>,
}

/// Resolves the best matching `faces.box_json` on a photo for a pending face
/// using its embedding similarity, falling back to the highest-confidence face.
async fn resolve_pending_face_box(
    db: &sqlx::SqlitePool,
    photo_id: i64,
    target_emb_json: Option<&str>,
) -> Option<String> {
    let candidates: Vec<PhotoFaceBoxRow> = sqlx::query_as(
        "SELECT box_json, embedding_json FROM faces \
         WHERE photo_id = ? AND rejected = 0 AND box_json IS NOT NULL AND box_json <> '' \
         ORDER BY confidence DESC",
    )
    .bind(photo_id)
    .fetch_all(db)
    .await
    .ok()?;

    if candidates.is_empty() {
        return None;
    }
    if candidates.len() == 1 {
        return candidates[0].box_json.clone();
    }

    if let Some(target_emb) =
        target_emb_json.and_then(crate::services::face_clustering::parse_embedding)
    {
        let mut best: Option<(usize, f32)> = None;
        for (idx, row) in candidates.iter().enumerate() {
            if let Some(emb) = row
                .embedding_json
                .as_deref()
                .and_then(crate::services::face_clustering::parse_embedding)
            {
                let sim = crate::services::face_clustering::cosine_similarity(&target_emb, &emb);
                if best.is_none_or(|(_, s)| sim > s) {
                    best = Some((idx, sim));
                }
            }
        }
        if let Some((idx, _)) = best {
            return candidates[idx].box_json.clone();
        }
    }

    candidates[0].box_json.clone()
}

/// Resolves a candidate person's padded face-crop avatar URL.
async fn resolve_person_avatar(
    db: &sqlx::SqlitePool,
    person_id: i64,
    scope: &PhotoScope,
) -> Option<String> {
    #[derive(sqlx::FromRow)]
    struct AvatarRow {
        photo_id: i64,
        photo_uuid: Option<String>,
        box_json: Option<String>,
    }

    let owner_pred = scope.sql_filter_for("ph").unwrap_or_default();
    let sql = format!(
        r#"
        SELECT
            ph.id AS photo_id,
            ph.uuid AS photo_uuid,
            COALESCE(
                NULLIF(pp.face_box_json, ''),
                (SELECT f.box_json FROM faces f WHERE f.photo_id = ph.id AND f.person_id = pp.person_id AND f.rejected = 0 ORDER BY f.confidence DESC LIMIT 1)
            ) AS box_json
        FROM photo_people pp
        JOIN photos ph ON ph.id = pp.photo_id
        WHERE pp.person_id = ? AND ph.is_trash = 0{owner_pred}
        ORDER BY pp.confidence DESC NULLS LAST, ph.date_taken DESC NULLS LAST, ph.id DESC
        LIMIT 1
        "#
    );
    let mut query = sqlx::query_as::<_, AvatarRow>(&sql).bind(person_id);
    if let Some(uid) = scope.owner_filter {
        query = query.bind(uid);
    }
    let row = query.fetch_optional(db).await.ok().flatten();

    row.map(|r| {
        let photo_ref = r
            .photo_uuid
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| r.photo_id.to_string());
        crate::services::face_clustering::build_face_crop_url(&photo_ref, r.box_json.as_deref())
    })
}

/// load_pending_faces - Loads pending face assignments, optionally scoped to a person.
async fn load_pending_faces(
    db: &sqlx::SqlitePool,
    person_id: Option<i64>,
    scope: &PhotoScope,
) -> Result<Vec<Value>, (StatusCode, String)> {
    let owner_pred = scope.sql_filter_for("ph").unwrap_or_default();
    let sql = format!(
        r#"
        SELECT
            MAX(pf.id) AS id,
            pf.photo_id,
            pf.person_id,
            MAX(pf.match_score) AS match_score,
            pf.face_embedding,
            p.name AS person_name,
            p.cover_face_thumbnail AS person_cover,
            ph.uuid AS photo_uuid,
            ph.filename AS filename,
            ph.city AS city,
            (
                SELECT COUNT(DISTINCT x.photo_id) FROM pending_faces x
                WHERE x.person_id = pf.person_id
            ) AS shot_count
        FROM pending_faces pf
        LEFT JOIN people p ON p.id = pf.person_id
        LEFT JOIN photos ph ON ph.id = pf.photo_id
        WHERE (? IS NULL OR pf.person_id = ?){owner_pred}
        GROUP BY pf.photo_id, pf.person_id
        ORDER BY match_score DESC NULLS LAST, id DESC
        LIMIT 100
        "#
    );
    let mut query = sqlx::query_as::<_, PendingFaceRow>(&sql)
        .bind(person_id)
        .bind(person_id);
    if let Some(uid) = scope.owner_filter {
        query = query.bind(uid);
    }
    let rows = query
        .fetch_all(db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut avatar_cache: std::collections::HashMap<i64, Option<String>> =
        std::collections::HashMap::new();
    let mut results = Vec::with_capacity(rows.len());

    for row in rows {
        let photo_ref = row
            .photo_uuid
            .as_deref()
            .filter(|u| !u.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| row.photo_id.to_string());

        let box_json =
            resolve_pending_face_box(db, row.photo_id, row.face_embedding.as_deref()).await;
        let thumbnail = Some(crate::services::face_clustering::build_face_crop_url(
            &photo_ref,
            box_json.as_deref(),
        ));

        let person_avatar = if let Some(pid) = row.person_id {
            if let Some(cached) = avatar_cache.get(&pid) {
                cached.clone()
            } else {
                let custom_cover = row
                    .person_cover
                    .as_deref()
                    .filter(|c| !c.is_empty() && !c.ends_with("/thumbnail"))
                    .map(str::to_string);
                let resolved = match custom_cover {
                    Some(c) => Some(c),
                    None => resolve_person_avatar(db, pid, scope).await,
                };
                avatar_cache.insert(pid, resolved.clone());
                resolved
            }
        } else {
            None
        };

        // Stored scores may be a 0..1 similarity or an already-scaled 0..100
        // percentage; normalise both to a percentage for the UI.
        let match_score = row.match_score.map(|score| {
            let percent = if score <= 1.0 { score * 100.0 } else { score };
            (percent.clamp(0.0, 100.0) * 10.0).round() / 10.0
        });
        results.push(json!({
            "id": row.id,
            "photo_id": row.photo_id,
            "person_id": row.person_id,
            "candidate_name": row.person_name.unwrap_or_else(|| "Unassigned cluster".to_string()),
            "person_avatar": person_avatar,
            "match_score": match_score,
            "thumbnail": thumbnail,
            "context_tag": row.city.or(row.filename).unwrap_or_else(|| "Unassigned face".to_string()),
            "shot_count": row.shot_count.max(1),
        }));
    }

    Ok(results)
}

/// GET /api/v1/people/pending-faces — Global face triage queue.
pub async fn list_pending_faces(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
) -> Result<Json<Vec<Value>>, (StatusCode, String)> {
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;
    let faces = load_pending_faces(&state.db, None, &scope).await?;
    Ok(Json(faces))
}

/// get_pending_faces - Retrieves pending face assignments for a single person.
pub async fn get_pending_faces(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    OptPrincipal(principal): OptPrincipal,
) -> Result<Json<Vec<Value>>, (StatusCode, String)> {
    let person = find_person_by_id_or_uuid(&state.db, &id).await?;
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;
    let faces = load_pending_faces(&state.db, Some(person.id), &scope).await?;
    Ok(Json(faces))
}

/// get_photo_faces - Retrieves get photo faces.
/// get_photo_faces - Returns detected and tagged faces for a photo (with bounding boxes).
pub async fn get_photo_faces(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id).await?;
    crate::routes::photos::ensure_photo_access_allowed(&state.db, &photo).await?;

    #[derive(sqlx::FromRow)]
    struct FaceRow {
        person_id: Option<i64>,
        person_name: Option<String>,
        box_json: Option<String>,
        confidence: Option<f64>,
    }

    let mut rows: Vec<FaceRow> = sqlx::query_as(
        r#"
        SELECT f.person_id, p.name AS person_name, f.box_json, f.confidence
        FROM faces f
        LEFT JOIN people p ON p.id = f.person_id
        WHERE f.photo_id = ?
        ORDER BY f.confidence DESC, f.id ASC
        "#,
    )
    .bind(photo.id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if rows.is_empty() {
        rows = sqlx::query_as(
            r#"
            SELECT pp.person_id, p.name AS person_name, pp.face_box_json AS box_json, pp.confidence
            FROM photo_people pp
            JOIN people p ON p.id = pp.person_id
            WHERE pp.photo_id = ?
            ORDER BY pp.confidence DESC
            "#,
        )
        .bind(photo.id)
        .fetch_all(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }

    let faces: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({
                "photo_id": photo.id,
                "person_id": r.person_id,
                "person_name": r.person_name.unwrap_or_else(|| "Unknown".to_string()),
                "face_box": r.box_json,
                "confidence": r.confidence.unwrap_or(1.0),
            })
        })
        .collect();

    Ok(Json(json!({
        "photo_id": photo.id,
        "faces": faces
    })))
}

/// scan_photo_faces - Rescans faces on a single photo, persists them into `faces`,
/// and runs face clustering so recognized people are linked immediately.
pub async fn scan_photo_faces(
    State(state): State<Arc<AppState>>,
    Path(photo_id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo_path: String = sqlx::query_scalar("SELECT path FROM photos WHERE id = ?")
        .bind(photo_id)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or((StatusCode::NOT_FOUND, "Photo not found".to_string()))?;

    // Run in-process face engine (SCRFD + ArcFace)
    let faces = crate::services::face_engine::scan_faces(&photo_path)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;

    // Replace existing face detections & automatic links for this photo, then re-cluster
    let _ = sqlx::query("DELETE FROM faces WHERE photo_id = ?")
        .bind(photo_id)
        .execute(&state.db)
        .await;
    let _ = sqlx::query("DELETE FROM photo_people WHERE photo_id = ?")
        .bind(photo_id)
        .execute(&state.db)
        .await;

    // Old labels are gone: stamp the photo so the phone notices the removal.
    let _ = sqlx::query("UPDATE photos SET updated_at = ? WHERE id = ?")
        .bind(chrono::Utc::now())
        .bind(photo_id)
        .execute(&state.db)
        .await;

    for face in &faces {
        let _ = sqlx::query(
            "INSERT INTO faces (photo_id, confidence, box_json, embedding_json) VALUES (?, ?, ?, ?)",
        )
        .bind(photo_id)
        .bind(face.confidence)
        .bind(&face.box_json)
        .bind(&face.embedding_json)
        .execute(&state.db)
        .await;
    }

    let _ = crate::services::face_clustering::cluster_unassigned_faces(&state.db).await;

    Ok(Json(json!({
        "photo_id": photo_id,
        "faces_detected": faces.len(),
        "status": "success",
        "faces": faces
    })))
}

// ── Pending face feedback (Python-only, TODO stub) ─────────────────────────

#[derive(serde::Deserialize)]
pub struct FeedbackRequest {
    pub decision: String, // "same" | "different" | "reject"
    pub target_person_id: Option<i64>,
}

/// trigger_clustering - Triggers biometric face clustering across all unassigned faces.
pub async fn trigger_clustering(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    // Enqueue any unscanned photos so "Scan Library" also triggers face detection
    // on photos that do not yet have rows in `faces`.
    let insert_res = sqlx::query(
        "INSERT INTO background_jobs (photo_id, job_type, status)
         SELECT p.id, 'sequential_analysis', 'pending'
         FROM photos p
         WHERE p.is_trash = 0
           AND p.is_locked = 0
           AND NOT EXISTS (SELECT 1 FROM faces f WHERE f.photo_id = p.id)
           AND NOT EXISTS (
               SELECT 1 FROM background_jobs j
               WHERE j.photo_id = p.id
                 AND j.job_type = 'sequential_analysis'
                 AND j.status IN ('pending', 'processing')
           )",
    )
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let photos_queued = insert_res.rows_affected();
    if photos_queued > 0 {
        state.worker.notify.notify_one();
    }

    let result = crate::services::face_clustering::cluster_unassigned_faces(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "status": "success",
        "photos_queued": photos_queued,
        "people_created": result.people_created,
        "faces_matched": result.faces_matched,
        "pending_created": result.pending_created,
    })))
}

#[derive(Deserialize)]
pub struct SavePeopleSettingsRequest {
    pub match_threshold: Option<f32>,
    pub min_face_confidence: Option<f32>,
    pub min_face_size_px: Option<i32>,
    pub auto_cover_mode: Option<String>,
}

/// get_people_settings - Returns the user-tunable people clustering settings.
pub async fn get_people_settings(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let config = crate::services::face_clustering::load_people_config(&state.db).await;
    Ok(Json(json!({
        "match_threshold": config.match_threshold,
        "min_face_confidence": config.min_face_confidence,
        "min_face_size_px": config.min_face_size_px,
        "auto_cover_mode": config.auto_cover_mode,
    })))
}

/// save_people_settings - Persists people clustering settings; takes effect on the next clustering run.
pub async fn save_people_settings(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SavePeopleSettingsRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let mut config = crate::services::face_clustering::load_people_config(&state.db).await;
    if let Some(t) = payload.match_threshold {
        if !t.is_finite() {
            return Err((
                StatusCode::BAD_REQUEST,
                "match_threshold must be a finite number".to_string(),
            ));
        }
        config.match_threshold = t;
    }
    if let Some(c) = payload.min_face_confidence {
        if !c.is_finite() {
            return Err((
                StatusCode::BAD_REQUEST,
                "min_face_confidence must be a finite number".to_string(),
            ));
        }
        config.min_face_confidence = c;
    }
    if let Some(s) = payload.min_face_size_px {
        config.min_face_size_px = s;
    }
    if let Some(mode) = payload.auto_cover_mode {
        config.auto_cover_mode = mode;
    }
    let config = config.clamped();
    crate::services::face_clustering::save_people_config(&state.db, &config)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({
        "match_threshold": config.match_threshold,
        "min_face_confidence": config.min_face_confidence,
        "min_face_size_px": config.min_face_size_px,
        "auto_cover_mode": config.auto_cover_mode,
    })))
}

/// POST /api/v1/people/pending-faces/:pending_id/feedback — Submit user feedback on a pending face assignment.
pub async fn submit_pending_face_feedback(
    State(state): State<Arc<AppState>>,
    Path(pending_id): Path<i64>,
    Json(payload): Json<FeedbackRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if payload.decision != "same" && payload.decision != "different" && payload.decision != "reject"
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "Invalid decision. Must be 'same', 'different' or 'reject'".to_string(),
        ));
    }

    // Get the pending face assignment
    let pending: (i64, i64, Option<i64>, Option<String>) = sqlx::query_as(
        "SELECT id, photo_id, person_id, face_embedding FROM pending_faces WHERE id = ?",
    )
    .bind(pending_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .ok_or((StatusCode::NOT_FOUND, "Pending face not found".to_string()))?;

    let (_id, photo_id, pending_person_id, embedding_json) = pending;

    if payload.decision == "reject" {
        // Not a face: tombstone the source detection so it never re-enters
        // clustering or the triage queue. The pending row carries the face's
        // embedding, so the source face on the same photo is matched by best
        // cosine similarity.
        if let Some(ref emb_json) = embedding_json {
            if let Some(target) = crate::services::face_clustering::parse_embedding(emb_json) {
                let candidates: Vec<RejectableFaceRow> = sqlx::query_as(
                    "SELECT id, embedding_json FROM faces \
                     WHERE photo_id = ? AND rejected = 0 \
                       AND embedding_json IS NOT NULL AND embedding_json <> ''",
                )
                .bind(photo_id)
                .fetch_all(&state.db)
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

                let mut best: Option<(i64, f32)> = None;
                for row in candidates {
                    let matched = row
                        .embedding_json
                        .as_deref()
                        .and_then(|json| crate::services::face_clustering::parse_embedding(json));
                    if let Some(emb) = matched {
                        let sim =
                            crate::services::face_clustering::cosine_similarity(&target, &emb);
                        if sim >= 0.5 && best.is_none_or(|(_, best_sim)| sim > best_sim) {
                            best = Some((row.id, sim));
                        }
                    }
                }

                if let Some((face_id, _)) = best {
                    sqlx::query("UPDATE faces SET rejected = 1 WHERE id = ?")
                        .bind(face_id)
                        .execute(&state.db)
                        .await
                        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
                }
            }
        }
    } else if payload.decision == "same" {
        // Target person ID from request or fallback to candidate in pending_faces
        let target_pid = match payload.target_person_id {
            Some(tid) => Some(tid),
            None => sqlx::query_scalar::<_, Option<i64>>(
                "SELECT person_id FROM pending_faces WHERE id = ?",
            )
            .bind(pending_id)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .flatten(),
        };

        if let Some(pid) = target_pid {
            // Create PhotoPerson mapping
            sqlx::query(&crate::db::insert_ignore(
                "INSERT OR IGNORE INTO photo_people (photo_id, person_id, confidence) VALUES (?, ?, 0.9)"
            ))
            .bind(photo_id)
            .bind(pid)
            .execute(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

            // Mark face as assigned in faces table
            sqlx::query("UPDATE faces SET person_id = ? WHERE photo_id = ? AND (person_id IS NULL OR person_id = ?)")
                .bind(pid)
                .bind(photo_id)
                .bind(pid)
                .execute(&state.db)
                .await
                .ok();

            // Update centroid if embedding is present
            if let Some(emb_str) = embedding_json {
                if let Some(new_emb) = crate::services::face_clustering::parse_embedding(&emb_str) {
                    let existing_emb_json: Option<String> =
                        sqlx::query_scalar("SELECT face_embedding FROM people WHERE id = ?")
                            .bind(pid)
                            .fetch_optional(&state.db)
                            .await
                            .unwrap_or(None);

                    if let Some(exist_str) = existing_emb_json {
                        if let Some(mut curr_emb) =
                            crate::services::face_clustering::parse_embedding(&exist_str)
                        {
                            crate::services::face_clustering::update_centroid(
                                &mut curr_emb,
                                3.0,
                                &new_emb,
                                1.0,
                            );
                            if let Ok(updated_json) = serde_json::to_string(&curr_emb) {
                                sqlx::query("UPDATE people SET face_embedding = ? WHERE id = ?")
                                    .bind(updated_json)
                                    .bind(pid)
                                    .execute(&state.db)
                                    .await
                                    .ok();
                            }
                        }
                    }
                }
            }
        }
    } else {
        // Create a new person from this face
        let total_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM people")
            .fetch_one(&state.db)
            .await
            .unwrap_or(0);
        let new_person_uuid = uuid::Uuid::new_v4().to_string();
        let new_name = format!("Person {}", total_count + 1);

        let result =
            sqlx::query("INSERT INTO people (uuid, name, face_embedding) VALUES (?, ?, ?)")
                .bind(&new_person_uuid)
                .bind(&new_name)
                .bind(&embedding_json)
                .execute(&state.db)
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let new_person_id = crate::db::last_insert_id(&result);

        // Link photo to new person
        sqlx::query(&crate::db::insert_ignore(
            "INSERT OR IGNORE INTO photo_people (photo_id, person_id, confidence) VALUES (?, ?, 0.9)"
        ))
        .bind(photo_id)
        .bind(new_person_id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        // Mark face as assigned in faces table
        sqlx::query("UPDATE faces SET person_id = ? WHERE photo_id = ? AND person_id IS NULL")
            .bind(new_person_id)
            .bind(photo_id)
            .execute(&state.db)
            .await
            .ok();
    }

    // Delete the pending face (and any duplicate triage rows for the same photo + candidate person)
    if let Some(pid) = pending_person_id {
        sqlx::query("DELETE FROM pending_faces WHERE id = ? OR (photo_id = ? AND person_id = ?)")
            .bind(pending_id)
            .bind(photo_id)
            .bind(pid)
            .execute(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    } else {
        sqlx::query("DELETE FROM pending_faces WHERE id = ?")
            .bind(pending_id)
            .execute(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }

    Ok(Json(json!({
        "status": "success",
        "resolved_id": pending_id,
        "action": payload.decision,
    })))
}

#[derive(Debug, Deserialize)]
pub struct MergePeopleRequest {
    pub target_id: i64,
    pub source_ids: Vec<i64>,
}

/// POST /api/v1/people/merge — Merges one or more duplicate people into `target_id`.
pub async fn merge_people(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<MergePeopleRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let source_ids: Vec<i64> = payload
        .source_ids
        .into_iter()
        .filter(|id| *id != payload.target_id)
        .collect();
    if source_ids.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Provide at least one source_id different from target_id".to_string(),
        ));
    }

    let target_emb_json: Option<String> =
        sqlx::query_scalar("SELECT face_embedding FROM people WHERE id = ?")
            .bind(payload.target_id)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .ok_or((StatusCode::NOT_FOUND, "Target person not found".to_string()))?;

    let target_weight: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM photo_people WHERE person_id = ?")
            .bind(payload.target_id)
            .fetch_one(&state.db)
            .await
            .unwrap_or(1);

    let mut merged_emb = target_emb_json
        .as_deref()
        .and_then(crate::services::face_clustering::parse_embedding);
    let mut merged_weight = target_weight.max(1) as f32;

    let mut tx = crate::db::begin_write(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    for src_id in &source_ids {
        // Combine centroid embeddings weighted by photo count
        let src_emb_json: Option<String> =
            sqlx::query_scalar("SELECT face_embedding FROM people WHERE id = ?")
                .bind(src_id)
                .fetch_optional(&mut *tx)
                .await
                .unwrap_or(None);

        if let Some(src_emb) = src_emb_json
            .as_deref()
            .and_then(crate::services::face_clustering::parse_embedding)
        {
            let src_weight: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM photo_people WHERE person_id = ?")
                    .bind(src_id)
                    .fetch_one(&mut *tx)
                    .await
                    .unwrap_or(1);
            let w = src_weight.max(1) as f32;
            match merged_emb.as_mut() {
                Some(curr) => {
                    crate::services::face_clustering::update_centroid(
                        curr,
                        merged_weight,
                        &src_emb,
                        w,
                    );
                    merged_weight += w;
                }
                None => {
                    merged_emb = Some(src_emb);
                    merged_weight = w;
                }
            }
        }

        // Move photo_people associations (avoiding duplicates)
        sqlx::query(&crate::db::insert_ignore(
            "INSERT OR IGNORE INTO photo_people (photo_id, person_id, confidence, face_box_json)
             SELECT photo_id, ?, confidence, face_box_json FROM photo_people WHERE person_id = ?",
        ))
        .bind(payload.target_id)
        .bind(src_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        sqlx::query("DELETE FROM photo_people WHERE person_id = ?")
            .bind(src_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        // Reassign faces
        sqlx::query("UPDATE faces SET person_id = ? WHERE person_id = ?")
            .bind(payload.target_id)
            .bind(src_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        // Remove pending_faces that would duplicate target_id or already-linked photos
        sqlx::query(
            "DELETE FROM pending_faces
             WHERE person_id = ?
               AND (
                   photo_id IN (SELECT photo_id FROM photo_people WHERE person_id = ?)
                   OR photo_id IN (SELECT photo_id FROM pending_faces WHERE person_id = ?)
               )",
        )
        .bind(src_id)
        .bind(payload.target_id)
        .bind(payload.target_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        sqlx::query("UPDATE pending_faces SET person_id = ? WHERE person_id = ?")
            .bind(payload.target_id)
            .bind(src_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        sqlx::query("DELETE FROM people WHERE id = ?")
            .bind(src_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }

    if let Some(emb) = merged_emb {
        if let Ok(emb_json) = serde_json::to_string(&emb) {
            sqlx::query("UPDATE people SET face_embedding = ? WHERE id = ?")
                .bind(emb_json)
                .bind(payload.target_id)
                .execute(&mut *tx)
                .await
                .ok();
        }
    }

    // Sources were folded into the target: every photo touched now shows a
    // different label set, so stamp them all.
    sqlx::query(
        "UPDATE photos SET updated_at = ? \
         WHERE id IN (SELECT photo_id FROM photo_people WHERE person_id = ?)",
    )
    .bind(chrono::Utc::now())
    .bind(payload.target_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    tx.commit()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "status": "success",
        "target_id": payload.target_id,
        "merged_count": source_ids.len(),
    })))
}

/// POST /api/v1/people/rescan-all — Clears existing face detections & people
/// clusters and wakes the background worker to rescan every photo in the library.
pub async fn rescan_all_faces(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let total_photos: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND is_locked = 0")
            .fetch_one(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut tx = crate::db::begin_write(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    for statement in [
        "DELETE FROM pending_faces",
        "DELETE FROM photo_people",
        "DELETE FROM faces",
        "DELETE FROM people",
        "UPDATE photos SET video_faces_scanned = 0 WHERE is_trash = 0",
        "INSERT INTO background_jobs (photo_id, job_type, status)
         SELECT p.id, 'sequential_analysis', 'pending'
         FROM photos p
         WHERE p.is_trash = 0
           AND p.is_locked = 0
           AND NOT EXISTS (
               SELECT 1 FROM background_jobs j
               WHERE j.photo_id = p.id
                 AND j.job_type = 'sequential_analysis'
                 AND j.status IN ('pending', 'processing')
           )",
    ] {
        sqlx::query(statement)
            .execute(&mut *tx)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }

    tx.commit()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    state.worker.notify.notify_one();

    Ok(Json(json!({
        "status": "queued",
        "photos_queued": total_photos,
    })))
}
