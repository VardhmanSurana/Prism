//! REST surface for the opt-in Telegram backup destination.
//!
//! The bot token is write-only: it goes into the encrypted vault and the API
//! only ever reports whether one is stored.

use axum::{extract::{Path, State}, http::StatusCode, Json};
use serde_json::{json, Value};
use std::sync::Arc;

use crate::services::backup::{
    self, runner, S3BackupPatch, TelegramBackupPatch, TelegramClient, WebdavClient,
};
use crate::AppState;

async fn settings_json(state: &AppState) -> Value {
    let master_key = *state.vault_key.read();
    let config = backup::load_config(&state.db, &master_key).await;
    let status = backup::backup_status(&state.db).await;
    json!({
        "enabled": config.enabled,
        "chat_id": config.chat_id,
        "has_token": config.bot_token.is_some(),
        "max_upload_mb": config.max_upload_mb,
        "max_upload_mb_limit": backup::telegram::MAX_UPLOAD_MB,
        "include_videos": config.include_videos,
        "status": status,
    })
}

/// GET /api/v1/backups/telegram
pub async fn get_telegram_backup(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(settings_json(&state).await)
}

/// PUT /api/v1/backups/telegram
pub async fn save_telegram_backup(
    State(state): State<Arc<AppState>>,
    Json(patch): Json<TelegramBackupPatch>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let master_key = *state.vault_key.read();

    if patch.enabled && patch.chat_id.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "A channel ID is required to enable Telegram backup.".to_string(),
        ));
    }
    let supplied_token = patch.bot_token.as_deref().map(str::trim).unwrap_or("");
    if patch.enabled && supplied_token.is_empty() {
        let existing = backup::load_config(&state.db, &master_key).await.bot_token;
        if existing.is_none() {
            return Err((
                StatusCode::BAD_REQUEST,
                "A bot token is required to enable Telegram backup.".to_string(),
            ));
        }
    }

    backup::save_config(&state.db, &master_key, &patch)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    runner::wake_backup_runner();
    Ok(Json(settings_json(&state).await))
}

/// POST /api/v1/backups/telegram/test
///
/// Verifies the token and (when set) that the bot can see the channel. Sends
/// nothing to the channel, so testing cannot spam it.
pub async fn test_telegram_backup(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let master_key = *state.vault_key.read();
    let config = backup::load_config(&state.db, &master_key).await;
    let token = config.bot_token.ok_or((
        StatusCode::BAD_REQUEST,
        "Save a bot token first.".to_string(),
    ))?;
    let client = TelegramClient::new(token);

    let me = client
        .get_me()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    let mut chat = Value::Null;
    if !config.chat_id.trim().is_empty() {
        let info = client
            .get_chat(&config.chat_id)
            .await
            .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
        chat = json!({
            "id": info.id,
            "title": info.title,
            "username": info.username,
            "type": info.kind,
        });
    }

    Ok(Json(json!({
        "ok": true,
        "bot": { "id": me.id, "username": me.username, "name": me.first_name },
        "chat": chat,
    })))
}

/// POST /api/v1/backups/telegram/run
pub async fn run_telegram_backup(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let master_key = *state.vault_key.read();
    let config = backup::load_config(&state.db, &master_key).await;
    if !config.enabled {
        return Err((
            StatusCode::CONFLICT,
            "Enable Telegram backup first.".to_string(),
        ));
    }
    if !config.is_ready() {
        return Err((
            StatusCode::CONFLICT,
            "Add the bot token and channel ID first.".to_string(),
        ));
    }

    let summary = backup::enqueue_candidates(&state.db, &config, backup::TELEGRAM, 500)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    runner::wake_backup_runner();
    Ok(Json(json!({
        "queued": summary.queued,
        "scanned": summary.scanned,
        "skipped": summary.skipped,
    })))
}

/// POST /api/v1/backups/telegram/retry
pub async fn retry_telegram_backup(State(state): State<Arc<AppState>>) -> Json<Value> {
    let retried = backup::retry_failed(&state.db, backup::TELEGRAM).await;
    runner::wake_backup_runner();
    Json(json!({ "retried": retried }))
}

/// GET /api/v1/backups/telegram/status
pub async fn get_backup_status(State(state): State<Arc<AppState>>) -> Json<Value> {
    let status = backup::backup_status(&state.db).await;
    Json(json!(status))
}

// ---------------------------------------------------------------------------
// WebDAV destination
// ---------------------------------------------------------------------------

async fn webdav_settings_json(state: &AppState) -> Value {
    let master_key = *state.vault_key.read();
    let config = backup::load_webdav_config(&state.db, &master_key).await;
    let status = backup::backup_status_for(&state.db, backup::WEBDAV).await;
    json!({
        "enabled": config.enabled,
        "url": config.url,
        "username": config.username,
        "has_password": config.password.is_some(),
        "partial_credentials": config.has_partial_credentials(),
        "max_upload_mb": config.max_upload_mb,
        "part_size_bytes": config.part_size_bytes(),
        "include_videos": config.include_videos,
        "status": status,
    })
}

/// GET /api/v1/backups/webdav
pub async fn get_webdav_backup(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(webdav_settings_json(&state).await)
}

/// PUT /api/v1/backups/webdav
pub async fn save_webdav_backup(
    State(state): State<Arc<AppState>>,
    Json(patch): Json<backup::WebdavBackupPatch>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let master_key = *state.vault_key.read();
    backup::save_webdav_config(&state.db, &master_key, &patch)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    backup::wake_webdav_runner();
    Ok(Json(webdav_settings_json(&state).await))
}

/// POST /api/v1/backups/webdav/test
///
/// Creates (or confirms) the parts folder and uploads a tiny marker file, then
/// deletes it. Proves URL + credentials + write permission without touching
/// any library data.
pub async fn test_webdav_backup(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let master_key = *state.vault_key.read();
    let config = backup::load_webdav_config(&state.db, &master_key).await;
    if config.url.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Save a server URL first.".to_string(),
        ));
    }
    let client = WebdavClient::new(
        &config.url,
        &config.username,
        config.password.as_deref().unwrap_or_default(),
    );

    client
        .mkcol("prism-parts")
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    let marker = format!("prism-parts/.prism-write-test-{}", std::process::id());
    client
        .put(&marker, b"prism".to_vec())
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    let round_trip = client
        .get(&marker)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    let _ = client.delete(&marker).await;

    Ok(Json(json!({
        "ok": round_trip == b"prism",
        "bytes": round_trip.len(),
    })))
}

/// POST /api/v1/backups/webdav/run
pub async fn run_webdav_backup(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let master_key = *state.vault_key.read();
    let config = backup::load_webdav_config(&state.db, &master_key).await;
    if !config.enabled {
        return Err((
            StatusCode::CONFLICT,
            "Enable WebDAV backup first.".to_string(),
        ));
    }
    if !config.is_ready() {
        return Err((
            StatusCode::CONFLICT,
            "Add the server URL and password first.".to_string(),
        ));
    }

    let telegram_shaped = backup::TelegramBackupConfig {
        enabled: config.enabled,
        chat_id: String::new(),
        bot_token: None,
        max_upload_mb: config.max_upload_mb,
        include_videos: config.include_videos,
    };
    let summary = backup::enqueue_candidates(&state.db, &telegram_shaped, backup::WEBDAV, 500)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    backup::wake_webdav_runner();
    Ok(Json(json!({
        "queued": summary.queued,
        "scanned": summary.scanned,
        "skipped": summary.skipped,
    })))
}

/// POST /api/v1/backups/webdav/retry
pub async fn retry_webdav_backup(State(state): State<Arc<AppState>>) -> Json<Value> {
    let retried = backup::retry_failed(&state.db, backup::WEBDAV).await;
    backup::wake_webdav_runner();
    Json(json!({ "retried": retried }))
}

// ---------------------------------------------------------------------------
// S3 / S3-compatible destination
// ---------------------------------------------------------------------------

async fn s3_settings_json(state: &AppState) -> Value {
    let master_key = *state.vault_key.read();
    let config = backup::load_s3_config(&state.db, &master_key).await;
    let status = backup::backup_status_for(&state.db, backup::S3).await;
    json!({
        "enabled": config.enabled,
        "endpoint": config.endpoint,
        "region": config.region,
        "bucket": config.bucket,
        "access_key_id": config.access_key_id,
        "has_secret": config.secret_access_key.is_some(),
        "prefix": config.prefix,
        "path_style": config.path_style,
        "max_upload_mb": config.max_upload_mb,
        "part_size_bytes": config.part_size_bytes(),
        "include_videos": config.include_videos,
        "status": status,
    })
}

/// GET /api/v1/backups/s3
pub async fn get_s3_backup(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(s3_settings_json(&state).await)
}

/// PUT /api/v1/backups/s3
pub async fn save_s3_backup(
    State(state): State<Arc<AppState>>,
    Json(patch): Json<S3BackupPatch>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let master_key = *state.vault_key.read();
    backup::save_s3_config(&state.db, &master_key, &patch)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    backup::wake_s3_runner();
    Ok(Json(s3_settings_json(&state).await))
}

/// POST /api/v1/backups/s3/test
///
/// Uploads a tiny marker object, reads it back and deletes it. Proves the
/// endpoint, credentials, bucket and write permission without touching any
/// library data.
pub async fn test_s3_backup(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let master_key = *state.vault_key.read();
    let config = backup::load_s3_config(&state.db, &master_key).await;
    let client = config.client().ok_or((
        StatusCode::BAD_REQUEST,
        "Save the endpoint, bucket, access key and secret first.".to_string(),
    ))?;

    let marker = format!("{}/.prism-write-test-{}", config.prefix, std::process::id());
    client
        .put(&marker, b"prism".to_vec())
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    let round_trip = client
        .get(&marker)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    let _ = client.delete(&marker).await;

    Ok(Json(json!({
        "ok": round_trip == b"prism",
        "bytes": round_trip.len(),
    })))
}

/// POST /api/v1/backups/s3/run
pub async fn run_s3_backup(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let master_key = *state.vault_key.read();
    let config = backup::load_s3_config(&state.db, &master_key).await;
    if !config.enabled {
        return Err((StatusCode::CONFLICT, "Enable S3 backup first.".to_string()));
    }
    if !config.is_ready() {
        return Err((
            StatusCode::CONFLICT,
            "Add the endpoint, bucket and credentials first.".to_string(),
        ));
    }

    let telegram_shaped = backup::TelegramBackupConfig {
        enabled: config.enabled,
        chat_id: String::new(),
        bot_token: None,
        max_upload_mb: config.max_upload_mb,
        include_videos: config.include_videos,
    };
    let summary = backup::enqueue_candidates(&state.db, &telegram_shaped, backup::S3, 500)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    backup::wake_s3_runner();
    Ok(Json(json!({
        "queued": summary.queued,
        "scanned": summary.scanned,
        "skipped": summary.skipped,
    })))
}

/// POST /api/v1/backups/s3/retry
pub async fn retry_s3_backup(State(state): State<Arc<AppState>>) -> Json<Value> {
    let retried = backup::retry_failed(&state.db, backup::S3).await;
    backup::wake_s3_runner();
    Json(json!({ "retried": retried }))
}

// ---------------------------------------------------------------------------
// Restore from S3 / WebDAV (one-click, hash-verified)
// ---------------------------------------------------------------------------

#[derive(serde::Deserialize, Default)]
pub struct RestoreRequest {
    /// Restore only this content hash; omit to restore every missing file.
    pub content_sha256: Option<String>,
}

async fn restore_plan_for(
    state: &AppState,
    destination: &str,
) -> Result<Json<Value>, (StatusCode, String)> {
    let items = backup::restore::plan(&state.db, destination)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let total: i64 = items.len() as i64;
    let present = items.iter().filter(|item| item.already_present).count();
    Ok(Json(json!({
        "destination": destination,
        "files": total,
        "already_present": present,
        "items": items,
    })))
}

async fn start_restore_for(
    state: Arc<AppState>,
    destination: &str,
    payload: Option<Json<RestoreRequest>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let sha = payload.and_then(|Json(body)| body.content_sha256);
    let job_id = backup::restore::start(state, destination.to_string(), sha)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(json!({ "job_id": job_id, "status": "running" })))
}

/// GET /api/v1/backups/:destination/restore/plan is exposed as two explicit
/// routes below to keep the destination allow-list in one place.
pub async fn s3_restore_plan(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    restore_plan_for(&state, backup::S3).await
}

pub async fn webdav_restore_plan(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    restore_plan_for(&state, backup::WEBDAV).await
}

pub async fn s3_restore(
    State(state): State<Arc<AppState>>,
    payload: Option<Json<RestoreRequest>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    start_restore_for(state, backup::S3, payload).await
}

pub async fn webdav_restore(
    State(state): State<Arc<AppState>>,
    payload: Option<Json<RestoreRequest>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    start_restore_for(state, backup::WEBDAV, payload).await
}

async fn restore_job_for(
    state: &AppState,
    destination: &str,
    id: i64,
) -> Result<Json<Value>, (StatusCode, String)> {
    let job = backup::restore::job(&state.db, id)
        .await
        .map_err(|_| (StatusCode::NOT_FOUND, "Restore job not found".to_string()))?;
    if job.destination != destination {
        return Err((StatusCode::NOT_FOUND, "Restore job not found".to_string()));
    }
    Ok(Json(serde_json::to_value(job).unwrap_or_default()))
}

pub async fn s3_restore_job(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, String)> {
    restore_job_for(&state, backup::S3, id).await
}

pub async fn webdav_restore_job(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, String)> {
    restore_job_for(&state, backup::WEBDAV, id).await
}

async fn cancel_restore_for(
    state: &AppState,
    destination: &str,
    id: i64,
) -> Result<Json<Value>, (StatusCode, String)> {
    let job = backup::restore::cancel(&state.db, id)
        .await
        .map_err(|_| (StatusCode::NOT_FOUND, "Restore job not found".to_string()))?;
    if job.destination != destination {
        return Err((StatusCode::NOT_FOUND, "Restore job not found".to_string()));
    }
    Ok(Json(json!({ "job_id": job.id, "cancel_requested": true })))
}

pub async fn s3_cancel_restore(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, String)> {
    cancel_restore_for(&state, backup::S3, id).await
}

pub async fn webdav_cancel_restore(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, String)> {
    cancel_restore_for(&state, backup::WEBDAV, id).await
}
