use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::services::importer::{is_importable_media, is_video_extension};
use crate::services::media_stream::{
    ensure_streamable_path, is_sensitive_filename, serve_seekable_file,
};
use crate::AppState;

#[derive(Debug, Deserialize)]
pub struct QuickLookQuery {
    pub path: String,
}

#[derive(Debug, Serialize)]
pub struct QuickLookExifInfo {
    pub make: Option<String>,
    pub model: Option<String>,
    pub iso: Option<i32>,
    pub focal_length: Option<f64>,
    pub date_taken: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct QuickLookInfoResponse {
    pub path: String,
    pub filename: String,
    pub file_size: u64,
    pub mime_type: String,
    pub is_video: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_secs: Option<f64>,
    pub fps: Option<f64>,
    pub date_modified: Option<String>,
    pub exif: Option<QuickLookExifInfo>,
    pub siblings: Vec<String>,
    pub current_index: usize,
    pub photo_id: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct OpenInPrismRequest {
    pub path: String,
}

/// Helper to scan sibling media files in the parent folder.
pub fn get_sibling_media_files(file_path: &Path) -> (Vec<String>, usize) {
    let parent = match file_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => return (vec![file_path.to_string_lossy().to_string()], 0),
    };

    let mut siblings = Vec::new();
    if let Ok(entries) = std::fs::read_dir(parent) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && is_importable_media(&path) && !is_sensitive_filename(&path) {
                siblings.push(path);
            }
        }
    }

    // Natural sort by filename (case-insensitive)
    siblings.sort_by(|a, b| {
        let fa = a
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        let fb = b
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        fa.cmp(&fb)
    });

    let target_canonical = file_path
        .canonicalize()
        .unwrap_or_else(|_| file_path.to_path_buf());
    let mut current_idx = 0;
    let string_siblings: Vec<String> = siblings
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            if p.canonicalize().unwrap_or_else(|_| p.clone()) == target_canonical {
                current_idx = i;
            }
            p.to_string_lossy().to_string()
        })
        .collect();

    (string_siblings, current_idx)
}

/// GET /api/v1/quicklook/info?path=...
/// Returns metadata, dimensions, EXIF, and sibling files in the same directory.
pub async fn quicklook_info(
    State(state): State<Arc<AppState>>,
    Query(query): Query<QuickLookQuery>,
) -> Result<Json<QuickLookInfoResponse>, (StatusCode, String)> {
    let target = PathBuf::from(&query.path);
    if !target.exists() {
        return Err((
            StatusCode::NOT_FOUND,
            format!("File not found: {}", query.path),
        ));
    }
    let canonical = target
        .canonicalize()
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;

    // Shared allowlist gate: configured roots, registered external locations,
    // and registered photos. Also rejects sensitive filenames.
    ensure_streamable_path(&canonical, &query.path, &state).await?;

    if !is_importable_media(&canonical) {
        return Err((
            StatusCode::BAD_REQUEST,
            "Target is not a supported media file".to_string(),
        ));
    }

    let meta = std::fs::metadata(&canonical)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let file_size = meta.len();
    let filename = canonical
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let is_video = is_video_extension(&canonical);
    let mime_type = mime_guess::from_path(&canonical)
        .first_or_octet_stream()
        .to_string();

    let date_modified = meta.modified().ok().map(|t| {
        let chrono_time: chrono::DateTime<chrono::Utc> = t.into();
        chrono_time.format("%Y-%m-%d %H:%M:%S UTC").to_string()
    });

    let mut width = None;
    let mut height = None;
    let mut duration_secs = None;
    let mut fps = None;
    let mut exif_info = None;

    if is_video {
        if let Ok(info) =
            crate::services::video_probe::probe_video_blocking(&canonical.to_string_lossy())
        {
            width = Some(info.width);
            height = Some(info.height);
            duration_secs = Some(info.duration);
            fps = Some(info.fps);
        }
    } else {
        if let Ok(img_info) = crate::services::thumbnail::get_image_info(&canonical) {
            width = Some(img_info.width);
            height = Some(img_info.height);
        }
        let exif = crate::services::exif::extract_exif(&canonical);
        exif_info = Some(QuickLookExifInfo {
            make: exif.make,
            model: exif.model,
            iso: exif.iso,
            focal_length: exif.focal_length,
            date_taken: exif.date_taken,
        });
    }

    // Scan sibling files in the same folder for fast navigation
    let (siblings, current_index) = get_sibling_media_files(&canonical);

    // Check if this photo is already indexed in Prism
    let raw_path = canonical.to_string_lossy().to_string();
    let photo_id: Option<i64> = sqlx::query_scalar("SELECT id FROM photos WHERE path = ? LIMIT 1")
        .bind(&raw_path)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();

    Ok(Json(QuickLookInfoResponse {
        path: raw_path,
        filename,
        file_size,
        mime_type,
        is_video,
        width,
        height,
        duration_secs,
        fps,
        date_modified,
        exif: exif_info,
        siblings,
        current_index,
        photo_id,
    }))
}

/// GET /api/v1/quicklook/stream?path=...
/// Streams media with HTTP Range (206 Partial Content) support for smooth video seeking.
pub async fn quicklook_stream(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<QuickLookQuery>,
) -> Result<Response, (StatusCode, String)> {
    let target = PathBuf::from(&query.path);
    if !target.exists() {
        return Err((
            StatusCode::NOT_FOUND,
            format!("File not found: {}", query.path),
        ));
    }
    let canonical = target
        .canonicalize()
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;

    // Shared allowlist gate: configured roots, registered external locations,
    // and registered photos. Also rejects sensitive filenames.
    ensure_streamable_path(&canonical, &query.path, &state).await?;

    if !is_importable_media(&canonical) {
        return Err((
            StatusCode::BAD_REQUEST,
            "Target is not a supported media file".to_string(),
        ));
    }

    serve_seekable_file(&headers, canonical).await
}

/// POST /api/v1/quicklook/open-in-prism
/// Imports the media file into Prism library in-place if not already indexed,
/// and returns the photo ID and navigation details.
pub async fn open_in_prism(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<OpenInPrismRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let target = PathBuf::from(&payload.path);
    if !target.exists() {
        return Err((
            StatusCode::NOT_FOUND,
            format!("File not found: {}", payload.path),
        ));
    }
    let canonical = target
        .canonicalize()
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;

    let (photo, newly_imported) = crate::services::importer::import_file(&state, &canonical)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(json!({
        "status": "success",
        "photo_id": photo.id,
        "uuid": photo.uuid,
        "newly_imported": newly_imported,
        "url": format!("/?photo={}", photo.id)
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_sibling_media_files_ordering_and_filtering() {
        let temp = tempfile::tempdir().unwrap();
        let f1 = temp.path().join("photo_b.jpg");
        let f2 = temp.path().join("photo_a.jpg");
        let f3 = temp.path().join("video_c.mp4");
        let f_ignored = temp.path().join("notes.txt");

        std::fs::write(&f1, b"fake jpg").unwrap();
        std::fs::write(&f2, b"fake jpg").unwrap();
        std::fs::write(&f3, b"fake mp4").unwrap();
        std::fs::write(&f_ignored, b"hello").unwrap();

        let (siblings, current_index) = get_sibling_media_files(&f1);

        // Expected sorted order: photo_a.jpg (0), photo_b.jpg (1), video_c.mp4 (2)
        assert_eq!(siblings.len(), 3);
        assert!(siblings[0].ends_with("photo_a.jpg"));
        assert!(siblings[1].ends_with("photo_b.jpg"));
        assert!(siblings[2].ends_with("video_c.mp4"));
        assert_eq!(current_index, 1);
    }
}
