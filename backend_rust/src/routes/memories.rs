//! Daily memory for the home screen and reminders.

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::services::memories;
use crate::services::library_scope::PhotoScope;
use crate::AppState;

#[derive(Deserialize)]
pub struct TodayQuery {
    /// The user's local date, `YYYY-MM-DD`. Defaults to the server's date.
    pub date: Option<String>,
}

/// GET /api/v1/memories/today — One memory for the day, or `{"memory": null}`.
pub async fn today(
    State(state): State<Arc<AppState>>,
    crate::routes::auth::OptPrincipal(principal): crate::routes::auth::OptPrincipal,
    Query(q): Query<TodayQuery>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let day = match q.date.as_deref() {
        Some(s) => chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                "date must be YYYY-MM-DD".to_string(),
            )
        })?,
        None => chrono::Local::now().date_naive(),
    };
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;
    let memory = memories::memory_for_scoped(&state.db, day, scope.owner_filter).await;
    Ok(Json(json!({ "date": day.to_string(), "memory": memory })))
}

#[derive(Deserialize)]
pub struct HideBody {
    pub key: String,
}

/// POST /api/v1/memories/hide — Never show this memory again.
pub async fn hide(
    State(state): State<Arc<AppState>>,
    Json(body): Json<HideBody>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let key = body.key.trim();
    if key.is_empty() || key.len() > 100 {
        return Err((StatusCode::BAD_REQUEST, "invalid key".to_string()));
    }
    memories::hide_memory(&state.db, key)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "hidden": key })))
}

/// GET /api/v1/memories/hidden — How many memories are hidden.
pub async fn hidden(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({ "count": memories::hidden_count(&state.db).await }))
}

/// POST /api/v1/memories/restore — Show every hidden memory again.
pub async fn restore(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let restored = memories::restore_hidden(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "restored": restored })))
}
