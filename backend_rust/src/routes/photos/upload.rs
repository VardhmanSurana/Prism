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
    /// Walk subdirectories (default true, the historical behaviour).
    #[serde(default = "default_true")]
    pub recursive: bool,
}

fn default_true() -> bool {
    true
}

/// True when the path contains a `..` component (traversal attempt).
fn has_parent_component(path: &Path) -> bool {
    path.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
}

/// Media extension (lowercase, without the dot) from the importer allowlist.
fn allowed_media_extension(path: &Path) -> Option<String> {
    let ext = crate::services::importer::file_extension(path);
    if crate::services::importer::IMAGE_EXTS.contains(&ext.as_str())
        || crate::services::importer::VIDEO_EXTS.contains(&ext.as_str())
    {
        Some(ext)
    } else {
        None
    }
}

/// Reduce a client-supplied filename stem to a safe token. Never returns an
/// empty string or a path separator.
fn sanitized_file_stem(stem: &str) -> String {
    let cleaned: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('_');
    if cleaned.is_empty() {
        "edited".to_string()
    } else {
        cleaned.to_string()
    }
}

/// Resolve and validate the on-disk target for an `upload_blob` request.
///
/// `original_path` and `save_as_path` are client-controlled, so both are
/// funnelled through the library allowlist (`safe_resolve_library_path`):
/// configured roots, registered external locations and registered photos,
/// with sensitive extensions rejected. A save-as target that does not exist
/// yet is gated on its (existing) parent directory, and the final filename is
/// generated server-side from an allowed media extension.
async fn resolve_blob_target_path(
    state: &Arc<AppState>,
    original_path: &str,
    is_save_as: bool,
    save_as_path: Option<&str>,
) -> Result<PathBuf, (StatusCode, String)> {
    let original_raw = Path::new(original_path);
    if original_path.trim().is_empty() || has_parent_component(original_raw) {
        return Err((StatusCode::BAD_REQUEST, "Invalid original_path".to_string()));
    }

    // In-place edits overwrite the original, so it must be a real media file
    // inside a registered root.
    let original = crate::routes::photos::safe_resolve_library_path(original_path, state).await?;
    if !original.is_file() {
        return Err((
            StatusCode::BAD_REQUEST,
            "original_path is not a file".to_string(),
        ));
    }
    if allowed_media_extension(&original).is_none() {
        return Err((
            StatusCode::BAD_REQUEST,
            "original_path is not a supported media file".to_string(),
        ));
    }

    if !is_save_as {
        return Ok(original);
    }

    let requested = save_as_path.map(str::trim).filter(|s| !s.is_empty());
    let target = match requested {
        // No name supplied: save next to the original (already validated).
        None => {
            let parent = original.parent().unwrap_or_else(|| Path::new("."));
            let stem = sanitized_file_stem(
                original
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("edited"),
            );
            let ext = allowed_media_extension(&original).unwrap_or_else(|| "jpg".to_string());
            parent.join(format!("{stem}_edited_{}.{ext}", Utc::now().timestamp()))
        }
        Some(raw) => {
            let requested_path = Path::new(raw);
            if has_parent_component(requested_path) {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "save_as_path must not contain '..'".to_string(),
                ));
            }
            if requested_path.is_absolute() {
                // Absolute targets are only accepted when their parent
                // directory is an allowed root (checked below).
                requested_path.to_path_buf()
            } else {
                // Relative names stay next to the validated original.
                original
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join(requested_path)
            }
        }
    };

    // The client-supplied name is never trusted for the bytes written: keep
    // only its stem as a sanitized token and require an allowed media
    // extension (existing targets must also be media).
    let extension = match allowed_media_extension(&target) {
        Some(ext) => ext,
        None if target.extension().is_none() => {
            allowed_media_extension(&original).unwrap_or_else(|| "jpg".to_string())
        }
        None => {
            return Err((
                StatusCode::BAD_REQUEST,
                "save_as_path must use a supported media extension".to_string(),
            ))
        }
    };
    let stem = sanitized_file_stem(
        target
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("edited"),
    );
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or((
            StatusCode::BAD_REQUEST,
            "save_as_path has no parent directory".to_string(),
        ))?;

    // Existing targets must themselves live in an allowed root.
    if target.exists() {
        let canonical =
            crate::routes::photos::safe_resolve_library_path(&target.to_string_lossy(), state)
                .await?;
        if !canonical.is_file() {
            return Err((
                StatusCode::BAD_REQUEST,
                "save_as_path is not a file".to_string(),
            ));
        }
        return Ok(canonical);
    }

    // New target: the parent must be the original's folder (the "save next to
    // the original" case, authorised by the registered photo) or an allowed
    // root. Canonicalization keeps symlinked parents from escaping either.
    let parent_canonical = parent
        .canonicalize()
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let original_parent = original.parent().unwrap_or_else(|| Path::new("."));
    if !parent_canonical.starts_with(original_parent) {
        crate::routes::photos::safe_resolve_library_path(
            &parent_canonical.to_string_lossy(),
            state,
        )
        .await?;
    }
    let mut final_path = parent_canonical.join(format!("{stem}.{extension}"));
    if final_path.exists() {
        final_path = parent_canonical.join(format!(
            "{stem}_{}.{extension}",
            Utc::now().timestamp_millis()
        ));
    }
    Ok(final_path)
}

/// upload_photo - Performs upload photo (JSON path, multipart form-data, or raw binary).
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
        let payload: UploadJsonPayload = serde_json::from_slice(&body).map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                format!("Invalid JSON payload: {}", e),
            )
        })?;

        let raw_path = payload.file_path.or(payload.path).ok_or((
            StatusCode::BAD_REQUEST,
            "Missing file_path in payload".to_string(),
        ))?;

        tracing::info!("Importing media path: {}", raw_path);
        let (photo, newly_imported) =
            crate::services::importer::import_file_checked(&state, Path::new(&raw_path))
                .await
                .map_err(|e| {
                    tracing::warn!("Failed to import path '{}': {}", raw_path, e);
                    if e.starts_with("File not found") {
                        (StatusCode::NOT_FOUND, e)
                    } else if e.starts_with("Access denied") {
                        (StatusCode::FORBIDDEN, e)
                    } else if e.starts_with("Invalid path") || e.starts_with("Not a") {
                        (StatusCode::BAD_REQUEST, e)
                    } else {
                        (StatusCode::INTERNAL_SERVER_ERROR, e)
                    }
                })?;

        tracing::info!(
            "Import photo success: id={}, uuid={:?}, newly_imported={}, path={}",
            photo.id,
            photo.uuid,
            newly_imported,
            photo.path
        );
        return Ok(Json(photo));
    }

    // Multipart branch: extract file payload from FormData
    if content_type.contains("multipart/form-data") {
        let boundary = multer::parse_boundary(content_type).map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                format!("Invalid multipart boundary: {}", e),
            )
        })?;
        let stream = futures::stream::once(futures::future::ready(Ok::<_, std::io::Error>(body)));
        let mut mp = multer::Multipart::new(stream, boundary);

        let mut file_bytes: Option<Bytes> = None;
        let mut original_filename: Option<String> = None;

        while let Ok(Some(field)) = mp.next_field().await {
            let name = field.name().unwrap_or("").to_string();
            if name == "file" {
                if let Some(fn_str) = field.file_name() {
                    original_filename = Some(fn_str.to_string());
                }
                file_bytes = field.bytes().await.ok();
                break;
            }
        }

        let bytes = file_bytes.ok_or((
            StatusCode::BAD_REQUEST,
            "Missing 'file' field in multipart payload".to_string(),
        ))?;
        if bytes.is_empty() {
            return Err((
                StatusCode::BAD_REQUEST,
                "Uploaded file is empty".to_string(),
            ));
        }

        let orig_name = original_filename.as_deref().unwrap_or("upload.jpg");
        let ext = Path::new(orig_name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("jpg")
            .to_lowercase();
        let safe_ext = if crate::services::importer::IMAGE_EXTS.contains(&ext.as_str())
            || crate::services::importer::VIDEO_EXTS.contains(&ext.as_str())
        {
            ext
        } else {
            "jpg".to_string()
        };

        let upload_filename = format!(
            "upload_{}_{}.{}",
            chrono::Utc::now().timestamp_millis(),
            &Uuid::new_v4().to_string()[..8],
            safe_ext
        );
        fs::create_dir_all(&state.config.upload_dir).map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to create upload dir: {}", e),
            )
        })?;
        let target_path = state.config.upload_dir.join(&upload_filename);
        fs::write(&target_path, &bytes).map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to write uploaded file: {}", e),
            )
        })?;

        tracing::info!(
            "Received multipart upload, saved to {}",
            target_path.display()
        );
        let (photo, newly_imported) = crate::services::importer::import_file(&state, &target_path)
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Failed to index uploaded file: {}", e),
                )
            })?;

        tracing::info!(
            "Multipart upload indexed photo id={}, newly_imported={}",
            photo.id,
            newly_imported
        );
        return Ok(Json(photo));
    }

    // Raw binary blob upload branch: write the body to the uploads dir.
    let ext = if content_type.contains("png") {
        "png"
    } else if content_type.contains("webp") {
        "webp"
    } else if content_type.contains("gif") {
        "gif"
    } else if content_type.contains("mp4") {
        "mp4"
    } else {
        "jpg"
    };

    let upload_filename = format!(
        "upload_{}_{}.{}",
        chrono::Utc::now().timestamp_millis(),
        &Uuid::new_v4().to_string()[..8],
        ext
    );
    fs::create_dir_all(&state.config.upload_dir).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to create upload dir: {}", e),
        )
    })?;
    let target_path = state.config.upload_dir.join(&upload_filename);
    fs::write(&target_path, &body).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to write uploaded file: {}", e),
        )
    })?;

    tracing::info!(
        "Received raw binary upload, saved to {}",
        target_path.display()
    );
    let (photo, newly_imported) = crate::services::importer::import_file(&state, &target_path)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to index uploaded file: {}", e),
            )
        })?;

    tracing::info!(
        "Raw upload indexed photo id={}, newly_imported={}",
        photo.id,
        newly_imported
    );
    Ok(Json(photo))
}

/// upload_blob - Performs upload blob.
pub async fn upload_blob(
    State(state): State<Arc<AppState>>,
    crate::routes::auth::OptPrincipal(principal): crate::routes::auth::OptPrincipal,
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
    let orig =
        original_path.ok_or((StatusCode::BAD_REQUEST, "Missing original_path".to_string()))?;

    // Both paths are client-supplied: never write them verbatim.
    let target_path =
        resolve_blob_target_path(&state, &orig, is_save_as, save_as_path.as_deref()).await?;

    fs::write(&target_path, bytes)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let filename = target_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "edited.jpg".to_string());
    let abs_path_str = target_path.to_string_lossy().to_string();
    let file_size = fs::metadata(&target_path).map(|m| m.len() as i64).ok();

    let img_info =
        get_image_info(&target_path).unwrap_or_else(|_| crate::services::thumbnail::ImageInfo {
            width: 1920,
            height: 1080,
            aspect_ratio: 1.77,
        });
    let exif = extract_exif(&target_path);
    let now_str = Utc::now().to_rfc3339();

    let new_uuid = Uuid::new_v4().to_string();

    if let Ok(Some(mut existing)) =
        sqlx::query_as::<_, Photo>("SELECT * FROM photos WHERE path = ?")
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

        let p_key = existing
            .uuid
            .as_deref()
            .unwrap_or(&existing.id.to_string())
            .to_string();
        existing.url = Some(format!("/api/v1/photos/{}/thumbnail?h={}", p_key, new_hash));
        return Ok(Json(existing));
    }

    let id_result = sqlx::query(
        r#"
        INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, exif_make, exif_model, exif_iso, exif_focal_length, date_taken, date, upload_date, updated_at, file_type, mime_type, file_size)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'image', 'image/jpeg', ?)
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
    .bind(&now_str)
    .bind(file_size)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let id = crate::db::last_insert_id(&id_result);
    // Per-user libraries: the importer owns the photo. Shared mode is a no-op.
    let _ = crate::services::library_scope::assign_owner(&state.db, id, principal.as_ref()).await;

    crate::services::motion_photo::process_motion_and_live_photo(
        &state.db,
        &state.config.thumbnails_dir,
        id,
        &new_uuid,
        &filename,
        &target_path,
        false,
    )
    .await;

    let mut photo = sqlx::query_as::<_, Photo>("SELECT * FROM photos WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let p_key = photo
        .uuid
        .as_deref()
        .unwrap_or(&photo.id.to_string())
        .to_string();
    photo.url = Some(format!("/api/v1/photos/{}/thumbnail", p_key));

    // Pre-generate thumbnail in background for newly saved blob
    let src_path = target_path.clone();
    let thumb_dir = state.config.thumbnails_dir.clone();
    let photo_id = photo.id;
    let thumb_quality = state.config.thumb_quality.clone();
    tokio::task::spawn_blocking(move || {
        let _ = crate::services::thumbnail::generate_thumbnail(
            &src_path,
            &thumb_dir,
            photo_id,
            400,
            Some(&thumb_quality),
        );
    });

    // Enqueue for 4-stage AI processing
    crate::services::worker::enqueue_photo(&state.db, photo.id).await;
    state.worker.notify.notify_one();

    Ok(Json(photo))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_traversal_components_are_detected() {
        assert!(has_parent_component(Path::new("../etc/passwd")));
        assert!(has_parent_component(Path::new("uploads/../../etc/passwd")));
        assert!(has_parent_component(Path::new("/tmp/a/../b.jpg")));
        assert!(!has_parent_component(Path::new("/tmp/photo.jpg")));
        assert!(!has_parent_component(Path::new("nested/photo.jpg")));
    }

    #[test]
    fn filename_stems_are_sanitized_server_side() {
        assert_eq!(sanitized_file_stem("holiday photo"), "holiday_photo");
        assert_eq!(sanitized_file_stem("../../etc/passwd"), "etc_passwd");
        assert_eq!(sanitized_file_stem(".."), "edited");
        assert_eq!(sanitized_file_stem(""), "edited");
        assert!(!sanitized_file_stem("a/b\\c").contains('/'));
    }

    #[test]
    fn only_allowlisted_media_extensions_pass() {
        assert_eq!(
            allowed_media_extension(Path::new("photo.JPG")),
            Some("jpg".to_string())
        );
        assert_eq!(
            allowed_media_extension(Path::new("clip.mp4")),
            Some("mp4".to_string())
        );
        assert_eq!(allowed_media_extension(Path::new("evil.sh")), None);
        assert_eq!(allowed_media_extension(Path::new("prism.db")), None);
        assert_eq!(allowed_media_extension(Path::new("no_extension")), None);
    }
}

/// expand_directory - Recursively scans a directory for importable media files.
pub async fn expand_directory(
    Json(payload): Json<ExpandDirectoryRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let folder_path = crate::services::importer::expand_tilde(&payload.file_path);
    if !folder_path.exists() {
        return Err((StatusCode::NOT_FOUND, "Path not found on disk".to_string()));
    }
    let canonical = folder_path.canonicalize().map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            format!("Invalid directory path: {}", e),
        )
    })?;

    if !canonical.is_dir() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Path is not a directory".to_string(),
        ));
    }
    if crate::services::importer::is_sensitive_path(&canonical) {
        return Err((
            StatusCode::FORBIDDEN,
            "Access denied: sensitive directory".to_string(),
        ));
    }

    // Shared media walker (same rules as the watch-folder indexer: skips
    // hidden entries and vault/backup artifacts); non-recursive lists one level.
    let mut media_files = Vec::new();
    if payload.recursive {
        crate::services::importer::collect_media_files_public(&canonical, &mut media_files);
    } else if let Ok(entries) = std::fs::read_dir(&canonical) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && crate::services::importer::is_importable_media(&path) {
                media_files.push(path);
            }
        }
    }

    tracing::info!(
        "Expanded directory '{}' into {} media files",
        canonical.display(),
        media_files.len()
    );

    Ok(Json(json!({
        "files": media_files
    })))
}

/// import_batch - Indexes a batch of on-disk media paths (bounded concurrency).
pub async fn import_batch(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ImportBatchRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if payload.paths.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "paths must not be empty".to_string(),
        ));
    }
    let paths: Vec<std::path::PathBuf> = payload
        .paths
        .iter()
        .map(|p| crate::services::importer::expand_tilde(p))
        .collect();
    let stats = crate::services::importer::import_batch(&state, &paths).await;
    Ok(Json(json!({
        "imported": stats.imported,
        "skipped": stats.skipped,
        "failed": stats.failed,
        "total": paths.len(),
    })))
}

#[derive(Deserialize)]
pub struct ImportBatchRequest {
    pub paths: Vec<String>,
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
    crate::routes::auth::OptPrincipal(principal): crate::routes::auth::OptPrincipal,
    Json(payload): Json<ImportUrlPayload>,
) -> Result<Json<Photo>, (StatusCode, String)> {
    let raw_url = payload.url.trim();
    if !raw_url.starts_with("http://") && !raw_url.starts_with("https://") {
        return Err((
            StatusCode::BAD_REQUEST,
            "URL must start with http:// or https://".to_string(),
        ));
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to create HTTP client: {}", e),
            )
        })?;

    let res = client
        .get(raw_url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (compatible; Prism/1.0; +https://prism.local)",
        )
        .send()
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                format!("Failed to fetch URL: {}", e),
            )
        })?;

    if !res.status().is_success() {
        return Err((
            StatusCode::BAD_GATEWAY,
            format!("Remote server returned status {}", res.status()),
        ));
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

    let bytes = res.bytes().await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            format!("Failed to download image bytes: {}", e),
        )
    })?;

    if bytes.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Downloaded file is empty".to_string(),
        ));
    }

    let uuid_str = Uuid::new_v4().to_string();
    let filename = format!(
        "web_import_{}_{}.{}",
        Utc::now().timestamp_millis(),
        &uuid_str[..8],
        ext
    );
    fs::create_dir_all(&state.config.upload_dir).ok();
    let target_path = state.config.upload_dir.join(&filename);

    fs::write(&target_path, &bytes)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let abs_path_str = target_path.to_string_lossy().to_string();
    let file_size = Some(bytes.len() as i64);

    let is_video = ext == "mp4";
    let mime = if is_video {
        "video/mp4".to_string()
    } else {
        format!("image/{}", if ext == "jpg" { "jpeg" } else { ext })
    };

    let img_info =
        get_image_info(&target_path).unwrap_or_else(|_| crate::services::thumbnail::ImageInfo {
            width: 1920,
            height: 1080,
            aspect_ratio: 1.77,
        });
    let exif = extract_exif(&target_path);
    let now_str = Utc::now().to_rfc3339();

    let id_result = sqlx::query(
        r#"
        INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, exif_make, exif_model, exif_iso, exif_focal_length, date_taken, date, upload_date, updated_at, file_type, mime_type, file_size, latitude, longitude)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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
    .bind(exif.date_taken.as_deref().unwrap_or(&now_str))
    .bind(exif.date_taken.as_deref().unwrap_or(&now_str))
    .bind(&now_str)
    .bind(&now_str)
    .bind(if is_video { "video" } else { "image" })
    .bind(&mime)
    .bind(file_size)
    .bind(exif.latitude)
    .bind(exif.longitude)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let id = crate::db::last_insert_id(&id_result);
    // Per-user libraries: the importer owns the photo. Shared mode is a no-op.
    let _ = crate::services::library_scope::assign_owner(&state.db, id, principal.as_ref()).await;

    crate::services::motion_photo::process_motion_and_live_photo(
        &state.db,
        &state.config.thumbnails_dir,
        id,
        &uuid_str,
        &filename,
        &target_path,
        is_video,
    )
    .await;

    let known_duration = if is_video {
        let info = crate::services::video_probe::probe_and_update_video_metadata(
            &state.db,
            id,
            &target_path,
        )
        .await;
        crate::services::video_proxy::notify_proxy_prewarm();
        info.map(|p| p.duration)
    } else {
        None
    };

    let mut photo = sqlx::query_as::<_, Photo>("SELECT * FROM photos WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let p_key = photo
        .uuid
        .as_deref()
        .unwrap_or(&photo.id.to_string())
        .to_string();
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
            crate::services::video_thumb::generate_video_thumbnail_with_duration(
                &src_path,
                &thumb_dir,
                photo_id,
                400,
                Some(&thumb_quality),
                known_duration,
            )
        } else {
            crate::services::thumbnail::generate_thumbnail(
                &src_path,
                &thumb_dir,
                photo_id,
                400,
                Some(&thumb_quality),
            )
        };
        if let Err(err) = result {
            tracing::warn!(
                "Thumbnail generation failed for photo {}: {}",
                photo_id,
                err
            );
        }
    });

    // Enqueue for 4-stage AI processing
    crate::services::worker::enqueue_photo(&state.db, photo.id).await;
    state.worker.notify.notify_one();

    Ok(Json(photo))
}
