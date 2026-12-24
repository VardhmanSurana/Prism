use axum::{
    extract::State,
    http::StatusCode,
    response::sse::{Event, KeepAlive, Sse},
    response::Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::convert::Infallible;
use std::env;
use std::sync::Arc;
use std::time::Duration;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::wrappers::IntervalStream;
use tokio_stream::{Stream, StreamExt};

use super::{
    get_telemetry_enabled, get_telemetry_response_logging, get_telemetry_sample_rate,
    set_telemetry_enabled, set_telemetry_response_logging, set_telemetry_sample_rate,
};
use crate::AppState;

/// get_advanced_settings - Retrieves advanced app configuration with masked secrets.
pub async fn get_advanced_settings(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, StatusCode> {
    let config = crate::services::app_config::load(&state.db).await;
    let master_key = *state.vault_key.read();

    let api_key = crate::services::secrets::get_secret(&state.db, &master_key, "api_key").await;
    let relay_token = crate::services::secrets::get_secret(&state.db, &master_key, "relay_token").await;
    let relay_secret = crate::services::secrets::get_secret(&state.db, &master_key, "relay_secret").await;

    Ok(Json(json!({
        "config": config,
        "secrets": {
            "api_key_masked": api_key.as_deref().map(crate::services::secrets::mask).unwrap_or_default(),
            "relay_token_masked": relay_token.as_deref().map(crate::services::secrets::mask).unwrap_or_default(),
            "relay_token_set": relay_token.as_deref().map(|t| !t.trim().is_empty()).unwrap_or(false),
            "relay_secret_masked": relay_secret.as_deref().map(crate::services::secrets::mask).unwrap_or_default(),
            "relay_secret_set": relay_secret.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false),
        },
        "vault_initialized": true,
        "restart_required": false,
        "backend": "rust-axum",
        "port": state.config.port,
    })))
}

#[derive(Deserialize, Clone)]
pub struct SaveAdvancedSettingsRequest {
    pub config: crate::services::app_config::AdvancedConfig,
    /// Optional new secret values; empty strings clear the secret, None keeps the existing one.
    pub api_key: Option<String>,
    /// Relay tunnel token, stored encrypted like the API key.
    pub relay_token: Option<String>,
    /// End-to-end secret shared with remote clients, never sent to the relay.
    pub relay_secret: Option<String>,
}

/// save_advanced_settings - Persists advanced config; secrets are encrypted at rest (AES-256-GCM).
pub async fn save_advanced_settings(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SaveAdvancedSettingsRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let master_key = *state.vault_key.read();

    let mut cfg = payload.config.clone();
    cfg.thumb_format = crate::services::thumbnail::ThumbFormat::from_str(&cfg.thumb_format)
        .as_str()
        .to_string();

    crate::services::app_config::validate(&cfg)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    crate::services::app_config::save(&state.db, &cfg)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    crate::services::thumbnail::set_runtime_thumb_format(&cfg.thumb_format);

    for (key, value) in [
        ("api_key", payload.api_key.clone()),
        ("relay_token", payload.relay_token.clone()),
        ("relay_secret", payload.relay_secret.clone()),
    ] {
        if let Some(value) = value {
            if value.is_empty() {
                let _ = sqlx::query("DELETE FROM settings WHERE key = ?")
                    .bind(format!("secret_{key}"))
                    .execute(&state.db)
                    .await;
            } else {
                crate::services::secrets::set_secret(&state.db, &master_key, key, &value)
                    .await
                    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            }
        }
    }
    Ok(Json(json!({
        "ok": true,
        "note": "Directory, network and compute changes take effect after backend restart."
    })))
}

/// GET /api/v1/settings/lan-pin — the pairing PIN shared with other Prism
/// instances on the same network.
///
/// The PIN only grants access to `/api/v1/lan/*`, so it can never be used
/// to browse the library.
pub async fn get_lan_pin(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let pin: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'lan_sync_pin'")
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
    let trimmed = pin.as_deref().map(str::trim).unwrap_or("");
    Ok(Json(json!({
        "pin_set": !trimmed.is_empty(),
        "pin_masked": crate::services::secrets::mask(trimmed),
    })))
}

#[derive(Deserialize)]
pub struct LanPinPayload {
    /// The new PIN. An empty string clears it.
    pub pin: String,
}

/// POST /api/v1/settings/lan-pin — set or clear the LAN pairing PIN.
pub async fn save_lan_pin(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<LanPinPayload>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let pin = payload.pin.trim().to_string();
    if !pin.is_empty() && pin.len() < 6 {
        return Err((
            StatusCode::BAD_REQUEST,
            "The pairing PIN must be at least 6 characters.".to_string(),
        ));
    }
    if pin.is_empty() {
        sqlx::query("DELETE FROM settings WHERE key = 'lan_sync_pin'")
            .execute(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    } else {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('lan_sync_pin', ?) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(&pin)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }
    Ok(Json(json!({
        "ok": true,
        "pin_set": !pin.is_empty(),
        "pin_masked": crate::services::secrets::mask(&pin),
    })))
}

/// POST /settings/relay/test — checks whether the configured relay URL is reachable.
pub async fn test_relay_connection(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let cfg = crate::services::app_config::load(&state.db).await;
    let url = cfg
        .relay_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .ok_or((
            StatusCode::BAD_REQUEST,
            "Relay URL is not configured".to_string(),
        ))?;
    let master_key = *state.vault_key.read();
    let token_set =
        crate::services::secrets::get_secret(&state.db, &master_key, "relay_token")
            .await
            .map(|t| !t.trim().is_empty())
            .unwrap_or(false);
    let secret_set =
        crate::services::secrets::get_secret(&state.db, &master_key, "relay_secret")
            .await
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
    let probe = if let Some(rest) = url.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if let Some(rest) = url.strip_prefix("ws://") {
        format!("http://{rest}")
    } else {
        url.to_string()
    };
    let probe = format!("{}/health", probe.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    match client.get(&probe).send().await {
        Ok(resp) => Ok(Json(json!({
            "ok": true,
            "reachable": true,
            "status": resp.status().as_u16(),
            "token_set": token_set,
            "secret_set": secret_set,
            "device": cfg.relay_device.clone().unwrap_or_else(|| "prism".to_string()),
            "message": format!(
                "Relay endpoint reachable (HTTP {}){}",
                resp.status().as_u16(),
                if token_set && secret_set {
                    ""
                } else {
                    "; both relay token and relay secret are required before the tunnel starts"
                }
            ),
        }))),
        Err(e) => Ok(Json(json!({
            "ok": false,
            "reachable": false,
            "token_set": token_set,
            "secret_set": secret_set,
            "message": format!("Could not reach relay: {e}"),
        }))),
    }
}

/// GET /api/v1/settings/relay/pairing-link — one-time pairing URI for a remote
/// browser or phone. Contains the relay URL, relay token and E2E secret so a
/// user can paste it on another device instead of typing four secrets by hand.
/// Treat the returned URI like a password; only an authenticated admin can
/// request it.
pub async fn get_relay_pairing_link(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let cfg = crate::services::app_config::load(&state.db).await;
    let url = cfg
        .relay_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .ok_or((StatusCode::BAD_REQUEST, "Relay URL is not configured".to_string()))?;
    let master_key = *state.vault_key.read();
    let token = crate::services::secrets::get_secret(&state.db, &master_key, "relay_token")
        .await
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .ok_or((StatusCode::BAD_REQUEST, "Relay token is not configured".to_string()))?;
    let secret = crate::services::secrets::get_secret(&state.db, &master_key, "relay_secret")
        .await
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or((StatusCode::BAD_REQUEST, "Relay E2E secret is not configured".to_string()))?;
    let device = cfg
        .relay_device
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .unwrap_or("prism")
        .to_string();
    let home = format!("http://127.0.0.1:{}", state.config.port);
    let pct = |value: &str| -> String {
        let mut out = String::with_capacity(value.len());
        for byte in value.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    out.push(byte as char)
                }
                _ => out.push_str(&format!("%{byte:02X}")),
            }
        }
        out
    };
    let link = format!(
        "prism-relay://connect?url={}&token={}&secret={}&device={}&home={}",
        pct(url),
        pct(&token),
        pct(&secret),
        pct(&device),
        pct(&home)
    );
    Ok(Json(json!({
        "link": link,
        "device": device,
        "relay_url": url,
        "warning": "Keep this link private: it contains the relay token and E2E secret."
    })))
}

/// get_settings_profile - Portable settings profile (`.prismprofile`) export.
///
/// GET /api/v1/settings/profile
///
/// Advanced config without machine-specific paths, plus the agent-visible
/// feature flags. Secrets never leave the backend.
pub async fn get_settings_profile(State(state): State<Arc<AppState>>) -> Json<Value> {
    let mut config = crate::services::app_config::load(&state.db).await;
    config.upload_dir = None;
    config.thumbnails_dir = None;
    config.models_dir = None;
    config.map_cache_dir = None;

    let flags: Value = sqlx::query_scalar::<_, String>(
        "SELECT value FROM settings WHERE key = 'general_settings'",
    )
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()
    .and_then(|raw| serde_json::from_str(&raw).ok())
    .unwrap_or_else(|| json!({}));

    Json(json!({
        "format": "prismprofile",
        "version": 1,
        "config": config,
        "general_settings": flags,
    }))
}

#[derive(Deserialize)]
pub struct ImportSettingsProfileRequest {
    /// The exported profile document (`config` + optional flag overrides).
    pub profile: Value,
    /// `true`: stored flags win, the profile only sets what is missing.
    /// `false` (default): the profile overwrites stored flags.
    #[serde(default)]
    pub only_missing: bool,
}

/// import_settings_profile - Applies a `.prismprofile` document.
///
/// POST /api/v1/settings/profile
///
/// Unknown fields are ignored by serde, so a newer profile still imports on
/// an older build. Machine-specific paths are never imported: a profile that
/// silently redirected the library to another machine's folders would lose
/// photos.
pub async fn import_settings_profile(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ImportSettingsProfileRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    // Field by field, so a profile can never move the library to another
    // machine's folders: storage paths and plugin locations stay local.
    let mut config = crate::services::app_config::load(&state.db).await;
    if let Some(cfg) = payload.profile.get("config").and_then(|c| c.as_object()) {
        let text = |key: &str| cfg.get(key).and_then(|v| v.as_str()).map(str::to_string);
        config.gpu_mode = text("gpu_mode").or(config.gpu_mode);
        if let Some(v) = cfg.get("updater_enabled").and_then(|v| v.as_bool()) {
            config.updater_enabled = v;
        }
        if let Some(v) = cfg
            .get("updater_check_interval_minutes")
            .and_then(|v| v.as_u64())
        {
            config.updater_check_interval_minutes = v as u32;
        }
        config.updater_android_manifest_url =
            text("updater_android_manifest_url").or(config.updater_android_manifest_url);
        config.updater_desktop_manifest_url =
            text("updater_desktop_manifest_url").or(config.updater_desktop_manifest_url);
        config.thumb_quality = text("thumb_quality").unwrap_or(config.thumb_quality);
        config.thumb_format = text("thumb_format").unwrap_or(config.thumb_format);
    }

    crate::services::app_config::save(&state.db, &config)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let profile_flags = payload
        .profile
        .get("general_settings")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let stored_flags: Value = sqlx::query_scalar::<_, String>(
        "SELECT value FROM settings WHERE key = 'general_settings'",
    )
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()
    .and_then(|raw| serde_json::from_str(&raw).ok())
    .unwrap_or_else(|| json!({}));

    let merged = match (stored_flags.as_object(), profile_flags.as_object()) {
        (Some(stored), Some(incoming)) if payload.only_missing => {
            let mut out = stored.clone();
            for (key, value) in incoming {
                out.entry(key.clone()).or_insert_with(|| value.clone());
            }
            Value::Object(out)
        }
        (_, Some(incoming)) => Value::Object(incoming.clone()),
        _ => profile_flags.clone(),
    };

    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('general_settings', ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(merged.to_string())
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "ok": true,
        "imported_keys": merged.as_object().map(|o| o.len()).unwrap_or(0),
        "note": "Storage paths are never imported; directory settings stay local."
    })))
}

/// get_settings - Retrieves get settings.
pub async fn get_settings(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "port": state.config.port,
        "upload_dir": state.config.upload_dir.to_string_lossy(),
        "thumbnails_dir": state.config.thumbnails_dir.to_string_lossy(),
        "backend": "rust-axum"
    }))
}

/// get_general_settings - Retrieves get general settings.
pub async fn get_general_settings(State(state): State<Arc<AppState>>) -> Json<Value> {
    let defaults = json!({
        "ENABLE_IMAGE_BG_PROCESS": true,
        "ENABLE_AI_CLIP": true,
        "ENABLE_AI_FACE": true,
        "ENABLE_AI_CAPTION": false,
        "ENABLE_AI_OCR": true,
        "ENABLE_VIDEO_BG_PROCESS": true,
        "ENABLE_VIDEO_FACE": true,
        "ENABLE_AI_SUBTITLES": false,
        "ENABLE_AI_INPAINTING": true,
        "ENABLE_VIDEO_EDITOR_AI": true,
        "GPU_MODE": "auto",
        "backend": "rust-axum",
        "port": state.config.port
    });

    let stored: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'general_settings'")
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    if let Some(json_str) = stored {
        if let Ok(mut val) = serde_json::from_str::<Value>(&json_str) {
            // Always inject live read-only fields
            val["backend"] = json!("rust-axum");
            val["port"] = json!(state.config.port);
            return Json(val);
        }
    }

    Json(defaults)
}

/// save_general_settings - Performs save general settings.
pub async fn save_general_settings(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<Value>,
) -> Json<Value> {
    let json_str = serde_json::to_string(&payload).unwrap_or_default();
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('general_settings', ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(&json_str)
    .execute(&state.db)
    .await
    .ok();
    Json(payload)
}

/// get_map_style - Retrieves get map style.
pub async fn get_map_style(State(state): State<Arc<AppState>>) -> Json<Value> {
    let stored: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'map_style'")
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let style = stored.unwrap_or_else(|| "dark".to_string());
    Json(json!({ "map_style": style }))
}

#[derive(Deserialize)]
pub struct SaveMapStyleRequest {
    pub map_style: String,
}

/// save_map_style - Performs save map style.
pub async fn save_map_style(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SaveMapStyleRequest>,
) -> Json<Value> {
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('map_style', ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(&payload.map_style)
    .execute(&state.db)
    .await
    .ok();
    Json(json!({
        "status": "success",
        "map_style": payload.map_style
    }))
}

/// get_folders_settings - Retrieves get folders settings.
pub async fn get_folders_settings(State(state): State<Arc<AppState>>) -> Json<Value> {
    let home = env::var("HOME").unwrap_or_else(|_| "/".to_string());
    let default_watched = json!([format!("{}/Pictures", home)]);
    let default_excluded: Vec<String> = vec![];

    let watched_str: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'watched_folders'")
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let excluded_str: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'excluded_folders'")
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let watched = watched_str
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(default_watched);
    let excluded = excluded_str
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| json!(default_excluded));

    Json(json!({
        "watched_folders": watched,
        "excluded_folders": excluded
    }))
}

#[derive(Deserialize)]
pub struct SaveFoldersRequest {
    pub watched_folders: Option<Vec<String>>,
    pub excluded_folders: Option<Vec<String>>,
}

/// save_folders_settings - Performs save folders settings.
pub async fn save_folders_settings(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SaveFoldersRequest>,
) -> Json<Value> {
    let watched = payload.watched_folders.unwrap_or_default();
    let excluded = payload.excluded_folders.unwrap_or_default();

    let watched_json = serde_json::to_string(&watched).unwrap_or_default();
    let excluded_json = serde_json::to_string(&excluded).unwrap_or_default();

    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('watched_folders', ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(&watched_json)
    .execute(&state.db)
    .await
    .ok();

    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('excluded_folders', ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(&excluded_json)
    .execute(&state.db)
    .await
    .ok();

    Json(json!({
        "status": "success",
        "watched_folders": watched,
        "excluded_folders": excluded
    }))
}

/// reset_library - Updates reset library.
pub async fn reset_library(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    // A trigram index that has drifted from `photos` makes the first DELETE
    // below fail with SQLITE_CORRUPT (the FTS delete trigger cannot remove
    // terms the index does not hold), which would abort the entire reset. Bring
    // the index back in sync first; this is a no-op when the two agree.
    crate::db::heal_search_index(&state.db).await;

    // All DELETEs run in one transaction: a partial reset would leave dangling
    // rows (e.g. albums whose photos are already gone).
    let mut tx = crate::db::begin_write(&state.db).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to begin reset transaction: {}", e),
        )
    })?;

    let deleted_photos: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos")
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to count photos: {}", e),
            )
        })?;

    for statement in [
        "DELETE FROM photo_albums",
        "DELETE FROM photo_people",
        "DELETE FROM pending_faces",
        "DELETE FROM photos",
        "DELETE FROM albums",
        "DELETE FROM people",
        "DELETE FROM faces",
        "DELETE FROM events",
        "DELETE FROM photo_categories",
        "DELETE FROM photo_category_scan",
        "DELETE FROM memory_hidden",
        "DELETE FROM video_projects",
        "DELETE FROM background_jobs",
    ] {
        sqlx::query(statement)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!(
                        "Failed to execute `{}` during library reset: {}",
                        statement, e
                    ),
                )
            })?;
    }

    tx.commit().await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to commit library reset: {}", e),
        )
    })?;

    // Forget the watched folders once the catalog is gone. Leaving them
    // registered would have the indexer re-import everything within one rescan
    // (and at every startup), silently undoing the reset; a scan already in
    // flight stops at its next slice, because it re-reads this configuration as
    // it goes. A failure here cannot be reported as a failed reset — the
    // library is already wiped.
    if let Err(e) = crate::services::watcher::clear_watch_config(&state.db).await {
        tracing::warn!("reset-library: failed to clear watch folders: {}", e);
    }

    // Reclaim freed disk space from SQLite file (VACUUM cannot run inside a
    // transaction, so it runs after commit).
    sqlx::query("VACUUM")
        .execute(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Library reset committed but VACUUM failed: {}", e),
            )
        })?;

    // Drop persisted vectors and rebuild the in-memory index so deleted photos
    // cannot resurface in semantic search after a restart.
    crate::services::vector_index::clear_persisted_index(&state.config.models_dir);
    if let Some(index) = crate::services::vector_index::get_vector_index() {
        index.rebuild_from_db().await;
    }

    // Wipe thumbnail cache directory completely
    if state.config.thumbnails_dir.exists() {
        let _ = std::fs::remove_dir_all(&state.config.thumbnails_dir);
        let _ = std::fs::create_dir_all(&state.config.thumbnails_dir);
    }

    // Reset background AI worker queue & progress counters
    state.worker.reset();

    Ok(Json(json!({
        "status": "success",
        "message": format!("Library reset completed. {} assets removed.", deleted_photos),
        "deleted_assets": deleted_photos,
        "locked_files_deleted": 0
    })))
}

/// clear_cache - Performs clear cache.
pub async fn clear_cache(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let mut deleted = 0;
    if state.config.thumbnails_dir.exists() {
        if let Ok(entries) = std::fs::read_dir(&state.config.thumbnails_dir) {
            for entry in entries.flatten() {
                if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    deleted += 1;
                }
            }
        }
        let _ = std::fs::remove_dir_all(&state.config.thumbnails_dir);
        let _ = std::fs::create_dir_all(&state.config.thumbnails_dir);
    }
    Ok(Json(json!({
        "status": "success",
        "deleted": deleted,
        "message": format!("Cache cleared. {} thumbnail(s) removed.", deleted)
    })))
}

/// vacuum_db - Performs vacuum db.
pub async fn vacuum_db(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    sqlx::query("VACUUM")
        .execute(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("VACUUM failed: {e}"),
            )
        })?;
    Ok(Json(json!({
        "status": "success",
        "message": "Database vacuum completed successfully."
    })))
}

#[derive(Deserialize)]
pub struct PurgeFolderRequest {
    pub folder_path: String,
}

/// purge_folder - Removes all library records for photos under a folder.
///
/// POST /api/v1/settings/purge-folder
///
/// Scope is an **exact path-prefix** on the absolute photo path: `/a/b` purges
/// photos in `/a/b` (and subfolders) but never sibling `/a/bc`. `~` is
/// expanded, the path is canonicalized when possible, and `%`/`_` in the
/// folder name are matched literally.
///
/// For each matched photo this removes relational data (`photo_albums`,
/// `photo_people`, `faces`, `background_jobs`), clears dangling
/// `cover_photo_id` references, deletes derived files (thumbnails and
/// segmentation masks), and removes vault artifacts (`<path>.prism_enc`,
/// `.thumb_enc` caches) for locked photos. Original media files are never
/// touched. Response: `{ status, folder, deleted_count }`.
pub async fn purge_folder(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<PurgeFolderRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    use crate::routes::photos::purge_photo_app_data;
    use std::path::PathBuf;

    let raw = payload.folder_path.trim();
    if raw.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "folder_path is required".to_string(),
        ));
    }

    // `~` expansion + best-effort canonicalization for stable prefix matching.
    let folder = if raw == "~" || raw.starts_with("~/") {
        if let Ok(home) = env::var("HOME") {
            PathBuf::from(home).join(raw.trim_start_matches("~").trim_start_matches('/'))
        } else {
            PathBuf::from(raw)
        }
    } else {
        PathBuf::from(raw)
    };
    let folder = folder.canonicalize().unwrap_or(folder);
    let folder_prefix = folder.to_string_lossy().to_string();

    // Exact-prefix candidates: the folder itself, or anything under it
    // (`{prefix}{SEPARATOR}%`). LIKE wildcards in the folder name are escaped
    // so sibling folders sharing a string prefix (`/a/bc` when purging `/a/b`)
    // are never matched.
    let escaped = folder_prefix
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let photos: Vec<(i64, String, Option<bool>)> = sqlx::query_as(&format!(
        "SELECT id, path, is_locked FROM photos WHERE path = ? OR path {} ? ESCAPE '\\'",
        crate::db::like()
    ))
    .bind(&folder_prefix)
    .bind(format!("{}{}%", escaped, std::path::MAIN_SEPARATOR))
    .fetch_all(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut deleted = 0usize;
    let mut failed = 0usize;
    for (photo_id, path, is_locked) in &photos {
        // Relational rows + derived thumbnails/masks, via the canonical purge.
        if let Err(e) =
            purge_photo_app_data(&state.db, &state.config.thumbnails_dir, *photo_id).await
        {
            tracing::warn!("purge-folder: failed to purge photo {}: {}", photo_id, e);
            failed += 1;
            continue;
        }

        // Vault artifacts the canonical purge doesn't know about.
        if *is_locked == Some(true) {
            let enc = PathBuf::from(format!("{}.prism_enc", path));
            if enc.exists() {
                let _ = tokio::fs::remove_file(&enc).await;
            }
        }

        deleted += 1;
    }

    if failed > 0 {
        return Ok(Json(json!({
            "status": "partial",
            "folder": folder_prefix,
            "deleted_count": deleted,
            "failed_count": failed
        })));
    }
    Ok(Json(json!({
        "status": "success",
        "folder": folder_prefix,
        "deleted_count": deleted
    })))
}

/// One `status` event: worker queue + watch-folder scan state, the shape the
/// frontend's sync store expects (`is_processing`, `queue_size`, ...).
async fn status_event(state: &AppState) -> Event {
    let mut is_processing = false;
    let mut queue_size: i64 = 0;
    if let Ok(rows) = sqlx::query_as::<_, (String, i64)>(
        "SELECT status, COUNT(*) FROM background_jobs GROUP BY status",
    )
    .fetch_all(&state.db)
    .await
    {
        for (status, count) in rows {
            match status.as_str() {
                "pending" | "processing" => {
                    queue_size += count;
                    if status == "processing" {
                        is_processing = true;
                    }
                }
                _ => {}
            }
        }
    }
    let watcher = crate::services::watcher::snapshot_status();
    let data = json!({
        "is_scanning": watcher.is_scanning,
        "total_files": watcher.total_imported,
        "processed_files": watcher.last_scan_imported,
        "progress": if watcher.is_scanning { 0 } else { 100 },
        "is_running": !state.worker.status_snapshot().paused,
        "is_processing": is_processing,
        "queue_size": queue_size,
    });
    Event::default().data(json!({ "type": "status", "data": data }).to_string())
}

/// sse_events - Server-sent events for the frontend event bus.
///
/// GET /api/v1/settings/events
///
/// Pushes a real `status` event every few seconds (the client applies it to
/// the sync store) and forwards bus events (`new_photo`, `photo_trashed`,
/// `photo_updated`, `job_completed`) as they are published.
pub async fn sse_events(
    State(state): State<Arc<AppState>>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let interval = tokio::time::interval(Duration::from_secs(2));
    let state = state.clone();
    let status_stream = IntervalStream::new(interval).then(move |_| {
        let state = state.clone();
        async move { status_event(&state).await }
    });

    // Lagged (queue overflowed) or closed bus: skip and keep streaming; the
    // client refetches on its own when it needs the missed events.
    let bus_stream =
        BroadcastStream::new(crate::services::event_bus::subscribe()).filter_map(|result| {
            match result {
                Ok(event) => Some(Event::default().data(event.to_json())),
                Err(_) => None,
            }
        });

    let merged = tokio_stream::StreamExt::merge(status_stream, bus_stream).map(Ok);

    Sse::new(merged).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(10))
            .text("keep-alive"),
    )
}

/// get_watcher_status - Current watch-folder indexer status for the settings
/// UI (scanning flag, totals, and the last scan's outcome).
///
/// GET /api/v1/settings/watcher-status
pub async fn get_watcher_status() -> Json<Value> {
    let snapshot = crate::services::watcher::snapshot_status();
    Json(serde_json::to_value(&snapshot).unwrap_or_default())
}

/// request_watcher_rescan - Queues an immediate manual rescan of watched
/// folders. Runs on the watcher's scan loop; returns immediately.
///
/// POST /api/v1/settings/watcher/rescan
pub async fn request_watcher_rescan() -> Json<Value> {
    crate::services::watcher::request_rescan();
    Json(json!({
        "status": "success",
        "message": "Rescan queued. Watched folders will be scanned now."
    }))
}

/// get_locked_folder_status - Retrieves get locked folder status.
pub async fn get_locked_folder_status(State(state): State<Arc<AppState>>) -> Json<Value> {
    let has_passcode: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM settings WHERE key = 'locked_folder_passcode_hash')",
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(false);

    let locked_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE is_locked = 1")
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);

    Json(json!({
        "is_configured": has_passcode,
        "has_passcode": has_passcode,
        "is_authenticated": false,
        "locked_count": locked_count
    }))
}

/// get_sync_settings - Retrieves get sync settings.
pub async fn get_sync_settings(State(state): State<Arc<AppState>>) -> Json<Value> {
    let stored: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'sync_enabled'")
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let is_enabled = stored.map(|v| v == "true").unwrap_or(true);

    Json(json!({
        "is_enabled": is_enabled,
        "sync_enabled": is_enabled
    }))
}

/// save_sync_settings - Performs save sync settings.
pub async fn save_sync_settings(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<Value>,
) -> Json<Value> {
    let is_enabled = payload
        .get("is_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let value_str = if is_enabled { "true" } else { "false" };

    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('sync_enabled', ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(value_str)
    .execute(&state.db)
    .await
    .ok();

    Json(json!({
        "status": "success",
        "is_enabled": is_enabled
    }))
}

/// GET /settings/telemetry — returns the current telemetry configuration.
pub async fn get_telemetry_settings() -> Json<Value> {
    Json(json!({
        "enabled": get_telemetry_enabled(),
        "sample_rate": get_telemetry_sample_rate(),
        "response_logging": get_telemetry_response_logging(),
    }))
}

/// POST /settings/telemetry — updates telemetry collection settings at runtime.
/// Supports updating `enabled` (global opt-out) and/or `sample_rate`.
#[derive(Deserialize)]
pub struct SaveTelemetrySettingsRequest {
    pub enabled: Option<bool>,
    pub sample_rate: Option<u64>,
    pub response_logging: Option<bool>,
}

/// save_telemetry_settings - Performs save telemetry settings.
pub async fn save_telemetry_settings(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SaveTelemetrySettingsRequest>,
) -> Json<Value> {
    if let Some(enabled) = payload.enabled {
        set_telemetry_enabled(enabled);
        let val = if enabled { "true" } else { "false" };
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('telemetry_enabled', ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(val)
        .execute(&state.db)
        .await
        .ok();
    }

    if let Some(rate) = payload.sample_rate {
        // Clamp to 0..=1000 to prevent abuse
        let clamped = rate.min(1000);
        set_telemetry_sample_rate(clamped);
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('telemetry_sample_rate', ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(clamped.to_string())
        .execute(&state.db)
        .await
        .ok();
    }

    if let Some(resp_logging) = payload.response_logging {
        set_telemetry_response_logging(resp_logging);
        let val = if resp_logging { "true" } else { "false" };
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('telemetry_response_logging', ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(val)
        .execute(&state.db)
        .await
        .ok();
    }

    Json(json!({
        "status": "success",
        "enabled": get_telemetry_enabled(),
        "sample_rate": get_telemetry_sample_rate(),
        "response_logging": get_telemetry_response_logging(),
    }))
}

/// GET /settings/onboarding — returns whether the first-run wizard has been completed.
///
/// The browser also keeps a localStorage flag, but a new browser or device has no
/// local flag: the server row is the source of truth shared across them.
pub async fn get_onboarding_settings(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, StatusCode> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT key, value FROM settings WHERE key LIKE 'onboarding_%'",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let value_of = |key: &str| -> Option<String> {
        rows.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .filter(|v| !v.is_empty())
    };

    let config = crate::services::app_config::load(&state.db).await;

    Ok(Json(json!({
        "completed": value_of("onboarding_completed").as_deref() == Some("true"),
        "storage_mode": value_of("onboarding_storage_mode"),
        "ai_profile": value_of("onboarding_ai_profile"),
        "preset": value_of("onboarding_preset"),
        "thumb_quality": config.thumb_quality,
    })))
}

/// POST /settings/onboarding — saves onboarding choices and applies them.
#[derive(Deserialize)]
pub struct OnboardingRequest {
    pub storage_mode: Option<String>,
    pub ai_profile: Option<String>,
    pub preset: Option<String>,
    pub thumb_quality: Option<String>,
    pub completed: Option<bool>,
}

/// save_onboarding_settings - Saves onboarding config (thumb_quality, etc.).
pub async fn save_onboarding_settings(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<OnboardingRequest>,
) -> Result<Json<Value>, StatusCode> {
    // Load current config
    let mut config = crate::services::app_config::load(&state.db).await;

    // Apply thumb_quality if provided
    if let Some(ref q) = payload.thumb_quality {
        let q_lower = q.trim().to_lowercase();
        if ["fast", "balanced", "quality"].contains(&q_lower.as_str()) {
            config.thumb_quality = q_lower;
        }
    }

    // Persist
    crate::services::app_config::save(&state.db, &config)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    // Mark onboarding as completed
    if payload.completed.unwrap_or(false) {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('onboarding_completed', 'true')
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind("true")
        .execute(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }

    // Store storage_mode, ai_profile, and preset for reference
    if let Some(ref mode) = payload.storage_mode {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('onboarding_storage_mode', ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(mode)
        .execute(&state.db)
        .await
        .ok();
    }
    if let Some(ref profile) = payload.ai_profile {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('onboarding_ai_profile', ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(profile)
        .execute(&state.db)
        .await
        .ok();
    }
    if let Some(ref p) = payload.preset {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('onboarding_preset', ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(p)
        .execute(&state.db)
        .await
        .ok();
    }

    // Note: thumb_quality takes effect on next request after reload.
    // For immediate effect, the app should reload config from DB.

    Ok(Json(json!({
        "status": "success",
        "thumb_quality": config.thumb_quality,
    })))
}

/// trigger_face_sync - Performs trigger face sync.
pub async fn trigger_face_sync(State(state): State<Arc<AppState>>) -> Json<Value> {
    let db = state.db.clone();

    tokio::spawn(async move {
        let photos: Vec<(i64, String)> =
            sqlx::query_as("SELECT id, path FROM photos WHERE is_trash = 0 LIMIT 100")
                .fetch_all(&db)
                .await
                .unwrap_or_default();

        for (_photo_id, path) in photos {
            let _ = crate::services::face_engine::scan_faces(&path).await;
        }
    });

    Json(json!({
        "status": "success",
        "message": "Face discovery scan initiated successfully."
    }))
}

// ── Locked folder sub-endpoints ────────────────────────────────────────────

#[derive(Deserialize)]
pub struct LockedFolderSetupRequest {
    pub passcode: String,
}

#[derive(Deserialize)]
pub struct LockedFolderVerifyRequest {
    pub passcode: String,
}

#[derive(Deserialize)]
pub struct LockSessionRequest {
    pub action: String,
}

use argon2::password_hash::{
    rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString,
};
use argon2::Argon2;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

const VAULT_MAX_FAILED_ATTEMPTS: usize = 5;
const VAULT_LOCKOUT_WINDOW: Duration = Duration::from_secs(15 * 60); // 15 minutes
const VAULT_COOLDOWN_DURATION: Duration = Duration::from_secs(15 * 60); // 15 minutes

pub struct VaultRateLimiter {
    failed_attempts: VecDeque<Instant>,
    lockout_until: Option<Instant>,
}

impl VaultRateLimiter {
    pub const fn new() -> Self {
        Self {
            failed_attempts: VecDeque::new(),
            lockout_until: None,
        }
    }

    pub fn check_lockout(&mut self) -> Result<(), Duration> {
        let now = Instant::now();
        if let Some(until) = self.lockout_until {
            if now < until {
                return Err(until - now);
            } else {
                self.lockout_until = None;
                self.failed_attempts.clear();
            }
        }
        Ok(())
    }

    pub fn record_failure(&mut self) {
        let now = Instant::now();
        while self
            .failed_attempts
            .front()
            .is_some_and(|t| now.duration_since(*t) > VAULT_LOCKOUT_WINDOW)
        {
            self.failed_attempts.pop_front();
        }
        self.failed_attempts.push_back(now);
        if self.failed_attempts.len() >= VAULT_MAX_FAILED_ATTEMPTS {
            self.lockout_until = Some(now + VAULT_COOLDOWN_DURATION);
        }
    }

    pub fn record_success(&mut self) {
        self.failed_attempts.clear();
        self.lockout_until = None;
    }

    pub fn reset(&mut self) {
        self.failed_attempts.clear();
        self.lockout_until = None;
    }
}

static VAULT_RATE_LIMITER: Mutex<VaultRateLimiter> = Mutex::new(VaultRateLimiter::new());

pub fn check_vault_lockout() -> Result<(), Duration> {
    VAULT_RATE_LIMITER
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .check_lockout()
}

pub fn record_vault_failure() {
    VAULT_RATE_LIMITER
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .record_failure();
}

pub fn record_vault_success() {
    VAULT_RATE_LIMITER
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .record_success();
}

pub fn reset_vault_rate_limiter() {
    VAULT_RATE_LIMITER
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .reset();
}

/// Settings key (in the general blob) for the vault idle timeout, in seconds.
pub const VAULT_IDLE_TIMEOUT_KEY: &str = "VAULT_IDLE_TIMEOUT_SECS";
/// Default idle timeout: 30 minutes. 0 disables it.
pub const DEFAULT_VAULT_IDLE_TIMEOUT_SECS: u64 = 30 * 60;

/// Reads `VAULT_IDLE_TIMEOUT_SECS` from the general settings blob.
pub async fn vault_idle_timeout_secs(state: &AppState) -> u64 {
    let stored: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'general_settings'")
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);
    stored
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get(VAULT_IDLE_TIMEOUT_KEY).and_then(|t| t.as_u64()))
        .unwrap_or(DEFAULT_VAULT_IDLE_TIMEOUT_SECS)
}

/// Master key for this request, honouring the idle timeout (locks on expiry).
pub fn vault_key_with_timeout(timeout_secs: u64) -> Option<[u8; 32]> {
    crate::services::vault_crypto::get_vault().get_key_with_timeout(timeout_secs)
}

/// POST /api/v1/settings/locked-folder/setup — Set up locked folder with passcode.
pub async fn setup_locked_folder(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<LockedFolderSetupRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if payload.passcode.len() < 4 {
        return Err((
            StatusCode::BAD_REQUEST,
            "Passcode must be at least 4 characters".to_string(),
        ));
    }

    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM settings WHERE key = 'locked_folder_passcode_hash')",
    )
    .fetch_one(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if exists {
        return Err((
            StatusCode::CONFLICT,
            "Locked folder already configured. Use change-passcode instead.".to_string(),
        ));
    }

    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    let hash = argon2
        .hash_password(payload.passcode.as_bytes(), &salt)
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Hashing failed: {}", e),
            )
        })?
        .to_string();

    sqlx::query("INSERT INTO settings (key, value) VALUES ('locked_folder_passcode_hash', ?)")
        .bind(&hash)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    reset_vault_rate_limiter();

    Ok(Json(
        json!({ "status": "success", "message": "Locked folder configured" }),
    ))
}

/// POST /api/v1/settings/locked-folder/verify — Verify locked folder passcode.
pub async fn verify_locked_folder(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<LockedFolderVerifyRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    // Check rate-limiting lockout
    if let Err(remaining) = check_vault_lockout() {
        let secs = remaining.as_secs().max(1);
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            format!(
                "Too many failed attempts. Vault is locked out. Try again in {} seconds.",
                secs
            ),
        ));
    }

    let stored_hash: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'locked_folder_passcode_hash'")
            .fetch_optional(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let Some(stored) = stored_hash else {
        return Ok(Json(json!({ "status": "success", "verified": false })));
    };

    let mut verified = false;
    let mut needs_migration = false;

    // Check if stored hash is in PHC Argon2id format
    if let Ok(parsed_hash) = PasswordHash::new(&stored) {
        verified = Argon2::default()
            .verify_password(payload.passcode.as_bytes(), &parsed_hash)
            .is_ok();
    } else {
        // Legacy unsalted SHA-256 backward compatibility
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(payload.passcode.as_bytes());
        let sha256_hex = format!("{:x}", hasher.finalize());

        if crate::routes::constant_time_eq_str(&sha256_hex, &stored) {
            verified = true;
            needs_migration = true;
        }
    }

    if verified {
        record_vault_success();

        // Transparent in-place migration to Argon2id
        if needs_migration {
            let salt = SaltString::generate(&mut OsRng);
            if let Ok(new_hash) =
                Argon2::default().hash_password(payload.passcode.as_bytes(), &salt)
            {
                let new_hash_str = new_hash.to_string();
                let _ = sqlx::query(
                    "UPDATE settings SET value = ? WHERE key = 'locked_folder_passcode_hash'",
                )
                .bind(&new_hash_str)
                .execute(&state.db)
                .await;
                tracing::info!("Transparently upgraded locked folder passcode to Argon2id");
            }
        }

        Ok(Json(json!({ "status": "success", "verified": true })))
    } else {
        record_vault_failure();
        Ok(Json(json!({ "status": "success", "verified": false })))
    }
}

/// POST /api/v1/settings/locked-folder/lock-session — Start/end lock session.
pub async fn lock_session(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<LockSessionRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    match payload.action.as_str() {
        "start" => {
            sqlx::query(&crate::db::insert_replace(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('locked_folder_session_active', '1')",
            ))
                .execute(&state.db).await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            Ok(Json(json!({ "status": "success", "session_active": true })))
        }
        "end" | "stop" => {
            sqlx::query(&crate::db::insert_replace(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('locked_folder_session_active', '0')",
            ))
                .execute(&state.db).await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            Ok(Json(
                json!({ "status": "success", "session_active": false }),
            ))
        }
        _ => Err((
            StatusCode::BAD_REQUEST,
            format!("Unknown action: {}", payload.action),
        )),
    }
}

// ── Security / API Key sub-endpoints ─────────────────────────────────────

#[derive(Deserialize)]
pub struct SecuritySettingsRequest {
    pub enabled: bool,
    pub api_key: Option<String>,
}

/// get_security_settings - Retrieves security settings with masked API key from encrypted vault.
pub async fn get_security_settings(State(state): State<Arc<AppState>>) -> Json<Value> {
    let enabled_setting: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'api_key_enabled'")
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let master_key = *state.vault_key.read();
    let current_key = crate::services::secrets::get_secret(&state.db, &master_key, "api_key")
        .await
        .or_else(|| state.config.api_key.clone());

    let is_enabled = enabled_setting.map(|v| v == "true").unwrap_or(false);

    let masked = current_key
        .as_ref()
        .map(|k| crate::services::secrets::mask(k));

    Json(json!({
        "enabled": is_enabled,
        "api_key_masked": masked,
        "has_key": current_key.is_some(),
        "vault_encrypted": true
    }))
}

/// reveal_api_key - Decrypts and returns the full current API key for local user inspection/clipboard.
pub async fn reveal_api_key(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let master_key = *state.vault_key.read();
    let key = crate::services::secrets::get_secret(&state.db, &master_key, "api_key")
        .await
        .or_else(|| state.config.api_key.clone())
        .ok_or_else(|| (StatusCode::NOT_FOUND, "No API key configured".to_string()))?;

    Ok(Json(json!({
        "api_key": key,
        "vault_encrypted": true
    })))
}

/// save_security_settings - Persists security settings with AES-256-GCM encryption at rest.
pub async fn save_security_settings(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SecuritySettingsRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let enabled_str = if payload.enabled { "true" } else { "false" };
    sqlx::query("INSERT INTO settings (key, value) VALUES ('api_key_enabled', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .bind(enabled_str)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if let Some(key) = payload.api_key {
        let trimmed = key.trim();
        if !trimmed.is_empty() {
            let master_key = *state.vault_key.read();
            crate::services::secrets::set_secret(&state.db, &master_key, "api_key", trimmed)
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            // Delete legacy plaintext key if any
            let _ = sqlx::query("DELETE FROM settings WHERE key = 'api_key_value'")
                .execute(&state.db)
                .await;
        }
    }

    crate::routes::invalidate_api_key_cache();
    Ok(Json(
        json!({ "status": "success", "enabled": payload.enabled, "vault_encrypted": true }),
    ))
}

/// generate_api_key - Generates a new cryptographically secure API key and stores it encrypted.
pub async fn generate_api_key(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let new_key = crate::services::secrets::generate_secure_api_key();
    let master_key = *state.vault_key.read();

    crate::services::secrets::set_secret(&state.db, &master_key, "api_key", &new_key)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    // Delete legacy plaintext key if any
    let _ = sqlx::query("DELETE FROM settings WHERE key = 'api_key_value'")
        .execute(&state.db)
        .await;

    sqlx::query("INSERT INTO settings (key, value) VALUES ('api_key_enabled', 'true') ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    crate::routes::invalidate_api_key_cache();
    Ok(Json(json!({
        "status": "success",
        "api_key": new_key,
        "enabled": true,
        "vault_encrypted": true
    })))
}

// ── Webhooks sub-endpoints ───────────────────────────────────────────────

use crate::services::webhooks::{Webhook, WebhookService};

#[derive(Deserialize)]
pub struct CreateWebhookRequest {
    pub url: String,
    pub events: Option<String>,
    pub secret: Option<String>,
    pub enabled: Option<bool>,
}

/// list_webhooks - Retrieves list webhooks.
pub async fn list_webhooks(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let webhooks: Vec<Webhook> = sqlx::query_as::<_, Webhook>(
        "SELECT id, url, events, secret, enabled, created_at FROM webhooks ORDER BY id DESC",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({ "webhooks": webhooks })))
}

/// create_webhook - Handles create webhook.
pub async fn create_webhook(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<CreateWebhookRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if payload.url.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Webhook URL cannot be empty".to_string(),
        ));
    }

    let events = payload.events.unwrap_or_else(|| "*".to_string());
    let enabled = payload.enabled.unwrap_or(true);

    let res =
        sqlx::query("INSERT INTO webhooks (url, events, secret, enabled) VALUES (?, ?, ?, ?)")
            .bind(payload.url.trim())
            .bind(events.trim())
            .bind(payload.secret)
            .bind(enabled)
            .execute(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let id = crate::db::last_insert_id(&res);

    Ok(Json(json!({
        "status": "success",
        "id": id,
        "url": payload.url,
        "events": events,
        "enabled": enabled
    })))
}

/// delete_webhook - Deletes delete webhook.
pub async fn delete_webhook(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Result<Json<Value>, (StatusCode, String)> {
    sqlx::query("DELETE FROM webhooks WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({ "status": "success", "id": id })))
}

/// test_webhooks - Performs test webhooks.
pub async fn test_webhooks(State(state): State<Arc<AppState>>) -> Json<Value> {
    WebhookService::dispatch_event(
        &state.db,
        "test.ping",
        json!({
            "message": "Prism webhook test ping event",
            "server": "rust-axum"
        }),
    )
    .await;

    Json(json!({
        "status": "success",
        "message": "Test event dispatched to all configured webhooks."
    }))
}

// ─── Embedding engine ─────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct ReembedRequest {
    /// Explicit opt-in: re-embedding discards every stored vector.
    #[serde(default)]
    pub confirm: bool,
}

async fn embedding_counts(db: &crate::db::DbPool) -> (i64, i64) {
    let embedded = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM photos WHERE embedding_blob IS NOT NULL",
    )
    .fetch_one(db)
    .await
    .unwrap_or(0);
    let queued = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM background_jobs \
         WHERE job_type = 'sequential_analysis' AND status IN ('pending', 'processing')",
    )
    .fetch_one(db)
    .await
    .unwrap_or(0);
    (embedded, queued)
}

/// GET /api/v1/settings/embedding
///
/// Reports which embedding engine is active and whether each engine's weights
/// are installed. The engine is chosen from what is on disk, so this is the
/// place to see why SigLIP 2 might be running instead of EmbeddingGemma 2.
pub async fn get_embedding_engine(State(state): State<Arc<AppState>>) -> Json<Value> {
    let (embedded, queued) = embedding_counts(&state.db).await;
    Json(json!({
        "engine": crate::services::embeddings::active_engine().as_str(),
        "embeddinggemma2_installed": crate::services::embedding_gemma2::is_installed(),
        "siglip2_installed": crate::services::siglip::is_installed(),
        "embedded_photos": embedded,
        "queued_jobs": queued,
    }))
}

/// POST /api/v1/settings/embedding/reindex
///
/// Drops every stored embedding (vectors from different engines are not
/// comparable), rebuilds the vector index, and re-queues analysis so the
/// active engine regenerates them. Requires `{"confirm": true}`.
pub async fn reembed_library(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ReembedRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if !payload.confirm {
        return Err((
            StatusCode::BAD_REQUEST,
            "Pass confirm=true: existing embeddings will be discarded and regenerated.".to_string(),
        ));
    }

    let engine = crate::services::embeddings::active_engine()
        .as_str()
        .to_string();

    // Clearing and re-queueing happen in one transaction: a crash cannot leave
    // photos without vectors and without a job to rebuild them.
    let mut tx = crate::db::begin_write(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let cleared =
        sqlx::query("UPDATE photos SET embedding_blob = NULL WHERE embedding_blob IS NOT NULL")
            .execute(&mut *tx)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let queued = sqlx::query(
        r#"
        INSERT INTO background_jobs (photo_id, job_type, status)
        SELECT p.id, 'sequential_analysis', 'pending'
        FROM photos p
        WHERE p.is_trash = 0
          AND p.is_locked = 0
          AND NOT EXISTS (
              SELECT 1 FROM background_jobs j
              WHERE j.photo_id = p.id
                AND j.job_type = 'sequential_analysis'
                AND j.status IN ('pending', 'processing')
          )
        "#,
    )
    .execute(&mut *tx)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    tx.commit()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    // Drop the persisted graph and rebuild the in-memory index from the now
    // empty column, otherwise stale vectors keep answering semantic search.
    crate::services::vector_index::clear_persisted_index(&state.config.models_dir);
    if let Some(index) = crate::services::vector_index::get_vector_index() {
        index.rebuild_from_db().await;
    }

    // Release both engines so the next job loads the active one cleanly.
    crate::services::embeddings::unload();

    Ok(Json(json!({
        "engine": engine,
        "cleared": cleared.rows_affected(),
        "queued": queued.rows_affected(),
    })))
}

// ---------------------------------------------------------------------------
// Per-user libraries
// ---------------------------------------------------------------------------

/// GET /api/v1/library/mode
///
/// `shared` (default) is one library for every account; `per_user` scopes
/// listing, search and single-photo access to the importer, with shared
/// (owner-less) photos visible to everyone.
pub async fn get_library_mode(State(state): State<Arc<AppState>>) -> Json<Value> {
    let mode = crate::services::library_scope::mode(&state.db).await;
    let owned_photos: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE owner_id IS NOT NULL")
            .fetch_one(&state.db)
            .await
            .unwrap_or(0);
    Json(json!({
        "mode": mode,
        "per_user": mode == crate::services::library_scope::MODE_PER_USER,
        "owned_photos": owned_photos,
    }))
}

#[derive(Deserialize)]
pub struct LibraryModeRequest {
    pub mode: String,
}

/// PUT /api/v1/library/mode — admin only: changing it changes who sees what.
pub async fn set_library_mode(
    State(state): State<Arc<AppState>>,
    crate::routes::auth::OptPrincipal(principal): crate::routes::auth::OptPrincipal,
    Json(payload): Json<LibraryModeRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if !principal.as_ref().is_some_and(|p| p.is_admin()) {
        return Err((StatusCode::FORBIDDEN, "admin_required".to_string()));
    }
    let mode = crate::services::library_scope::set_mode(&state.db, &payload.mode)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(json!({
        "mode": mode,
        "per_user": mode == crate::services::library_scope::MODE_PER_USER,
    })))
}
