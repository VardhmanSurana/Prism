use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::models::{Person, Photo};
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
) -> Result<Json<Vec<Value>>, (StatusCode, String)> {
    let start_time = std::time::Instant::now();
    let config = crate::services::face_clustering::load_people_config(&state.db).await;
    let cover_order_clause = match config.auto_cover_mode.as_str() {
        "highest_confidence" => "pp2.confidence DESC NULLS LAST, ph.date_taken DESC NULLS LAST, ph.id DESC",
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
                NULLIF(p.cover_face_thumbnail, ''),
                (
                    SELECT CASE
                        WHEN ph.uuid IS NOT NULL AND ph.uuid <> ''
                        THEN '/api/v1/photos/' || ph.uuid || '/thumbnail'
                        ELSE '/api/v1/photos/' || ph.id || '/thumbnail'
                    END
                    FROM photo_people pp2
                    JOIN photos ph ON ph.id = pp2.photo_id
                    WHERE pp2.person_id = p.id AND ph.is_trash = 0
                    ORDER BY {cover_order_clause}
                    LIMIT 1
                )
            ) AS cover_face_thumbnail,
            (
                SELECT COUNT(*) FROM photo_people pp
                JOIN photos ph ON ph.id = pp.photo_id
                WHERE pp.person_id = p.id AND ph.is_trash = 0
                  AND ph.mime_type NOT LIKE 'video/%'
            ) AS photo_count,
            (
                SELECT COUNT(*) FROM photo_people pp
                JOIN photos ph ON ph.id = pp.photo_id
                WHERE pp.person_id = p.id AND ph.is_trash = 0
                  AND ph.mime_type LIKE 'video/%'
            ) AS video_count,
            (
                SELECT MIN(strftime('%Y', ph.date_taken)) FROM photo_people pp
                JOIN photos ph ON ph.id = pp.photo_id
                WHERE pp.person_id = p.id AND ph.date_taken IS NOT NULL
            ) AS first_year,
            (
                SELECT MAX(strftime('%Y', ph.date_taken)) FROM photo_people pp
                JOIN photos ph ON ph.id = pp.photo_id
                WHERE pp.person_id = p.id AND ph.date_taken IS NOT NULL
            ) AS last_year,
            (
                SELECT ph.city FROM photo_people pp
                JOIN photos ph ON ph.id = pp.photo_id
                WHERE pp.person_id = p.id AND ph.city IS NOT NULL AND ph.city <> ''
                GROUP BY ph.city
                ORDER BY COUNT(*) DESC
                LIMIT 1
            ) AS primary_location
        FROM people p
        ORDER BY photo_count DESC, p.name ASC
        "#
    );
    let people = sqlx::query_as::<_, PersonSummary>(&query_sql)
    .fetch_all(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let payload: Vec<Value> = people
        .iter()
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
) -> Result<Json<Value>, (StatusCode, String)> {
    let person = find_person_by_id_or_uuid(&state.db, &id).await?;

    let photos = sqlx::query_as::<_, Photo>(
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
    .unwrap_or_default();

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

    let mut tx = state
        .db
        .begin()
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
    person_name: Option<String>,
    photo_uuid: Option<String>,
    filename: Option<String>,
    city: Option<String>,
    shot_count: i64,
}

/// load_pending_faces - Loads pending face assignments, optionally scoped to a person.
async fn load_pending_faces(
    db: &sqlx::SqlitePool,
    person_id: Option<i64>,
) -> Result<Vec<Value>, (StatusCode, String)> {
    let rows = sqlx::query_as::<_, PendingFaceRow>(
        r#"
        SELECT
            pf.id,
            pf.photo_id,
            pf.person_id,
            pf.match_score,
            p.name AS person_name,
            ph.uuid AS photo_uuid,
            ph.filename AS filename,
            ph.city AS city,
            (
                SELECT COUNT(*) FROM pending_faces x
                WHERE x.person_id = pf.person_id
            ) AS shot_count
        FROM pending_faces pf
        LEFT JOIN people p ON p.id = pf.person_id
        LEFT JOIN photos ph ON ph.id = pf.photo_id
        WHERE (? IS NULL OR pf.person_id = ?)
        ORDER BY pf.match_score DESC NULLS LAST, pf.id DESC
        LIMIT 100
        "#,
    )
    .bind(person_id)
    .bind(person_id)
    .fetch_all(db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let thumbnail = Some(match row.photo_uuid.as_deref() {
                Some(uuid) if !uuid.is_empty() => format!("/api/v1/photos/{}/thumbnail", uuid),
                _ => format!("/api/v1/photos/{}/thumbnail", row.photo_id),
            });
            // Stored scores may be a 0..1 similarity or an already-scaled 0..100
            // percentage; normalise both to a percentage for the UI.
            let match_score = row.match_score.map(|score| {
                let percent = if score <= 1.0 { score * 100.0 } else { score };
                (percent.clamp(0.0, 100.0) * 10.0).round() / 10.0
            });
            json!({
                "id": row.id,
                "photo_id": row.photo_id,
                "person_id": row.person_id,
                "candidate_name": row.person_name.unwrap_or_else(|| "Unassigned cluster".to_string()),
                "match_score": match_score,
                "thumbnail": thumbnail,
                "context_tag": row.city.or(row.filename).unwrap_or_else(|| "Unassigned face".to_string()),
                "shot_count": row.shot_count.max(1),
            })
        })
        .collect())
}

/// GET /api/v1/people/pending-faces — Global face triage queue.
pub async fn list_pending_faces(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<Value>>, (StatusCode, String)> {
    let faces = load_pending_faces(&state.db, None).await?;
    Ok(Json(faces))
}

/// get_pending_faces - Retrieves pending face assignments for a single person.
pub async fn get_pending_faces(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Vec<Value>>, (StatusCode, String)> {
    let person = find_person_by_id_or_uuid(&state.db, &id).await?;
    let faces = load_pending_faces(&state.db, Some(person.id)).await?;
    Ok(Json(faces))
}

/// get_photo_faces - Retrieves get photo faces.
/// get_photo_faces - Returns detected and tagged faces for a photo (with bounding boxes).
pub async fn get_photo_faces(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id).await?;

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
    let result = crate::services::face_clustering::cluster_unassigned_faces(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "status": "success",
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
    let pending: (i64, i64, Option<String>) =
        sqlx::query_as("SELECT id, photo_id, face_embedding FROM pending_faces WHERE id = ?")
            .bind(pending_id)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .ok_or((StatusCode::NOT_FOUND, "Pending face not found".to_string()))?;

    let (_id, photo_id, embedding_json) = pending;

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
            sqlx::query(
                "INSERT OR IGNORE INTO photo_people (photo_id, person_id, confidence) VALUES (?, ?, 0.9)"
            )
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
        let new_person_id = result.last_insert_rowid();

        // Link photo to new person
        sqlx::query(
            "INSERT OR IGNORE INTO photo_people (photo_id, person_id, confidence) VALUES (?, ?, 0.9)"
        )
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

    // Delete the pending face
    sqlx::query("DELETE FROM pending_faces WHERE id = ?")
        .bind(pending_id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "status": "success",
        "resolved_id": pending_id,
        "action": payload.decision,
    })))
}
