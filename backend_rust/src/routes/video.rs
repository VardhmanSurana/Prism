use axum::extract::State;
/// Video subtitle endpoints.
///
/// Video rendering lives in the NLE service (`/api/v1/nle/export`); this module
/// only hosts the Whisper-based subtitle generation route.
use axum::http::StatusCode;
use axum::response::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Deserialize)]
pub struct SubtitleRequest {
    #[serde(default)]
    pub photo_id: Option<i64>,
    #[serde(default)]
    pub source_path: Option<String>,
}

async fn lookup_video_path(
    state: &crate::AppState,
    photo_id: i64,
) -> Result<String, (StatusCode, String)> {
    let video_path: Option<String> =
        sqlx::query_scalar("SELECT path FROM photos WHERE id = ? AND is_locked = 0")
            .bind(photo_id)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .flatten();

    video_path.ok_or_else(|| (StatusCode::NOT_FOUND, "Video not found".to_string()))
}

/// POST /api/v1/video/subtitles/generate — Whisper-based subtitle generation.
pub async fn generate_subtitles(
    State(state): State<Arc<crate::AppState>>,
    Json(payload): Json<SubtitleRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let raw_path = match payload
        .source_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(sp) => sp.to_string(),
        None => match payload.photo_id {
            Some(pid) => lookup_video_path(&state, pid).await?,
            None => {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "photo_id or source_path is required".to_string(),
                ));
            }
        },
    };

    let canonical = crate::services::media_stream::resolve_media_path(&raw_path)
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Video not found".to_string()))?;
    crate::services::media_stream::ensure_streamable_path(&canonical, &raw_path, &state).await?;

    let path = canonical.to_string_lossy().to_string();
    let subtitles = crate::services::subtitle_gen::generate_subtitles(&path)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(json!({
        "subtitles": subtitles,
    })))
}
