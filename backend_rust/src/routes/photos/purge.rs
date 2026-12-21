use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::path::Path as FsPath;
use std::sync::Arc;

use crate::AppState;

/// Removes every piece of app-side data tied to a photo:
/// - `photos` row
/// - `photo_albums` / `photo_people` / `faces` / `background_jobs` entries
/// - dangling `cover_photo_id` references on events / video projects
/// - derived thumbnail files on disk (`{id}_thumb*.jpg`)
///
/// The actual media file at `photos.path` is NEVER touched.
pub async fn purge_photo_app_data(
    db: &SqlitePool,
    thumbnails_dir: &FsPath,
    photo_id: i64,
) -> Result<(), String> {
    // Capture source path, uuid, and motion video path before deleting rows
    // so we can clean up derived proxies, extracted motion clips, and any
    // paired hidden Live Photo video row.
    let meta: Option<(String, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT path, uuid, motion_video_path FROM photos WHERE id = ?")
            .bind(photo_id)
            .fetch_optional(db)
            .await
            .ok()
            .flatten();

    let paired_live_video_id: Option<i64> = if let Some((_, _, Some(ref mpath))) = meta {
        sqlx::query_scalar(
            "SELECT id FROM photos WHERE path = ? AND COALESCE(is_live_video, 0) = 1 LIMIT 1",
        )
        .bind(mpath)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
    } else {
        None
    };

    let mut tx = crate::db::begin_write(db)
        .await
        .map_err(|e| e.to_string())?;

    // Relational data — the schema has no FK cascades on these tables, so
    // every row must be deleted explicitly.
    sqlx::query("DELETE FROM photo_albums WHERE photo_id = ?")
        .bind(photo_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM photo_people WHERE photo_id = ?")
        .bind(photo_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM faces WHERE photo_id = ?")
        .bind(photo_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM background_jobs WHERE photo_id = ?")
        .bind(photo_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

    // Clear dangling references.
    sqlx::query("UPDATE events SET cover_photo_id = NULL WHERE cover_photo_id = ?")
        .bind(photo_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("UPDATE video_projects SET cover_photo_id = NULL WHERE cover_photo_id = ?")
        .bind(photo_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

    // The main row, last.
    sqlx::query("DELETE FROM photos WHERE id = ?")
        .bind(photo_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

    if let Some(live_vid_id) = paired_live_video_id {
        let _ = sqlx::query("DELETE FROM background_jobs WHERE photo_id = ?")
            .bind(live_vid_id)
            .execute(&mut *tx)
            .await;
        let _ = sqlx::query("DELETE FROM photos WHERE id = ?")
            .bind(live_vid_id)
            .execute(&mut *tx)
            .await;
    }

    tx.commit().await.map_err(|e| e.to_string())?;

    // Drop the vectors of the row(s) just deleted so semantic search cannot
    // return a photo that no longer exists (the HNSW graph has no delete).
    if let Some(index) = crate::services::vector_index::get_vector_index() {
        index.remove(photo_id);
        if let Some(live_vid_id) = paired_live_video_id {
            index.remove(live_vid_id);
        }
    }

    // Derived files on disk (media file + .xmp sidecar are NEVER touched):
    // - thumbnails: all size variants share the `{id}_thumb` prefix
    // - segmentation masks: `mask_{id}_background[_model].png` under masks dir
    // - extracted motion clips: `<thumbnails_dir>/motion/{uuid}.mp4`
    // - transcoded video proxies: `video_proxy::proxy_path_for(&path, h)`
    let dir = thumbnails_dir.to_path_buf();
    let thumb_prefix = format!("{}_thumb", photo_id);
    let mask_prefix = format!("mask_{}_", photo_id);
    let live_thumb_prefix = paired_live_video_id.map(|lid| format!("{}_thumb", lid));
    let meta_clone = meta.clone();
    let _ = tokio::task::spawn_blocking(move || {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with(&thumb_prefix)
                    || name.starts_with(&mask_prefix)
                    || live_thumb_prefix
                        .as_deref()
                        .map(|p| name.starts_with(p))
                        .unwrap_or(false)
                {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        // Masks live in `<thumbnails_dir>/masks/`
        let masks_dir = dir.join("masks");
        if let Ok(entries) = std::fs::read_dir(&masks_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name.to_string_lossy().starts_with(&mask_prefix) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        // Extracted motion clip & cached video proxies
        if let Some((source_path, uuid_opt, _)) = meta_clone {
            if let Some(u) = uuid_opt {
                let motion_clip = dir.join("motion").join(format!("{}.mp4", u));
                let _ = std::fs::remove_file(motion_clip);
            }
            for h in [480u32, 720, 1080, 1440, 2160] {
                let proxy = crate::services::video_proxy::proxy_path_for(&source_path, h);
                let _ = std::fs::remove_file(proxy);
            }
        }
    })
    .await;

    Ok(())
}

/// DELETE /api/v1/photos/:uuid/purge — permanently removes ALL app-side data
/// for a photo. Lookup is by UUID only (no legacy numeric-id fallback).
pub async fn purge_photo(
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = sqlx::query_as::<_, crate::models::Photo>("SELECT * FROM photos WHERE uuid = ?")
        .bind(&uuid)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or((
            StatusCode::NOT_FOUND,
            format!("Photo with uuid '{}' not found", uuid),
        ))?;

    purge_photo_app_data(&state.db, &state.config.thumbnails_dir, photo.id)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(
        json!({ "status": "success", "purged_uuid": photo.uuid }),
    ))
}
