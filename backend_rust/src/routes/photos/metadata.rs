use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use super::{find_photo_by_id_or_uuid, resolve_photo_path};
use crate::AppState;

/// toggle_favorite - Performs toggle favorite.
pub async fn toggle_favorite(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    let new_fav = !photo.is_favorite;

    sqlx::query("UPDATE photos SET is_favorite = ? WHERE id = ?")
        .bind(new_fav)
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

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

    sqlx::query("UPDATE photos SET is_trash = ? WHERE id = ?")
        .bind(new_trash)
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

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

    sqlx::query("UPDATE photos SET is_trash = 0 WHERE id = ?")
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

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
    sqlx::query("UPDATE photos SET latitude = ?, longitude = ? WHERE id = ?")
        .bind(payload.latitude)
        .bind(payload.longitude)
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

    sqlx::query("UPDATE photos SET adjustments_json = ? WHERE id = ?")
        .bind(&adj_str)
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let photo_path = std::path::Path::new(&photo.path);
    if photo_path.exists() {
        let _ = crate::services::xmp::write_xmp_sidecar(photo_path, &payload.adjustments);
    }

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
            if sqlx::query("UPDATE photos SET adjustments_json = ? WHERE id = ?")
                .bind(&adj_str)
                .bind(n)
                .execute(&state.db)
                .await
                .is_ok()
            {
                updated_count += 1;
                if let Ok(Some(path_str)) =
                    sqlx::query_scalar::<_, String>("SELECT path FROM photos WHERE id = ?")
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

    sqlx::query(&crate::db::insert_replace(
        "INSERT OR REPLACE INTO photo_people (photo_id, person_id, confidence, face_box_json) VALUES (?, ?, 1.0, ?)",
    ))
        .bind(photo.id)
        .bind(pid)
        .bind(&fbox)
        .execute(&state.db)
        .await
        .ok();

    Ok(Json(json!({
        "status": "success",
        "person_id": pid,
        "person_name": name,
        "face_box": fbox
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

    let update = sqlx::query("UPDATE photos SET filename = ?, path = ? WHERE id = ?")
        .bind(&new_filename)
        .bind(&new_path)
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
