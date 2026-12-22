use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{Json, Response},
};
use base64::Engine as _;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::FromRow;
use std::process::Command;
use std::sync::Arc;
use uuid::Uuid;

use crate::AppState;

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct VideoProject {
    pub id: i64,
    pub uuid: Option<String>,
    pub name: String,
    pub cover_photo_id: Option<i64>,
    pub width: i32,
    pub height: i32,
    pub fps: i32,
    pub status: Option<String>,
    pub project_json: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
pub struct CreateProjectRequest {
    pub name: Option<String>,
    pub cover_photo_id: Option<i64>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub fps: Option<i32>,
    pub status: Option<String>,
    pub project_json: Option<String>,
}

#[derive(Deserialize)]
pub struct UpdateProjectRequest {
    pub name: Option<String>,
    pub project_json: Option<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub fps: Option<i32>,
    pub status: Option<String>,
}

/// normalize_status - Validates a project status, falling back to "draft".
fn normalize_status(status: &str) -> &'static str {
    match status {
        "in-progress" => "in-progress",
        "final" => "final",
        _ => "draft",
    }
}

/// derive_status_from_timeline - Computes the project status from its saved timeline.
///
/// A timeline with at least one clip is considered in progress; an empty one stays
/// a draft. A project explicitly marked "final" keeps that status.
fn derive_status_from_timeline(project_json: Option<&str>, current: Option<&str>) -> String {
    if current == Some("final") {
        return "final".to_string();
    }
    let parsed = project_json.and_then(|json| serde_json::from_str::<Value>(json).ok());
    let has_clips = parsed
        .as_ref()
        .map(|value| {
            let has_spine = value
                .get("spine")
                .and_then(|s| s.as_array())
                .is_some_and(|clips| !clips.is_empty());
            let has_overlays = value
                .get("overlays")
                .and_then(|o| o.as_array())
                .is_some_and(|items| !items.is_empty());
            let has_audio = value
                .get("audio")
                .and_then(|a| a.as_array())
                .is_some_and(|clips| !clips.is_empty());
            let has_tracks = value
                .get("tracks")
                .and_then(|t| t.as_array())
                .is_some_and(|tracks| {
                    tracks.iter().any(|track| {
                        track
                            .get("clips")
                            .and_then(|c| c.as_array())
                            .is_some_and(|clips| !clips.is_empty())
                    })
                });
            has_spine || has_overlays || has_audio || has_tracks
        })
        .unwrap_or(false);

    if has_clips {
        "in-progress".to_string()
    } else {
        current.unwrap_or("draft").to_string()
    }
}

async fn validate_media_path(
    raw_path: &str,
    state: &AppState,
) -> Result<std::path::PathBuf, (StatusCode, String)> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "source_path is required".to_string(),
        ));
    }
    let canonical =
        crate::services::media_stream::resolve_media_path(trimmed).ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                "Source video file not found".to_string(),
            )
        })?;
    crate::services::media_stream::ensure_streamable_path(&canonical, trimmed, state).await?;
    Ok(canonical)
}

/// find_project_by_id_or_uuid - Performs find project by id or uuid.
pub async fn find_project_by_id_or_uuid(
    db: &sqlx::SqlitePool,
    id_or_uuid: &str,
) -> Result<VideoProject, (StatusCode, String)> {
    if let Ok(id) = id_or_uuid.parse::<i64>() {
        if let Ok(Some(proj)) =
            sqlx::query_as::<_, VideoProject>("SELECT * FROM video_projects WHERE id = ?")
                .bind(id)
                .fetch_optional(db)
                .await
        {
            return Ok(proj);
        }
    }

    if let Ok(Some(proj)) =
        sqlx::query_as::<_, VideoProject>("SELECT * FROM video_projects WHERE uuid = ?")
            .bind(id_or_uuid)
            .fetch_optional(db)
            .await
    {
        return Ok(proj);
    }

    Err((StatusCode::NOT_FOUND, "Project not found".to_string()))
}

#[derive(Deserialize, Default)]
pub struct ListProjectsQuery {
    pub cover_photo_id: Option<i64>,
}

/// list_projects - Retrieves list projects.
pub async fn list_projects(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ListProjectsQuery>,
) -> Result<Json<Vec<VideoProject>>, (StatusCode, String)> {
    let projects = if let Some(cover_photo_id) = query.cover_photo_id {
        sqlx::query_as::<_, VideoProject>(
            "SELECT * FROM video_projects WHERE cover_photo_id = ? ORDER BY updated_at DESC, id DESC",
        )
        .bind(cover_photo_id)
        .fetch_all(&state.db)
        .await
    } else {
        sqlx::query_as::<_, VideoProject>(
            "SELECT * FROM video_projects ORDER BY updated_at DESC, id DESC",
        )
        .fetch_all(&state.db)
        .await
    }
    .unwrap_or_default();

    Ok(Json(projects))
}

/// create_project - Handles create project.
pub async fn create_project(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<CreateProjectRequest>,
) -> Result<Json<VideoProject>, (StatusCode, String)> {
    let name = payload.name.unwrap_or_else(|| "Untitled Edit".to_string());
    let width = payload.width.unwrap_or(1920);
    let height = payload.height.unwrap_or(1080);
    let fps = payload.fps.unwrap_or(30);
    let status = payload
        .status
        .as_deref()
        .map(normalize_status)
        .unwrap_or("draft");
    let now = Utc::now();
    let new_uuid = Uuid::new_v4().to_string();

    let id_result = sqlx::query(
        r#"
        INSERT INTO video_projects (uuid, name, cover_photo_id, width, height, fps, status, project_json, created_at, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#
    )
    .bind(&new_uuid)
    .bind(&name)
    .bind(payload.cover_photo_id)
    .bind(width)
    .bind(height)
    .bind(fps)
    .bind(status)
    .bind(&payload.project_json)
    .bind(now)
    .bind(now)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let id = crate::db::last_insert_id(&id_result);

    let project = sqlx::query_as::<_, VideoProject>("SELECT * FROM video_projects WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(project))
}

/// get_project - Retrieves get project.
pub async fn get_project(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let project = find_project_by_id_or_uuid(&state.db, &id).await?;

    let parsed_json: Option<Value> = project
        .project_json
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok());

    Ok(Json(json!({
        "id": project.id,
        "uuid": project.uuid,
        "name": project.name,
        "width": project.width,
        "height": project.height,
        "fps": project.fps,
        "status": project.status,
        "cover_photo_id": project.cover_photo_id,
        "project_json": parsed_json,
        "created_at": project.created_at,
        "updated_at": project.updated_at
    })))
}

/// update_project - Updates update project.
pub async fn update_project(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<UpdateProjectRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let now = Utc::now();

    let mut project = find_project_by_id_or_uuid(&state.db, &id).await?;

    if let Some(name) = payload.name {
        project.name = name;
    }
    if let Some(w) = payload.width {
        project.width = w;
    }
    if let Some(h) = payload.height {
        project.height = h;
    }
    if let Some(fps) = payload.fps {
        project.fps = fps;
    }
    if let Some(pj) = payload.project_json {
        project.project_json = Some(pj);
    }
    project.status = Some(match payload.status.as_deref() {
        Some(status) => normalize_status(status).to_string(),
        None => {
            derive_status_from_timeline(project.project_json.as_deref(), project.status.as_deref())
        }
    });
    project.updated_at = Some(now);

    sqlx::query(
        r#"
        UPDATE video_projects
        SET name = ?, width = ?, height = ?, fps = ?, status = ?, project_json = ?, updated_at = ?
        WHERE id = ?
        "#,
    )
    .bind(&project.name)
    .bind(project.width)
    .bind(project.height)
    .bind(project.fps)
    .bind(&project.status)
    .bind(&project.project_json)
    .bind(now)
    .bind(project.id)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "id": project.id,
        "uuid": project.uuid,
        "name": project.name,
        "width": project.width,
        "height": project.height,
        "fps": project.fps,
        "status": project.status,
        "project_json": project.project_json,
        "updated_at": now
    })))
}

/// delete_project - Deletes delete project.
pub async fn delete_project(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let project = find_project_by_id_or_uuid(&state.db, &id).await?;

    sqlx::query("DELETE FROM video_projects WHERE id = ?")
        .bind(project.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "status": "success",
        "id": project.id,
        "uuid": project.uuid
    })))
}

#[derive(Deserialize)]
pub struct GenerateProxyRequest {
    pub source_path: String,
    pub target_height: Option<i32>,
}

/// is_ffmpeg_installed - Performs is ffmpeg installed.
pub fn is_ffmpeg_installed() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[derive(Deserialize)]
pub struct ProbeRequest {
    pub source_path: String,
}

/// probe_video - Report a file's codec/dimensions and whether a browser can
/// play it natively. Runs ffprobe on the blocking pool so it never stalls a
/// tokio worker.
pub async fn probe_video(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ProbeRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let canonical = validate_media_path(&payload.source_path, &state).await?;
    let source = canonical.to_string_lossy().to_string();
    let info = tokio::task::spawn_blocking(move || {
        crate::services::video_probe::probe_video_blocking(&source)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    Ok(Json(
        serde_json::to_value(info).unwrap_or_else(|_| json!({})),
    ))
}

/// generate_proxy_video - Kick off (or reuse) an async H.264 browser-proxy
/// encode. Returns a `job_id` to poll at `/nle/clips/proxy/:job_id`, or an
/// immediate `ready` + `proxy_path` when the proxy already exists.
pub async fn generate_proxy_video(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<GenerateProxyRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let canonical = validate_media_path(&payload.source_path, &state).await?;
    if !is_ffmpeg_installed() {
        return Ok(Json(json!({
            "status": "skipped",
            "message": "FFmpeg binary not detected on host system. Using native original video source.",
            "ffmpeg_available": false
        })));
    }

    let source = canonical.to_string_lossy().to_string();
    let height = payload.target_height.unwrap_or(720).max(1) as u32;
    let start = crate::services::video_proxy::start_or_reuse(&source, height);

    Ok(Json(json!({
        "status": start.status,
        "job_id": start.job_id,
        "proxy_path": start.proxy_path,
        "ffmpeg_available": true
    })))
}

/// get_proxy_status - Poll the state of a proxy job started by
/// [`generate_proxy_video`].
pub async fn get_proxy_status(
    axum::extract::Path(job_id): axum::extract::Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    match crate::services::video_proxy::job_status(&job_id) {
        Some(job) => Ok(Json(json!({
            "job_id": job_id,
            "status": job.status,
            "proxy_path": job.proxy_path,
            "error": job.error
        }))),
        None => Ok(Json(json!({
            "job_id": job_id,
            "status": "not_found"
        }))),
    }
}

// ---------------------------------------------------------------------------
// CorridorKey neural keying
// ---------------------------------------------------------------------------

/// keyer_runtime - Reports whether the local CorridorKey engine is installed.
pub async fn keyer_runtime(State(state): State<Arc<AppState>>) -> Json<Value> {
    let runtime = crate::services::corridorkey::runtime_status_async(state.config.clone()).await;
    Json(serde_json::to_value(runtime).unwrap_or_else(|_| json!({})))
}

/// keyer_install - Starts (or short-circuits) a runtime engine install.
pub async fn keyer_install(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let job = crate::services::corridorkey::start_install_job(&state).await?;
    Ok(Json(
        serde_json::to_value(job).unwrap_or_else(|_| json!({})),
    ))
}

/// keyer_job - Polls an install or keying job.
pub async fn keyer_job(Path(job_id): Path<String>) -> Result<Json<Value>, (StatusCode, String)> {
    match crate::services::corridorkey::job_snapshot(&job_id) {
        Some(job) => Ok(Json(
            serde_json::to_value(job).unwrap_or_else(|_| json!({})),
        )),
        None => Err((StatusCode::NOT_FOUND, "Unknown keyer job".to_string())),
    }
}

/// key_clip - Starts (or reuses) a neural keying pass for a clip range.
pub async fn key_clip(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<crate::services::corridorkey::KeyClipRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let job = crate::services::corridorkey::start_key_job(&state, payload).await?;
    Ok(Json(
        serde_json::to_value(job).unwrap_or_else(|_| json!({})),
    ))
}

/// cancel_key_job - Requests cancellation of a running keying job.
pub async fn cancel_key_job(
    Path(job_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    crate::services::corridorkey::cancel_job(&job_id).map_err(|e| (StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "status": "cancelling", "job_id": job_id })))
}

#[derive(Deserialize)]
pub struct AnalyzeClipRequest {
    pub photo_id: Option<Value>,
    pub source_path: Option<String>,
}

/// analyze_video_clip - Real clip analysis via ffprobe. Returns true duration,
/// fps, dimensions and codec (previously hardcoded to 5s/30fps for every
/// file), plus a browser-compatibility verdict. Sources the browser cannot
/// decode get an H.264 proxy started (or reused) eagerly so the NLE can swap
/// `clip.proxyPath` in as soon as the encode finishes.
pub async fn analyze_video_clip(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<AnalyzeClipRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo_id = payload
        .photo_id
        .as_ref()
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let mut source = payload.source_path.unwrap_or_default();

    // Fall back to the photos table when only an id was supplied.
    if source.is_empty() && photo_id != 0 {
        source = sqlx::query_scalar::<_, String>("SELECT path FROM photos WHERE id = ?")
            .bind(photo_id)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .ok_or_else(|| (StatusCode::NOT_FOUND, "Video not found".to_string()))?;
    }
    if source.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "source_path or photo_id required".to_string(),
        ));
    }
    let canonical = validate_media_path(&source, &state).await?;
    let canonical_source = canonical.to_string_lossy().to_string();

    // ffprobe is a process spawn — keep it off the async runtime.
    let probe_source = canonical_source.clone();
    let info = tokio::task::spawn_blocking(move || {
        crate::services::video_probe::probe_video_blocking(&probe_source)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    let (proxy_path, proxy_status, job_id) = if info.browser_compatible {
        (Value::Null, "not_needed", Value::Null)
    } else if !is_ffmpeg_installed() {
        (Value::Null, "unavailable", Value::Null)
    } else {
        let start = crate::services::video_proxy::start_or_reuse(&canonical_source, 720);
        let proxy_path = start.proxy_path.map(Value::String).unwrap_or(Value::Null);
        let job_id = if start.job_id.is_empty() {
            Value::Null
        } else {
            Value::String(start.job_id)
        };
        (proxy_path, start.status, job_id)
    };

    Ok(Json(json!({
        "clip_id": photo_id,
        "source_path": canonical_source,
        "duration": info.duration,
        "fps": if info.fps > 0.0 { info.fps } else { 30.0 },
        "width": info.width,
        "height": info.height,
        "codec": info.codec,
        "pix_fmt": info.pix_fmt,
        "audio_codec": info.audio_codec,
        "has_audio": !info.audio_codec.is_empty(),
        "browser_compatible": info.browser_compatible,
        "proxy_path": proxy_path,
        "proxy_status": proxy_status,
        "job_id": job_id,
    })))
}

// ---------------------------------------------------------------------------
// Video streaming endpoint — serves media files for the preview player and
// the /local, /transcode and /hls/playlist aliases. Paths are resolved and
// validated against the library allowlist (see services::media_stream) and
// served with HTTP Range support so browsers can scrub large files.
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct StreamQuery {
    pub path: String,
}

/// stream_video - Performs stream video.
pub async fn stream_video(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    axum::extract::Query(query): axum::extract::Query<StreamQuery>,
) -> Result<axum::response::Response, (StatusCode, String)> {
    crate::services::media_stream::serve_stream_route(&state, headers, &query.path).await
}

#[derive(Deserialize)]
pub struct StreamTranscodeQuery {
    pub path: String,
    pub height: Option<u32>,
}

/// stream_transcode_video - Serves a cached H.264 proxy with Range support when
/// ready, or streams a live low-latency fragmented MP4 (`ffmpeg` -> `pipe:1`)
/// so the first frame renders in < 0.5s instead of waiting for full transcode.
pub async fn stream_transcode_video(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    axum::extract::Query(query): axum::extract::Query<StreamTranscodeQuery>,
) -> Result<axum::response::Response, (StatusCode, String)> {
    let canonical = tokio::fs::canonicalize(&query.path)
        .await
        .map_err(|_| (StatusCode::NOT_FOUND, "File not found".to_string()))?;
    crate::services::media_stream::ensure_streamable_path(&canonical, &query.path, &state).await?;

    let height = query.height.unwrap_or(1080).clamp(240, 2160);
    let cached_proxy = crate::services::video_proxy::proxy_path_for(&query.path, height);
    if let Ok(meta) = tokio::fs::metadata(&cached_proxy).await {
        if meta.len() > 0 {
            let proxy_str = cached_proxy.to_string_lossy().to_string();
            return crate::services::media_stream::serve_stream_route(&state, headers, &proxy_str)
                .await;
        }
    }

    let source_str = canonical.to_string_lossy().to_string();
    let mut child = crate::services::video_proxy::spawn_live_fmp4_stream(&source_str, height)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let stdout = child.stdout.take().ok_or((
        StatusCode::INTERNAL_SERVER_ERROR,
        "ffmpeg stdout unavailable".to_string(),
    ))?;

    let reader_stream = tokio_util::io::ReaderStream::with_capacity(stdout, 64 * 1024);
    let body_stream =
        futures::stream::unfold((reader_stream, child), |(mut stream, child)| async move {
            use futures::StreamExt;
            stream.next().await.map(|item| (item, (stream, child)))
        });

    Ok(axum::response::Response::builder()
        .status(StatusCode::OK)
        .header(axum::http::header::CONTENT_TYPE, "video/mp4")
        .header(axum::http::header::CACHE_CONTROL, "no-store")
        .header(axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(axum::body::Body::from_stream(body_stream))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?)
}

// ---------------------------------------------------------------------------
// Thumbnail strip — returns empty array (real generation needs FFmpeg).
// ClipElement.tsx silently ignores an empty thumbnails array.
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct ThumbnailStripRequest {
    pub source_path: Option<String>,
    pub num_thumbnails: Option<u32>,
    pub speed: Option<f64>,
    pub in_point: Option<f64>,
    pub out_point: Option<f64>,
}

/// thumbnail_strip - Performs single-pass generation of timeline thumbnail strip
/// returning base64-encoded JPEG strings and cleaning up temporary JPEGs.
pub async fn thumbnail_strip(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ThumbnailStripRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let raw_path = payload.source_path.as_deref().unwrap_or("").trim();
    if raw_path.is_empty() {
        return Ok(Json(json!({ "thumbnails": [] })));
    }

    let in_point = payload.in_point.unwrap_or(0.0).max(0.0);
    let out_point = payload.out_point.unwrap_or(60.0);
    if !in_point.is_finite() || !out_point.is_finite() || out_point <= in_point {
        return Ok(Json(json!({ "thumbnails": [] })));
    }

    let canonical = validate_media_path(raw_path, &state).await?;
    let path = canonical.to_string_lossy().to_string();
    let count = payload.num_thumbnails.unwrap_or(12).clamp(1, 50);

    let thumbnails = tokio::task::spawn_blocking(move || -> Vec<String> {
        let duration = out_point - in_point;
        let session_id = Uuid::new_v4();
        let temp_dir = std::env::temp_dir();
        let mut thumbnails = Vec::new();

        if count == 1 {
            let out = temp_dir.join(format!("thumb_{}_0001.jpg", session_id));
            let ts = format!("{:.3}", in_point);
            let _ = Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-y",
                    "-ss",
                    &ts,
                    "-i",
                    &path,
                    "-frames:v",
                    "1",
                    "-q:v",
                    "8",
                    "-vf",
                    "scale=160:-1",
                    out.to_str().unwrap_or_default(),
                ])
                .output();
            if out.exists() {
                if let Ok(bytes) = std::fs::read(&out) {
                    if !bytes.is_empty() {
                        thumbnails.push(base64::engine::general_purpose::STANDARD.encode(bytes));
                    }
                }
                let _ = std::fs::remove_file(&out);
            }
        } else {
            let fps_filter = format!("fps={count}/{duration},scale=160:-1");
            let pattern = temp_dir.join(format!("thumb_{}_%04d.jpg", session_id));
            let ss_str = format!("{:.3}", in_point);
            let t_str = format!("{:.3}", duration);

            let _ = Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-y",
                    "-ss",
                    &ss_str,
                    "-i",
                    &path,
                    "-t",
                    &t_str,
                    "-vf",
                    &fps_filter,
                    "-q:v",
                    "8",
                    "-vframes",
                    &count.to_string(),
                    pattern.to_str().unwrap_or_default(),
                ])
                .output();

            for i in 0..count {
                let thumb_path = temp_dir.join(format!("thumb_{}_{:04}.jpg", session_id, i + 1));
                if thumb_path.exists() {
                    if let Ok(bytes) = std::fs::read(&thumb_path) {
                        if !bytes.is_empty() {
                            thumbnails
                                .push(base64::engine::general_purpose::STANDARD.encode(bytes));
                        }
                    }
                    let _ = std::fs::remove_file(&thumb_path);
                }
            }
        }

        thumbnails
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({ "thumbnails": thumbnails })))
}

/// get_timeline_thumbnails - Alias for thumbnail_strip.
pub async fn get_timeline_thumbnails(
    State(state): State<Arc<AppState>>,
    payload: Json<ThumbnailStripRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    thumbnail_strip(State(state), payload).await
}

#[derive(serde::Deserialize)]
#[allow(dead_code)]
pub struct WaveformRequest {
    #[serde(default)]
    pub source_path: String,
    #[serde(default)]
    pub photo_id: Option<i64>,
    #[serde(default)]
    pub in_point: Option<f64>,
    #[serde(default)]
    pub out_point: Option<f64>,
    #[serde(default)]
    pub speed: Option<f64>,
}

/// POST /api/v1/nle/clips/waveform — Extract audio waveform peaks for visualization.
pub async fn get_waveform(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<WaveformRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let mut raw_source = payload.source_path.trim().to_string();
    if raw_source.is_empty() {
        if let Some(pid) = payload.photo_id {
            raw_source = sqlx::query_scalar::<_, String>("SELECT path FROM photos WHERE id = ?")
                .bind(pid)
                .fetch_optional(&state.db)
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
                .ok_or_else(|| (StatusCode::NOT_FOUND, "Source video not found".to_string()))?;
        }
    }

    let canonical = validate_media_path(&raw_source, &state).await?;
    let source = canonical.to_string_lossy().to_string();
    let in_point = payload.in_point.filter(|v| v.is_finite() && *v >= 0.0);
    let out_point = payload.out_point.filter(|v| v.is_finite());

    let normalized =
        tokio::task::spawn_blocking(move || -> Result<Vec<f32>, (StatusCode, String)> {
            let mut cmd = Command::new("ffmpeg");
            cmd.arg("-nostdin");
            let start = in_point.unwrap_or(0.0);
            if start > 0.0 {
                cmd.args(["-ss", &format!("{start:.3}")]);
            }
            cmd.args(["-i", &source]);
            if let Some(end) = out_point {
                if end > start {
                    cmd.args(["-t", &format!("{:.3}", end - start)]);
                }
            }
            cmd.args(["-vn", "-ac", "1", "-ar", "44100", "-f", "f32le", "-"]);

            let output = cmd.output().map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("FFmpeg not found: {}", e),
                )
            })?;

            if !output.status.success() {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "FFmpeg audio extraction failed".to_string(),
                ));
            }

            let bytes = &output.stdout;
            let samples: Vec<f32> = bytes
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();

            let num_peaks = 200;
            let chunk_size = (samples.len() / num_peaks).max(1);
            let peaks: Vec<f32> = samples
                .chunks(chunk_size)
                .map(|chunk| chunk.iter().map(|s| s.abs()).fold(0.0f32, f32::max))
                .take(num_peaks)
                .collect();

            let max_peak = peaks.iter().cloned().fold(0.0f32, f32::max).max(0.001);
            Ok(peaks.iter().map(|p| p / max_peak).collect())
        })
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;

    Ok(Json(json!({ "peaks": normalized })))
}

/// POST /api/v1/nle/preview/render — Preview rendering.
pub async fn render_preview(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<Value>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let raw_source = payload
        .get("source")
        .or_else(|| payload.get("source_path"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let canonical = validate_media_path(raw_source, &state).await?;
    let source = canonical.to_string_lossy().to_string();

    let time = payload
        .get("time")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
        .max(0.0);
    let width = payload
        .get("width")
        .and_then(|v| v.as_u64())
        .unwrap_or(640)
        .clamp(64, 3840) as u32;

    let output_path = std::env::temp_dir().join(format!("prism_preview_{}.jpg", Uuid::new_v4()));
    let out_clone = output_path.clone();

    tokio::task::spawn_blocking(move || -> Result<(), (StatusCode, String)> {
        let ts = format!("{:.3}", time);
        let output = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-y",
                "-ss",
                &ts,
                "-i",
                &source,
                "-frames:v",
                "1",
                "-q:v",
                "5",
                "-vf",
                &format!("scale={}:-1", width),
                out_clone.to_str().unwrap_or_default(),
            ])
            .output()
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("FFmpeg not found: {}", e),
                )
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("FFmpeg failed: {}", stderr),
            ));
        }
        Ok(())
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;

    Ok(Json(json!({
        "status": "success",
        "preview_path": output_path.to_string_lossy(),
    })))
}

/// POST /api/v1/nle/export — Start async linear FFmpeg export job.
pub async fn export_project(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<crate::services::video_export::ExportProjectRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let job = crate::services::video_export::start_export_job(&state, payload).await?;
    Ok(Json(
        serde_json::to_value(job).unwrap_or_else(|_| json!({})),
    ))
}

#[derive(Deserialize)]
pub struct PreviewFrameRequest {
    pub video_path: String,
    pub timestamp: f64,
    #[serde(default = "default_width")]
    pub width: u32,
}

/// default_width - Performs default width.
fn default_width() -> u32 {
    640
}

/// POST /api/v1/nle/preview/frame — Render a single preview frame via FFmpeg.
pub async fn preview_frame(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<PreviewFrameRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let canonical = validate_media_path(&payload.video_path, &state).await?;
    let source = canonical.to_string_lossy().to_string();
    let timestamp = payload.timestamp.max(0.0);
    let width = payload.width.clamp(64, 3840);

    let output_path = std::env::temp_dir().join(format!("prism_frame_{}.jpg", Uuid::new_v4()));
    let out_clone = output_path.clone();

    tokio::task::spawn_blocking(move || -> Result<(), (StatusCode, String)> {
        let ts = format!("{:.3}", timestamp);
        let output = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-y",
                "-ss",
                &ts,
                "-i",
                &source,
                "-frames:v",
                "1",
                "-q:v",
                "5",
                "-vf",
                &format!("scale={}:-1", width),
                out_clone.to_str().unwrap_or_default(),
            ])
            .output()
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("FFmpeg not found: {}", e),
                )
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("FFmpeg failed: {}", stderr),
            ));
        }
        Ok(())
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;

    Ok(Json(json!({
        "status": "success",
        "frame_path": output_path.to_string_lossy(),
        "timestamp": payload.timestamp,
    })))
}

#[derive(Deserialize)]
pub struct PreviewSegmentRequest {
    pub video_path: String,
    pub start_time: f64,
    pub end_time: f64,
    #[serde(default = "default_width")]
    pub width: u32,
}

/// POST /api/v1/nle/preview/segment — Render a preview segment via FFmpeg.
pub async fn preview_segment(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<PreviewSegmentRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let canonical = validate_media_path(&payload.video_path, &state).await?;
    if !payload.start_time.is_finite()
        || !payload.end_time.is_finite()
        || payload.end_time <= payload.start_time
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "end_time must be after start_time".to_string(),
        ));
    }

    let source = canonical.to_string_lossy().to_string();
    let start_time = payload.start_time.max(0.0);
    let duration = payload.end_time - start_time;
    let width = payload.width.clamp(64, 3840);
    let output_path = std::env::temp_dir().join(format!("prism_segment_{}.mp4", Uuid::new_v4()));
    let out_clone = output_path.clone();

    tokio::task::spawn_blocking(move || -> Result<(), (StatusCode, String)> {
        let start = format!("{:.3}", start_time);
        let dur = format!("{:.3}", duration);
        let output = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-y",
                "-ss",
                &start,
                "-i",
                &source,
                "-t",
                &dur,
                "-vf",
                &format!("scale={}:-1", width),
                "-c:v",
                "libx264",
                "-preset",
                "fast",
                "-crf",
                "23",
                "-an",
                out_clone.to_str().unwrap_or_default(),
            ])
            .output()
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("FFmpeg not found: {}", e),
                )
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("FFmpeg failed: {}", stderr),
            ));
        }
        Ok(())
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;

    Ok(Json(json!({
        "status": "success",
        "segment_path": output_path.to_string_lossy(),
        "start_time": payload.start_time,
        "end_time": payload.end_time,
    })))
}

/// GET /api/v1/nle/export/:job_id — Get NLE export job status.
pub async fn get_export_status(Path(job_id): Path<String>) -> Json<Value> {
    match crate::services::video_export::job_snapshot(&job_id) {
        Some(job) => Json(serde_json::to_value(job).unwrap_or_else(|_| json!({}))),
        None => Json(json!({ "job_id": job_id, "status": "not_found" })),
    }
}

/// DELETE /api/v1/nle/export/:job_id — Cancel a running NLE export job.
pub async fn cancel_export(
    Path(job_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    crate::services::video_export::cancel_export_job(&job_id)
        .map_err(|e| (StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "status": "cancelling", "job_id": job_id })))
}

/// GET /api/v1/nle/export/:job_id/download — Download NLE export result.
pub async fn download_export(
    headers: HeaderMap,
    Path(job_id): Path<String>,
) -> Result<Response, (StatusCode, String)> {
    let output_file = crate::services::video_export::output_file_path(&job_id)
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Export not found".to_string()))?;

    let mut response =
        crate::services::media_stream::serve_seekable_file(&headers, output_file).await?;
    if let Ok(disposition) = HeaderValue::from_str("attachment; filename=\"prism_export.mp4\"") {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, disposition);
    }
    Ok(response)
}

#[derive(Deserialize)]
pub struct RelinkProjectRequest {
    pub old_base_path: String,
    pub new_base_path: String,
}

/// POST /api/v1/nle/projects/:id/relink — Relink missing media in project timeline.
pub async fn relink_project(
    State(state): State<Arc<AppState>>,
    Path(id_or_uuid): Path<String>,
    Json(payload): Json<RelinkProjectRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let proj = find_project_by_id_or_uuid(&state.db, &id_or_uuid).await?;
    let current_json = proj.project_json.unwrap_or_else(|| "{}".to_string());

    let updated_json = current_json.replace(&payload.old_base_path, &payload.new_base_path);
    let now = Utc::now();

    sqlx::query("UPDATE video_projects SET project_json = ?, updated_at = ? WHERE id = ?")
        .bind(&updated_json)
        .bind(now)
        .bind(proj.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "status": "success",
        "project_id": proj.id,
        "message": "Project media paths relinked successfully"
    })))
}

/// POST /api/v1/nle/projects/:id/package — Bundle project timeline and media into package archive.
pub async fn package_project(
    State(state): State<Arc<AppState>>,
    Path(id_or_uuid): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let proj = find_project_by_id_or_uuid(&state.db, &id_or_uuid).await?;
    let pkg_dir =
        std::env::temp_dir().join(format!("prism_pkg_{}_{}", proj.id, Utc::now().timestamp()));
    std::fs::create_dir_all(&pkg_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let project_file = pkg_dir.join("project.json");
    let json_content = proj.project_json.unwrap_or_else(|| "{}".to_string());
    std::fs::write(&project_file, json_content)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "status": "success",
        "package_dir": pkg_dir.to_string_lossy(),
        "project_id": proj.id,
        "project_name": proj.name
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn test_app_state(upload_dir: std::path::PathBuf) -> Arc<AppState> {
        use crate::config::Config;
        use crate::services::llm_client::LlmClient;
        use crate::services::llm_server::LlmServer;
        use crate::services::ml_client::MlClient;
        use crate::services::model_manager::ModelManager;
        use crate::services::packs::PackManager;
        use crate::services::telemetry::TelemetryService;
        use crate::services::worker::{AnalyzerRegistry, JobScheduler, WorkerState};

        let pool = crate::db::init_db("sqlite::memory:").await.unwrap();
        let config = Config {
            port: 8269,
            host: "127.0.0.1".to_string(),
            database_url: "sqlite::memory:".to_string(),
            upload_dir: upload_dir.clone(),
            thumbnails_dir: upload_dir.join("thumbs"),
            api_key: None,
            gpu_mode: "cpu".to_string(),
            models_dir: upload_dir.join("models"),
            packs_dir: upload_dir.join("packs"),
            map_cache_dir: upload_dir.join("map_cache"),
            ..Default::default()
        };
        let llm_server = LlmServer::new(config.models_dir.clone(), config.gpu_mode.clone());
        let ml_client = MlClient::new(LlmClient::new(llm_server));
        let telemetry = TelemetryService::new(pool.clone());
        let registry = Arc::new(AnalyzerRegistry::new());
        let worker = WorkerState::new(&registry.names());
        let scheduler = JobScheduler::new(config.upload_dir.clone(), config.thumbnails_dir.clone());
        let model_manager = Arc::new(ModelManager::new(config.models_dir.clone()));
        let pack_manager = Arc::new(PackManager::new(
            config.packs_dir.clone(),
            config.models_dir.clone(),
        ));
        let lan_beacon = Arc::new(crate::services::lan_beacon::LanBeaconService::new(
            "test_peer".to_string(),
            config.port,
        ));

        Arc::new(AppState {
            state_id: crate::next_state_id(),
            config,
            db: crate::db::Db::sqlite(pool),
            background_counts_cache: parking_lot::Mutex::new(None),
            vault_key: parking_lot::RwLock::new([0u8; 32]),
            thumb_inflight: parking_lot::Mutex::new(std::collections::HashMap::new()),
            ml_client,
            telemetry,
            worker,
            scheduler,
            registry,
            model_manager,
            pack_manager,
            lan_beacon,
            mdns: None,
            sync_device: crate::services::sync::SyncDevice(std::sync::Arc::from("test_peer")),
        })
    }

    #[test]
    fn test_derive_status_from_timeline_v1_and_v2() {
        let v2_with_spine = r#"{"schemaVersion":2,"spine":[{"id":"c1"}],"overlays":[],"audio":[]}"#;
        assert_eq!(
            derive_status_from_timeline(Some(v2_with_spine), Some("draft")),
            "in-progress"
        );

        let v2_empty = r#"{"schemaVersion":2,"spine":[],"overlays":[],"audio":[]}"#;
        assert_eq!(
            derive_status_from_timeline(Some(v2_empty), Some("draft")),
            "draft"
        );

        let v1_with_clips = r#"{"tracks":[{"id":"t1","clips":[{"id":"c1"}]}]}"#;
        assert_eq!(
            derive_status_from_timeline(Some(v1_with_clips), None),
            "in-progress"
        );

        assert_eq!(
            derive_status_from_timeline(Some(v2_with_spine), Some("final")),
            "final"
        );
    }

    #[tokio::test]
    async fn test_list_projects_filters_by_cover_photo_id() {
        let dir = tempfile::tempdir().unwrap();
        let state = test_app_state(dir.path().to_path_buf()).await;

        let _ = create_project(
            State(state.clone()),
            Json(CreateProjectRequest {
                name: Some("P1".into()),
                cover_photo_id: Some(42),
                width: None,
                height: None,
                fps: None,
                status: None,
                project_json: None,
            }),
        )
        .await
        .unwrap();

        let _ = create_project(
            State(state.clone()),
            Json(CreateProjectRequest {
                name: Some("P2".into()),
                cover_photo_id: Some(99),
                width: None,
                height: None,
                fps: None,
                status: None,
                project_json: None,
            }),
        )
        .await
        .unwrap();

        let filtered = list_projects(
            State(state.clone()),
            Query(ListProjectsQuery {
                cover_photo_id: Some(42),
            }),
        )
        .await
        .unwrap();
        assert_eq!(filtered.0.len(), 1);
        assert_eq!(filtered.0[0].name, "P1");

        let all = list_projects(
            State(state),
            Query(ListProjectsQuery {
                cover_photo_id: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(all.0.len(), 2);
    }

    #[tokio::test]
    async fn test_thumbnail_strip_empty_path() {
        let dir = tempfile::tempdir().unwrap();
        let state = test_app_state(dir.path().to_path_buf()).await;
        let req = ThumbnailStripRequest {
            source_path: None,
            num_thumbnails: Some(10),
            speed: None,
            in_point: Some(0.0),
            out_point: Some(10.0),
        };
        let res = thumbnail_strip(State(state), Json(req)).await.unwrap();
        let thumbs = res.0.get("thumbnails").unwrap().as_array().unwrap();
        assert!(thumbs.is_empty());
    }

    #[tokio::test]
    async fn test_thumbnail_strip_invalid_range() {
        let dir = tempfile::tempdir().unwrap();
        let state = test_app_state(dir.path().to_path_buf()).await;
        let req = ThumbnailStripRequest {
            source_path: Some("/tmp/sample.mp4".to_string()),
            num_thumbnails: Some(10),
            speed: None,
            in_point: Some(10.0),
            out_point: Some(5.0),
        };
        let res = thumbnail_strip(State(state), Json(req)).await.unwrap();
        let thumbs = res.0.get("thumbnails").unwrap().as_array().unwrap();
        assert!(thumbs.is_empty());
    }

    #[tokio::test]
    async fn test_get_timeline_thumbnails_alias() {
        let dir = tempfile::tempdir().unwrap();
        let state = test_app_state(dir.path().to_path_buf()).await;
        let req = ThumbnailStripRequest {
            source_path: None,
            num_thumbnails: Some(5),
            speed: None,
            in_point: Some(0.0),
            out_point: Some(5.0),
        };
        let res = get_timeline_thumbnails(State(state), Json(req))
            .await
            .unwrap();
        let thumbs = res.0.get("thumbnails").unwrap().as_array().unwrap();
        assert!(thumbs.is_empty());
    }

    #[tokio::test]
    async fn test_probe_rejects_outside_media_root() {
        let dir = tempfile::tempdir().unwrap();
        let state = test_app_state(dir.path().to_path_buf()).await;
        let outside_dir = tempfile::tempdir().unwrap();
        let outside_file = outside_dir.path().join("outside.mp4");
        std::fs::write(&outside_file, b"not allowed").unwrap();

        let res = probe_video(
            State(state),
            Json(ProbeRequest {
                source_path: outside_file.to_string_lossy().to_string(),
            }),
        )
        .await;
        assert!(matches!(res, Err((StatusCode::FORBIDDEN, _))));
    }

    #[tokio::test]
    async fn test_thumbnail_strip_success_base64_and_cleanup() {
        if !is_ffmpeg_installed() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let state = test_app_state(dir.path().to_path_buf()).await;
        let sample = dir.path().join("sample.mp4");
        let gen = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=d=3:s=160x90:r=15",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&sample)
            .output();
        if !matches!(gen, Ok(o) if o.status.success()) {
            return;
        }

        let req = ThumbnailStripRequest {
            source_path: Some(sample.to_string_lossy().to_string()),
            num_thumbnails: Some(3),
            speed: None,
            in_point: Some(0.0),
            out_point: Some(3.0),
        };
        let res = thumbnail_strip(State(state), Json(req)).await.unwrap();
        let thumbs = res.0.get("thumbnails").unwrap().as_array().unwrap();
        assert_eq!(thumbs.len(), 3);
        for item in thumbs {
            let b64 = item
                .as_str()
                .expect("thumbnail item must be a base64 string");
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .expect("valid base64 JPEG");
            assert!(decoded.starts_with(&[0xFF, 0xD8])); // JPEG SOI marker
        }
    }
}
