use axum::{extract::State, response::Json};
use serde_json::{json, Value};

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
