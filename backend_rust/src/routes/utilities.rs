use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use crate::models::Photo;
use crate::AppState;

#[derive(Deserialize)]
pub struct ListDirRequest {
    pub path: Option<String>,
    pub show_hidden: Option<bool>,
}

/// list_directory_contents - Retrieves list directory contents.
pub async fn list_directory_contents(
    Json(payload): Json<ListDirRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let show_hidden = payload.show_hidden.unwrap_or(false);
    let path_str = payload.path.unwrap_or_else(|| {
        env::var("HOME").unwrap_or_else(|_| "/".to_string())
    });

    let target_path = PathBuf::from(&path_str);
    if !target_path.exists() {
        return Err((StatusCode::NOT_FOUND, "Path not found".to_string()));
    }
    if !target_path.is_dir() {
        return Err((StatusCode::BAD_REQUEST, "Path is not a directory".to_string()));
    }

    let canonical = target_path.canonicalize().unwrap_or(target_path.clone());
    let mut folders = Vec::new();
    let mut files = Vec::new();

    if let Ok(entries) = fs::read_dir(&canonical) {
        for entry in entries.flatten() {
            let filename = entry.file_name().to_string_lossy().to_string();
            let is_hidden = filename.starts_with('.');
            if is_hidden && !show_hidden {
                continue;
            }

            let entry_path = entry.path();
            let modified_ms = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64);

            if entry_path.is_dir() {
                folders.push(json!({
                    "name": filename,
                    "path": entry_path.to_string_lossy(),
                    "is_hidden": is_hidden,
                    "modified_ms": modified_ms
                }));
            } else if entry_path.is_file() {
                let ext = entry_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();

                let is_image = matches!(
                    ext.as_str(),
                    "jpg" | "jpeg" | "png" | "webp" | "gif" | "heic" | "bmp" | "tiff" | "dng" | "arw" | "cr2" | "nef"
                );
                let is_video = matches!(
                    ext.as_str(),
                    "mp4" | "mov" | "m4v" | "avi" | "mkv" | "webm" | "3gp"
                );

                let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);

                files.push(json!({
                    "name": filename,
                    "path": entry_path.to_string_lossy(),
                    "is_hidden": is_hidden,
                    "size_bytes": size_bytes,
                    "modified_ms": modified_ms,
                    "is_image": is_image,
                    "is_video": is_video
                }));
            }
        }
    }

    folders.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
    });

    files.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
    });

    let parent_path = canonical
        .parent()
        .map(|p| p.to_string_lossy().to_string());

    Ok(Json(json!({
        "current_path": canonical.to_string_lossy(),
        "parent_path": parent_path,
        "folders": folders,
        "files": files,
        "is_root": parent_path.is_none()
    })))
}

/// get_browser_locations - Retrieves get browser locations.
pub async fn get_browser_locations(
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    let home = env::var("HOME").unwrap_or_else(|_| "/".to_string());
    let mut mounts = vec![
        json!({ "name": "Home", "path": home.clone() }),
        json!({ "name": "Pictures", "path": format!("{}/Pictures", home) }),
        json!({ "name": "Downloads", "path": format!("{}/Downloads", home) }),
        json!({ "name": "Documents", "path": format!("{}/Documents", home) }),
        json!({ "name": "Desktop", "path": format!("{}/Desktop", home) }),
        json!({ "name": "Root (/)", "path": "/" }),
    ];

    let rows = sqlx::query("SELECT id, name, provider, mount_path, enabled FROM external_locations WHERE enabled = 1")
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();

    let mut ext_locations = Vec::new();
    for row in rows {
        let id: i64 = row.get("id");
        let name: String = row.get("name");
        let provider: String = row.get("provider");
        let mount_path: String = row.get("mount_path");
        let enabled: bool = row.get("enabled");

        ext_locations.push(json!({
            "id": id,
            "name": name.clone(),
            "provider": provider,
            "mount_path": mount_path.clone(),
            "enabled": enabled
        }));

        if !mount_path.is_empty() && std::path::Path::new(&mount_path).exists() {
            mounts.push(json!({ "name": name, "path": mount_path }));
        }
    }

    Json(json!({
        "mounts": mounts,
        "external_locations": ext_locations,
        "providers": [
            { "id": "local_path", "label": "Local / Network Mount", "ready": true, "description": "Existing directory mounted on your operating system" },
            { "id": "smb", "label": "SMB / Samba Share", "ready": true, "description": "Network share mounted locally" }
        ],
        "home_path": home
    }))
}

/// is_removable_mount - Decides whether a disk should be offered as a removable volume.
///
/// `Disk::is_removable()` reads the kernel `RM` flag, which stays `0` for many USB
/// bridges and external SATA enclosures, so fall back to the convention that
/// hot-pluggable volumes are mounted under these roots.
fn is_removable_mount(disk: &sysinfo::Disk) -> bool {
    if disk.is_removable() {
        return true;
    }
    let mount_point = disk.mount_point().to_string_lossy();
    ["/media/", "/run/media/", "/mnt/", "/Volumes/"]
        .iter()
        .any(|root| mount_point.starts_with(root))
}

/// get_removable_devices - Lists mounted removable volumes and their capacity.
pub async fn get_removable_devices() -> Json<Value> {
    use std::collections::HashSet;
    use sysinfo::Disks;

    let disks = Disks::new_with_refreshed_list();
    let mut seen: HashSet<String> = HashSet::new();
    let mut devices: Vec<Value> = disks
        .list()
        .iter()
        .filter(|disk| is_removable_mount(disk))
        .filter_map(|disk| {
            let mount_point = disk.mount_point();
            let path = mount_point.to_string_lossy().to_string();
            if !seen.insert(path.clone()) {
                return None;
            }
            let device_name = disk.name().to_string_lossy().to_string();
            let label = mount_point
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .filter(|name| !name.is_empty())
                .unwrap_or(device_name);

            Some(json!({
                "id": path,
                "name": label,
                "path": path,
                "fstype": disk.file_system().to_string_lossy(),
                "total_bytes": disk.total_space(),
                "free_bytes": disk.available_space(),
                "removable": true
            }))
        })
        .collect();

    devices.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
    });

    Json(json!({ "devices": devices }))
}

/// list_external_locations_api - Retrieves list external locations api.
pub async fn list_external_locations_api(
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    let rows = sqlx::query("SELECT id, name, provider, mount_path, enabled FROM external_locations")
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();

    let locations: Vec<Value> = rows.into_iter().map(|row| {
        let id: i64 = row.get("id");
        let name: String = row.get("name");
        let provider: String = row.get("provider");
        let mount_path: String = row.get("mount_path");
        let enabled: bool = row.get("enabled");
        json!({
            "id": id,
            "name": name,
            "provider": provider,
            "mount_path": mount_path,
            "enabled": enabled
        })
    }).collect();

    Json(json!({
        "locations": locations,
        "providers": [
            { "id": "local_path", "label": "Local / Network Mount", "ready": true, "description": "Existing directory mounted on your operating system" },
            { "id": "smb", "label": "SMB / Samba Share", "ready": true, "description": "Network share mounted locally" }
        ]
    }))
}

/// get_duplicates - Retrieves get duplicates.
pub async fn get_duplicates(State(state): State<Arc<AppState>>) -> Json<Value> {
    let rows = sqlx::query(
        "SELECT hash FROM photos WHERE hash IS NOT NULL AND is_trash = 0 GROUP BY hash HAVING COUNT(*) > 1"
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut clusters = Vec::new();
    for row in rows {
        if let Ok(hash_val) = row.try_get::<String, _>("hash") {
            let photos = sqlx::query_as::<_, Photo>(
                "SELECT * FROM photos WHERE hash = ? AND is_trash = 0"
            )
            .bind(&hash_val)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();

            if photos.len() > 1 {
                clusters.push(json!({
                    "key": hash_val,
                    "photo_count": photos.len(),
                    "photos": photos
                }));
            }
        }
    }

    Json(json!(clusters))
}

/// get_blurry_photos - Retrieves get blurry photos.
pub async fn get_blurry_photos(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<Photo>>, (StatusCode, String)> {
    let photos = sqlx::query_as::<_, Photo>(
        "SELECT * FROM photos WHERE is_trash = 0 AND blur_score IS NOT NULL AND blur_score < 100.0 ORDER BY blur_score ASC LIMIT 50"
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(photos))
}

/// get_document_photos - Retrieves get document photos.
pub async fn get_document_photos(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<Photo>>, (StatusCode, String)> {
    let photos = sqlx::query_as::<_, Photo>(
        "SELECT * FROM photos WHERE is_trash = 0 AND content_type = 'document' ORDER BY date_taken DESC LIMIT 50"
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(photos))
}

pub fn dir_size_recursive(path: &std::path::Path) -> u64 {
    let mut total: u64 = 0;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total += dir_size_recursive(&p);
            } else if let Ok(meta) = entry.metadata() {
                total += meta.len();
            }
        }
    }
    total
}

/// get_diagnostics - Retrieves system diagnostics with live telemetry.
pub async fn get_diagnostics(State(state): State<Arc<AppState>>) -> Json<Value> {
    let db_path = state.config.database_url.trim_start_matches("sqlite://");
    let db_size = fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
    let wal_size = fs::metadata(format!("{}-wal", db_path)).map(|m| m.len()).unwrap_or(0);
    let total_db_size = db_size + wal_size;

    let thumb_size = dir_size_recursive(&state.config.thumbnails_dir);
    let models_size = dir_size_recursive(&state.config.models_dir);

    let total_photos: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE is_trash = 0")
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);

    let missing_photos: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND missing_since IS NOT NULL")
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);

    let external_locs: Vec<(String, Option<String>, bool)> = sqlx::query_as(
        "SELECT name, mount_path, enabled FROM external_locations"
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut active_mounts = Vec::new();
    for (name, mount_path, enabled) in external_locs {
        let is_available = mount_path.as_ref().map_or(false, |p| std::path::Path::new(p).exists());
        active_mounts.push(json!({
            "name": name,
            "path": mount_path,
            "enabled": enabled,
            "is_available": is_available
        }));
    }

    let worker_snapshot = state.worker.status_snapshot();
    let home = env::var("HOME").unwrap_or_else(|_| "/".to_string());

    Json(json!({
        "status": "healthy",
        "backend": "rust-axum",
        "platform": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        "database_path": db_path,
        "database_size_bytes": total_db_size,
        "thumbnail_cache_size_bytes": thumb_size,
        "models_dir_size_bytes": models_size,
        "total_active_photos": total_photos,
        "missing_photos_count": missing_photos,
        "sync_status": {
            "is_running": !worker_snapshot.paused,
            "is_processing": worker_snapshot.is_processing,
            "queue_size": worker_snapshot.total_photos.saturating_sub(worker_snapshot.completed),
            "processed_count": worker_snapshot.completed,
            "failed_count": worker_snapshot.failed
        },
        "active_mounts": active_mounts,
        "watched_folders": [format!("{}/Pictures", home)],
        "excluded_folders": [],
        "models_loaded": {
            "florence": state.config.models_dir.join("florence").exists() || state.config.models_dir.join("florence-2-base").exists(),
            "siglip": state.config.models_dir.join("siglip").exists() || state.config.models_dir.join("clip").exists()
        },
        "features_enabled": {
            "magic_eraser": true,
            "face": true,
            "clip": true,
            "rembg": true,
            "atomic_backup": true,
            "burst_culling": true
        }
    }))
}

/// get_logs - Retrieves get logs.
pub async fn get_logs() -> Json<Value> {
    Json(json!({
        "logs": "INFO [Prism Core Engine] Rust Backend active on port 8269\nINFO System monitoring operational."
    }))
}


/// get_background_jobs_status - Retrieves get background jobs status.
pub async fn get_background_jobs_status(
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    let s = state.worker.status_snapshot_with_scheduler(&state.scheduler);
    let sys = state.scheduler.get_system_state();

    // Query DB for total photos and per-stage completion counts
    let total_photos: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND is_locked = 0"
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    let clip_done: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND is_locked = 0 AND embedding IS NOT NULL AND embedding != ''"
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    let face_done: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT photo_id) FROM faces"
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    let vision_done: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND is_locked = 0 AND ai_summary IS NOT NULL AND ai_summary != ''"
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    let ocr_done: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND is_locked = 0 AND ocr_text IS NOT NULL AND ocr_text != ''"
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    let thumbnail_done: i64 = if let Ok(entries) = fs::read_dir(&state.config.thumbnails_dir) {
        let mut ids = std::collections::HashSet::new();
        for entry in entries.flatten() {
            if let Some(file_name) = entry.file_name().to_str() {
                if let Some(prefix) = file_name.split('_').next() {
                    if let Ok(id) = prefix.parse::<i64>() {
                        ids.insert(id);
                    }
                }
            }
        }
        (ids.len() as i64).min(total_photos)
    } else {
        0
    };

    let queue_counts = sqlx::query(
        "SELECT status, COUNT(*) as cnt FROM background_jobs GROUP BY status"
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut queue = json!({ "pending": 0, "processing": 0, "failed": 0, "completed": 0 });
    for row in &queue_counts {
        let status: String = row.get("status");
        let cnt: i64 = row.get("cnt");
        if let Some(slot) = queue.get_mut(&status) {
            *slot = json!(cnt);
        }
    }

    let t = total_photos.max(1) as f64;

    Json(json!({
        "total_photos": total_photos,
        "paused": s.paused,
        "is_processing": s.is_processing,
        "pause_reason": s.pause_reason,
        "paused_stages": s.paused_stages,
        "hardware": s.hardware,
        "thumbnail": {
            "processed": thumbnail_done,
            "total": total_photos,
            "progress": (thumbnail_done as f64 / t * 100.0).round() as i64,
            "is_processing": s.is_processing
        },
        "clip": {
            "processed": clip_done,
            "total": total_photos,
            "progress": (clip_done as f64 / t * 100.0).round() as i64,
            "is_processing": s.is_processing
        },
        "face": {
            "processed": face_done,
            "total": total_photos,
            "progress": (face_done as f64 / t * 100.0).round() as i64,
            "is_processing": s.is_processing
        },
        "gemma": {
            "processed": vision_done,
            "total": total_photos,
            "progress": (vision_done as f64 / t * 100.0).round() as i64,
            "is_processing": false
        },
        "ocr": {
            "processed": ocr_done,
            "total": total_photos,
            "progress": (ocr_done as f64 / t * 100.0).round() as i64,
            "is_processing": false
        },
        "queue": queue,
        "system": {
            "cpu_usage": sys.cpu_usage,
            "on_battery": sys.on_battery,
            "battery_percent": sys.battery_percent,
            "cpu_temp_c": sys.cpu_temp_c,
            "disk_free_bytes": sys.disk_free_bytes,
            "disk_free_gb": sys.disk_free_gb,
            "gpu_busy": sys.gpu_busy,
            "external_disconnected": sys.external_disconnected,
            "user_active": sys.user_active,
            "is_throttled": s.hardware.is_throttled
        }
    }))
}

#[derive(Deserialize)]
pub struct StageControlPayload {
    pub stage: String,
}

/// pause_stage - Pauses a specific background stage (e.g. embedding, face, ocr).
pub async fn pause_stage(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<StageControlPayload>,
) -> Json<Value> {
    state.worker.pause_stage(&payload.stage);
    Json(json!({
        "success": true,
        "paused_stage": payload.stage,
        "paused_stages": state.worker.get_paused_stages()
    }))
}

/// resume_stage - Resumes a paused background stage.
pub async fn resume_stage(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<StageControlPayload>,
) -> Json<Value> {
    state.worker.resume_stage(&payload.stage);
    state.worker.notify.notify_one();
    Json(json!({
        "success": true,
        "resumed_stage": payload.stage,
        "paused_stages": state.worker.get_paused_stages()
    }))
}

/// prioritize_album - Prioritizes background jobs for photos inside an album.
pub async fn prioritize_album(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(album_id): axum::extract::Path<i64>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let affected = crate::services::worker::prioritize_album(&state.db, album_id)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state.worker.notify.notify_one();
    Ok(Json(json!({
        "success": true,
        "album_id": album_id,
        "jobs_prioritized": affected
    })))
}

/// start_background_jobs - Performs start background jobs.
pub async fn start_background_jobs(
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    use std::sync::atomic::Ordering;
    state.worker.paused.store(false, Ordering::Relaxed);
    state.worker.notify.notify_one();
    Json(json!({ "status": "started", "paused": false }))
}

/// stop_background_jobs - Performs stop background jobs.
pub async fn stop_background_jobs(
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    use std::sync::atomic::Ordering;
    state.worker.paused.store(true, Ordering::Relaxed);
    Json(json!({ "status": "stopped", "paused": true }))
}

/// pause_background_jobs - Performs pause background jobs.
pub async fn pause_background_jobs(
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    use std::sync::atomic::Ordering;
    state.worker.paused.store(true, Ordering::Relaxed);
    Json(json!({ "status": "paused", "paused": true }))
}

/// resume_background_jobs - Performs resume background jobs.
pub async fn resume_background_jobs(
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    use std::sync::atomic::Ordering;
    state.worker.paused.store(false, Ordering::Relaxed);
    state.worker.notify.notify_one();
    Json(json!({ "status": "resumed", "paused": true }))
}

/// GET /api/v1/utilities/system-state — Current system resource snapshot.
pub async fn get_system_state(
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    let s = state.scheduler.get_system_state();
    Json(json!({
        "cpu_usage": s.cpu_usage,
        "on_battery": s.on_battery,
        "battery_percent": s.battery_percent,
        "gpu_busy": s.gpu_busy,
        "external_disconnected": s.external_disconnected,
        "user_active": s.user_active
    }))
}


// ── Utility endpoints (Python-only, TODO stubs) ────────────────────────────

fn compute_phash_distance(ha: &str, hb: &str) -> u32 {
    if ha.len() == hb.len() {
        if let (Ok(val_a), Ok(val_b)) = (u64::from_str_radix(ha, 16), u64::from_str_radix(hb, 16)) {
            (val_a ^ val_b).count_ones()
        } else {
            ha.bytes().zip(hb.bytes()).map(|(x, y)| (x ^ y).count_ones()).sum()
        }
    } else {
        u32::MAX
    }
}

#[derive(sqlx::FromRow)]
struct PhotoHashItem {
    id: i64,
    filename: String,
    path: String,
    phash: Option<String>,
}

/// GET /api/v1/utilities/visual-duplicates — Visual duplicate detection by perceptual hash.
pub async fn get_visual_duplicates(
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    let photos: Vec<PhotoHashItem> = sqlx::query_as::<_, PhotoHashItem>(
        "SELECT id, filename, path, phash FROM photos WHERE is_trash = 0 AND phash IS NOT NULL"
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut clusters: Vec<Value> = Vec::new();
    let mut visited: std::collections::HashSet<i64> = std::collections::HashSet::new();

    for (i, a) in photos.iter().enumerate() {
        if visited.contains(&a.id) {
            continue;
        }
        let Some(ref ha) = a.phash else { continue };

        let mut cluster = vec![json!({ "id": a.id, "filename": a.filename, "path": a.path })];

        for b in photos.iter().skip(i + 1) {
            if visited.contains(&b.id) {
                continue;
            }
            if let Some(ref hb) = b.phash {
                let dist = compute_phash_distance(ha, hb);
                if dist <= 5 {
                    cluster.push(json!({ "id": b.id, "filename": b.filename, "path": b.path, "distance": dist }));
                    visited.insert(b.id);
                }
            }
        }

        if cluster.len() > 1 {
            visited.insert(a.id);
            clusters.push(json!({ "photos": cluster }));
        }
    }

    Json(json!({ "clusters": clusters }))
}


/// POST /api/v1/utilities/backup/export — Export atomic backup via SQLite VACUUM INTO.
pub async fn export_backup(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let backups_dir = PathBuf::from("backups");
    fs::create_dir_all(&backups_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to create backups directory: {}", e)))?;

    let timestamp = chrono::Utc::now().format("%Y%m%d_%H%M%S").to_string();
    let filename = format!("prism_backup_{}.db", timestamp);
    let abs_backup_path = fs::canonicalize(&backups_dir)
        .unwrap_or_else(|_| env::current_dir().unwrap_or_default().join(&backups_dir))
        .join(&filename);

    let backup_path_str = abs_backup_path.to_string_lossy().replace('\'', "''");

    // Execute atomic SQLite VACUUM INTO
    sqlx::query(&format!("VACUUM INTO '{}'", backup_path_str))
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("SQLite VACUUM INTO failed: {}", e)))?;

    // PRAGMA quick_check to verify database integrity
    let integrity_check: String = sqlx::query_scalar("PRAGMA quick_check;")
        .fetch_one(&state.db)
        .await
        .unwrap_or_else(|_| "error".to_string());

    let size_bytes = fs::metadata(&abs_backup_path)
        .map(|m| m.len() as i64)
        .unwrap_or(0);

    // Record backup in library_backups table
    sqlx::query(
        "INSERT INTO library_backups (filename, path, size_bytes, integrity_status) VALUES (?, ?, ?, ?)"
    )
    .bind(&filename)
    .bind(&abs_backup_path.to_string_lossy().to_string())
    .bind(size_bytes)
    .bind(&integrity_check)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to record backup metadata: {}", e)))?;

    Ok(Json(json!({
        "status": "success",
        "filename": filename,
        "backup_path": abs_backup_path.to_string_lossy(),
        "size_bytes": size_bytes,
        "integrity_status": integrity_check,
    })))
}

#[derive(Deserialize)]
pub struct RestoreBackupRequest {
    pub filename: Option<String>,
    pub path: Option<String>,
}

fn find_latest_backup_file(backups_dir: &std::path::Path) -> Result<PathBuf, (StatusCode, String)> {
    if !backups_dir.exists() {
        return Err((StatusCode::NOT_FOUND, "No backups directory found".to_string()));
    }
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(backups_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() && p.extension().map_or(false, |ext| ext == "db") {
                if let Ok(meta) = p.metadata() {
                    let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    files.push((p, mtime));
                }
            }
        }
    }
    files.sort_by_key(|(_, mtime)| *mtime);
    files.last().map(|(p, _)| p.clone()).ok_or((StatusCode::NOT_FOUND, "No backup files found in backups directory".to_string()))
}

/// POST /api/v1/utilities/backup/restore — Restore backup.
pub async fn restore_backup(
    State(state): State<Arc<AppState>>,
    payload: Option<Json<RestoreBackupRequest>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let db_path_str = state.config.database_url.trim_start_matches("sqlite://");
    let db_path = PathBuf::from(db_path_str);

    let backups_dir = PathBuf::from("backups");
    let target_backup_file = if let Some(Json(req)) = payload {
        if let Some(ref path) = req.path {
            let p = PathBuf::from(path);
            if !p.exists() {
                return Err((StatusCode::NOT_FOUND, format!("Backup file not found at path: {}", path)));
            }
            p
        } else if let Some(ref filename) = req.filename {
            let p = backups_dir.join(filename);
            if !p.exists() {
                return Err((StatusCode::NOT_FOUND, format!("Backup file not found: {}", filename)));
            }
            p
        } else {
            find_latest_backup_file(&backups_dir)?
        }
    } else {
        find_latest_backup_file(&backups_dir)?
    };

    let meta = fs::metadata(&target_backup_file)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Cannot read backup metadata: {}", e)))?;
    if meta.len() == 0 {
        return Err((StatusCode::BAD_REQUEST, "Backup file is empty".to_string()));
    }

    // Clean up any existing WAL / SHM files to prevent corruption upon restore
    let wal_path = PathBuf::from(format!("{}-wal", db_path_str));
    let shm_path = PathBuf::from(format!("{}-shm", db_path_str));
    let _ = fs::remove_file(&wal_path);
    let _ = fs::remove_file(&shm_path);

    // Overwrite the DB file
    fs::copy(&target_backup_file, &db_path)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to restore backup: {}", e)))?;

    Ok(Json(json!({
        "status": "success",
        "restored_from": target_backup_file.to_string_lossy(),
        "message": "Database restored successfully. Please restart the application if connections are cached.",
    })))
}

/// GET /api/v1/utilities/backup/list — List all backups.
pub async fn list_backups(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<crate::models::LibraryBackup>>, (StatusCode, String)> {
    let backups = sqlx::query_as::<_, crate::models::LibraryBackup>(
        "SELECT id, filename, path, size_bytes, integrity_status, created_at FROM library_backups ORDER BY id DESC"
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(backups))
}

#[derive(serde::Deserialize)]
pub struct ExternalLocationCreate {
    pub name: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub mount_path: Option<String>,
    #[serde(default)]
    pub enabled: bool,
}

/// POST /api/v1/utilities/external-locations — Create external location.
pub async fn create_external_location(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ExternalLocationCreate>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let mount = payload.mount_path.unwrap_or_default();

    if payload.provider == "local_path" || payload.provider == "smb" {
        if mount.trim().is_empty() {
            return Err((StatusCode::BAD_REQUEST, Json(json!({"detail": "Mount path is required"}))));
        }
        if !std::path::Path::new(&mount).exists() {
            return Err((StatusCode::BAD_REQUEST, Json(json!({"detail": format!("Mount path '{}' does not exist on this system", mount)}))));
        }
    }

    let result = sqlx::query(
        "INSERT INTO external_locations (name, provider, mount_path, enabled) VALUES (?, ?, ?, ?)"
    )
    .bind(&payload.name)
    .bind(&payload.provider)
    .bind(&mount)
    .bind(payload.enabled)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"detail": format!("Database error: {}", e)}))))?;

    let id = result.last_insert_rowid();

    Ok(Json(json!({
        "status": "success",
        "id": id,
        "name": payload.name,
        "provider": payload.provider,
        "mount_path": mount,
        "enabled": payload.enabled,
    })))
}

/// PATCH /api/v1/utilities/external-locations/:loc_id — Update external location.
pub async fn update_external_location(
    State(state): State<Arc<AppState>>,
    Path(loc_id): Path<i64>,
    Json(payload): Json<ExternalLocationCreate>,
) -> Result<Json<Value>, (StatusCode, String)> {
    sqlx::query(
        "UPDATE external_locations SET name = ?, provider = ?, mount_path = ?, enabled = ? WHERE id = ?"
    )
    .bind(&payload.name)
    .bind(&payload.provider)
    .bind(&payload.mount_path.unwrap_or_default())
    .bind(payload.enabled)
    .bind(loc_id)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({ "status": "success", "id": loc_id })))
}

/// DELETE /api/v1/utilities/external-locations/:loc_id — Delete external location.
pub async fn delete_external_location(
    State(state): State<Arc<AppState>>,
    Path(loc_id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, String)> {
    sqlx::query("DELETE FROM external_locations WHERE id = ?")
        .bind(loc_id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({ "status": "success", "id": loc_id })))
}

#[derive(serde::Deserialize)]
pub struct BatchRenameRequest {
    pub paths: Vec<String>,
    pub pattern: String,
    #[serde(default)]
    pub start_index: i32,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default = "default_preserve_ext")]
    pub preserve_extension: bool,
}

/// default_preserve_ext - Performs default preserve ext.
fn default_preserve_ext() -> bool { true }

/// POST /api/v1/utilities/batch-rename — Pattern-based batch file rename.
pub async fn batch_rename_files(
    Json(payload): Json<BatchRenameRequest>,
) -> Json<Value> {
    let mut renamed = 0;
    let mut skipped = 0;
    let mut failed = 0;
    let mut results = Vec::new();

    for (i, path) in payload.paths.iter().enumerate() {
        let src = std::path::Path::new(path);
        if !src.exists() {
            skipped += 1;
            continue;
        }

        let ext = if payload.preserve_extension {
            src.extension().and_then(|e| e.to_string_lossy().to_string().into()).unwrap_or_default()
        } else {
            String::new()
        };

        let name = payload.pattern
            .replace("{n}", &format!("{}", payload.start_index + i as i32))
            .replace("{name}", src.file_stem().and_then(|s| s.to_str()).unwrap_or(""))
            .replace("{ext}", &ext);

        let new_path = src.parent().unwrap_or(src).join(&name);
        if new_path.exists() {
            skipped += 1;
            results.push(json!({ "from": path, "status": "skipped", "reason": "target exists" }));
            continue;
        }

        if payload.dry_run {
            results.push(json!({ "from": path, "to": new_path.to_string_lossy(), "status": "preview" }));
        } else {
            match std::fs::rename(src, &new_path) {
                Ok(_) => { renamed += 1; results.push(json!({ "from": path, "to": new_path.to_string_lossy(), "status": "renamed" })); }
                Err(e) => { failed += 1; results.push(json!({ "from": path, "status": "failed", "error": e.to_string() })); }
            }
        }
    }

    Json(json!({
        "dry_run": payload.dry_run,
        "renamed": renamed,
        "skipped": skipped,
        "failed": failed,
        "results": results,
    }))
}

#[derive(serde::Deserialize)]
pub struct OpenInExplorerRequest {
    pub path: String,
}

/// POST /api/v1/utilities/open-in-os-explorer — Open a path in the host OS file explorer.
pub async fn open_in_os_explorer(
    Json(payload): Json<OpenInExplorerRequest>,
) -> Json<Value> {
    let path = std::path::Path::new(&payload.path);
    let target = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };

    let result = std::process::Command::new(if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    })
    .arg(target)
    .output();

    match result {
        Ok(_) => Json(json!({ "status": "success", "path": payload.path })),
        Err(e) => Json(json!({ "status": "error", "path": payload.path, "error": e.to_string() })),
    }
}

// ── New stubs for Python-parity endpoints ──────────────────────────────────

/// GET /api/v1/utilities/search/fused — Multi-strategy fused search.
fn extract_search_snippet(text: &str, term: &str) -> String {
    let lower = text.to_lowercase();
    let term_lower = term.to_lowercase();
    if let Some(idx) = lower.find(&term_lower) {
        let start = idx.saturating_sub(25);
        let end = (idx + term.len() + 25).min(text.len());
        let prefix = if start > 0 { "..." } else { "" };
        let suffix = if end < text.len() { "..." } else { "" };
        format!("{}{}{}", prefix, text[start..end].trim(), suffix)
    } else {
        text.chars().take(60).collect()
    }
}

/// GET /api/v1/utilities/search/fused — Multi-strategy fused search with match explanations and negative keyword filtering.
pub async fn fused_search(
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    let raw_query = params.get("q").map(|s| s.as_str()).unwrap_or("").trim();
    let limit: usize = params.get("limit")
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);

    if raw_query.is_empty() {
        let results = sqlx::query_as::<_, (i64, String, String, String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>)>(
            "SELECT id, uuid, filename, path, date_taken, city, state, country, caption, ai_summary
             FROM photos WHERE is_trash = 0 AND is_locked = 0 ORDER BY date_taken DESC LIMIT ?"
        )
        .bind(limit as i64)
        .fetch_all(&state.db)
        .await
        .map(|rows| rows.into_iter().map(|(id, uuid, filename, path, date_taken, city, state_val, country, caption, ai_summary)| {
            json!({
                "id": id, "uuid": uuid, "filename": filename, "path": path,
                "date_taken": date_taken, "city": city, "state": state_val,
                "country": country, "caption": caption, "ai_summary": ai_summary,
                "match_reasons": []
            })
        }).collect::<Vec<_>>())
        .unwrap_or_default();

        return Json(json!({ "results": results, "total": results.len() }));
    }

    // Parse query terms into positive and negative exclusion filters
    let all_tokens: Vec<&str> = raw_query.split_whitespace().collect();
    let mut positive_terms: Vec<&str> = Vec::new();
    let mut negative_terms: Vec<String> = Vec::new();

    for token in all_tokens {
        if let Some(neg) = token.strip_prefix('-') {
            if !neg.is_empty() {
                negative_terms.push(neg.to_lowercase());
            }
        } else {
            positive_terms.push(token);
        }
    }

    let positive_query = positive_terms.join(" ");

    // Helper: checks if a photo text matches any negative keyword
    let matches_negative = |caption: &str, ai_summary: &str, auto_tags: &str, ocr_text: &str, filename: &str| -> bool {
        for neg in &negative_terms {
            if caption.to_lowercase().contains(neg)
                || ai_summary.to_lowercase().contains(neg)
                || auto_tags.to_lowercase().contains(neg)
                || ocr_text.to_lowercase().contains(neg)
                || filename.to_lowercase().contains(neg)
            {
                return true;
            }
        }
        false
    };

    let search_tools = crate::services::agent_search::SearchTools::new(
        state.db.clone(),
        crate::services::siglip::get_engine().ok(),
        crate::services::vector_index::get_vector_index(),
    );

    let mut results = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    // 1. Semantic search if positive query exists
    if !positive_query.is_empty() {
        let scored_matches = search_tools.semantic_search_with_scores(&positive_query, limit, false).await;

        for (id, score) in scored_matches {
            if let Ok(row) = sqlx::query_as::<_, (i64, String, String, String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>)>(
                "SELECT id, uuid, filename, path, date_taken, city, state, country, caption, ai_summary, auto_tags, ocr_text
                 FROM photos WHERE id = ? AND is_trash = 0 AND is_locked = 0"
            )
            .bind(id)
            .fetch_one(&state.db)
            .await {
                let caption_str = row.8.as_deref().unwrap_or("");
                let summary_str = row.9.as_deref().unwrap_or("");
                let tags_str = row.10.as_deref().unwrap_or("");
                let ocr_str = row.11.as_deref().unwrap_or("");

                // Negative keyword exclusion check
                if matches_negative(caption_str, summary_str, tags_str, ocr_str, &row.2) {
                    continue;
                }

                let mut match_reasons = Vec::new();
                match_reasons.push(json!({
                    "type": "semantic",
                    "label": format!("Matched concept: {}", positive_query),
                    "score": ((score * 100.0).round() / 100.0)
                }));

                for term in &positive_terms {
                    if !ocr_str.is_empty() && ocr_str.to_lowercase().contains(&term.to_lowercase()) {
                        match_reasons.push(json!({
                            "type": "ocr",
                            "label": "Matched text in image",
                            "snippet": extract_search_snippet(ocr_str, term)
                        }));
                        break;
                    }
                }

                seen_ids.insert(row.0);
                results.push(json!({
                    "id": row.0, "uuid": row.1, "filename": row.2, "path": row.3,
                    "date_taken": row.4, "city": row.5, "state": row.6,
                    "country": row.7, "caption": row.8, "ai_summary": row.9,
                    "match_reasons": match_reasons
                }));
            }
        }
    }

    // 2. Keyword fallback / supplement
    if results.len() < limit && !positive_terms.is_empty() {
        type FullPhotoRow = (i64, String, String, String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>);
        let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT id, uuid, filename, path, date_taken, city, state, country, caption, ai_summary, auto_tags, ocr_text \
             FROM photos WHERE is_trash = 0 AND is_locked = 0"
        );

        qb.push(" AND (");
        let mut first_term = true;
        for t in &positive_terms {
            if !first_term {
                qb.push(" OR ");
            }
            first_term = false;
            let escaped = format!("%{}%", t.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            qb.push("(ai_summary LIKE ")
              .push_bind(escaped.clone())
              .push(" ESCAPE '\\' OR caption LIKE ")
              .push_bind(escaped.clone())
              .push(" ESCAPE '\\' OR auto_tags LIKE ")
              .push_bind(escaped.clone())
              .push(" ESCAPE '\\' OR ocr_text LIKE ")
              .push_bind(escaped.clone())
              .push(" ESCAPE '\\' OR filename LIKE ")
              .push_bind(escaped)
              .push(" ESCAPE '\\')");
        }
        qb.push(")");

        if !seen_ids.is_empty() {
            qb.push(" AND id NOT IN (");
            let mut sep = qb.separated(", ");
            for id in &seen_ids {
                sep.push_bind(*id);
            }
            qb.push(")");
        }

        qb.push(" ORDER BY date_taken DESC LIMIT ");
        qb.push_bind((limit - results.len()) as i64);

        if let Ok(text_rows) = qb.build_query_as::<FullPhotoRow>().fetch_all(&state.db).await {
            for row in text_rows {
                let caption_str = row.8.as_deref().unwrap_or("");
                let summary_str = row.9.as_deref().unwrap_or("");
                let tags_str = row.10.as_deref().unwrap_or("");
                let ocr_str = row.11.as_deref().unwrap_or("");

                if matches_negative(caption_str, summary_str, tags_str, ocr_str, &row.2) {
                    continue;
                }

                let mut match_reasons = Vec::new();
                for term in &positive_terms {
                    if !ocr_str.is_empty() && ocr_str.to_lowercase().contains(&term.to_lowercase()) {
                        match_reasons.push(json!({
                            "type": "ocr",
                            "label": "Matched text in image",
                            "snippet": extract_search_snippet(ocr_str, term)
                        }));
                        break;
                    }
                    if !summary_str.is_empty() && summary_str.to_lowercase().contains(&term.to_lowercase()) {
                        match_reasons.push(json!({
                            "type": "text",
                            "label": "Matched visual summary",
                            "snippet": extract_search_snippet(summary_str, term)
                        }));
                        break;
                    }
                    if !caption_str.is_empty() && caption_str.to_lowercase().contains(&term.to_lowercase()) {
                        match_reasons.push(json!({
                            "type": "text",
                            "label": "Matched caption",
                            "snippet": extract_search_snippet(caption_str, term)
                        }));
                        break;
                    }
                    if !tags_str.is_empty() && tags_str.to_lowercase().contains(&term.to_lowercase()) {
                        match_reasons.push(json!({
                            "type": "tag",
                            "label": format!("Matched tag: {}", term)
                        }));
                        break;
                    }
                }

                if match_reasons.is_empty() {
                    match_reasons.push(json!({
                        "type": "keyword",
                        "label": "Matched filename or keyword"
                    }));
                }

                results.push(json!({
                    "id": row.0, "uuid": row.1, "filename": row.2, "path": row.3,
                    "date_taken": row.4, "city": row.5, "state": row.6,
                    "country": row.7, "caption": row.8, "ai_summary": row.9,
                    "match_reasons": match_reasons
                }));
            }
        }
    }

    Json(json!({ "results": results, "total": results.len() }))
}

/// POST /api/v1/utilities/purge-trash — Permanently removes ALL trashed items'
/// app-side data (DB rows + derived thumbnail files). Media files on disk are
/// NEVER touched.
pub async fn purge_trash(State(state): State<Arc<AppState>>) -> Json<Value> {
    let trashed = sqlx::query_as::<_, crate::models::Photo>(
        "SELECT * FROM photos WHERE is_trash = 1"
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut purged: i64 = 0;
    for photo in &trashed {
        if crate::routes::photos::purge_photo_app_data(
            &state.db,
            &state.config.thumbnails_dir,
            photo.id,
        )
        .await
        .is_ok()
        {
            purged += 1;
        }
    }

    Json(json!({ "status": "success", "purged": purged }))
}
