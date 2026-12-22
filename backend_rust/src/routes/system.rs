use axum::{extract::State, response::Json};
use serde_json::{json, Value};

use std::sync::OnceLock;
use std::time::{Duration, Instant};
use std::sync::Arc;

use crate::models::{HealthStatus, PhotoStatsResponse};
use crate::services::{hardware, inference_slot, library_scope::PhotoScope};
use crate::AppState;

/// GET /api/v1/system/hardware
///
/// Reports the machine's AI capabilities (GPU/VRAM/RAM/backend) plus current
/// inference-slot occupancy so plugins can gate features that don't fit
/// (e.g. heavyweight generative models on a 4 GB VRAM laptop).
pub async fn get_hardware_profile(State(state): State<Arc<AppState>>) -> Json<Value> {
    let gpu_mode = state.config.gpu_mode.clone();
    let profile = tokio::task::spawn_blocking(move || hardware::detect(&gpu_mode))
        .await
        .unwrap_or_else(|_| hardware::detect("cpu"));

    Json(json!({
        "profile": profile,
        "inference_slot": inference_slot::status().await,
    }))
}

/// root - Performs root.
pub async fn root() -> Json<Value> {
    Json(json!({
        "name": "Prism Rust Backend API",
        "version": "0.1.0",
        "status": "online"
    }))
}

/// health_check - Performs health check.
pub async fn health_check(State(state): State<Arc<AppState>>) -> Json<HealthStatus> {
    let db_ok = sqlx::query("SELECT 1").execute(&state.db).await.is_ok();

    Json(HealthStatus {
        status: if db_ok { "ok" } else { "degraded" }.to_string(),
        service: "prism-backend-rust".to_string(),
        version: "0.1.0-rust".to_string(),
        database: if db_ok { "connected" } else { "disconnected" }.to_string(),
    })
}

/// Runs a single-number photo aggregate restricted to the caller's scope.
async fn scoped_photo_metric(state: &AppState, base_sql: &str, scope: &PhotoScope) -> i64 {
    let sql = if scope.is_filtered() {
        format!("{base_sql} AND (owner_id IS NULL OR owner_id = ?)")
    } else {
        base_sql.to_string()
    };
    let mut query = sqlx::query_scalar::<_, i64>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    query.fetch_one(&state.db).await.unwrap_or(0)
}

/// get_photo_stats - Retrieves get photo stats.
pub async fn get_photo_stats(
    State(state): State<Arc<AppState>>,
    crate::routes::auth::OptPrincipal(principal): crate::routes::auth::OptPrincipal,
) -> Json<PhotoStatsResponse> {
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;

    let total_photos = scoped_photo_metric(
        &state,
        "SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND file_type = 'image'",
        &scope,
    )
    .await;

    let total_videos = scoped_photo_metric(
        &state,
        "SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND file_type = 'video'",
        &scope,
    )
    .await;

    let favorites_count = scoped_photo_metric(
        &state,
        "SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND is_favorite = 1",
        &scope,
    )
    .await;

    let trash_count = scoped_photo_metric(
        &state,
        "SELECT COUNT(*) FROM photos WHERE is_trash = 1",
        &scope,
    )
    .await;

    let locked_count = scoped_photo_metric(
        &state,
        "SELECT COUNT(*) FROM photos WHERE is_locked = 1",
        &scope,
    )
    .await;

    let storage_used_bytes = scoped_photo_metric(
        &state,
        "SELECT COALESCE(SUM(file_size), 0) FROM photos WHERE is_trash = 0",
        &scope,
    )
    .await;

    Json(PhotoStatsResponse {
        total_photos,
        total_videos,
        favorites_count,
        trash_count,
        locked_count,
        storage_used_bytes,
    })
}

// ─── Update check ──────────────────────────────────────────────────────────

/// How long a successful or failed check is cached before the next explicit
/// request is allowed to hit GitHub again. This is a user-initiated check,
/// never a background poll — consistent with Prism's "contact external
/// registries only upon explicit user request" privacy stance (see
/// docs/SECURITY.md).
const UPDATE_CHECK_CACHE_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/VardhmanSurana/Prism/releases/latest";

static UPDATE_CHECK_CACHE: OnceLock<tokio::sync::Mutex<Option<(Instant, Value)>>> =
    OnceLock::new();

/// GET /api/v1/system/update-check
///
/// Explicit, user-triggered check against the GitHub Releases API for a
/// newer tagged Prism release than the one currently running. Never called
/// automatically/on a timer by the backend itself — the frontend/CLI call it
/// only when a user clicks "Check for updates" or runs `prism update`.
/// Results are cached in memory for `UPDATE_CHECK_CACHE_TTL` so repeated
/// clicks don't hammer GitHub's unauthenticated rate limit.
pub async fn check_for_updates() -> Json<Value> {
    let current_version = env!("CARGO_PKG_VERSION");
    let cache = UPDATE_CHECK_CACHE.get_or_init(|| tokio::sync::Mutex::new(None));

    {
        let guard = cache.lock().await;
        if let Some((checked_at, cached)) = guard.as_ref() {
            if checked_at.elapsed() < UPDATE_CHECK_CACHE_TTL {
                return Json(cached.clone());
            }
        }
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .user_agent(concat!("prism-backend-rust/", env!("CARGO_PKG_VERSION")))
        .build();

    let payload = match client {
        Err(e) => json!({
            "checked": false,
            "current_version": current_version,
            "error": format!("could not build HTTP client: {e}"),
        }),
        Ok(client) => match client.get(GITHUB_LATEST_RELEASE_URL).send().await {
            Ok(resp) if resp.status().is_success() => match resp.json::<Value>().await {
                Ok(body) => {
                    let latest_version = body
                        .get("tag_name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim_start_matches('v').to_string())
                        .unwrap_or_default();
                    let update_available =
                        !latest_version.is_empty() && latest_version != current_version;
                    json!({
                        "checked": true,
                        "current_version": current_version,
                        "latest_version": latest_version,
                        "update_available": update_available,
                        "release_url": body.get("html_url").and_then(|v| v.as_str()).unwrap_or(""),
                        "published_at": body.get("published_at").and_then(|v| v.as_str()).unwrap_or(""),
                        "release_notes": body.get("body").and_then(|v| v.as_str()).unwrap_or(""),
                    })
                }
                Err(e) => json!({
                    "checked": false,
                    "current_version": current_version,
                    "error": format!("could not parse GitHub response: {e}"),
                }),
            },
            Ok(resp) => json!({
                "checked": false,
                "current_version": current_version,
                "error": format!("GitHub responded with HTTP {}", resp.status()),
            }),
            Err(e) => json!({
                "checked": false,
                "current_version": current_version,
                "error": format!("request to GitHub failed: {e}"),
            }),
        },
    };

    let mut guard = cache.lock().await;
    *guard = Some((Instant::now(), payload.clone()));
    Json(payload)
}
