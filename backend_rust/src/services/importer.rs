//! Shared file-import engine.
//!
//! Prism indexes media **in place** (no copying). A single media file is
//! indexed by inserting a `photos` row pointing at its absolute on-disk path,
//! pre-generating a thumbnail, and enqueueing AI analysis. This module is the
//! one implementation of that flow, shared by:
//!
//! - `POST /api/v1/photos/upload` (JSON path-indexing branch and blob branch)
//! - the watch-folder indexer (`services::watcher`)
//! - tests
//!
//! Deduplication is by absolute path: importing an already-indexed file is a
//! no-op that only backfills missing `uuid`/`file_size` (legacy rows).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use uuid::Uuid;

/// Caps concurrent background thumbnail pre-generation during batch imports so
/// Tokio's blocking pool and CPU stay responsive for interactive gallery requests.
fn import_thumb_semaphore() -> &'static tokio::sync::Semaphore {
    static SEM: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    SEM.get_or_init(|| tokio::sync::Semaphore::new(4))
}

use crate::models::Photo;
use crate::services::exif::extract_exif;
use crate::services::thumbnail::get_image_info;
use crate::AppState;

/// Image extensions accepted for in-place indexing.
pub const IMAGE_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "heic", "heif", "tif", "tiff",
];

/// Video extensions accepted for in-place indexing.
pub const VIDEO_EXTS: &[&str] = &["mp4", "mov", "m4v", "avi", "mkv", "webm", "3gp"];

/// file_extension - Lowercased extension of `path` (without the dot).
pub fn file_extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
}

/// is_importable_media - True when the path has a supported media extension.
pub fn is_importable_media(path: &Path) -> bool {
    let ext = file_extension(path);
    IMAGE_EXTS.contains(&ext.as_str()) || VIDEO_EXTS.contains(&ext.as_str())
}

/// is_video_extension - True when the path looks like a video file.
pub fn is_video_extension(path: &Path) -> bool {
    VIDEO_EXTS.contains(&file_extension(path).as_str())
}

/// is_sensitive_path - Checks if path or any of its components points to
/// sensitive system directories, hidden directories, or protected file types.
pub fn is_sensitive_path(path: &Path) -> bool {
    if crate::services::media_stream::is_sensitive_filename(path) {
        return true;
    }

    for component in path.components() {
        if let std::path::Component::Normal(comp) = component {
            let s = comp.to_string_lossy();
            if s.starts_with('.') && !s.starts_with(".tmp") {
                return true;
            }
        }
    }

    #[cfg(unix)]
    {
        let forbidden = [
            "/etc", "/proc", "/sys", "/dev", "/run", "/var/run", "/boot", "/root",
        ];
        for prefix in &forbidden {
            if path.starts_with(prefix) {
                return true;
            }
        }
    }

    false
}

/// ensure_importable_media_path - Gate for client-supplied paths before they
/// are indexed into the library.
///
/// Prism indexes media in place. Client-supplied paths are validated:
/// - Leading `~` is expanded to `$HOME`
/// - Path must exist, resolve to a regular file, and have a supported media extension
/// - Sensitive system directories (/etc, /proc, etc.), hidden folders (.ssh, .git),
///   and sensitive file types (.db, .key, .env, etc.) are strictly denied.
///
/// Returns the canonical path on success.
pub async fn ensure_importable_media_path(
    _state: &AppState,
    path: &Path,
) -> Result<PathBuf, String> {
    let expanded = expand_tilde(&path.to_string_lossy());
    let canonical = expanded
        .canonicalize()
        .map_err(|e| format!("Invalid path '{}': {}", path.to_string_lossy(), e))?;

    if !canonical.is_file() {
        return Err(format!("Not a file: {}", canonical.to_string_lossy()));
    }
    if is_sensitive_path(&canonical) {
        return Err("Access denied: sensitive file or directory".to_string());
    }
    if !is_importable_media(&canonical) {
        return Err(format!(
            "Not a supported media file: {}",
            canonical.to_string_lossy()
        ));
    }

    Ok(canonical)
}

/// import_file_checked - Validates an untrusted path with
/// [`ensure_importable_media_path`], then indexes it in place.
///
/// HTTP routes that accept a path from the caller (JSON uploads) must use
/// this instead of [`import_file`], which trusts its input for internal
/// callers such as the watch-folder indexer.
pub async fn import_file_checked(state: &AppState, path: &Path) -> Result<(Photo, bool), String> {
    let canonical = ensure_importable_media_path(state, path).await?;
    import_file(state, &canonical).await
}

/// expand_tilde - Expands a leading `~` or `~/` using `$HOME`.
///
/// Watched/excluded folder entries and manual inputs frequently use `~`
/// (the default watched folder is `~/Pictures`), while the library stores
/// absolute paths — everything that compares or matches paths must expand.
pub fn expand_tilde(path_str: &str) -> PathBuf {
    let trimmed = path_str.trim();
    if trimmed == "~" {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home);
        }
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(trimmed)
}

/// Loads a photo row and attaches its canonical thumbnail URL.
async fn load_photo_with_url(db: &crate::db::DbPool, id: i64) -> Result<Photo, String> {
    let mut photo = sqlx::query_as::<_, Photo>("SELECT * FROM photos WHERE id = ?")
        .bind(id)
        .fetch_one(db)
        .await
        .map_err(|e| e.to_string())?;
    photo.normalize_display_fields();
    Ok(photo)
}

/// import_file - Indexes one on-disk media file into the library.
///
/// Returns the indexed photo (with thumbnail URL set) and whether it was
/// newly imported. Existing rows (matched by absolute path) are returned with
/// `newly_imported = false` after backfilling any missing `uuid`/`file_size`.
pub async fn import_file(state: &AppState, target_path: &Path) -> Result<(Photo, bool), String> {
    let abs_path_str = target_path.to_string_lossy().to_string();

    if !target_path.exists() {
        return Err(format!("File not found: {}", abs_path_str));
    }

    // Never index a non-media file: a photo row is served by `/local` and
    // `/photos/:id/file`, so only allowlist extensions may enter the library.
    if !is_importable_media(target_path) {
        return Err(format!("Not a supported media file: {}", abs_path_str));
    }

    // Dedupe by absolute path; backfill uuid/file_size on legacy rows.
    if let Ok(Some(mut existing)) =
        sqlx::query_as::<_, Photo>("SELECT * FROM photos WHERE path = ?")
            .bind(&abs_path_str)
            .fetch_optional(&state.db)
            .await
    {
        let file_size = std::fs::metadata(target_path).ok().map(|m| m.len() as i64);
        let sz = existing.file_size.or(file_size);
        if existing.uuid.is_none() || existing.file_size.is_none() {
            let u = existing
                .uuid
                .clone()
                .unwrap_or_else(|| Uuid::new_v4().to_string());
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
        let p_key = existing
            .uuid
            .as_deref()
            .unwrap_or(&existing.id.to_string())
            .to_string();
        existing.url = Some(format!("/api/v1/photos/{}/thumbnail", p_key));
        return Ok((existing, false));
    }

    let filename = target_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "photo.jpg".to_string());
    let is_video = is_video_extension(target_path);
    let file_size = std::fs::metadata(target_path).ok().map(|m| m.len() as i64);
    let mime = mime_guess::from_path(target_path)
        .first_or_octet_stream()
        .to_string();

    // Dimensions: images decode through the thumbnail engine; videos keep
    // placeholder dimensions (same fallback as the upload API).
    let img_info =
        get_image_info(target_path).unwrap_or_else(|_| crate::services::thumbnail::ImageInfo {
            width: 1920,
            height: 1080,
            aspect_ratio: 1.77,
        });
    let exif = extract_exif(target_path);
    let now_str = chrono::Utc::now().to_rfc3339();
    let new_uuid = Uuid::new_v4().to_string();

    // No EXIF date: try the file name before falling back to the import time.
    let effective_date = exif
        .date_taken
        .clone()
        .or_else(|| {
            crate::services::capture_dates::filename_timestamp(&filename)
                .map(crate::services::capture_dates::as_db)
        })
        .unwrap_or_else(|| now_str.clone());
    let effective_date = effective_date.as_str();

    let insert_result = sqlx::query(
        r#"
        INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, exif_make, exif_model, exif_iso, exif_focal_length, date_taken, date, upload_date, updated_at, file_type, mime_type, file_size, latitude, longitude)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#,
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
    .bind(effective_date)
    .bind(effective_date)
    .bind(&now_str)
    .bind(&now_str)
    .bind(if is_video { "video" } else { "image" })
    .bind(&mime)
    .bind(file_size)
    .bind(exif.latitude)
    .bind(exif.longitude)
    .execute(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    let id = crate::db::last_insert_id(&insert_result);

    crate::services::motion_photo::process_motion_and_live_photo(
        &state.db,
        &state.config.thumbnails_dir,
        id,
        &new_uuid,
        &filename,
        target_path,
        is_video,
    )
    .await;

    let known_duration = if is_video {
        let info = crate::services::video_probe::probe_and_update_video_metadata(
            &state.db,
            id,
            target_path,
        )
        .await;
        crate::services::video_proxy::notify_proxy_prewarm();
        info.map(|p| p.duration)
    } else {
        None
    };

    // Pre-generate the thumbnail in the background. Videos take the ffmpeg
    // frame-extraction path; the image decoder cannot read their containers.
    let src = target_path.to_path_buf();
    let thumb_dir = state.config.thumbnails_dir.clone();
    let thumb_quality = state.config.thumb_quality.clone();
    let (_, default_dim) = crate::services::thumbnail::quality_preset(&thumb_quality);
    tokio::spawn(async move {
        let Ok(_permit) = import_thumb_semaphore().acquire().await else {
            return;
        };
        let _ = tokio::task::spawn_blocking(move || {
            let result = if is_video {
                crate::services::video_thumb::generate_video_thumbnail_with_duration(
                    &src,
                    &thumb_dir,
                    id,
                    default_dim,
                    Some(&thumb_quality),
                    known_duration,
                )
            } else {
                crate::services::thumbnail::generate_thumbnail(
                    &src,
                    &thumb_dir,
                    id,
                    default_dim,
                    Some(&thumb_quality),
                )
            };
            if let Err(err) = result {
                tracing::warn!("Thumbnail generation failed for photo {}: {}", id, err);
            }
        })
        .await;
    });

    // Enqueue for AI processing.
    crate::services::worker::enqueue_photo(&state.db, id).await;
    state.worker.notify.notify_one();

    let photo = load_photo_with_url(&state.db, id).await?;
    // Tell connected clients immediately; the SSE `status` poll alone can lag
    // behind a fast batch import by seconds.
    if let Ok(value) = serde_json::to_value(&photo) {
        crate::services::event_bus::publish_new_photo(&value);
    }
    Ok((photo, true))
}

/// BatchImportStats - Outcome counters for a batch import.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BatchImportStats {
    pub imported: usize,
    pub skipped: usize,
    pub failed: usize,
}

/// collect_media_files_public - Recursively lists importable media files under
/// `dir`, skipping hidden entries and vault/backup artifacts (but with no
/// exclusion list — used by `expand-directory`).
pub fn collect_media_files_public(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.')
            || name.ends_with(".prism_enc")
            || name.ends_with(".prism_backup")
            || name.ends_with(".prism_backup.lock")
        {
            continue;
        }
        match entry.file_type() {
            Ok(t) if t.is_dir() => collect_media_files_public(&path, out),
            Ok(t) if t.is_file() => {
                if is_importable_media(&path) {
                    out.push(path);
                }
            }
            _ => {}
        }
    }
}

/// import_batch - Imports a batch of file paths with bounded concurrency.
pub async fn import_batch(state: &AppState, paths: &[PathBuf]) -> BatchImportStats {
    const CONCURRENCY: usize = 8;
    let mut stats = BatchImportStats::default();

    for chunk in paths.chunks(CONCURRENCY) {
        let results = futures::future::join_all(chunk.iter().map(|p| import_file(state, p))).await;
        for result in results {
            match result {
                Ok((_photo, newly_imported)) => {
                    if newly_imported {
                        stats.imported += 1;
                    } else {
                        stats.skipped += 1;
                    }
                }
                Err(_) => stats.failed += 1,
            }
        }
    }

    stats
}
