use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use super::{ensure_photo_access_allowed, find_photo_by_id_or_uuid, resolve_photo_path};
use crate::AppState;

/// toggle_favorite - Performs toggle favorite.
pub async fn toggle_favorite(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    let new_fav = !photo.is_favorite;

    sqlx::query("UPDATE photos SET is_favorite = ?, updated_at = ? WHERE id = ?")
        .bind(new_fav)
        .bind(chrono::Utc::now())
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    // Versioned record so the change reaches peers (multi-master sync).
    let sync_id = crate::services::sync::entity_id_for(
        photo.uuid.as_deref().unwrap_or(&photo.id.to_string()),
    );
    let _ = crate::services::sync::record_local(
        state.db.as_sqlite(),
        state.sync_device.id(),
        crate::services::sync::ENTITY_PHOTO,
        &sync_id,
        "is_favorite",
        &json!(new_fav as i64).to_string(),
        false,
    )
    .await;

    Ok(Json(
        json!({ "id": photo.id, "uuid": photo.uuid, "is_favorite": new_fav }),
    ))
}

/// toggle_trash - Performs toggle trash.
pub async fn toggle_trash(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    let new_trash = !photo.is_trash;

    sqlx::query("UPDATE photos SET is_trash = ?, updated_at = ? WHERE id = ?")
        .bind(new_trash)
        .bind(chrono::Utc::now())
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    crate::services::event_bus::publish_photo_trashed(
        photo.uuid.as_deref().unwrap_or(&photo.id.to_string()),
    );

    Ok(Json(
        json!({ "id": photo.id, "uuid": photo.uuid, "is_trash": new_trash }),
    ))
}

/// restore_photo - Performs restore photo.
pub async fn restore_photo(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;

    sqlx::query("UPDATE photos SET is_trash = 0, updated_at = ? WHERE id = ?")
        .bind(chrono::Utc::now())
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    crate::services::event_bus::publish_photo_updated(
        &json!({ "id": photo.id, "uuid": photo.uuid, "is_trash": false }),
    );

    Ok(Json(
        json!({ "id": photo.id, "uuid": photo.uuid, "is_trash": false }),
    ))
}

#[derive(Deserialize)]
pub struct LocationUpdateRequest {
    pub latitude: f64,
    pub longitude: f64,
}

/// update_photo_location - Updates update photo location.
pub async fn update_photo_location(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<LocationUpdateRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    sqlx::query("UPDATE photos SET latitude = ?, longitude = ?, updated_at = ? WHERE id = ?")
        .bind(payload.latitude)
        .bind(payload.longitude)
        .bind(chrono::Utc::now())
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "id": photo.id,
        "latitude": payload.latitude,
        "longitude": payload.longitude
    })))
}

#[derive(Deserialize)]
pub struct AdjustmentsUpdateRequest {
    pub adjustments: Value,
}
/// update_photo_adjustments - Updates update photo adjustments.
pub async fn update_photo_adjustments(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<AdjustmentsUpdateRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    let adj_str = payload.adjustments.to_string();

    sqlx::query("UPDATE photos SET adjustments_json = ?, updated_at = ? WHERE id = ?")
        .bind(&adj_str)
        .bind(chrono::Utc::now())
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let photo_path = std::path::Path::new(&photo.path);
    if photo_path.exists() {
        let _ = crate::services::xmp::write_xmp_sidecar(photo_path, &payload.adjustments);
    }

    // Versioned record so an edit recipe reaches peers (multi-master sync).
    let sync_id = crate::services::sync::entity_id_for(
        photo.uuid.as_deref().unwrap_or(&photo.id.to_string()),
    );
    let _ = crate::services::sync::record_local(
        state.db.as_sqlite(),
        state.sync_device.id(),
        crate::services::sync::ENTITY_PHOTO,
        &sync_id,
        "adjustments",
        &adj_str,
        false,
    )
    .await;

    Ok(Json(json!({ "status": "success", "photo_id": photo.id })))
}

#[derive(Deserialize)]
pub struct BulkAdjustmentsRequest {
    pub photo_ids: Vec<Value>,
    pub adjustments: Value,
}

/// bulk_update_adjustments - Performs bulk update adjustments.
pub async fn bulk_update_adjustments(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<BulkAdjustmentsRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let adj_str = payload.adjustments.to_string();
    let mut updated_count = 0;

    for item in &payload.photo_ids {
        if let Some(n) = item.as_i64() {
            if sqlx::query("UPDATE photos SET adjustments_json = ?, updated_at = ? WHERE id = ?")
                .bind(&adj_str)
                .bind(chrono::Utc::now())
                .bind(n)
                .execute(&state.db)
                .await
                .is_ok()
            {
                updated_count += 1;
                if let Ok(Some((path_str, uuid))) = sqlx::query_as::<_, (String, Option<String>)>(
                    "SELECT path, uuid FROM photos WHERE id = ?",
                )
                .bind(n)
                .fetch_optional(&state.db)
                .await
                {
                    let photo_path = std::path::Path::new(&path_str);
                    if photo_path.exists() {
                        let _ = crate::services::xmp::write_xmp_sidecar(
                            photo_path,
                            &payload.adjustments,
                        );
                    }
                    // Versioned record so the bulk edit reaches peers too.
                    let sync_id = crate::services::sync::entity_id_for(
                        uuid.as_deref().unwrap_or(&n.to_string()),
                    );
                    let _ = crate::services::sync::record_local(
                        state.db.as_sqlite(),
                        state.sync_device.id(),
                        crate::services::sync::ENTITY_PHOTO,
                        &sync_id,
                        "adjustments",
                        &adj_str,
                        false,
                    )
                    .await;
                }
            }
        }
    }

    Ok(Json(
        json!({ "status": "success", "updated_count": updated_count }),
    ))
}

#[derive(Deserialize)]
pub struct TagFaceRequest {
    pub person_name: String,
    pub face_box: Option<String>,
    pub person_id: Option<i64>,
}

/// tag_photo_face - Performs tag photo face.
pub async fn tag_photo_face(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<TagFaceRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    ensure_photo_access_allowed(&state.db, &photo).await?;

    let name = payload.person_name.trim().to_string();
    let pid = if let Some(p_id) = payload.person_id {
        p_id
    } else {
        let existing_id: Option<i64> = sqlx::query_scalar("SELECT id FROM people WHERE name = ?")
            .bind(&name)
            .fetch_optional(&state.db)
            .await
            .unwrap_or_default();

        if let Some(eid) = existing_id {
            eid
        } else {
            let new_person_uuid = uuid::Uuid::new_v4().to_string();
            let insert_result =
                sqlx::query("INSERT INTO people (uuid, name, photo_count) VALUES (?, ?, 1)")
                    .bind(&new_person_uuid)
                    .bind(&name)
                    .execute(&state.db)
                    .await
                    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            crate::db::last_insert_id(&insert_result)
        }
    };

    let fbox = payload
        .face_box
        .unwrap_or_else(|| r#"{"x":0.25,"y":0.25,"w":0.5,"h":0.5}"#.to_string());

    // Ignore, not replace: relabeling a face must not wipe the box the
    // detector stored for this person on this photo.
    sqlx::query(&crate::db::insert_ignore(
        "INSERT OR IGNORE INTO photo_people (photo_id, person_id, confidence, face_box_json) VALUES (?, ?, 1.0, ?)",
    ))
        .bind(photo.id)
        .bind(pid)
        .bind(&fbox)
        .execute(&state.db)
        .await
        .ok();

    let _ = sqlx::query("UPDATE photos SET updated_at = ? WHERE id = ?")
        .bind(chrono::Utc::now())
        .bind(photo.id)
        .execute(&state.db)
        .await;

    Ok(Json(json!({
        "status": "success",
        "person_id": pid,
        "person_name": name,
        "face_box": fbox
    })))
}

#[derive(Deserialize)]
pub struct TagsUpdateRequest {
    pub tags: Vec<String>,
}

/// PUT /api/v1/photos/:id/tags - Replaces the photo's tags.
///
/// Stored in `auto_tags` as a JSON array string (the format the vision
/// analyzer writes), so AI tags and user tags share one column and the phone
/// syncs them as a single field.
#[allow(clippy::result_large_err)]
pub async fn update_photo_tags(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<TagsUpdateRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    ensure_photo_access_allowed(&state.db, &photo).await?;

    let tags_json = serde_json::to_string(&payload.tags)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;

    sqlx::query("UPDATE photos SET auto_tags = ?, updated_at = ? WHERE id = ?")
        .bind(&tags_json)
        .bind(chrono::Utc::now())
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    // Versioned record so the tags reach peers (multi-master sync).
    let sync_id = crate::services::sync::entity_id_for(
        photo.uuid.as_deref().unwrap_or(&photo.id.to_string()),
    );
    let _ = crate::services::sync::record_local(
        state.db.as_sqlite(),
        state.sync_device.id(),
        crate::services::sync::ENTITY_PHOTO,
        &sync_id,
        "tags",
        &json!(payload.tags).to_string(),
        false,
    )
    .await;

    Ok(Json(json!({
        "photo_id": photo.id,
        "status": "success",
        "tags": payload.tags,
    })))
}

#[derive(Deserialize)]
pub struct PhotoPeopleUpdateRequest {
    /// People by id; kept for older clients.
    #[serde(default)]
    pub person_ids: Vec<i64>,
    /// People by name (what the phone stores). A name that matches an
    /// existing person links to it; an unknown name creates that person, so
    /// a label typed on the phone is not silently dropped.
    #[serde(default)]
    pub people: Vec<String>,
}

/// PUT /api/v1/photos/:id/people - Replaces the photo's person labels.
///
/// `photo_people` rows for the listed people are kept (with their existing
/// `face_box_json`), rows for anyone else are dropped, and missing ones are
/// inserted. Bumps `updated_at` even when the set ends up empty so the phone
/// can tell a label was removed.
#[allow(clippy::result_large_err)]
pub async fn update_photo_people(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<PhotoPeopleUpdateRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    ensure_photo_access_allowed(&state.db, &photo).await?;

    let mut desired: Vec<i64> = {
        let mut seen = std::collections::HashSet::new();
        payload
            .person_ids
            .into_iter()
            .filter(|pid| seen.insert(*pid))
            .collect()
    };

    let mut tx = crate::db::begin_write(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    // Names from the phone: link to the existing person, or create one.
    for name in payload
        .people
        .iter()
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
    {
        let existing: Option<(i64,)> = sqlx::query_as("SELECT id FROM people WHERE name = ?")
            .bind(name)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let pid = match existing {
            Some((pid,)) => pid,
            None => {
                let res = sqlx::query("INSERT INTO people (name) VALUES (?)")
                    .bind(name)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
                res.last_insert_rowid()
            }
        };
        if !desired.contains(&pid) {
            desired.push(pid);
        }
    }

    // Delete links to people no longer in the list.
    let placeholders = std::iter::repeat("?")
        .take(desired.len())
        .collect::<Vec<_>>()
        .join(", ");
    let delete_sql = if desired.is_empty() {
        "DELETE FROM photo_people WHERE photo_id = ?".to_string()
    } else {
        format!("DELETE FROM photo_people WHERE photo_id = ? AND person_id NOT IN ({placeholders})")
    };
    let mut delete = sqlx::query(&delete_sql).bind(photo.id);
    for pid in &desired {
        delete = delete.bind(pid);
    }
    delete
        .execute(&mut *tx)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    // Add the missing ones; existing rows keep their face box.
    for pid in &desired {
        sqlx::query(&crate::db::insert_ignore(
            "INSERT OR IGNORE INTO photo_people (photo_id, person_id, confidence) VALUES (?, ?, 1.0)",
        ))
        .bind(photo.id)
        .bind(pid)
        .execute(&mut *tx)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }

    sqlx::query("UPDATE photos SET updated_at = ? WHERE id = ?")
        .bind(chrono::Utc::now())
        .bind(photo.id)
        .execute(&mut *tx)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    tx.commit()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let labels: Vec<(i64, String)> = sqlx::query_as(
        "SELECT p.id, p.name FROM photo_people pp JOIN people p ON p.id = pp.person_id \
         WHERE pp.photo_id = ? ORDER BY p.name",
    )
    .bind(photo.id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    // Versioned record of the label set (by name, what a peer can apply) so
    // people changes reach other devices too (multi-master sync).
    let sync_id = crate::services::sync::entity_id_for(
        photo.uuid.as_deref().unwrap_or(&photo.id.to_string()),
    );
    let names: Vec<String> = labels.iter().map(|(_, name)| name.clone()).collect();
    let _ = crate::services::sync::record_local(
        state.db.as_sqlite(),
        state.sync_device.id(),
        crate::services::sync::ENTITY_PHOTO,
        &sync_id,
        "people",
        &json!(names).to_string(),
        false,
    )
    .await;

    Ok(Json(json!({
        "photo_id": photo.id,
        "status": "success",
        "people": labels
            .into_iter()
            .map(|(pid, name)| json!({ "person_id": pid, "person_name": name }))
            .collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct RenamePhotoRequest {
    /// New file stem only (no extension). The current extension is preserved;
    /// changing it is the toolbox converter's job.
    pub filename_stem: String,
}

/// Validates a user-supplied file stem and rebuilds the full filename with the
/// photo's existing extension appended.
fn build_renamed_filename(
    current_filename: &str,
    requested_stem: &str,
) -> Result<String, (StatusCode, String)> {
    let bad = |msg: &str| (StatusCode::BAD_REQUEST, msg.to_string());

    let extension = std::path::Path::new(current_filename)
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .map(|e| e.to_string());

    // Tolerate a stem that already carries the current extension.
    let mut stem = requested_stem.trim().to_string();
    if let Some(ext) = &extension {
        let suffix = format!(".{ext}").to_ascii_lowercase();
        if stem.len() > suffix.len() && stem.to_ascii_lowercase().ends_with(&suffix) {
            stem.truncate(stem.len() - suffix.len());
        }
    }
    let stem = stem.trim_end_matches('.').trim();

    if stem.is_empty() {
        return Err(bad("File name cannot be empty"));
    }
    if stem.len() > 200 {
        return Err(bad("File name is too long"));
    }
    if stem.starts_with('.') || stem == ".." {
        return Err(bad("File name cannot start with a dot"));
    }
    if stem
        .chars()
        .any(|c| c == '/' || c == '\\' || c.is_control())
    {
        return Err(bad("File name contains invalid characters"));
    }
    // Windows device names are unusable as stems on every platform we ship to.
    let first_component = stem.split('.').next().unwrap_or("");
    let upper = first_component.to_ascii_uppercase();
    let numbered_device = upper.len() == 4
        && upper.is_ascii()
        && (upper.starts_with("COM") || upper.starts_with("LPT"))
        && upper[3..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() && c != '0');
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered_device {
        return Err(bad("That file name is reserved"));
    }

    Ok(match &extension {
        Some(ext) => format!("{stem}.{ext}"),
        None => stem.to_string(),
    })
}

fn rename_sibling(
    src: &std::path::Path,
    dst: &std::path::Path,
    moved: &mut Vec<(std::path::PathBuf, std::path::PathBuf)>,
) {
    if src.exists() && !dst.exists() && std::fs::rename(src, dst).is_ok() {
        moved.push((src.to_path_buf(), dst.to_path_buf()));
    }
}

/// PUT /api/v1/photos/:id/rename — renames a photo's file (stem only,
/// extension preserved) on disk and in the `photos` table. The FTS trigger on
/// `photos.filename` keeps_full-text search in sync automatically.
pub async fn rename_photo(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<RenamePhotoRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    let new_filename = build_renamed_filename(&photo.filename, &payload.filename_stem)?;

    if new_filename == photo.filename {
        return Ok(Json(json!({
            "status": "success",
            "photo_id": photo.id,
            "filename": photo.filename,
            "path": photo.path,
            "file_renamed": false,
            "photo": photo,
        })));
    }

    let new_path = std::path::Path::new(&photo.path)
        .with_file_name(&new_filename)
        .to_string_lossy()
        .to_string();

    let conflicting: Option<i64> =
        sqlx::query_scalar("SELECT id FROM photos WHERE path = ? AND id <> ?")
            .bind(&new_path)
            .bind(photo.id)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if conflicting.is_some() {
        return Err((
            StatusCode::CONFLICT,
            "Another photo already uses that file name".to_string(),
        ));
    }

    // Move the media file (plus its vault ciphertext and XMP sidecar when
    // present) before touching the DB, so a failed rename leaves no drift.
    let mut moved: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
    if let Some(src) = resolve_photo_path(&photo.path) {
        let dst = src.with_file_name(&new_filename);
        if dst != src {
            let same_file = dst.exists()
                && match (src.canonicalize(), dst.canonicalize()) {
                    (Ok(a), Ok(b)) => a == b,
                    _ => false,
                };
            if dst.exists() && !same_file {
                return Err((
                    StatusCode::CONFLICT,
                    "A file with that name already exists on disk".to_string(),
                ));
            }
            std::fs::rename(&src, &dst).map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Failed to rename file on disk: {e}"),
                )
            })?;
            moved.push((src.clone(), dst.clone()));

            rename_sibling(
                &std::path::PathBuf::from(format!("{}.prism_enc", src.display())),
                &std::path::PathBuf::from(format!("{}.prism_enc", dst.display())),
                &mut moved,
            );
            rename_sibling(
                &src.with_extension("xmp"),
                &dst.with_extension("xmp"),
                &mut moved,
            );
        }
    }

    let update =
        sqlx::query("UPDATE photos SET filename = ?, path = ?, updated_at = ? WHERE id = ?")
            .bind(&new_filename)
            .bind(&new_path)
            .bind(chrono::Utc::now())
            .bind(photo.id)
            .execute(&state.db)
            .await;
    if let Err(e) = update {
        // Roll the disk rename back so DB and filesystem stay consistent.
        for (src, dst) in moved.iter().rev() {
            let _ = std::fs::rename(dst, src);
        }
        return Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
    }

    let mut updated = photo;
    updated.filename = new_filename.clone();
    updated.path = new_path.clone();

    Ok(Json(json!({
        "status": "success",
        "photo_id": updated.id,
        "filename": new_filename,
        "path": new_path,
        "file_renamed": !moved.is_empty(),
        "photo": updated,
    })))
}

// ---------------------------------------------------------------------------
// Edit history (undo/redo timeline)
// ---------------------------------------------------------------------------

/// Upper bound on stored entries. The editor keeps 30; a future client may
/// send more, but a runaway payload should never fill the row.
const MAX_EDIT_HISTORY_ENTRIES: usize = 60;

#[derive(Deserialize)]
pub struct EditHistoryUpdateRequest {
    /// JSON array of history entries with `imageSrc` already stripped.
    pub history: Value,
    #[serde(default)]
    pub current_index: i64,
}

/// get_photo_edit_history - Returns a photo's stored undo/redo timeline.
pub async fn get_photo_edit_history(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    let stored = crate::services::edit_history::load(&state.db, photo.id)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let Some(stored) = stored else {
        return Ok(Json(json!({
            "history": [],
            "current_index": 0,
            "stored": false,
        })));
    };
    let entries: Value = serde_json::from_str(&stored.history_json).unwrap_or_else(|_| json!([]));
    Ok(Json(json!({
        "history": entries,
        "current_index": stored.current_index,
        "stored": true,
    })))
}

/// update_photo_edit_history - Replaces a photo's stored timeline.
///
/// The whole bounded stack is one sync field (`edit_history`), so a peer that
/// wins the version-vector comparison replaces the timeline wholesale instead
/// of interleaving two divergent undo stacks.
pub async fn update_photo_edit_history(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<EditHistoryUpdateRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;

    let Some(entries) = payload.history.as_array() else {
        return Err((
            StatusCode::BAD_REQUEST,
            "history must be a JSON array".to_string(),
        ));
    };
    if entries.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "history must not be empty".to_string(),
        ));
    }
    if entries.len() > MAX_EDIT_HISTORY_ENTRIES {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("history holds at most {MAX_EDIT_HISTORY_ENTRIES} entries"),
        ));
    }
    let current_index = payload.current_index.clamp(0, entries.len() as i64 - 1);
    let history_json = payload.history.to_string();

    crate::services::edit_history::upsert(&state.db, photo.id, &history_json, current_index)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    // Versioned record so the timeline reaches peers (multi-master sync).
    let sync_value = json!({
        "history": payload.history,
        "current_index": current_index,
    })
    .to_string();
    let sync_id = crate::services::sync::entity_id_for(
        photo.uuid.as_deref().unwrap_or(&photo.id.to_string()),
    );
    let _ = crate::services::sync::record_local(
        state.db.as_sqlite(),
        state.sync_device.id(),
        crate::services::sync::ENTITY_PHOTO,
        &sync_id,
        "edit_history",
        &sync_value,
        false,
    )
    .await;

    Ok(Json(json!({
        "status": "success",
        "photo_id": photo.id,
        "entries": entries.len(),
        "current_index": current_index,
    })))
}

#[cfg(test)]
mod tests {
    use super::build_renamed_filename;
    use axum::http::StatusCode;

    #[test]
    fn renamed_filename_preserves_existing_extension() {
        assert_eq!(
            build_renamed_filename("IMG_0014.JPG", "beach-day").unwrap(),
            "beach-day.JPG"
        );
        assert_eq!(
            build_renamed_filename("my.photo.v2.mov", "clip one").unwrap(),
            "clip one.mov"
        );
        // A stem that repeats the extension is not doubled.
        assert_eq!(build_renamed_filename("a.jpg", "b.JPG").unwrap(), "b.jpg");
        assert_eq!(build_renamed_filename("noext", "stem").unwrap(), "stem");
    }

    #[test]
    fn renamed_filename_rejects_invalid_stems() {
        for stem in ["", "   ", ".hidden", "../evil", "a/b", "a\\b", ".."] {
            let err = build_renamed_filename("x.jpg", stem).unwrap_err();
            assert_eq!(err.0, StatusCode::BAD_REQUEST, "stem {stem:?} must fail");
        }
        assert!(build_renamed_filename("x.jpg", "CON").is_err());
    }
}
