/// LAN Sync endpoints — peer discovery, pairing, and photo sync between Prism instances.
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{Json, Response},
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use uuid::Uuid;

use crate::models::SyncPeer;
use crate::routes::photos::find_photo_by_id_or_uuid;
use crate::AppState;

/// Helper function to retrieve or create the persistent local peer ID in settings table.
pub async fn get_or_create_local_peer_id(db: &sqlx::SqlitePool) -> String {
    if let Ok(Some(peer_id)) =
        sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = 'local_peer_id'")
            .fetch_optional(db)
            .await
    {
        if !peer_id.trim().is_empty() {
            return peer_id;
        }
    }

    let new_peer_id = Uuid::new_v4().to_string();
    let _ = sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('local_peer_id', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(&new_peer_id)
    .execute(db)
    .await;

    new_peer_id
}

/// GET /api/v1/lan/discover — List all discovered Prism peers on the LAN.
pub async fn discover_peers(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let local_peer_id = get_or_create_local_peer_id(&state.db).await;

    let peers: Vec<SyncPeer> = sqlx::query_as::<_, SyncPeer>(
        "SELECT peer_id, hostname, device_type, paired_at, status FROM sync_peers",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    Ok(Json(json!({
        "peers": peers,
        "local_peer_id": local_peer_id
    })))
}

#[derive(Deserialize)]
pub struct PairWithPeerPayload {
    pub pin: Option<String>,
    pub hostname: Option<String>,
    pub device_type: Option<String>,
}

/// POST /api/v1/lan/peers/:peer_id/pair — Pair with a discovered Prism peer.
pub async fn pair_with_peer(
    State(state): State<Arc<AppState>>,
    Path(peer_id): Path<String>,
    payload: Option<Json<PairWithPeerPayload>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let payload_data = payload.map(|p| p.0);
    let pin = payload_data
        .as_ref()
        .and_then(|p| p.pin.clone())
        .unwrap_or_default();
    let hostname = payload_data
        .as_ref()
        .and_then(|p| p.hostname.clone())
        .unwrap_or_else(|| "Unknown".to_string());
    let device_type = payload_data
        .as_ref()
        .and_then(|p| p.device_type.clone())
        .unwrap_or_else(|| "desktop".to_string());

    // Validate PIN if set in local settings
    if let Ok(Some(expected_pin)) =
        sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = 'lan_sync_pin'")
            .fetch_optional(&state.db)
            .await
    {
        if !expected_pin.trim().is_empty()
            && !crate::routes::constant_time_eq_str(&pin, &expected_pin)
        {
            return Err((StatusCode::BAD_REQUEST, "Invalid pairing PIN".to_string()));
        }
    }

    sqlx::query(&format!(
        r#"
        INSERT INTO sync_peers (peer_id, hostname, device_type, paired_at, status)
        VALUES (?, ?, ?, {now}, 'paired')
        ON CONFLICT(peer_id) DO UPDATE SET
            hostname = excluded.hostname,
            device_type = excluded.device_type,
            paired_at = {now},
            status = 'paired'
        "#,
        now = crate::db::now()
    ))
    .bind(&peer_id)
    .bind(&hostname)
    .bind(&device_type)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "success": true,
        "peer_id": peer_id,
        "hostname": hostname,
        "status": "paired"
    })))
}

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct PairIncomingRequest {
    pub peer_id: String,
    pub hostname: String,
    #[serde(default)]
    pub pin: String,
    #[serde(default)]
    pub device_type: String,
}

/// POST /api/v1/lan/pair/request — Handle an incoming pairing request from another Prism instance.
pub async fn handle_pair_request(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<PairIncomingRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    // Validate PIN if set in settings
    if let Ok(Some(expected_pin)) =
        sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = 'lan_sync_pin'")
            .fetch_optional(&state.db)
            .await
    {
        if !expected_pin.trim().is_empty()
            && !crate::routes::constant_time_eq_str(&payload.pin, &expected_pin)
        {
            return Ok(Json(json!({
                "accepted": false,
                "error": "Invalid PIN",
                "peer_id": payload.peer_id,
                "hostname": payload.hostname
            })));
        }
    }

    let device_type = if payload.device_type.is_empty() {
        "desktop".to_string()
    } else {
        payload.device_type.clone()
    };

    sqlx::query(&format!(
        r#"
        INSERT INTO sync_peers (peer_id, hostname, device_type, paired_at, status)
        VALUES (?, ?, ?, {now}, 'paired')
        ON CONFLICT(peer_id) DO UPDATE SET
            hostname = excluded.hostname,
            device_type = excluded.device_type,
            paired_at = {now},
            status = 'paired'
        "#,
        now = crate::db::now()
    ))
    .bind(&payload.peer_id)
    .bind(&payload.hostname)
    .bind(&device_type)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "accepted": true,
        "peer_id": payload.peer_id,
        "hostname": payload.hostname,
        "status": "paired"
    })))
}

/// Payload for bidirectional desktop-to-desktop media sync.
#[derive(Deserialize, Default)]
pub struct PeerSyncPayload {
    pub peer_ip: Option<String>,
    pub peer_port: Option<u16>,
    pub photo_ids: Option<Vec<i64>>,
}

fn peer_base(payload: &PeerSyncPayload) -> Result<String, (StatusCode, String)> {
    let ip: std::net::IpAddr = payload
        .peer_ip
        .as_deref()
        .ok_or((StatusCode::BAD_REQUEST, "peer_ip is required".to_string()))?
        .parse()
        .map_err(|_| (StatusCode::BAD_REQUEST, "invalid peer_ip".to_string()))?;
    if !crate::services::lan_media_sync::is_lan_address(ip) {
        return Err((
            StatusCode::BAD_REQUEST,
            "peer_ip must be a private or loopback address".to_string(),
        ));
    }
    let port = payload.peer_port.unwrap_or(8269);
    Ok(format!("http://{ip}:{port}"))
}

async fn local_pin(state: &AppState) -> String {
    // Only send a PIN header if this machine has one configured; never echo
    // back an arbitrary PIN supplied by the caller.
    sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = 'lan_sync_pin'")
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// POST /api/v1/lan/peers/:peer_id/sync — Bidirectional media sync with a peer.
pub async fn initiate_sync(
    State(state): State<Arc<AppState>>,
    Path(peer_id): Path<String>,
    payload: Option<Json<PeerSyncPayload>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let payload = payload.map(|p| p.0).unwrap_or_default();
    let base = peer_base(&payload)?;
    let pin = local_pin(&state).await;
    let client = crate::services::lan_media_sync::http_client()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let manifest = crate::services::lan_media_sync::fetch_manifest(&client, &base, Some(&pin))
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    let mut pull = crate::services::lan_media_sync::pull_from_peer(
        &state,
        &client,
        &base,
        Some(&pin),
        payload.photo_ids.as_deref(),
    )
    .await;
    let push = crate::services::lan_media_sync::push_missing_to_peer(
        &state,
        &client,
        &base,
        Some(&pin),
        &manifest,
    )
    .await;
    pull.imported += push.imported;
    pull.pushed = push.pushed;
    pull.skipped += push.skipped;
    pull.errors.extend(push.errors);
    Ok(Json(json!({
        "success": pull.errors.is_empty(),
        "peer_id": peer_id,
        "status": "completed",
        "imported": pull.imported,
        "pushed": pull.pushed,
        "skipped": pull.skipped,
        "errors": pull.errors
    })))
}

/// GET /api/v1/lan/sync/status — Get current sync progress.
pub async fn sync_status(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let total_photos: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND is_locked = 0")
            .fetch_one(&state.db)
            .await
            .unwrap_or(0);

    Ok(Json(json!({
        "is_syncing": false,
        "progress": 1.0,
        "total_photos": total_photos,
        "synced_photos": total_photos
    })))
}

/// POST /api/v1/lan/peers/:peer_id/import — Pull missing media from a peer.
/// When `photo_ids` is omitted, every photo the peer has that we lack is pulled.
pub async fn import_from_peer(
    State(state): State<Arc<AppState>>,
    Path(peer_id): Path<String>,
    Json(payload): Json<PeerSyncPayload>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let base = peer_base(&payload)?;
    let pin = local_pin(&state).await;
    let client = crate::services::lan_media_sync::http_client()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let stats = crate::services::lan_media_sync::pull_from_peer(
        &state,
        &client,
        &base,
        Some(&pin),
        payload.photo_ids.as_deref(),
    )
    .await;
    Ok(Json(json!({
        "success": stats.errors.is_empty(),
        "peer_id": peer_id,
        "status": "completed",
        "imported": stats.imported,
        "skipped": stats.skipped,
        "errors": stats.errors
    })))
}

/// GET /api/v1/lan/manifest — Return a lightweight manifest of photos available for sync.
pub async fn get_manifest(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    #[derive(sqlx::FromRow)]
    struct ManifestItem {
        id: i64,
        uuid: Option<String>,
        hash: Option<String>,
        filename: String,
        mime_type: String,
        date_taken: Option<chrono::DateTime<chrono::Utc>>,
        date: Option<chrono::DateTime<chrono::Utc>>,
        upload_date: Option<chrono::DateTime<chrono::Utc>>,
        updated_at: Option<chrono::DateTime<chrono::Utc>>,
        is_favorite: bool,
        file_size: Option<i64>,
        content_sha256: Option<String>,
    }

    let items = sqlx::query_as::<_, ManifestItem>(
        r#"
        SELECT id, uuid, hash, filename, mime_type, date_taken, date, upload_date,
               updated_at, is_favorite, file_size, content_sha256
        FROM photos
        WHERE is_trash = 0 AND is_locked = 0
        ORDER BY id DESC
        "#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let json_items: Vec<Value> = items
        .into_iter()
        .map(|item| {
            // `date_taken` keeps its historical fallback chain; `updated_at`
            // prefers the real change stamp and falls back the same way only
            // for rows that predate the column.
            let date_taken = item
                .date_taken
                .or(item.date)
                .or(item.upload_date)
                .map(|d| d.to_rfc3339());
            let updated_at = item
                .updated_at
                .map(|d| d.to_rfc3339())
                .or_else(|| date_taken.clone());
            json!({
                "id": item.id,
                "uuid": item.uuid.unwrap_or_else(|| item.id.to_string()),
                "hash": item.hash.unwrap_or_default(),
                "filename": item.filename,
                "mime_type": item.mime_type,
                "date_taken": date_taken,
                "updated_at": updated_at,
                "is_favorite": item.is_favorite,
                "file_size": item.file_size.unwrap_or(0),
                "content_sha256": item.content_sha256
            })
        })
        .collect();

    let total = json_items.len();

    Ok(Json(json!({
        "photos": json_items,
        "total_count": total
    })))
}

/// GET /api/v1/lan/photos/:photo_id/metadata — Return full metadata for a photo (served to peers).
pub async fn get_photo_metadata(
    State(state): State<Arc<AppState>>,
    Path(photo_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &photo_id).await?;
    let photo_value = serde_json::to_value(photo)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(photo_value))
}

/// GET /api/v1/lan/photos/:photo_id/file — Serve a photo file to a peer.
pub async fn get_photo_file(
    State(state): State<Arc<AppState>>,
    Path(photo_id): Path<String>,
    headers: axum::http::HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    crate::routes::photos::get_photo_file(State(state), Path(photo_id), headers).await
}

/// GET /api/v1/lan/nearby — Return live nearby peers discovered via UDP beacon
/// and mDNS (`_prism._tcp.local.`), deduplicated by peer id and address.
pub async fn get_nearby_peers(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let beacon = state.lan_beacon.get_nearby_peers().await;
    let mdns = state
        .mdns
        .as_ref()
        .map(|service| service.nearby_peers())
        .unwrap_or_default();
    let peers = crate::services::mdns::merge_with_beacon(beacon, mdns);
    let local_ip = state.lan_beacon.get_local_ip();
    let local_peer_id = get_or_create_local_peer_id(&state.db).await;

    Ok(Json(json!({
        "peers": peers,
        "local_peer_id": local_peer_id,
        "local_ip": local_ip,
        "port": state.config.port
    })))
}

/// GET /api/v1/lan/network-info — Return local LAN IP and listening port
pub async fn get_network_info(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let local_ip = state.lan_beacon.get_local_ip();
    Ok(Json(json!({
        "local_ip": local_ip,
        "port": state.config.port
    })))
}

#[derive(Deserialize)]
pub struct PushToPeerRequest {
    pub peer_ip: String,
    pub peer_port: u16,
    pub photo_ids: Vec<i64>,
}

/// POST /api/v1/lan/push-to-peer — Push selected photos to a discovered peer via its upload endpoint
pub async fn push_to_peer(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<PushToPeerRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if payload.photo_ids.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "photo_ids cannot be empty".to_string(),
        ));
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if let Ok(ip) = payload.peer_ip.parse::<std::net::IpAddr>() {
        if !crate::services::lan_media_sync::is_lan_address(ip) {
            return Err((
                StatusCode::BAD_REQUEST,
                "peer_ip must be a private or loopback address".to_string(),
            ));
        }
    } else {
        return Err((StatusCode::BAD_REQUEST, "invalid peer_ip".to_string()));
    }
    let lan_pin = local_pin(&state).await;
    let target_url = format!(
        "http://{}:{}/api/v1/lan/receive",
        payload.peer_ip, payload.peer_port
    );
    let mut transferred = 0;
    let mut errors: Vec<String> = Vec::new();

    for id in &payload.photo_ids {
        let photo_res: Result<crate::models::Photo, _> =
            sqlx::query_as::<_, crate::models::Photo>("SELECT * FROM photos WHERE id = ?")
                .bind(id)
                .fetch_one(&state.db)
                .await;

        let photo = match photo_res {
            Ok(p) => p,
            Err(e) => {
                errors.push(format!("Photo {} not found: {}", id, e));
                continue;
            }
        };

        let file_path = match crate::routes::photos::resolve_photo_path(&photo.path) {
            Some(p) => p,
            None => {
                errors.push(format!("Photo {} file not found on disk", id));
                continue;
            }
        };

        let file_bytes = match tokio::fs::read(&file_path).await {
            Ok(b) => b,
            Err(e) => {
                errors.push(format!("Failed to read photo {}: {}", id, e));
                continue;
            }
        };

        let filename = std::path::Path::new(&file_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("photo.jpg")
            .to_string();

        let mime = mime_guess::from_path(&file_path)
            .first_or_octet_stream()
            .to_string();

        let sha = hex::encode(Sha256::digest(&file_bytes));
        let part = match reqwest::multipart::Part::bytes(file_bytes)
            .file_name(filename)
            .mime_str(&mime)
        {
            Ok(p) => p,
            Err(e) => {
                errors.push(format!("Multipart error for photo {}: {}", id, e));
                continue;
            }
        };

        let form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("content_sha256", sha);
        let mut request = client.post(&target_url).multipart(form);
        if !lan_pin.is_empty() {
            request = request.header("x-prism-lan-pin", &lan_pin);
        }

        match request.send().await {
            Ok(resp) => {
                if resp.status().is_success() {
                    transferred += 1;
                } else {
                    errors.push(format!(
                        "Peer returned status {} for photo {}",
                        resp.status(),
                        id
                    ));
                }
            }
            Err(e) => {
                errors.push(format!("Failed to transfer photo {}: {}", id, e));
            }
        }
    }

    Ok(Json(json!({
        "success": transferred > 0,
        "transferred_count": transferred,
        "total": payload.photo_ids.len(),
        "errors": errors
    })))
}
