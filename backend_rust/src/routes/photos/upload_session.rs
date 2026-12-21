//! Resumable chunked uploads.
//!
//! The single-shot `/photos/upload` route buffers a whole file in memory and
//! restarts from zero when the connection drops. This module adds a small
//! session protocol on top of it, for clients on flaky links (the phone
//! backing up a 200 MB video over Wi-Fi):
//!
//! 1. `POST /api/v1/photos/upload/init` with
//!    `{filename, mime_type?, size?, client_id?}` creates a session (or finds
//!    the matching unfinished one) and answers `{session_id, received_bytes, total_bytes?}`.
//!    A resumed session reports how much the server already holds.
//! 2. `PUT /api/v1/photos/upload/:session/chunk` with the raw bytes in the body
//!    appends them and answers `{session_id, received_bytes, total_bytes?}`.
//!    `X-Upload-Offset` is optional: when sent, it must equal the current
//!    received size (409 with the real size otherwise), which turns a retried
//!    chunk from silent corruption into a detectable mismatch.
//! 3. `POST /api/v1/photos/upload/:session/complete` finalizes: the assembled
//!    file goes through exactly the same indexer as the multipart path
//!    (`importer::import_file`) and the imported `Photo` is returned.
//!
//! The partial file lives in `<upload_dir>/.upload-sessions/<session id>/`
//! (`part` and a small `meta.json`) so a server restart keeps the progress,
//! and a stray session can be judged by its age. `DELETE` on the session
//! drops it.
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

use crate::models::Photo;
use crate::AppState;

/// Partial uploads older than this are treated as abandoned and removed.
const SESSION_MAX_AGE_HOURS: i64 = 72;

/// Folder (inside the uploads dir) that holds every unfinished session.
fn sessions_root(state: &AppState) -> PathBuf {
    state.config.upload_dir.join(".upload-sessions")
}

fn session_dir(state: &AppState, id: &str) -> Option<PathBuf> {
    // The id comes from the URL: only accept what we minted (a UUID) so a
    // `..` cannot escape the sessions folder.
    if Uuid::parse_str(id).is_err() {
        return None;
    }
    Some(sessions_root(state).join(id))
}

fn part_path(dir: &FsPath) -> PathBuf {
    dir.join("part")
}

fn meta_path(dir: &FsPath) -> PathBuf {
    dir.join("meta.json")
}

/// Everything needed to finish (or later clean up) a session.
#[derive(Debug, Serialize, Deserialize)]
struct SessionMeta {
    session_id: String,
    /// Client-supplied name; only its extension is ever trusted.
    filename: String,
    mime_type: Option<String>,
    /// Declared total size, when the client knows it.
    total_bytes: Option<u64>,
    /// Opaque per-device id: the same item retried finds its session again.
    client_id: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

fn read_meta(dir: &FsPath) -> Option<SessionMeta> {
    let bytes = fs::read(meta_path(dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_meta(dir: &FsPath, meta: &SessionMeta) -> Result<(), (StatusCode, String)> {
    let bytes =
        serde_json::to_vec(meta).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    fs::write(meta_path(dir), bytes).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

fn received_bytes(dir: &FsPath) -> u64 {
    fs::metadata(part_path(dir)).map(|m| m.len()).unwrap_or(0)
}

/// Media extension from the client filename, allowlisted like the upload route.
fn safe_extension(filename: &str) -> String {
    let ext = FsPath::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("jpg")
        .to_lowercase();
    if crate::services::importer::IMAGE_EXTS.contains(&ext.as_str())
        || crate::services::importer::VIDEO_EXTS.contains(&ext.as_str())
    {
        ext
    } else {
        "jpg".to_string()
    }
}

/// Removes sessions nobody touched for [`SESSION_MAX_AGE_HOURS`], and empty
/// leftovers. Cheap: one directory listing, run on init.
fn sweep_stale(root: &FsPath) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let cutoff = Utc::now() - chrono::Duration::hours(SESSION_MAX_AGE_HOURS);
    for entry in entries.flatten() {
        let path = entry.path();
        let stale = read_meta(&path)
            .map(|m| m.updated_at < cutoff)
            .unwrap_or(true);
        if stale {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct InitRequest {
    pub filename: String,
    #[serde(default)]
    pub mime_type: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    /// Opaque per-item id from the client; a retry with the same value
    /// resumes instead of starting over.
    #[serde(default)]
    pub client_id: Option<String>,
}

/// `POST /api/v1/photos/upload/init`
pub async fn init_upload(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<InitRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    if payload.filename.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "filename is required".to_string()));
    }
    let root = sessions_root(&state);
    fs::create_dir_all(&root).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    sweep_stale(&root);

    // Resume: the same client_id with the same name and size is the same
    // transfer, retried. Match on size too so a re-encoded file is not
    // appended to an old partial.
    if let Some(client_id) = payload.client_id.as_deref() {
        if let Ok(entries) = fs::read_dir(&root) {
            for entry in entries.flatten() {
                let dir = entry.path();
                let Some(meta) = read_meta(&dir) else {
                    continue;
                };
                if meta.client_id.as_deref() == Some(client_id)
                    && meta.filename == payload.filename
                    && meta.total_bytes == payload.size
                {
                    let received = received_bytes(&dir);
                    if payload.size.map(|s| received <= s).unwrap_or(true) {
                        return Ok(Json(json!({
                            "session_id": meta.session_id,
                            "received_bytes": received,
                            "total_bytes": meta.total_bytes,
                            "resumed": true,
                        })));
                    }
                }
            }
        }
    }

    let id = Uuid::new_v4().to_string();
    let dir = root.join(&id);
    fs::create_dir_all(&dir).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    fs::File::create(part_path(&dir))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let now = Utc::now();
    let meta = SessionMeta {
        session_id: id.clone(),
        filename: payload.filename,
        mime_type: payload.mime_type,
        total_bytes: payload.size,
        client_id: payload.client_id,
        created_at: now,
        updated_at: now,
    };
    write_meta(&dir, &meta)?;
    Ok(Json(json!({
        "session_id": id,
        "received_bytes": 0,
        "total_bytes": meta.total_bytes,
        "resumed": false,
    })))
}

/// Reads `X-Upload-Offset` (a byte count) when the client sends one.
fn requested_offset(headers: &HeaderMap) -> Result<Option<u64>, (StatusCode, String)> {
    let Some(raw) = headers
        .get("x-upload-offset")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_string())
    else {
        return Ok(None);
    };
    if raw.is_empty() {
        return Ok(None);
    }
    raw.parse::<u64>().map(Some).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            "X-Upload-Offset must be a byte count".to_string(),
        )
    })
}

/// `PUT /api/v1/photos/upload/:session/chunk`
///
/// The body is the raw chunk. Appending (instead of seeking) means two
/// concurrent chunks for one session would interleave, so the optional
/// offset header is the guard against a retried or duplicated chunk.
pub async fn upload_chunk(
    State(state): State<Arc<AppState>>,
    Path(session): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let dir = session_dir(&state, &session)
        .ok_or((StatusCode::BAD_REQUEST, "Invalid session id".to_string()))?;
    let mut meta =
        read_meta(&dir).ok_or((StatusCode::NOT_FOUND, "Unknown upload session".to_string()))?;
    if body.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Empty chunk".to_string()));
    }

    let received = received_bytes(&dir);
    if let Some(offset) = requested_offset(&headers)? {
        if offset != received {
            return Err((
                StatusCode::CONFLICT,
                format!("Offset mismatch: server has {received} bytes"),
            ));
        }
    }
    if let Some(total) = meta.total_bytes {
        if received + body.len() as u64 > total {
            return Err((
                StatusCode::BAD_REQUEST,
                "Chunk exceeds the declared file size".to_string(),
            ));
        }
    }

    use std::io::Write as _;
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(part_path(&dir))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    file.write_all(&body)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    drop(file);

    let received = received_bytes(&dir);
    meta.updated_at = Utc::now();
    write_meta(&dir, &meta)?;
    Ok(Json(json!({
        "session_id": session,
        "received_bytes": received,
        "total_bytes": meta.total_bytes,
    })))
}

/// `POST /api/v1/photos/upload/:session/complete`
///
/// Finalizes the upload: moves the assembled bytes under the uploads dir with
/// a server-generated name and indexes them with the same importer the
/// one-shot upload uses, so EXIF, thumbnails, jobs and the DB row all happen
/// exactly as before.
pub async fn complete_upload(
    State(state): State<Arc<AppState>>,
    Path(session): Path<String>,
) -> Result<Json<Photo>, (StatusCode, String)> {
    let dir = session_dir(&state, &session)
        .ok_or((StatusCode::BAD_REQUEST, "Invalid session id".to_string()))?;
    let meta =
        read_meta(&dir).ok_or((StatusCode::NOT_FOUND, "Unknown upload session".to_string()))?;

    let received = received_bytes(&dir);
    if received == 0 {
        return Err((
            StatusCode::BAD_REQUEST,
            "Nothing uploaded for this session".to_string(),
        ));
    }
    if let Some(total) = meta.total_bytes {
        if received != total {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("Incomplete upload: {received} of {total} bytes"),
            ));
        }
    }

    fs::create_dir_all(&state.config.upload_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let target_path = state.config.upload_dir.join(format!(
        "upload_{}_{}.{}",
        Utc::now().timestamp_millis(),
        &Uuid::new_v4().to_string()[..8],
        safe_extension(&meta.filename)
    ));
    fs::rename(part_path(&dir), &target_path).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to finalize upload: {e}"),
        )
    })?;
    let _ = fs::remove_dir_all(&dir);

    let (photo, newly_imported) = crate::services::importer::import_file(&state, &target_path)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to index uploaded file: {e}"),
            )
        })?;

    tracing::info!(
        "Chunked upload {} indexed photo id={}, newly_imported={}",
        session,
        photo.id,
        newly_imported
    );
    Ok(Json(photo))
}

/// `DELETE /api/v1/photos/upload/:session` — drop a partial upload.
pub async fn cancel_upload(
    State(state): State<Arc<AppState>>,
    Path(session): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    let dir = session_dir(&state, &session)
        .ok_or((StatusCode::BAD_REQUEST, "Invalid session id".to_string()))?;
    if !dir.exists() {
        return Err((StatusCode::NOT_FOUND, "Unknown upload session".to_string()));
    }
    fs::remove_dir_all(&dir).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}
