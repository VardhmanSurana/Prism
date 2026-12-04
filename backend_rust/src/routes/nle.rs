use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
};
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
    let has_clips = project_json
        .and_then(|json| serde_json::from_str::<Value>(json).ok())
        .and_then(|value| value.get("tracks").and_then(|t| t.as_array()).cloned())
        .map(|tracks| {
            tracks.iter().any(|track| {
                track
                    .get("clips")
                    .and_then(|c| c.as_array())
                    .map(|clips| !clips.is_empty())
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);

    if has_clips {
        "in-progress".to_string()
    } else {
        current.unwrap_or("draft").to_string()
    }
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

/// list_projects - Retrieves list projects.
pub async fn list_projects(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<VideoProject>>, (StatusCode, String)> {
    let projects = sqlx::query_as::<_, VideoProject>(
        "SELECT * FROM video_projects ORDER BY updated_at DESC, id DESC",
    )
    .fetch_all(&state.db)
    .await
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

    let id = sqlx::query(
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
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .last_insert_rowid();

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
    Json(payload): Json<ProbeRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let source = payload.source_path;
    if !std::path::Path::new(&source).exists() {
        return Err((
            StatusCode::NOT_FOUND,
            "Source video file not found".to_string(),
        ));
    }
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
    Json(payload): Json<GenerateProxyRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if !is_ffmpeg_installed() {
        return Ok(Json(json!({
            "status": "skipped",
            "message": "FFmpeg binary not detected on host system. Using native original video source.",
            "ffmpeg_available": false
        })));
    }

    let source = payload.source_path;
    if !std::path::Path::new(&source).exists() {
        return Err((
            StatusCode::NOT_FOUND,
            "Source video file not found".to_string(),
        ));
    }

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
    if !std::path::Path::new(&source).exists() {
        return Err((
            StatusCode::NOT_FOUND,
            "Source video file not found".to_string(),
        ));
    }

    // ffprobe is a process spawn — keep it off the async runtime.
    let probe_source = source.clone();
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
        let start = crate::services::video_proxy::start_or_reuse(&source, 720);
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
        "source_path": source,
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

/// thumbnail_strip - Performs single-pass generation of timeline thumbnail strip.
pub async fn thumbnail_strip(
    Json(payload): Json<ThumbnailStripRequest>,
) -> axum::response::Json<Value> {
    tokio::task::spawn_blocking(move || {
        let path = payload.source_path.clone().unwrap_or_default();
        if path.is_empty() {
            return Json(json!({ "thumbnails": [] }));
        }

        let in_point = payload.in_point.unwrap_or(0.0).max(0.0);
        let out_point = payload.out_point.unwrap_or(60.0);
        if out_point <= in_point {
            return Json(json!({ "thumbnails": [] }));
        }

        let count = payload.num_thumbnails.unwrap_or(12).clamp(1, 50);
        let duration = out_point - in_point;
        let interval = duration / count as f64;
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
                thumbnails.push(json!({ "timestamp": in_point, "path": out.to_string_lossy() }));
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
                    let t = in_point + (i as f64) * interval;
                    thumbnails
                        .push(json!({ "timestamp": t, "path": thumb_path.to_string_lossy() }));
                }
            }
        }

        Json(json!({ "thumbnails": thumbnails }))
    })
    .await
    .unwrap_or_else(|_| Json(json!({ "thumbnails": [] })))
}

/// get_timeline_thumbnails - Alias for thumbnail_strip.
pub async fn get_timeline_thumbnails(
    payload: Json<ThumbnailStripRequest>,
) -> axum::response::Json<Value> {
    thumbnail_strip(payload).await
}

// ── NLE endpoints (Python-only, TODO stubs) ────────────────────────────────

#[derive(serde::Deserialize)]
#[allow(dead_code)]
pub struct WaveformRequest {
    pub source_path: String,
    #[serde(default)]
    pub photo_id: Option<i64>,
}

/// POST /api/v1/nle/clips/waveform — Extract audio waveform peaks for visualization.
pub async fn get_waveform(
    Json(payload): Json<WaveformRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let output = Command::new("ffmpeg")
        .args([
            "-i",
            &payload.source_path,
            "-ac",
            "1",
            "-ar",
            "44100",
            "-f",
            "f32le",
            "-",
        ])
        .output()
        .map_err(|e| {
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

    // Downsample to 200 peaks
    let num_peaks = 200;
    let chunk_size = (samples.len() / num_peaks).max(1);
    let peaks: Vec<f32> = samples
        .chunks(chunk_size)
        .map(|chunk| chunk.iter().map(|s| s.abs()).fold(0.0f32, f32::max))
        .take(num_peaks)
        .collect();

    let max_peak = peaks.iter().cloned().fold(0.0f32, f32::max).max(0.001);
    let normalized: Vec<f32> = peaks.iter().map(|p| p / max_peak).collect();

    Ok(Json(json!({ "peaks": normalized })))
}

/// POST /api/v1/nle/preview/render — Preview rendering.
pub async fn render_preview(
    State(_state): State<Arc<AppState>>,
    Json(payload): Json<Value>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let source = payload.get("source").and_then(|v| v.as_str()).unwrap_or("");
    let time = payload.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let width = payload.get("width").and_then(|v| v.as_u64()).unwrap_or(640) as u32;

    let output_path = std::env::temp_dir().join(format!("prism_preview_{}.jpg", Uuid::new_v4()));
    let ts = format!("{:.3}", time);

    let output = Command::new("ffmpeg")
        .args([
            "-y",
            "-ss",
            &ts,
            "-i",
            source,
            "-frames:v",
            "1",
            "-q:v",
            "5",
            "-vf",
            &format!("scale={}:-1", width),
            output_path.to_str().unwrap_or_default(),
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

    Ok(Json(json!({
        "status": "success",
        "preview_path": output_path.to_string_lossy(),
    })))
}

/// POST /api/v1/nle/export — NLE project export via FFmpeg.
pub async fn export_project(
    Json(payload): Json<Value>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let project_json = payload
        .get("project_json")
        .and_then(|v| v.as_str())
        .unwrap_or("{}");
    let project: Value = serde_json::from_str(project_json).unwrap_or(json!({}));

    let tracks = project
        .get("tracks")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut inputs = Vec::new();
    let mut filter_parts = Vec::new();

    for track in tracks.iter() {
        let clips = track
            .get("clips")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for clip in clips.iter() {
            if let Some(path) = clip.get("path").and_then(|v| v.as_str()) {
                inputs.push(path.to_string());
                let idx = inputs.len() - 1;
                filter_parts.push(format!(
                    "[{}:v]trim=start={}:duration={},setpts=PTS-STARTPTS[v{}]",
                    idx, 0, 4, idx
                ));
            }
        }
    }

    if inputs.is_empty() {
        return Ok(Json(
            json!({ "status": "error", "message": "No clips to export" }),
        ));
    }

    let output_path = std::env::temp_dir().join(format!("prism_export_{}.mp4", Uuid::new_v4()));
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-y");
    for input in &inputs {
        cmd.args(["-i", input]);
    }

    let filter = if filter_parts.len() == 1 {
        filter_parts.join(";")
    } else {
        format!(
            "{};{}",
            filter_parts.join(";"),
            (0..filter_parts.len())
                .map(|i| format!("[v{}]", i))
                .collect::<Vec<_>>()
                .join("")
                + "concat=n="
                + &filter_parts.len().to_string()
                + ":v=1:a=0[outv]"
        )
    };

    cmd.args(["-filter_complex", &filter, "-map", "[outv]"]);
    cmd.args(["-c:v", "libx264", "-preset", "fast", "-crf", "23"]);
    cmd.arg(output_path.to_str().unwrap_or_default());

    let output = cmd.output().map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("FFmpeg not found: {}", e),
        )
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("FFmpeg export failed: {}", stderr),
        ));
    }

    Ok(Json(json!({
        "status": "success",
        "output_path": output_path.to_string_lossy(),
    })))
}

// ── New stubs for Python-parity endpoints ──────────────────────────────────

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
    Json(payload): Json<PreviewFrameRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let output_path = std::env::temp_dir().join(format!("prism_frame_{}.jpg", Uuid::new_v4()));
    let ts = format!("{:.3}", payload.timestamp);

    let output = Command::new("ffmpeg")
        .args([
            "-y",
            "-ss",
            &ts,
            "-i",
            &payload.video_path,
            "-frames:v",
            "1",
            "-q:v",
            "5",
            "-vf",
            &format!("scale={}:-1", payload.width),
            output_path.to_str().unwrap_or_default(),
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
    Json(payload): Json<PreviewSegmentRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let output_path = std::env::temp_dir().join(format!("prism_segment_{}.mp4", Uuid::new_v4()));
    let duration = payload.end_time - payload.start_time;
    let start = format!("{:.3}", payload.start_time);
    let dur = format!("{:.3}", duration);

    let output = Command::new("ffmpeg")
        .args([
            "-y",
            "-ss",
            &start,
            "-i",
            &payload.video_path,
            "-t",
            &dur,
            "-vf",
            &format!("scale={}:-1", payload.width),
            "-c:v",
            "libx264",
            "-preset",
            "fast",
            "-crf",
            "23",
            "-an",
            output_path.to_str().unwrap_or_default(),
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

    Ok(Json(json!({
        "status": "success",
        "segment_path": output_path.to_string_lossy(),
        "start_time": payload.start_time,
        "end_time": payload.end_time,
    })))
}

#[derive(Deserialize)]
pub struct ExportXmlRequest {
    pub project_name: String,
    pub tracks: Vec<Value>,
}

/// POST /api/v1/nle/export/xml — Generate MLT XML for Kdenlive.
pub async fn export_xml(
    Json(payload): Json<ExportXmlRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let mut mlt = String::from(
        r#"<?xml version="1.0" encoding="utf-8"?>
<mlt LC_NUMERIC="C" version="7.0.0" title="Prism Export">
  <profile description="HD 1080p" width="1920" height="1080" progressive="1" sample_aspect_num="1" sample_aspect_den="1" display_aspect_num="16" display_aspect_den="9" frame_rate_num="30" frame_rate_den="1"/>
  <playlist id="maintrack">"#,
    );

    for track in &payload.tracks {
        if let Some(path) = track.get("path").and_then(|v| v.as_str()) {
            let producer_id = Uuid::new_v4();
            mlt.push_str(&format!(
                r#"
    <producer id="{}">
      <property name="resource">{}</property>
    </producer>"#,
                producer_id, path
            ));
        }
    }

    mlt.push_str(
        r#"
  </playlist>
</mlt>"#,
    );

    let output_path = std::env::temp_dir().join(format!("prism_{}.mlt", Uuid::new_v4()));
    std::fs::write(&output_path, &mlt)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "status": "success",
        "xml_path": output_path.to_string_lossy(),
        "project_name": payload.project_name,
    })))
}

/// GET /api/v1/nle/export/:job_id — Get NLE export job status.
pub async fn get_export_status(Path(job_id): Path<String>) -> Json<Value> {
    // ponytail: export jobs are tracked via filesystem, not DB
    let job_dir = std::env::temp_dir().join(format!("prism_export_{}", job_id));
    if job_dir.exists() {
        let output_file = job_dir.join("output.mp4");
        if output_file.exists() {
            let size = std::fs::metadata(&output_file)
                .map(|m| m.len())
                .unwrap_or(0);
            Json(
                json!({ "job_id": job_id, "status": "completed", "output_path": output_file.to_string_lossy(), "size": size }),
            )
        } else {
            Json(json!({ "job_id": job_id, "status": "processing" }))
        }
    } else {
        Json(json!({ "job_id": job_id, "status": "not_found" }))
    }
}

/// GET /api/v1/nle/export/:job_id/download — Download NLE export result.
pub async fn download_export(
    Path(job_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let output_file = std::env::temp_dir().join(format!("prism_export_{}/output.mp4", job_id));
    if !output_file.exists() {
        return Err((StatusCode::NOT_FOUND, "Export not found".to_string()));
    }
    Ok(Json(json!({
        "status": "success",
        "download_path": output_file.to_string_lossy(),
        "job_id": job_id,
    })))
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

    #[tokio::test]
    async fn test_thumbnail_strip_empty_path() {
        let req = ThumbnailStripRequest {
            source_path: None,
            num_thumbnails: Some(10),
            speed: None,
            in_point: Some(0.0),
            out_point: Some(10.0),
        };
        let res = thumbnail_strip(Json(req)).await;
        let thumbs = res.0.get("thumbnails").unwrap().as_array().unwrap();
        assert!(thumbs.is_empty());
    }

    #[tokio::test]
    async fn test_thumbnail_strip_invalid_range() {
        let req = ThumbnailStripRequest {
            source_path: Some("/tmp/sample.mp4".to_string()),
            num_thumbnails: Some(10),
            speed: None,
            in_point: Some(10.0),
            out_point: Some(5.0),
        };
        let res = thumbnail_strip(Json(req)).await;
        let thumbs = res.0.get("thumbnails").unwrap().as_array().unwrap();
        assert!(thumbs.is_empty());
    }

    #[tokio::test]
    async fn test_get_timeline_thumbnails_alias() {
        let req = ThumbnailStripRequest {
            source_path: None,
            num_thumbnails: Some(5),
            speed: None,
            in_point: Some(0.0),
            out_point: Some(5.0),
        };
        let res = get_timeline_thumbnails(Json(req)).await;
        let thumbs = res.0.get("thumbnails").unwrap().as_array().unwrap();
        assert!(thumbs.is_empty());
    }

    #[tokio::test]
    async fn test_thumbnail_strip_success() {
        if !std::path::Path::new("/tmp/sample.mp4").exists() {
            return;
        }
        let req = ThumbnailStripRequest {
            source_path: Some("/tmp/sample.mp4".to_string()),
            num_thumbnails: Some(5),
            speed: None,
            in_point: Some(1.0),
            out_point: Some(6.0),
        };
        let res = thumbnail_strip(Json(req)).await;
        let thumbs = res.0.get("thumbnails").unwrap().as_array().unwrap();
        assert_eq!(thumbs.len(), 5);
        for (i, t) in thumbs.iter().enumerate() {
            let ts = t.get("timestamp").unwrap().as_f64().unwrap();
            let expected_ts = 1.0 + (i as f64) * 1.0;
            assert!((ts - expected_ts).abs() < 1e-4);
            let path = t.get("path").unwrap().as_str().unwrap();
            assert!(std::path::Path::new(path).exists());
        }
    }
}
