//! HTTP surface for multi-master sync.
//!
//! The existing LAN endpoints stay as they are; these are the metadata plane
//! that makes sync multi-master instead of a one-way push:
//!
//! - `GET  /sync/changes?since=<seq>&limit=<n>`: the local change feed, one
//!   entry per field with its value and version vector.
//! - `POST /sync/changes`: apply a peer's feed. Records are merged per field
//!   (dominating version wins, concurrent versions keep the loser as a
//!   conflict), so both sides converge no matter who pulls first.
//! - `GET  /sync/conflicts` / `POST /sync/conflicts/resolve`: the conflict log.

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

use crate::services::sync::{self, version_vector::VersionVector};
use crate::AppState;

/// Wire form of one field record.
#[derive(Serialize, Deserialize)]
pub struct WireRecord {
    pub entity_kind: String,
    pub entity_id: String,
    pub field: String,
    pub value: String,
    #[serde(default)]
    pub clock: String,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub seq: i64,
}

impl From<sync::FieldRecord> for WireRecord {
    fn from(record: sync::FieldRecord) -> Self {
        Self {
            entity_kind: record.entity_kind,
            entity_id: record.entity_id,
            field: record.field,
            value: record.value,
            clock: record.clock.to_json(),
            deleted: record.deleted,
            origin: record.origin,
            seq: record.seq,
        }
    }
}

impl From<WireRecord> for sync::FieldRecord {
    fn from(wire: WireRecord) -> Self {
        Self {
            entity_kind: wire.entity_kind,
            entity_id: wire.entity_id,
            field: wire.field,
            value: wire.value,
            clock: VersionVector::parse(&wire.clock),
            deleted: wire.deleted,
            origin: wire.origin,
            seq: wire.seq,
        }
    }
}

#[derive(Deserialize)]
pub struct ChangesQuery {
    #[serde(default)]
    pub since: i64,
    pub limit: Option<i64>,
}

/// GET /api/v1/sync/changes?since=<seq>&limit=<n>
///
/// The feed is inclusive of nothing: only records with `seq > since`. Clients
/// store the highest returned `seq` as their next cursor. `has_more` tells a
/// client to pull again instead of waiting for the next interval.
pub async fn get_changes(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ChangesQuery>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let limit = query.limit.unwrap_or(500).clamp(1, 2000);
    // One extra row tells us whether more remain without a second count.
    let mut records = sync::changes_since(state.db.as_sqlite(), query.since, limit + 1)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let has_more = records.len() as i64 > limit;
    records.truncate(limit as usize);
    let next_cursor = records.iter().map(|r| r.seq).max().unwrap_or(query.since);
    let device_id = state.sync_device.id().to_string();
    let items: Vec<WireRecord> = records.into_iter().map(WireRecord::from).collect();
    Ok(Json(json!({
        "device_id": device_id,
        "records": items,
        "next_cursor": next_cursor,
        "has_more": has_more,
    })))
}

#[derive(Deserialize)]
pub struct PushChangesRequest {
    pub peer_id: Option<String>,
    pub records: Vec<WireRecord>,
}

/// POST /api/v1/sync/changes
///
/// Applies a peer's records. Idempotent: sending the same batch twice changes
/// nothing the second time, so a client may retry a failed push freely.
pub async fn push_changes(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<PushChangesRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let db = state.db.as_sqlite();
    let mut applied = 0u32;
    let mut ignored = 0u32;
    let mut conflicts = 0u32;
    let map = sync::entity_map(db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    for wire in payload.records {
        let record: sync::FieldRecord = wire.into();
        if record.entity_kind.is_empty() || record.entity_id.is_empty() || record.field.is_empty() {
            return Err((
                StatusCode::BAD_REQUEST,
                "records need entity_kind, entity_id and field".to_string(),
            ));
        }
        match sync::apply_remote(db, &record).await {
            Ok(outcome) => {
                match outcome {
                    sync::ApplyOutcome::Applied => applied += 1,
                    sync::ApplyOutcome::Ignored => ignored += 1,
                    sync::ApplyOutcome::Conflict => conflicts += 1,
                }
                // The merged value is the source of truth: mirror it into the
                // column the rest of the app reads.
                if outcome != sync::ApplyOutcome::Ignored {
                    if let Err(e) = sync::apply_to_library(db, &map, &record).await {
                        return Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
                    }
                }
            }
            Err(e) => return Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
        }
    }
    if applied + conflicts > 0 {
        crate::services::event_bus::publish_photo_updated(&json!({
            "sync": true,
            "from_peer": payload.peer_id,
            "applied": applied,
            "conflicts": conflicts,
        }));
    }
    Ok(Json(json!({
        "applied": applied,
        "ignored": ignored,
        "conflicts": conflicts,
    })))
}

/// GET /api/v1/sync/conflicts
pub async fn get_conflicts(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let rows = sync::list_conflicts(state.db.as_sqlite(), 200)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let db = state.db.as_sqlite();
    let mut conflicts = Vec::with_capacity(rows.len());
    for (
        entity_kind,
        entity_id,
        field,
        losing_value,
        losing_clock,
        losing_origin,
        winning_origin,
    ) in rows
    {
        // The surviving value, so the UI can show both sides of the choice.
        let current_value = sync::read_field(db, &entity_kind, &entity_id, &field)
            .await
            .ok()
            .flatten()
            .map(|r| r.value);
        conflicts.push(json!({
            "entity_kind": entity_kind,
            "entity_id": entity_id,
            "field": field,
            "current_value": current_value,
            "losing_value": losing_value,
            "losing_clock": VersionVector::parse(&losing_clock),
            "losing_origin": losing_origin,
            "winning_origin": winning_origin,
        }));
    }
    Ok(Json(json!({ "conflicts": conflicts })))
}

#[derive(Deserialize)]
pub struct ResolveConflictRequest {
    pub entity_kind: String,
    pub entity_id: String,
    pub field: String,
    /// True keeps the losing (peer's) value, false keeps the current one.
    #[serde(default)]
    pub keep_losing: bool,
}

/// POST /api/v1/sync/conflicts/resolve
pub async fn resolve_conflict(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ResolveConflictRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let resolved = sync::resolve_conflict(
        state.db.as_sqlite(),
        state.sync_device.id(),
        &payload.entity_kind,
        &payload.entity_id,
        &payload.field,
        payload.keep_losing,
    )
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if !resolved {
        return Err((StatusCode::NOT_FOUND, "No such conflict".to_string()));
    }
    // A resolution can change the surviving value: write it back to the
    // library column too, so the choice shows up without waiting for a pull.
    let db = state.db.as_sqlite();
    if let Ok(Some(record)) =
        sync::read_field(db, &payload.entity_kind, &payload.entity_id, &payload.field).await
    {
        if let Ok(map) = sync::entity_map(db).await {
            sync::apply_to_library(db, &map, &record)
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        }
    }
    Ok(Json(json!({ "resolved": true })))
}
