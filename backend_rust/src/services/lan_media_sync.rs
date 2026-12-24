//! Two-way media sync between Prism desktop/server instances on a LAN.
//!
//! Peers exchange a lightweight manifest (`GET /api/v1/lan/manifest`), pull
//! missing files from `/api/v1/lan/photos/:id/file`, and push files the other
//! side lacks to `/api/v1/lan/receive`. Content is deduplicated by SHA-256 in
//! `photos.content_sha256`, so repeated syncs are idempotent and never create
//! duplicate rows. Peer targets are restricted to private/loopback addresses
//! to keep the sync endpoint from being used as an SSRF primitive.

use axum::{extract::State, http::StatusCode, response::Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

use crate::AppState;

/// Only private or loopback addresses may be used as LAN sync targets.
pub fn is_lan_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local(),
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ManifestItem {
    pub id: i64,
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default)]
    pub date_taken: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub is_favorite: bool,
    #[serde(default)]
    pub file_size: i64,
    #[serde(default)]
    pub content_sha256: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ManifestResponse {
    #[serde(default)]
    pub photos: Vec<ManifestItem>,
}

#[derive(Debug, Default, Serialize)]
pub struct SyncStats {
    pub imported: usize,
    pub pushed: usize,
    pub skipped: usize,
    pub errors: Vec<String>,
}

pub fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())
}

pub fn headers(pin: Option<&str>) -> reqwest::header::HeaderMap {
    let mut map = reqwest::header::HeaderMap::new();
    if let Some(pin) = pin.filter(|p| !p.is_empty()) {
        if let Ok(value) = reqwest::header::HeaderValue::from_str(pin) {
            map.insert("x-prism-lan-pin", value);
        }
    }
    map
}

pub async fn fetch_manifest(
    client: &reqwest::Client,
    base: &str,
    pin: Option<&str>,
) -> Result<Vec<ManifestItem>, String> {
    let response = client
        .get(format!("{base}/api/v1/lan/manifest"))
        .headers(headers(pin))
        .send()
        .await
        .map_err(|e| format!("manifest request failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("manifest returned HTTP {}", response.status()));
    }
    let body: ManifestResponse = response
        .json()
        .await
        .map_err(|e| format!("invalid manifest JSON: {e}"))?;
    Ok(body.photos)
}

/// Safe sync filename derived from the peer's photo id and extension.
fn synced_filename(item: &ManifestItem, sha: &str) -> String {
    let ext = std::path::Path::new(&item.filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("jpg")
        .to_ascii_lowercase();
    let ext = if crate::services::importer::IMAGE_EXTS.contains(&ext.as_str())
        || crate::services::importer::VIDEO_EXTS.contains(&ext.as_str())
    {
        ext
    } else if item.mime_type.starts_with("video/") {
        "mp4".to_string()
    } else {
        "jpg".to_string()
    };
    format!(
        "sync_{}_{}.{}",
        &Uuid::new_v4().to_string()[..8],
        &sha[..sha.len().min(12)],
        ext
    )
}

#[derive(sqlx::FromRow)]
struct LocalPhoto {
    id: i64,
    filename: String,
    file_size: Option<i64>,
    content_sha256: Option<String>,
}

async fn local_photos(state: &AppState) -> Result<Vec<LocalPhoto>, String> {
    sqlx::query_as::<_, LocalPhoto>(
        "SELECT id, filename, file_size, content_sha256 FROM photos WHERE is_trash = 0",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| e.to_string())
}

/// Import a downloaded file into the local library and record its content hash.
async fn index_synced_file(
    state: &Arc<AppState>,
    path: &PathBuf,
    sha: &str,
    favorite: bool,
) -> Result<(), String> {
    let (photo, _new) = crate::services::importer::import_file(state, path).await?;
    sqlx::query("UPDATE photos SET content_sha256 = ?, hash = ? WHERE id = ?")
        .bind(sha)
        .bind(sha)
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| e.to_string())?;
    if favorite {
        let _ = sqlx::query("UPDATE photos SET is_favorite = 1 WHERE id = ?")
            .bind(photo.id)
            .execute(&state.db)
            .await;
    }
    Ok(())
}

/// Pull photos from a peer that are not already in the local library.
pub async fn pull_from_peer(
    state: &Arc<AppState>,
    client: &reqwest::Client,
    base: &str,
    pin: Option<&str>,
    only_ids: Option<&[i64]>,
) -> SyncStats {
    let mut stats = SyncStats::default();
    let manifest = match fetch_manifest(client, base, pin).await {
        Ok(m) => m,
        Err(e) => {
            stats.errors.push(e);
            return stats;
        }
    };
    let local = match local_photos(state).await {
        Ok(p) => p,
        Err(e) => {
            stats.errors.push(format!("local library query failed: {e}"));
            return stats;
        }
    };
    let known_sha: HashSet<String> = local
        .iter()
        .filter_map(|p| p.content_sha256.clone())
        .collect();
    let known_file: HashSet<(String, i64)> = local
        .iter()
        .map(|p| (p.filename.clone(), p.file_size.unwrap_or(0)))
        .collect();

    std::fs::create_dir_all(&state.config.upload_dir).ok();
    for item in manifest {
        if let Some(ids) = only_ids {
            if !ids.contains(&item.id) {
                continue;
            }
        }
        if let Some(sha) = item.content_sha256.as_deref() {
            if known_sha.contains(sha) {
                stats.skipped += 1;
                continue;
            }
        }
        if known_file.contains(&(item.filename.clone(), item.file_size)) {
            stats.skipped += 1;
            continue;
        }
        let response = match client
            .get(format!("{base}/api/v1/lan/photos/{}/file", item.id))
            .headers(headers(pin))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                stats
                    .errors
                    .push(format!("photo {} returned HTTP {}", item.id, r.status()));
                continue;
            }
            Err(e) => {
                stats.errors.push(format!("photo {} failed: {e}", item.id));
                continue;
            }
        };
        let bytes = match response.bytes().await {
            Ok(b) if !b.is_empty() => b,
            Ok(_) => {
                stats.errors.push(format!("photo {} was empty", item.id));
                continue;
            }
            Err(e) => {
                stats.errors.push(format!("photo {} body failed: {e}", item.id));
                continue;
            }
        };
        let sha = hex::encode(Sha256::digest(&bytes));
        if known_sha.contains(&sha) {
            stats.skipped += 1;
            continue;
        }
        let filename = synced_filename(&item, &sha);
        let target = state.config.upload_dir.join(&filename);
        if let Err(e) = tokio::fs::write(&target, &bytes).await {
            stats
                .errors
                .push(format!("failed to write photo {}: {e}", item.id));
            continue;
        }
        match index_synced_file(state, &target, &sha, item.is_favorite).await {
            Ok(()) => {
                stats.imported += 1;
                let _ = tokio::fs::remove_file(&target).await;
            }
            Err(e) => {
                stats.errors.push(format!("photo {} import failed: {e}", item.id));
                let _ = tokio::fs::remove_file(&target).await;
            }
        }
    }
    stats
}

/// Push local photos that a peer does not have to `{base}/api/v1/lan/receive`.
pub async fn push_missing_to_peer(
    state: &Arc<AppState>,
    client: &reqwest::Client,
    base: &str,
    pin: Option<&str>,
    peer_manifest: &[ManifestItem],
) -> SyncStats {
    let mut stats = SyncStats::default();
    let peer_files: HashSet<(String, i64)> = peer_manifest
        .iter()
        .map(|p| (p.filename.clone(), p.file_size))
        .collect();
    let local = match local_photos(state).await {
        Ok(p) => p,
        Err(e) => {
            stats.errors.push(format!("local library query failed: {e}"));
            return stats;
        }
    };

    for photo in local {
        if peer_files.contains(&(photo.filename.clone(), photo.file_size.unwrap_or(0))) {
            stats.skipped += 1;
            continue;
        }
        let row: Option<(String,)> =
            sqlx::query_as("SELECT path FROM photos WHERE id = ?")
                .bind(photo.id)
                .fetch_optional(&state.db)
                .await
                .ok()
                .flatten();
        let Some((path_str,)) = row else { continue };
        let Some(path) = crate::routes::photos::resolve_photo_path(&path_str) else {
            continue;
        };
        let bytes = match tokio::fs::read(&path).await {
            Ok(b) if !b.is_empty() => b,
            _ => continue,
        };
        let sha = hex::encode(Sha256::digest(&bytes));
        let part = match reqwest::multipart::Part::bytes(bytes)
            .file_name(photo.filename.clone())
            .mime_str(
                mime_guess::from_path(&photo.filename)
                    .first_or_octet_stream()
                    .as_ref(),
            ) {
            Ok(p) => p,
            Err(e) => {
                stats.errors.push(format!("photo {} part failed: {e}", photo.id));
                continue;
            }
        };
        let form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("content_sha256", sha);
        match client
            .post(format!("{base}/api/v1/lan/receive"))
            .headers(headers(pin))
            .multipart(form)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => stats.pushed += 1,
            Ok(r) => stats
                .errors
                .push(format!("photo {} push returned HTTP {}", photo.id, r.status())),
            Err(e) => stats.errors.push(format!("photo {} push failed: {e}", photo.id)),
        }
    }
    stats
}

/// POST /api/v1/lan/receive — multipart intake for a peer pushing media.
pub async fn receive_from_peer(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<Value>, (StatusCode, String)> {
    let content_type = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let boundary = multer::parse_boundary(content_type)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("invalid boundary: {e}")))?;
    let stream = futures::stream::once(futures::future::ready(
        Ok::<_, std::io::Error>(body),
    ));
    let mut mp = multer::Multipart::new(stream, boundary);
    let mut file_bytes: Option<axum::body::Bytes> = None;
    let mut filename: Option<String> = None;
    let mut declared_sha: Option<String> = None;

    while let Ok(Some(field)) = mp.next_field().await {
        match field.name() {
            Some("file") => {
                filename = field.file_name().map(|s| s.to_string());
                file_bytes = field.bytes().await.ok();
            }
            Some("content_sha256") => {
                declared_sha = field.text().await.ok().map(|s| s.trim().to_string());
            }
            _ => {}
        }
    }
    let bytes = file_bytes.ok_or((
        StatusCode::BAD_REQUEST,
        "missing 'file' field".to_string(),
    ))?;
    if bytes.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "empty file".to_string()));
    }
    let sha = hex::encode(Sha256::digest(&bytes));
    if let Some(declared) = declared_sha {
        if declared != sha {
            return Err((StatusCode::BAD_REQUEST, "content checksum mismatch".to_string()));
        }
    }
    let existing: Option<i64> =
        sqlx::query_scalar("SELECT id FROM photos WHERE content_sha256 = ?")
            .bind(&sha)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
    if existing.is_some() {
        return Ok(Json(json!({ "ok": true, "duplicate": true })));
    }

    let safe_stem = format!("sync_{}", &Uuid::new_v4().to_string()[..8]);
    let ext = std::path::Path::new(filename.as_deref().unwrap_or("photo.jpg"))
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("jpg")
        .to_ascii_lowercase();
    let ext = if crate::services::importer::IMAGE_EXTS.contains(&ext.as_str())
        || crate::services::importer::VIDEO_EXTS.contains(&ext.as_str())
    {
        ext
    } else {
        "jpg".to_string()
    };
    std::fs::create_dir_all(&state.config.upload_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let path = state.config.upload_dir.join(format!("{safe_stem}.{ext}"));
    tokio::fs::write(&path, &bytes)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    index_synced_file(&state, &path, &sha, false)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let _ = tokio::fs::remove_file(&path).await;
    Ok(Json(json!({ "ok": true, "duplicate": false, "content_sha256": sha })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_addresses_allow_private_and_block_public() {
        assert!(is_lan_address("192.168.1.42".parse().unwrap()));
        assert!(is_lan_address("10.0.0.5".parse().unwrap()));
        assert!(is_lan_address("172.16.0.1".parse().unwrap()));
        assert!(is_lan_address("127.0.0.1".parse().unwrap()));
        assert!(is_lan_address("fd00::1".parse().unwrap()));
        assert!(!is_lan_address("8.8.8.8".parse().unwrap()));
        assert!(!is_lan_address("169.254.169.254".parse().unwrap()));
    }

    #[test]
    fn synced_filename_uses_an_allowlisted_extension() {
        let item = ManifestItem {
            id: 1,
            uuid: "u".into(),
            hash: String::new(),
            filename: "photo.unknownext".into(),
            mime_type: "image/jpeg".into(),
            date_taken: None,
            updated_at: None,
            is_favorite: false,
            file_size: 10,
            content_sha256: None,
        };
        let name = synced_filename(&item, "abcdef1234567890");
        assert!(name.starts_with("sync_"));
        assert!(name.ends_with(".jpg"));
        assert!(name.contains("abcdef123456"));
    }
}
