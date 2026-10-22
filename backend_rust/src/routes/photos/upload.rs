use axum::{
    body::Bytes,
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

use crate::models::Photo;
use crate::services::exif::extract_exif;
use crate::services::thumbnail::get_image_info;
use crate::AppState;

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct UploadJsonPayload {
    pub file_path: Option<String>,
    pub path: Option<String>,
    pub resize_width: Option<u32>,
}

#[derive(Deserialize)]
pub struct ExpandDirectoryRequest {
    pub file_path: String,
}

/// upload_photo - Performs upload photo.
pub async fn upload_photo(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Photo>, (StatusCode, String)> {
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    // JSON branch: index an existing on-disk file in place.
    if content_type.contains("application/json") {
        let payload: UploadJsonPayload = serde_json::from_slice(&body)
            .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid JSON payload: {}", e)))?;

        let raw_path = payload
            .file_path
            .or(payload.path)
            .ok_or((StatusCode::BAD_REQUEST, "Missing file_path in payload".to_string()))?;

        // Shared in-place indexing flow (dedupe, EXIF, thumbnail, AI enqueue).
        let (photo, _newly_imported) = crate::services::importer::import_file(&state, Path::new(&raw_path))
            .await
            .map_err(|e| {
                if e.starts_with("File not found") {
                    (StatusCode::NOT_FOUND, e)
                } else {
                    (StatusCode::INTERNAL_SERVER_ERROR, e)
                }
            })?;
        return Ok(Json(photo));
    }

    // Blob upload branch: write the body to the uploads dir.
    let upload_filename = format!("upload_{}.jpg", chrono::Utc::now().timestamp_millis());
    fs::create_dir_all(&state.config.upload_dir).ok();
    let target_path = state.config.upload_dir.join(&upload_filename);
    fs::write(&target_path, body).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let filename = target_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "photo.jpg".to_string());

    let abs_path_str = target_path.to_string_lossy().to_string();
    let file_size = fs::metadata(&target_path).map(|m| m.len() as i64).ok();

    if let Ok(Some(mut existing)) = sqlx::query_as::<_, Photo>("SELECT * FROM photos WHERE path = ?")
        .bind(&abs_path_str)
        .fetch_optional(&state.db)
        .await
    {
        let sz = existing.file_size.or(file_size);
        if existing.uuid.is_none() || existing.file_size.is_none() {
            let u = existing.uuid.clone().unwrap_or_else(|| Uuid::new_v4().to_string());
            sqlx::query("UPDATE photos SET uuid = ?, file_size = ? WHERE id = ?")
                .bind(&u)
                .bind(sz)
                .bind(existing.id)
                .execute(&state.db)
                .await
                .ok();
            existing.uuid = Some(u);
            existing.file_size = sz;
        }
        let p_key = existing.uuid.as_deref().unwrap_or(&existing.id.to_string()).to_string();
        existing.url = Some(format!("/api/v1/photos/{}/thumbnail", p_key));
        if existing.date_taken.is_none() {
            existing.date_taken = Some(Utc::now());
        }
        return Ok(Json(existing));
    }

    let img_info = get_image_info(&target_path).unwrap_or_else(|_| crate::services::thumbnail::ImageInfo {
        width: 1920,
        height: 1080,
        aspect_ratio: 1.77,
    });
    let exif = extract_exif(&target_path);
    let now_str = Utc::now().to_rfc3339();
    let new_uuid = Uuid::new_v4().to_string();

    let id = sqlx::query(
        r#"
        INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, exif_make, exif_model, exif_iso, exif_focal_length, date_taken, date, upload_date, file_type, mime_type, file_size)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'image', 'image/jpeg', ?)
        "#
    )
    .bind(&new_uuid)
    .bind(&filename)
    .bind(&abs_path_str)
    .bind(img_info.width as i32)
    .bind(img_info.height as i32)
    .bind(img_info.aspect_ratio)
    .bind(&exif.make)
    .bind(&exif.model)
    .bind(&exif.iso)
    .bind(&exif.focal_length)
    .bind(&now_str)
    .bind(&now_str)
    .bind(&now_str)
    .bind(file_size)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .last_insert_rowid();

    let mut photo = sqlx::query_as::<_, Photo>("SELECT * FROM photos WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let p_key = photo.uuid.as_deref().unwrap_or(&photo.id.to_string()).to_string();
    photo.url = Some(format!("/api/v1/photos/{}/thumbnail", p_key));

    if photo.date_taken.is_none() {
        photo.date_taken = Some(Utc::now());
    }
    if photo.date.is_none() {
        photo.date = photo.date_taken;
    }

    crate::services::webhooks::WebhookService::dispatch_event(
        &state.db,
        "photo.imported",
        serde_json::json!({
            "id": photo.id,
            "uuid": photo.uuid,
            "filename": photo.filename,
            "path": photo.path
        }),
    )
    .await;

    // Pre-generate thumbnail in background so grid loads instantly
    let src_path = target_path.clone();
    let thumb_dir = state.config.thumbnails_dir.clone();
    let photo_id = photo.id;
    let thumb_quality = state.config.thumb_quality.clone();
    tokio::task::spawn_blocking(move || {
        let _ = crate::services::thumbnail::generate_thumbnail(&src_path, &thumb_dir, photo_id, 400, Some(&thumb_quality));
    });

    // Enqueue for 4-stage AI processing
    crate::services::worker::enqueue_photo(&state.db, photo.id).await;
    state.worker.notify.notify_one();

    Ok(Json(photo))
}

/// upload_blob - Performs upload blob.
pub async fn upload_blob(
    State(state): State<Arc<AppState>>,
    mut multipart: axum::extract::Multipart,
) -> Result<Json<Photo>, (StatusCode, String)> {
    let mut file_bytes: Option<Bytes> = None;
    let mut original_path: Option<String> = None;
    let mut is_save_as = false;
    let mut save_as_path: Option<String> = None;

    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        if name == "file" {
            file_bytes = field.bytes().await.ok();
        } else if name == "original_path" {
            original_path = field.text().await.ok();
        } else if name == "is_save_as" {
            let txt = field.text().await.unwrap_or_default();
            is_save_as = txt == "true";
        } else if name == "save_as_path" {
            save_as_path = field.text().await.ok();
        }
    }

    let bytes = file_bytes.ok_or((StatusCode::BAD_REQUEST, "Missing file".to_string()))?;
    let orig = original_path.ok_or((StatusCode::BAD_REQUEST, "Missing original_path".to_string()))?;

    let target_path_str = if is_save_as {
        if let Some(sp) = save_as_path {
            sp
        } else {
            let path_buf = PathBuf::from(&orig);
            let parent = path_buf.parent().unwrap_or_else(|| std::path::Path::new("."));
            let file_stem = path_buf.file_stem().and_then(|s| s.to_str()).unwrap_or("edited");
            let ext = path_buf.extension().and_then(|s| s.to_str()).unwrap_or("jpg");
            parent.join(format!("{}_edited_{}.{}", file_stem, Utc::now().timestamp(), ext)).to_string_lossy().to_string()
        }
    } else {
        orig.clone()
    };

    let target_path = PathBuf::from(&target_path_str);
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent).ok();
    }

    fs::write(&target_path, bytes).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let filename = target_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "edited.jpg".to_string());
    let abs_path_str = target_path.to_string_lossy().to_string();
    let file_size = fs::metadata(&target_path).map(|m| m.len() as i64).ok();

    let img_info = get_image_info(&target_path).unwrap_or_else(|_| crate::services::thumbnail::ImageInfo {
        width: 1920,
        height: 1080,
        aspect_ratio: 1.77,
    });
    let exif = extract_exif(&target_path);
    let now_str = Utc::now().to_rfc3339();

    let new_uuid = Uuid::new_v4().to_string();

    if let Ok(Some(mut existing)) = sqlx::query_as::<_, Photo>("SELECT * FROM photos WHERE path = ?")
        .bind(&abs_path_str)
        .fetch_optional(&state.db)
        .await
    {
        // Remove old cached thumbnails so they regenerate with the newly edited image
        if let Ok(entries) = fs::read_dir(&state.config.thumbnails_dir) {
            let prefix = format!("{}_thumb", existing.id);
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str() {
                    if name.starts_with(&prefix) {
                        fs::remove_file(entry.path()).ok();
                    }
                }
            }
        }

        let new_hash = Utc::now().timestamp_millis().to_string();
        sqlx::query("UPDATE photos SET width = ?, height = ?, aspect_ratio = ?, hash = ?, file_size = ? WHERE id = ?")
            .bind(img_info.width as i32)
            .bind(img_info.height as i32)
            .bind(img_info.aspect_ratio)
            .bind(&new_hash)
            .bind(file_size)
            .bind(existing.id)
            .execute(&state.db)
            .await
            .ok();

        existing.width = img_info.width as i64;
        existing.height = img_info.height as i64;
        existing.aspect_ratio = img_info.aspect_ratio;
        existing.hash = Some(new_hash.clone());
        existing.file_size = file_size;

        let p_key = existing.uuid.as_deref().unwrap_or(&existing.id.to_string()).to_string();
        existing.url = Some(format!("/api/v1/photos/{}/thumbnail?h={}", p_key, new_hash));
        return Ok(Json(existing));
    }

    let id = sqlx::query(
        r#"
        INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, exif_make, exif_model, exif_iso, exif_focal_length, date_taken, date, upload_date, file_type, mime_type, file_size)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'image', 'image/jpeg', ?)
        "#
    )
    .bind(&new_uuid)
    .bind(&filename)
    .bind(&abs_path_str)
    .bind(img_info.width as i32)
    .bind(img_info.height as i32)
    .bind(img_info.aspect_ratio)
    .bind(&exif.make)
    .bind(&exif.model)
    .bind(&exif.iso)
    .bind(&exif.focal_length)
    .bind(&now_str)
    .bind(&now_str)
    .bind(&now_str)
    .bind(file_size)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .last_insert_rowid();

    let mut photo = sqlx::query_as::<_, Photo>("SELECT * FROM photos WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let p_key = photo.uuid.as_deref().unwrap_or(&photo.id.to_string()).to_string();
    photo.url = Some(format!("/api/v1/photos/{}/thumbnail", p_key));

    // Pre-generate thumbnail in background for newly saved blob
    let src_path = target_path.clone();
    let thumb_dir = state.config.thumbnails_dir.clone();
    let photo_id = photo.id;
    let thumb_quality = state.config.thumb_quality.clone();
    tokio::task::spawn_blocking(move || {
        let _ = crate::services::thumbnail::generate_thumbnail(&src_path, &thumb_dir, photo_id, 400, Some(&thumb_quality));
    });

    // Enqueue for 4-stage AI processing
    crate::services::worker::enqueue_photo(&state.db, photo.id).await;
    state.worker.notify.notify_one();

    Ok(Json(photo))
}

/// expand_directory - Performs expand directory.
pub async fn expand_directory(
    Json(payload): Json<ExpandDirectoryRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let folder_path = PathBuf::from(&payload.file_path);
    if !folder_path.exists() {
        return Err((StatusCode::NOT_FOUND, "Path not found on disk".to_string()));
    }
    if !folder_path.is_dir() {
        return Err((StatusCode::BAD_REQUEST, "Path is not a directory".to_string()));
    }

    // Shared recursive walker (same rules as the watch-folder indexer:
    // skips hidden entries and vault/backup artifacts).
    let mut media_files = Vec::new();
    crate::services::importer::collect_media_files_public(&folder_path, &mut media_files);

    Ok(Json(json!({
        "files": media_files
    })))
}

/// unload_inpaint - Performs unload inpaint.
pub async fn unload_inpaint() -> Json<Value> {
    Json(crate::services::editor_models::unload_all().await)
}

#[derive(Deserialize)]
pub struct ImportUrlPayload {
    pub url: String,
}

/// import_from_url - Downloads media from a web URL and ingests it into the library.
pub async fn import_from_url(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ImportUrlPayload>,
) -> Result<Json<Photo>, (StatusCode, String)> {
    let raw_url = payload.url.trim();
    if !raw_url.starts_with("http://") && !raw_url.starts_with("https://") {
        return Err((StatusCode::BAD_REQUEST, "URL must start with http:// or https://".to_string()));
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to create HTTP client: {}", e)))?;

    let res = client
        .get(raw_url)
        .header("User-Agent", "Mozilla/5.0 (compatible; Prism/1.0; +https://prism.local)")
        .send()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, format!("Failed to fetch URL: {}", e)))?;

    if !res.status().is_success() {
        return Err((StatusCode::BAD_GATEWAY, format!("Remote server returned status {}", res.status())));
    }

    let content_type = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let ext = if content_type.contains("png") {
        "png"
    } else if content_type.contains("webp") {
        "webp"
    } else if content_type.contains("gif") {
        "gif"
    } else if content_type.contains("avif") {
        "avif"
    } else if content_type.contains("mp4") || content_type.contains("video/mp4") {
        "mp4"
    } else if let Ok(parsed) = reqwest::Url::parse(raw_url) {
        let path = parsed.path().to_lowercase();
        if path.ends_with(".png") {
            "png"
        } else if path.ends_with(".webp") {
            "webp"
        } else if path.ends_with(".avif") {
            "avif"
        } else if path.ends_with(".gif") {
            "gif"
        } else if path.ends_with(".mp4") {
            "mp4"
        } else {
            "jpg"
        }
    } else {
        "jpg"
    };

    let bytes = res
        .bytes()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, format!("Failed to download image bytes: {}", e)))?;

    if bytes.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Downloaded file is empty".to_string()));
    }

    let uuid_str = Uuid::new_v4().to_string();
    let filename = format!("web_import_{}_{}.{}", Utc::now().timestamp_millis(), &uuid_str[..8], ext);
    fs::create_dir_all(&state.config.upload_dir).ok();
    let target_path = state.config.upload_dir.join(&filename);

    fs::write(&target_path, &bytes).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let abs_path_str = target_path.to_string_lossy().to_string();
    let file_size = Some(bytes.len() as i64);

    let is_video = ext == "mp4";
    let mime = if is_video {
        "video/mp4".to_string()
    } else {
        format!("image/{}", if ext == "jpg" { "jpeg" } else { ext })
    };

    let img_info = get_image_info(&target_path).unwrap_or_else(|_| crate::services::thumbnail::ImageInfo {
        width: 1920,
        height: 1080,
        aspect_ratio: 1.77,
    });
    let exif = extract_exif(&target_path);
    let now_str = Utc::now().to_rfc3339();

    let id = sqlx::query(
        r#"
        INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, exif_make, exif_model, exif_iso, exif_focal_length, date_taken, date, upload_date, file_type, mime_type, file_size)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#
    )
    .bind(&uuid_str)
    .bind(&filename)
    .bind(&abs_path_str)
    .bind(img_info.width as i32)
    .bind(img_info.height as i32)
    .bind(img_info.aspect_ratio)
    .bind(&exif.make)
    .bind(&exif.model)
    .bind(&exif.iso)
    .bind(&exif.focal_length)
    .bind(&now_str)
    .bind(&now_str)
    .bind(&now_str)
    .bind(if is_video { "video" } else { "image" })
    .bind(&mime)
    .bind(file_size)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .last_insert_rowid();

    let mut photo = sqlx::query_as::<_, Photo>("SELECT * FROM photos WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let p_key = photo.uuid.as_deref().unwrap_or(&photo.id.to_string()).to_string();
    photo.url = Some(format!("/api/v1/photos/{}/thumbnail", p_key));
    if is_video {
        photo.animated_url = Some(format!("/api/v1/photos/{}/animated", p_key));
    }

    if photo.date_taken.is_none() {
        photo.date_taken = Some(Utc::now());
    }
    if photo.date.is_none() {
        photo.date = photo.date_taken;
    }

    crate::services::webhooks::WebhookService::dispatch_event(
        &state.db,
        "photo.imported",
        serde_json::json!({
            "id": photo.id,
            "uuid": photo.uuid,
            "filename": photo.filename,
            "path": photo.path,
            "source_url": raw_url,
        }),
    )
    .await;

    // Pre-generate thumbnail in background. Videos need the ffmpeg frame
    // extractor; the image decoder cannot read their containers.
    let src_path = target_path.clone();
    let thumb_dir = state.config.thumbnails_dir.clone();
    let photo_id = photo.id;
    let thumb_quality = state.config.thumb_quality.clone();
    tokio::task::spawn_blocking(move || {
        let result = if is_video {
            crate::services::video_thumb::generate_video_thumbnail(&src_path, &thumb_dir, photo_id, 400, Some(&thumb_quality))
        } else {
            crate::services::thumbnail::generate_thumbnail(&src_path, &thumb_dir, photo_id, 400, Some(&thumb_quality))
        };
        if let Err(err) = result {
            tracing::warn!("Thumbnail generation failed for photo {}: {}", photo_id, err);
        }
    });

    // Enqueue for 4-stage AI processing
    crate::services::worker::enqueue_photo(&state.db, photo.id).await;
    state.worker.notify.notify_one();

    Ok(Json(photo))
}

