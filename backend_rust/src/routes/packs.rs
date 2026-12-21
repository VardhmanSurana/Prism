use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
    routing::{get, post},
    Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::AppState;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_packs))
        .route("/refresh", post(refresh_packs))
        .route("/verify/:id", post(verify_pack_model))
        .route("/acknowledge-license", post(acknowledge_license))
        .route("/:id/settings", get(get_pack_settings).put(set_pack_settings))
}

pub async fn list_packs(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let packs = state.pack_manager.get_packs_info().await;
    Ok(Json(json!({ "packs": packs })))
}

pub async fn refresh_packs(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    state.pack_manager.refresh().await;
    let pack_models = state.pack_manager.to_model_definitions().await;
    // Update model definitions in model manager if available
    let packs = state.pack_manager.get_packs_info().await;
    Ok(Json(json!({
        "status": "refreshed",
        "pack_count": packs.len(),
        "packs": packs,
        "models_registered": pack_models.len()
    })))
}

pub async fn verify_pack_model(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    match state.pack_manager.verify_model_file(&id).await {
        Ok((is_valid, message)) => Ok(Json(json!({
            "model_id": id,
            "is_valid": is_valid,
            "message": message
        }))),
        Err(e) => Err((StatusCode::BAD_REQUEST, e)),
    }
}

#[derive(Deserialize)]
pub struct AcknowledgeLicenseRequest {
    pub model_id: String,
    pub acknowledged: bool,
}

pub async fn acknowledge_license(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<AcknowledgeLicenseRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if payload.acknowledged {
        state.pack_manager.acknowledge_license(&payload.model_id);
        state
            .model_manager
            .acknowledge_license(&payload.model_id)
            .await;

        // Also persist acknowledgment in SQLite settings table so it survives restarts
        let key = format!("pack_ack_{}", payload.model_id);
        let _ = sqlx::query("INSERT INTO settings (key, value) VALUES (?, 'true') ON CONFLICT(key) DO UPDATE SET value = 'true'")
            .bind(&key)
            .execute(&state.db)
            .await;

        Ok(Json(json!({
            "status": "acknowledged",
            "model_id": payload.model_id
        })))
    } else {
        Ok(Json(json!({
            "status": "not_acknowledged",
            "model_id": payload.model_id
        })))
    }
}

/// The settings row key for one pack setting.
fn pack_setting_key(pack_id: &str, key: &str) -> String {
    format!("pack.{pack_id}.{key}")
}

/// GET /api/v1/packs/:id/settings
///
/// The pack's settings schema plus the current value of each, so a UI can
/// render the controls from the manifest instead of hard-coding them.
pub async fn get_pack_settings(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let Some(defs) = state.pack_manager.get_pack_settings(&id) else {
        return Err((StatusCode::NOT_FOUND, format!("No such pack: {id}")));
    };
    let mut settings = Vec::with_capacity(defs.len());
    for def in &defs {
        let stored: Option<String> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
                .bind(pack_setting_key(&id, &def.key))
                .fetch_optional(&state.db)
                .await
                .unwrap_or(None);
        let value = stored
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
            .or_else(|| def.default.clone());
        settings.push(json!({
            "key": def.key,
            "label": def.label,
            "description": def.description,
            "kind": def.kind,
            "default": def.default,
            "options": def.options,
            "min": def.min,
            "max": def.max,
            "value": value,
        }));
    }
    Ok(Json(json!({ "pack_id": id, "settings": settings })))
}

#[derive(Deserialize)]
pub struct SetPackSettingsRequest {
    /// Key -> value. Every key must exist in the manifest and every value must
    /// match its declared kind, or the whole write is refused.
    pub values: serde_json::Map<String, Value>,
}

/// PUT /api/v1/packs/:id/settings
///
/// Validates every value against the manifest's schema before storing any of
/// them, so a bad value cannot leave the pack half-configured.
pub async fn set_pack_settings(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<SetPackSettingsRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let Some(defs) = state.pack_manager.get_pack_settings(&id) else {
        return Err((StatusCode::NOT_FOUND, format!("No such pack: {id}")));
    };
    for (key, value) in &payload.values {
        let Some(def) = defs.iter().find(|d| &d.key == key) else {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("Pack '{id}' has no setting '{key}'"),
            ));
        };
        if !crate::services::packs::setting_value_is_valid(def, value) {
            return Err((
                StatusCode::BAD_REQUEST,
                format!(
                    "Setting '{key}' expects a {} value",
                    def.kind
                ),
            ));
        }
    }
    for (key, value) in &payload.values {
        let stored = serde_json::to_string(value).unwrap_or_else(|_| "null".to_string());
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?, ?) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(pack_setting_key(&id, key))
        .bind(&stored)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }
    Ok(Json(json!({
        "status": "saved",
        "pack_id": id,
        "updated": payload.values.len()
    })))
}
