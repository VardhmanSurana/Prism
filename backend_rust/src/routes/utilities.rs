use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::collections::HashMap;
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
    let path_str = payload
        .path
        .unwrap_or_else(|| env::var("HOME").unwrap_or_else(|_| "/".to_string()));

    let target_path = PathBuf::from(&path_str);
    if !target_path.exists() {
        return Err((StatusCode::NOT_FOUND, "Path not found".to_string()));
    }
    if !target_path.is_dir() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Path is not a directory".to_string(),
        ));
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
                    "jpg"
                        | "jpeg"
                        | "png"
                        | "webp"
                        | "gif"
                        | "heic"
                        | "bmp"
                        | "tiff"
                        | "dng"
                        | "arw"
                        | "cr2"
                        | "nef"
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

    let parent_path = canonical.parent().map(|p| p.to_string_lossy().to_string());

    Ok(Json(json!({
        "current_path": canonical.to_string_lossy(),
        "parent_path": parent_path,
        "folders": folders,
        "files": files,
        "is_root": parent_path.is_none()
    })))
}

/// get_browser_locations - Retrieves get browser locations.
pub async fn get_browser_locations(State(state): State<Arc<AppState>>) -> Json<Value> {
    let home = env::var("HOME").unwrap_or_else(|_| "/".to_string());
    let mut mounts = vec![
        json!({ "name": "Home", "path": home.clone() }),
        json!({ "name": "Pictures", "path": format!("{}/Pictures", home) }),
        json!({ "name": "Downloads", "path": format!("{}/Downloads", home) }),
        json!({ "name": "Documents", "path": format!("{}/Documents", home) }),
        json!({ "name": "Desktop", "path": format!("{}/Desktop", home) }),
        json!({ "name": "Root (/)", "path": "/" }),
    ];

    let rows = sqlx::query(
        "SELECT id, name, provider, mount_path, enabled FROM external_locations WHERE enabled = 1",
    )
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
pub async fn list_external_locations_api(State(state): State<Arc<AppState>>) -> Json<Value> {
    let rows =
        sqlx::query("SELECT id, name, provider, mount_path, enabled FROM external_locations")
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();

    let locations: Vec<Value> = rows
        .into_iter()
        .map(|row| {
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
        })
        .collect();

    Json(json!({
        "locations": locations,
        "providers": [
            { "id": "local_path", "label": "Local / Network Mount", "ready": true, "description": "Existing directory mounted on your operating system" },
            { "id": "smb", "label": "SMB / Samba Share", "ready": true, "description": "Network share mounted locally" }
        ]
    }))
}

/// get_duplicates - Retrieves exact-hash duplicate clusters.
///
/// One grouped join replaces the previous pattern of an unindexed `GROUP BY`
/// followed by a full-table `SELECT *` per matching hash (N+1 scans).
pub async fn get_duplicates(
    State(state): State<Arc<AppState>>,
    crate::routes::auth::OptPrincipal(principal): crate::routes::auth::OptPrincipal,
) -> Json<Value> {
    let scope = crate::services::library_scope::PhotoScope::for_principal(
        &state.db,
        principal.as_ref(),
    )
    .await;
    let mut sql = String::from(
        "SELECT p.* FROM photos p \
         JOIN (SELECT hash FROM photos \
               WHERE hash IS NOT NULL AND is_trash = 0",
    );
    if scope.is_filtered() {
        sql.push_str(" AND (owner_id IS NULL OR owner_id = ?)");
    }
    sql.push_str(" GROUP BY hash HAVING COUNT(*) > 1) dup ON p.hash = dup.hash WHERE p.is_trash = 0");
    if scope.is_filtered() {
        sql.push_str(" AND (p.owner_id IS NULL OR p.owner_id = ?)");
    }
    sql.push_str(" ORDER BY p.hash");
    let mut query = sqlx::query_as::<_, Photo>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id).bind(user_id);
    }
    let photos = query.fetch_all(&state.db).await.unwrap_or_default();

    fn push_cluster(clusters: &mut Vec<Value>, hash: &str, photos: Vec<Photo>) {
        if photos.len() > 1 {
            clusters.push(json!({
                "key": hash,
                "photo_count": photos.len(),
                "photos": photos
            }));
        }
    }

    let mut clusters: Vec<Value> = Vec::new();
    let mut current_hash: Option<String> = None;
    let mut current: Vec<Photo> = Vec::new();

    for photo in photos {
        match photo.hash.clone() {
            Some(hash) if current_hash.as_deref() == Some(hash.as_str()) => current.push(photo),
            Some(hash) => {
                if let Some(previous) = current_hash.replace(hash) {
                    push_cluster(&mut clusters, &previous, std::mem::take(&mut current));
                }
                current.push(photo);
            }
            None => {}
        }
    }
    if let Some(previous) = current_hash {
        push_cluster(&mut clusters, &previous, current);
    }

    Json(json!(clusters))
}

/// get_blurry_photos - Retrieves get blurry photos.
pub async fn get_blurry_photos(
    State(state): State<Arc<AppState>>,
    crate::routes::auth::OptPrincipal(principal): crate::routes::auth::OptPrincipal,
) -> Result<Json<Vec<Photo>>, (StatusCode, String)> {
    let scope = crate::services::library_scope::PhotoScope::for_principal(
        &state.db,
        principal.as_ref(),
    )
    .await;
    let sql = format!(
        "SELECT * FROM photos WHERE is_trash = 0 AND blur_score IS NOT NULL AND blur_score < 100.0{} ORDER BY blur_score ASC LIMIT 50",
        scope.sql_filter().unwrap_or("")
    );
    let mut query = sqlx::query_as::<_, Photo>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    let photos = query
        .fetch_all(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(photos))
}

/// get_document_photos - Retrieves get document photos.
pub async fn get_document_photos(
    State(state): State<Arc<AppState>>,
    crate::routes::auth::OptPrincipal(principal): crate::routes::auth::OptPrincipal,
) -> Result<Json<Vec<Photo>>, (StatusCode, String)> {
    let scope = crate::services::library_scope::PhotoScope::for_principal(
        &state.db,
        principal.as_ref(),
    )
    .await;
    let sql = format!(
        "SELECT * FROM photos WHERE is_trash = 0 AND content_type = 'document'{} ORDER BY date_taken DESC LIMIT 50",
        scope.sql_filter().unwrap_or("")
    );
    let mut query = sqlx::query_as::<_, Photo>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    let photos = query
        .fetch_all(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(photos))
}

#[derive(Deserialize)]
pub struct FusedSearchQuery {
    pub q: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// Cached availability of the FTS5 trigram index (mirrors `photos::listing`).
static FUSED_FTS_AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Cosine-distance ceiling for semantic matches (hnsw_rs DistCosine: 0 =
/// identical, 1 = unrelated). SigLIP2's sigmoid-loss space compresses
/// similarities hard: in practice relevant matches land around 0.10-0.15
/// similarity while unrelated queries sit below 0.06, so the default floor
/// of ~0.08 similarity separates them. Overridable with
/// PRISM_SEMANTIC_MAX_DISTANCE.
const SEMANTIC_MAX_DISTANCE: f32 = 0.92;

static SEMANTIC_DISTANCE_OVERRIDE: std::sync::OnceLock<f32> = std::sync::OnceLock::new();

/// configure_semantic_max_distance - Applies the DB-backed threshold at startup.
pub fn configure_semantic_max_distance(value: Option<f32>) {
    if let Some(distance) = value {
        if distance.is_finite() {
            let _ = SEMANTIC_DISTANCE_OVERRIDE.set(distance);
        }
    }
}

fn semantic_max_distance() -> f32 {
    if let Some(distance) = SEMANTIC_DISTANCE_OVERRIDE.get() {
        return *distance;
    }
    static OVERRIDE: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *OVERRIDE.get_or_init(|| {
        std::env::var("PRISM_SEMANTIC_MAX_DISTANCE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(SEMANTIC_MAX_DISTANCE)
    })
}

/// fused_search - Lexical (FTS5 trigram) and semantic (SigLIP vector) photo search.
///
/// Both legs run when the SigLIP engine is loaded and the vector index has
/// entries; the legs are merged with reciprocal-rank fusion so photos matched
/// by both rank first. Without a query the endpoint returns recent photos
/// (`prism search` with no argument). Vaulted and trashed photos are excluded.
pub async fn fused_search(
    State(state): State<Arc<AppState>>,
    crate::routes::auth::OptPrincipal(principal): crate::routes::auth::OptPrincipal,
    Query(mut params): Query<FusedSearchQuery>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let limit = params.limit.unwrap_or(50).clamp(1, 200);
    let offset = params.offset.unwrap_or(0).max(0);

    let Some(term) = params
        .q
        .take()
        .map(|q| q.trim().to_string())
        .filter(|t| !t.is_empty())
    else {
        // Per-user libraries: shared photos plus the caller's own.
        let scope = crate::services::library_scope::PhotoScope::for_principal(
            &state.db,
            principal.as_ref(),
        )
        .await;
        let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!(
            "SELECT {} FROM photos WHERE is_trash = 0 AND is_locked = 0",
            crate::models::PHOTO_LIST_COLUMNS
        ));
        if let Some(user_id) = scope.owner_filter {
            qb.push(" AND (owner_id IS NULL OR owner_id = ")
                .push_bind(user_id)
                .push(")");
        }
        qb.push(" ORDER BY date_taken DESC, id DESC LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);
        let photos = qb
            .build_query_as::<Photo>()
            .fetch_all(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        return Ok(Json(json!({ "results": photos, "total": photos.len() })));
    };

    if FUSED_FTS_AVAILABLE.get().is_none() {
        let exists: i64 = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'photos_fts')",
        )
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);
        let _ = FUSED_FTS_AVAILABLE.set(exists == 1);
    }
    let use_fts = FUSED_FTS_AVAILABLE.get().copied().unwrap_or(false);

    let escaped = format!(
        "%{}%",
        term.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    );

    // ── Lexical leg ─────────────────────────────────────────────────────
    // Trigram FTS table serves the substring match from the index instead of
    // scanning every photo row; photos_fts only mirrors searchable columns,
    // so trash/locked filtering happens on the joined photos row.
    let text_ids: Vec<i64> = if use_fts {
        sqlx::query_scalar(&format!(
            "SELECT p.id FROM photos p JOIN photos_fts f ON f.rowid = p.id \
             WHERE p.is_trash = 0 AND p.is_locked = 0 AND (\
             f.filename {like} ? ESCAPE '\\' OR f.caption {like} ? ESCAPE '\\' \
             OR f.ai_summary {like} ? ESCAPE '\\' OR f.auto_tags {like} ? ESCAPE '\\' \
             OR f.ocr_text {like} ? ESCAPE '\\') \
             ORDER BY p.date_taken DESC, p.id DESC LIMIT ?",
            like = crate::db::like()
        ))
        .bind(&escaped)
        .bind(&escaped)
        .bind(&escaped)
        .bind(&escaped)
        .bind(&escaped)
        .bind(limit * 3)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
    } else {
        sqlx::query_scalar(&format!(
            "SELECT id FROM photos WHERE is_trash = 0 AND is_locked = 0 AND (\
             filename {like} ? ESCAPE '\\' OR caption {like} ? ESCAPE '\\' \
             OR ai_summary {like} ? ESCAPE '\\' OR auto_tags {like} ? ESCAPE '\\' \
             OR ocr_text {like} ? ESCAPE '\\') \
             ORDER BY date_taken DESC, id DESC LIMIT ?",
            like = crate::db::like()
        ))
        .bind(&escaped)
        .bind(&escaped)
        .bind(&escaped)
        .bind(&escaped)
        .bind(&escaped)
        .bind(limit * 3)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
    };

    // ── Semantic leg ────────────────────────────────────────────────────
    // Embeds the query with SigLIP's text tower and takes the nearest
    // neighbours from the in-memory index. get_engine() loads the models on
    // demand (heavy — hence spawn_blocking), so the leg works on a fresh
    // boot and only no-ops when the model files are genuinely absent or the
    // index is empty; the response then degrades to lexical-only.
    let vector_ids: Vec<(i64, f32)> = {
        let index = crate::services::vector_index::get_vector_index()
            .filter(|vi| vi.is_loaded() && vi.len() > 0);
        if let Some(index) = index {
            match tokio::task::spawn_blocking(move || {
                crate::services::embeddings::embed_text_query(&term).ok()
            })
            .await
            {
                Ok(Some(query_vec)) if !query_vec.is_empty() => {
                    let hits = index.search(&query_vec, (limit * 3) as usize);
                    let top: Vec<String> = hits
                        .iter()
                        .take(5)
                        .map(|(id, d)| format!("{}={:.3}", id, d))
                        .collect();
                    tracing::debug!("[FusedSearch] top distances: {}", top.join(" "));
                    hits.into_iter()
                        .filter(|(_, distance)| *distance <= semantic_max_distance())
                        .collect()
                }
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        }
    };

    // ── Reciprocal-rank fusion ──────────────────────────────────────────
    // Rank positions from each leg contribute 1/(60 + rank); appearing in
    // both legs accumulates, so cross-matched photos surface first without
    // needing the two score scales to be calibrated against each other.
    let mut scores: HashMap<i64, f64> = HashMap::new();
    for (rank, id) in text_ids.iter().enumerate() {
        *scores.entry(*id).or_default() += 1.0 / (60.0 + rank as f64);
    }
    for (rank, (id, _)) in vector_ids.iter().enumerate() {
        *scores.entry(*id).or_default() += 1.0 / (60.0 + rank as f64);
    }
    let mut ranked: Vec<(i64, f64)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    ranked.truncate((limit + offset) as usize);
    let page: Vec<(i64, f64)> = ranked
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect();

    if page.is_empty() {
        return Ok(Json(json!({ "results": [], "total": 0 })));
    }

    let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!(
        "SELECT {} FROM photos WHERE is_trash = 0 AND is_locked = 0 AND id IN (",
        crate::models::PHOTO_LIST_COLUMNS
    ));
    let mut sep = "";
    for (id, _) in &page {
        qb.push(sep).push_bind(id);
        sep = ",";
    }
    qb.push(")");
    // Both legs are ranked first; this drops ids the caller may not see.
    let scope =
        crate::services::library_scope::PhotoScope::for_principal(&state.db, principal.as_ref())
            .await;
    if let Some(user_id) = scope.owner_filter {
        qb.push(" AND (owner_id IS NULL OR owner_id = ")
            .push_bind(user_id)
            .push(")");
    }
    let mut photos = qb
        .build_query_as::<Photo>()
        .fetch_all(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let order: HashMap<i64, usize> = page
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, i))
        .collect();
    photos.sort_by_key(|p| order.get(&p.id).copied().unwrap_or(usize::MAX));
    for p in &mut photos {
        p.normalize_display_fields();
    }

    Ok(Json(json!({ "results": photos, "total": photos.len() })))
}

#[derive(Deserialize)]
pub struct MultimodalSearchRequest {
    pub query: Option<String>,
    pub image_paths: Option<Vec<String>>,
    pub limit: Option<i64>,
}

/// multimodal_search - Composed image + text search (e.g. reference image + text description)
/// using Google EmbeddingGemma 2's unified multimodal embedding space.
pub async fn multimodal_search(
    State(state): State<Arc<AppState>>,
    crate::routes::auth::OptPrincipal(principal): crate::routes::auth::OptPrincipal,
    Json(payload): Json<MultimodalSearchRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let query = payload.query.unwrap_or_default();
    let image_paths = payload.image_paths.unwrap_or_default();
    let limit = payload.limit.unwrap_or(50).clamp(1, 200);

    if query.trim().is_empty() && image_paths.is_empty() {
        return Ok(Json(json!({
            "results": [],
            "total": 0,
            "engine": crate::services::embeddings::active_engine().as_str()
        })));
    }

    let index = crate::services::vector_index::get_vector_index()
        .filter(|vi| vi.is_loaded() && vi.len() > 0);
    let Some(index) = index else {
        return Ok(Json(json!({
            "results": [],
            "total": 0,
            "engine": crate::services::embeddings::active_engine().as_str()
        })));
    };

    let query_vec = tokio::task::spawn_blocking(move || {
        let refs: Vec<&str> = image_paths.iter().map(|s| s.as_str()).collect();
        crate::services::embeddings::embed_composed(&query, &refs)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let hits: Vec<(i64, f32)> = index
        .search(&query_vec, (limit * 2) as usize)
        .into_iter()
        .filter(|(_, d)| *d <= semantic_max_distance())
        .take(limit as usize)
        .collect();

    if hits.is_empty() {
        return Ok(Json(json!({
            "results": [],
            "total": 0,
            "engine": crate::services::embeddings::active_engine().as_str()
        })));
    }

    let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!(
        "SELECT {} FROM photos WHERE is_trash = 0 AND is_locked = 0 AND id IN (",
        crate::models::PHOTO_LIST_COLUMNS
    ));
    let mut sep = "";
    for (id, _) in &hits {
        qb.push(sep).push_bind(id);
        sep = ",";
    }
    qb.push(")");
    // Semantic hits are ranked first; this drops ids the caller may not see.
    let scope = crate::services::library_scope::PhotoScope::for_principal(
        &state.db,
        principal.as_ref(),
    )
    .await;
    if let Some(user_id) = scope.owner_filter {
        qb.push(" AND (owner_id IS NULL OR owner_id = ")
            .push_bind(user_id)
            .push(")");
    }

    let mut photos = qb
        .build_query_as::<crate::models::Photo>()
        .fetch_all(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let order: HashMap<i64, usize> = hits
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, i))
        .collect();
    photos.sort_by_key(|p| order.get(&p.id).copied().unwrap_or(usize::MAX));
    for p in &mut photos {
        p.normalize_display_fields();
    }

    Ok(Json(json!({
        "results": photos,
        "total": photos.len(),
        "engine": crate::services::embeddings::active_engine().as_str()
    })))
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
    let wal_size = fs::metadata(format!("{}-wal", db_path))
        .map(|m| m.len())
        .unwrap_or(0);
    let total_db_size = db_size + wal_size;

    let thumb_size = dir_size_recursive(&state.config.thumbnails_dir);
    let models_size = dir_size_recursive(&state.config.models_dir);

    let total_photos: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE is_trash = 0")
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);

    let missing_photos: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND missing_since IS NOT NULL",
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    let external_locs: Vec<(String, Option<String>, bool)> =
        sqlx::query_as("SELECT name, mount_path, enabled FROM external_locations")
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();

    let mut active_mounts = Vec::new();
    for (name, mount_path, enabled) in external_locs {
        let is_available = mount_path
            .as_ref()
            .map_or(false, |p| std::path::Path::new(p).exists());
        active_mounts.push(json!({
            "name": name,
            "path": mount_path,
            "enabled": enabled,
            "is_available": is_available
        }));
    }

    let worker_snapshot = state.worker.status_snapshot();

    // Queue figures come from the durable job table rather than process-local
    // counters so they survive restarts and reflect every enqueue path.
    let queue_rows =
        sqlx::query("SELECT status, COUNT(*) as cnt FROM background_jobs GROUP BY status")
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();

    let mut pending_jobs: i64 = 0;
    let mut processing_jobs: i64 = 0;
    let mut completed_jobs: i64 = 0;
    let mut failed_jobs: i64 = 0;
    for row in &queue_rows {
        let status: String = row.get("status");
        let cnt: i64 = row.get("cnt");
        match status.as_str() {
            "pending" => pending_jobs = cnt,
            "processing" => processing_jobs = cnt,
            "completed" => completed_jobs = cnt,
            "failed" => failed_jobs = cnt,
            _ => {}
        }
    }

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
            "is_processing": processing_jobs > 0,
            "queue_size": pending_jobs + processing_jobs,
            "processed_count": completed_jobs,
            "failed_count": failed_jobs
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

/// Derived per-stage completion counts for the jobs status endpoint.
#[derive(Clone)]
pub struct BackgroundDerivedCounts {
    total_photos: i64,
    clip_done: i64,
    face_done: i64,
    vision_done: i64,
    ocr_done: i64,
    thumbnail_done: i64,
}

/// Several UI components poll `/utilities/background-jobs/status` every 3-4 s.
/// The counts below require five photo scans, a faces DISTINCT and a full
/// directory walk, so share one snapshot for a short window to collapse
/// concurrent pollers. The cache lives on `AppState` so it is bound to a single
/// database instead of leaking counts between pools (notably across tests).
const BACKGROUND_COUNTS_TTL: std::time::Duration = std::time::Duration::from_secs(2);

/// derived_background_counts - Returns cached per-stage completion counts.
async fn derived_background_counts(state: &AppState) -> BackgroundDerivedCounts {
    if let Some((cached_at, counts)) = state.background_counts_cache.lock().clone() {
        if cached_at.elapsed() < BACKGROUND_COUNTS_TTL {
            return counts;
        }
    }

    // Query DB for total photos and per-stage completion counts
    let total_photos: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND is_locked = 0")
            .fetch_one(&state.db)
            .await
            .unwrap_or(0);

    let clip_done: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND is_locked = 0 AND embedding_blob IS NOT NULL"
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    let face_done: i64 = sqlx::query_scalar("SELECT COUNT(DISTINCT photo_id) FROM faces")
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

    let counts = BackgroundDerivedCounts {
        total_photos,
        clip_done,
        face_done,
        vision_done,
        ocr_done,
        thumbnail_done,
    };
    *state.background_counts_cache.lock() = Some((std::time::Instant::now(), counts.clone()));
    counts
}

/// get_background_jobs_status - Retrieves get background jobs status.
pub async fn get_background_jobs_status(State(state): State<Arc<AppState>>) -> Json<Value> {
    // One scheduler snapshot: `status_snapshot_with_scheduler` already reads
    // the live system state internally, so reuse its hardware block below.
    let s = state
        .worker
        .status_snapshot_with_scheduler(&state.scheduler);
    let BackgroundDerivedCounts {
        total_photos,
        clip_done,
        face_done,
        vision_done,
        ocr_done,
        thumbnail_done,
    } = derived_background_counts(&state).await;

    let queue_counts =
        sqlx::query("SELECT status, COUNT(*) as cnt FROM background_jobs GROUP BY status")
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

    let caption_counts = sqlx::query(
        "SELECT status, COUNT(*) as cnt FROM background_jobs WHERE job_type = 'ai_caption' GROUP BY status"
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut caption_queue = json!({ "pending": 0, "processing": 0, "failed": 0, "completed": 0 });
    for row in &caption_counts {
        let status: String = row.get("status");
        let cnt: i64 = row.get("cnt");
        if let Some(slot) = caption_queue.get_mut(&status) {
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
        "ai_caption": {
            "processed": vision_done,
            "total": total_photos,
            "progress": (vision_done as f64 / t * 100.0).round() as i64,
            "pending": caption_queue["pending"],
            "processing": caption_queue["processing"],
            "failed": caption_queue["failed"],
            "completed": caption_queue["completed"]
        },
        "queue": queue,
        "system": {
            "cpu_usage": s.hardware.cpu_usage,
            "on_battery": s.hardware.on_battery,
            "battery_percent": s.hardware.battery_percent,
            "cpu_temp_c": s.hardware.cpu_temp_c,
            "disk_free_bytes": s.hardware.disk_free_bytes,
            "disk_free_gb": s.hardware.disk_free_gb,
            "gpu_busy": s.hardware.gpu_busy,
            "external_disconnected": s.hardware.external_disconnected,
            "user_active": s.hardware.user_active,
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

#[derive(Deserialize)]
pub struct AiCaptionPayload {
    /// "uncaptioned" (default) | "album" | "ids"
    #[serde(default)]
    pub scope: Option<String>,
    pub album_id: Option<i64>,
    pub photo_ids: Option<Vec<i64>>,
}

/// enqueue_ai_captions - On-demand Gemma/Florence-2 captioning for a scope.
///
/// Captioning is no longer part of the default indexing pipeline: it costs two
/// LLM calls per photo, so it runs only when the user asks for it from Utilities.
pub async fn enqueue_ai_captions(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<AiCaptionPayload>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let scope = payload.scope.as_deref().unwrap_or("uncaptioned");

    let photo_ids: Vec<i64> = match scope {
        "ids" => Ok(payload.photo_ids.unwrap_or_default()),
        "album" => {
            let album_id = payload.album_id.ok_or((
                StatusCode::BAD_REQUEST,
                "album_id is required when scope=album".to_string(),
            ))?;
            sqlx::query_scalar(
                r#"
                SELECT p.id
                FROM photos p
                JOIN photo_albums pa ON pa.photo_id = p.id
                WHERE pa.album_id = ?
                  AND p.is_trash = 0
                  AND p.is_locked = 0
                  AND (p.ai_summary IS NULL OR p.ai_summary = '')
                ORDER BY p.date_taken ASC
                "#,
            )
            .bind(album_id)
            .fetch_all(&state.db)
            .await
        }
        "uncaptioned" => {
            sqlx::query_scalar(
                r#"
                SELECT id FROM photos
                WHERE is_trash = 0
                  AND is_locked = 0
                  AND (ai_summary IS NULL OR ai_summary = '')
                ORDER BY date_taken ASC
                "#,
            )
            .fetch_all(&state.db)
            .await
        }
        other => {
            return Err((
                StatusCode::BAD_REQUEST,
                format!(
                    "unknown scope '{}' (expected uncaptioned, album, or ids)",
                    other
                ),
            ))
        }
    }
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let candidates = photo_ids.len();
    let enqueued = crate::services::worker::enqueue_ai_caption_jobs(&state.db, &photo_ids).await;
    if enqueued > 0 {
        state.worker.notify.notify_one();
    }

    Ok(Json(json!({
        "success": true,
        "scope": scope,
        "candidates": candidates,
        "enqueued": enqueued
    })))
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
pub async fn start_background_jobs(State(state): State<Arc<AppState>>) -> Json<Value> {
    crate::routes::jobs::resume_worker(&state);
    Json(json!({ "status": "started", "paused": false }))
}

/// stop_background_jobs - Performs stop background jobs.
pub async fn stop_background_jobs(State(state): State<Arc<AppState>>) -> Json<Value> {
    crate::routes::jobs::pause_worker(&state);
    Json(json!({ "status": "stopped", "paused": true }))
}

/// pause_background_jobs - Performs pause background jobs.
pub async fn pause_background_jobs(State(state): State<Arc<AppState>>) -> Json<Value> {
    crate::routes::jobs::pause_worker(&state);
    Json(json!({ "status": "paused", "paused": true }))
}

/// resume_background_jobs - Performs resume background jobs.
pub async fn resume_background_jobs(State(state): State<Arc<AppState>>) -> Json<Value> {
    crate::routes::jobs::resume_worker(&state);
    crate::services::video_proxy::notify_proxy_prewarm();
    Json(json!({ "status": "resumed", "paused": false }))
}

/// get_video_transcode_settings - Returns the persisted video transcoding settings
/// along with the auto-detected hardware encoder name and proxy cache stats.
pub async fn get_video_transcode_settings(State(state): State<Arc<AppState>>) -> Json<Value> {
    let settings = crate::services::video_proxy::load_transcode_settings_from_db(&state.db).await;
    let detected = crate::services::video_proxy::detect_encoder().name();
    let (cache_files, cache_bytes) =
        tokio::task::spawn_blocking(crate::services::video_proxy::proxy_cache_stats)
            .await
            .unwrap_or((0, 0));
    Json(json!({
        "settings": settings,
        "detected_encoder": detected,
        "proxy_cache_files": cache_files,
        "proxy_cache_bytes": cache_bytes,
    }))
}

/// clear_video_proxy_cache - Deletes cached transcoded video proxies from disk.
pub async fn clear_video_proxy_cache() -> Json<Value> {
    let (deleted_files, freed_bytes) =
        tokio::task::spawn_blocking(crate::services::video_proxy::clear_proxy_cache)
            .await
            .unwrap_or((0, 0));
    Json(json!({
        "success": true,
        "deleted_files": deleted_files,
        "freed_bytes": freed_bytes,
    }))
}

/// update_video_transcode_settings - Persists video transcoding settings and
/// notifies the background proxy pre-warmer to apply them immediately.
pub async fn update_video_transcode_settings(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<crate::services::video_proxy::TranscodeSettings>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let saved = crate::services::video_proxy::save_transcode_settings_to_db(&state.db, payload)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({
        "success": true,
        "settings": saved,
    })))
}

/// GET /api/v1/utilities/system-state — Current system resource snapshot.
pub async fn get_system_state(State(state): State<Arc<AppState>>) -> Json<Value> {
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

#[derive(sqlx::FromRow)]
struct PhotoHashItem {
    id: i64,
    filename: String,
    path: String,
    phash: Option<String>,
}

/// Visual duplicate detection by perceptual hash.
///
/// A naive pairwise scan is O(n²) — 5×10⁹ comparisons at 100k photos, each
/// re-parsing two hex strings. Instead we use multi-index hashing: split the
/// 64-bit pHash into six blocks. By the pigeonhole principle, any pair within
/// Hamming distance 5 must match exactly on at least one block, so only
/// same-bucket candidates are compared. Duplicate hash values are collapsed
/// first, which keeps pathological inputs (e.g. many blank frames) linear.
pub async fn get_visual_duplicates(
    State(state): State<Arc<AppState>>,
    crate::routes::auth::OptPrincipal(principal): crate::routes::auth::OptPrincipal,
) -> Json<Value> {
    let scope = crate::services::library_scope::PhotoScope::for_principal(
        &state.db,
        principal.as_ref(),
    )
    .await;
    let sql = format!(
        "SELECT id, filename, path, phash FROM photos WHERE is_trash = 0 AND phash IS NOT NULL{}",
        scope.sql_filter().unwrap_or("")
    );
    let mut query = sqlx::query_as::<_, PhotoHashItem>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    let photos: Vec<PhotoHashItem> = query.fetch_all(&state.db).await.unwrap_or_default();

    let clusters = tokio::task::spawn_blocking(move || cluster_visual_duplicates(photos))
        .await
        .unwrap_or_default();

    Json(json!({ "clusters": clusters }))
}

const PHASH_BLOCK_BITS: [u32; 6] = [11, 11, 11, 11, 10, 10];
const PHASH_DUPLICATE_DISTANCE: u32 = 5;

fn cluster_visual_duplicates(photos: Vec<PhotoHashItem>) -> Vec<Value> {
    use std::collections::HashMap;

    // Parse once, grouping photos that share an identical hash.
    let mut by_hash: HashMap<u64, Vec<usize>> = HashMap::new();
    for (idx, photo) in photos.iter().enumerate() {
        if let Some(hash) = photo
            .phash
            .as_deref()
            .and_then(|s| u64::from_str_radix(s.trim(), 16).ok())
        {
            by_hash.entry(hash).or_default().push(idx);
        }
    }

    let hashes: Vec<u64> = by_hash.keys().copied().collect();
    let hash_index: HashMap<u64, usize> = hashes.iter().enumerate().map(|(i, h)| (*h, i)).collect();

    let mut parent: Vec<usize> = (0..hashes.len()).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    fn union(parent: &mut [usize], a: usize, b: usize) {
        let (ra, rb) = (find(parent, a), find(parent, b));
        if ra != rb {
            parent[rb] = ra;
        }
    }

    // Bucket unique hashes by each block value.
    let mut buckets: Vec<HashMap<u64, Vec<usize>>> = vec![HashMap::new(); PHASH_BLOCK_BITS.len()];
    for (hash_pos, hash) in hashes.iter().enumerate() {
        let mut shift = 0u32;
        for (block, bits) in PHASH_BLOCK_BITS.iter().enumerate() {
            let mask = (1u64 << bits) - 1;
            buckets[block]
                .entry((hash >> shift) & mask)
                .or_default()
                .push(hash_pos);
            shift += bits;
        }
    }

    let mut compared: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    for bucket in &buckets {
        for members in bucket.values() {
            for i in 0..members.len() {
                for j in (i + 1)..members.len() {
                    let (a, b) = (members[i], members[j]);
                    let pair = if a < b { (a, b) } else { (b, a) };
                    if !compared.insert(pair) {
                        continue;
                    }
                    if (hashes[a] ^ hashes[b]).count_ones() <= PHASH_DUPLICATE_DISTANCE {
                        union(&mut parent, a, b);
                    }
                }
            }
        }
    }

    // Collapse hash groups into photo clusters.
    let mut clusters: HashMap<usize, Vec<usize>> = HashMap::new();
    for (hash, photo_indices) in &by_hash {
        let root = find(&mut parent, hash_index[hash]);
        clusters
            .entry(root)
            .or_default()
            .extend(photo_indices.iter().copied());
    }

    let mut out: Vec<Value> = clusters
        .into_values()
        .filter(|members| members.len() > 1)
        .map(|mut members| {
            members.sort_unstable();
            let base_photo = &photos[members[0]];
            let base_hash = base_photo
                .phash
                .as_deref()
                .and_then(|s| u64::from_str_radix(s.trim(), 16).ok());

            let cluster: Vec<Value> = members
                .iter()
                .map(|idx| {
                    let photo = &photos[*idx];
                    let distance = match (
                        base_hash,
                        photo
                            .phash
                            .as_deref()
                            .and_then(|s| u64::from_str_radix(s.trim(), 16).ok()),
                    ) {
                        (Some(a), Some(b)) => Some((a ^ b).count_ones()),
                        _ => None,
                    };
                    json!({
                        "id": photo.id,
                        "filename": photo.filename,
                        "path": photo.path,
                        "distance": distance,
                    })
                })
                .collect();

            json!({ "photos": cluster })
        })
        .collect();

    out.sort_by(|a, b| {
        let len_a = a["photos"].as_array().map_or(0, |p| p.len());
        let len_b = b["photos"].as_array().map_or(0, |p| p.len());
        len_b.cmp(&len_a)
    });
    out
}

/// POST /api/v1/utilities/backup/export — Export atomic backup via SQLite VACUUM INTO.
pub async fn export_backup(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let backups_dir = PathBuf::from("backups");
    fs::create_dir_all(&backups_dir).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to create backups directory: {}", e),
        )
    })?;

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
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("SQLite VACUUM INTO failed: {}", e),
            )
        })?;

    // PRAGMA quick_check to verify database integrity
    let integrity_check: String =
        sqlx::query_scalar(crate::db::Dialect::current().quick_check_stmt())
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
        return Err((
            StatusCode::NOT_FOUND,
            "No backups directory found".to_string(),
        ));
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
    files.last().map(|(p, _)| p.clone()).ok_or((
        StatusCode::NOT_FOUND,
        "No backup files found in backups directory".to_string(),
    ))
}

/// Validate that `candidate` is a regular file directly inside `backups_dir`,
/// then run `PRAGMA integrity_check` against a temporary copy of it.
async fn validate_backup_for_restore(
    db: &crate::db::DbPool,
    candidate: &std::path::Path,
    backups_dir: &std::path::Path,
    db_path_str: &str,
) -> Result<PathBuf, (StatusCode, String)> {
    let canonical_backups = backups_dir.canonicalize().map_err(|_| {
        (
            StatusCode::NOT_FOUND,
            "No backups directory found".to_string(),
        )
    })?;
    let canonical = candidate.canonicalize().map_err(|_| {
        (
            StatusCode::NOT_FOUND,
            format!("Backup file not found: {}", candidate.to_string_lossy()),
        )
    })?;

    if !canonical.is_file() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Backup path is not a regular file".to_string(),
        ));
    }
    // `parent() == backups_dir` (rather than `starts_with`) rejects files in
    // nested directories and any path outside the configured backups folder.
    if canonical.parent() != Some(canonical_backups.as_path()) {
        return Err((
            StatusCode::FORBIDDEN,
            "Backup must be a file directly inside the backups directory".to_string(),
        ));
    }

    let meta = fs::metadata(&canonical).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            format!("Cannot read backup metadata: {}", e),
        )
    })?;
    if meta.len() == 0 {
        return Err((StatusCode::BAD_REQUEST, "Backup file is empty".to_string()));
    }

    // Check integrity on a throwaway copy so the candidate (and any adjacent
    // WAL/SHM) is never attached to the live connection.
    let temp_path = PathBuf::from(format!("{}.restore_check.tmp", db_path_str));
    let _ = fs::remove_file(&temp_path);
    fs::copy(&canonical, &temp_path).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to stage backup for integrity check: {}", e),
        )
    })?;

    let check_result: Result<Vec<String>, sqlx::Error> = async {
        let mut conn = db.acquire().await?;
        sqlx::query("ATTACH DATABASE ? AS restore_check")
            .bind(temp_path.to_string_lossy().to_string())
            .execute(&mut *conn)
            .await?;
        let rows: Vec<String> = sqlx::query_scalar("PRAGMA restore_check.integrity_check")
            .fetch_all(&mut *conn)
            .await?;
        let _ = sqlx::query("DETACH DATABASE restore_check")
            .execute(&mut *conn)
            .await;
        Ok(rows)
    }
    .await;

    let _ = fs::remove_file(&temp_path);
    let _ = fs::remove_file(format!("{}-wal", temp_path.to_string_lossy()));
    let _ = fs::remove_file(format!("{}-shm", temp_path.to_string_lossy()));

    let rows = check_result.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Backup integrity check failed to run: {}", e),
        )
    })?;
    if rows.is_empty() || rows.iter().any(|r| r != "ok") {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("Backup failed PRAGMA integrity_check: {}", rows.join("; ")),
        ));
    }

    Ok(canonical)
}

/// POST /api/v1/utilities/backup/restore — Restore backup.
pub async fn restore_backup(
    State(state): State<Arc<AppState>>,
    payload: Option<Json<RestoreBackupRequest>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    use std::sync::atomic::Ordering;

    // Never swap the database file while jobs are writing to it.
    if state.worker.currently_processing.load(Ordering::Relaxed) {
        return Err((
            StatusCode::CONFLICT,
            "Cannot restore a backup while background jobs are processing".to_string(),
        ));
    }
    let was_paused = state.worker.paused.load(Ordering::Relaxed);

    // Stop the scheduler before we spend time validating the backup, so no new
    // job can start between validation and the file swap.
    crate::routes::jobs::pause_worker(&state);

    let db_path_str = state.config.database_url.trim_start_matches("sqlite://");
    let db_path = PathBuf::from(db_path_str);

    let backups_dir = PathBuf::from("backups");
    let requested_backup_file = if let Some(Json(req)) = payload {
        if let Some(ref path) = req.path {
            PathBuf::from(path)
        } else if let Some(ref filename) = req.filename {
            backups_dir.join(filename)
        } else {
            find_latest_backup_file(&backups_dir)?
        }
    } else {
        find_latest_backup_file(&backups_dir)?
    };

    let target_backup_file = match validate_backup_for_restore(
        &state.db,
        &requested_backup_file,
        &backups_dir,
        db_path_str,
    )
    .await
    {
        Ok(path) => path,
        Err(e) => {
            // Validation failed without touching the DB; restore prior state.
            if !was_paused {
                crate::routes::jobs::resume_worker(&state);
            }
            return Err(e);
        }
    };

    // A job that was already running when we paused may still be writing.
    if state.worker.currently_processing.load(Ordering::Relaxed) {
        if !was_paused {
            crate::routes::jobs::resume_worker(&state);
        }
        return Err((
            StatusCode::CONFLICT,
            "Cannot restore a backup while background jobs are processing".to_string(),
        ));
    }

    // Flush the live WAL into the main DB file before it is overwritten.
    if let Err(e) = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&state.db)
        .await
    {
        if !was_paused {
            crate::routes::jobs::resume_worker(&state);
        }
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to checkpoint WAL before restore: {}", e),
        ));
    }

    // Clean up any existing WAL / SHM files to prevent corruption upon restore
    let wal_path = PathBuf::from(format!("{}-wal", db_path_str));
    let shm_path = PathBuf::from(format!("{}-shm", db_path_str));
    let _ = fs::remove_file(&wal_path);
    let _ = fs::remove_file(&shm_path);

    // Overwrite the DB file. The shared pool is intentionally NOT hot-swapped:
    // re-opening it safely would require shutting down the worker and every
    // in-flight request, so the caller must restart the backend.
    if let Err(e) = fs::copy(&target_backup_file, &db_path) {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to restore backup: {}", e),
        ));
    }

    Ok(Json(json!({
        "status": "success",
        "restored_from": target_backup_file.to_string_lossy(),
        "restart_required": true,
        "message": "Database restored successfully. Restart the application: the connection pool still points at the previous database state.",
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
            return Err((
                StatusCode::BAD_REQUEST,
                Json(json!({"detail": "Mount path is required"})),
            ));
        }
        if !std::path::Path::new(&mount).exists() {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(
                    json!({"detail": format!("Mount path '{}' does not exist on this system", mount)}),
                ),
            ));
        }
    }

    let result = sqlx::query(
        "INSERT INTO external_locations (name, provider, mount_path, enabled) VALUES (?, ?, ?, ?)",
    )
    .bind(&payload.name)
    .bind(&payload.provider)
    .bind(&mount)
    .bind(payload.enabled)
    .execute(&state.db)
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"detail": format!("Database error: {}", e)})),
        )
    })?;

    let id = crate::db::last_insert_id(&result);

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
fn default_preserve_ext() -> bool {
    true
}

/// POST /api/v1/utilities/batch-rename — Pattern-based batch file rename.
pub async fn batch_rename_files(Json(payload): Json<BatchRenameRequest>) -> Json<Value> {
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
            src.extension()
                .and_then(|e| e.to_string_lossy().to_string().into())
                .unwrap_or_default()
        } else {
            String::new()
        };

        let name = payload
            .pattern
            .replace("{n}", &format!("{}", payload.start_index + i as i32))
            .replace(
                "{name}",
                src.file_stem().and_then(|s| s.to_str()).unwrap_or(""),
            )
            .replace("{ext}", &ext);

        let new_path = src.parent().unwrap_or(src).join(&name);
        if new_path.exists() {
            skipped += 1;
            results.push(json!({ "from": path, "status": "skipped", "reason": "target exists" }));
            continue;
        }

        if payload.dry_run {
            results.push(
                json!({ "from": path, "to": new_path.to_string_lossy(), "status": "preview" }),
            );
        } else {
            match std::fs::rename(src, &new_path) {
                Ok(_) => {
                    renamed += 1;
                    results.push(json!({ "from": path, "to": new_path.to_string_lossy(), "status": "renamed" }));
                }
                Err(e) => {
                    failed += 1;
                    results
                        .push(json!({ "from": path, "status": "failed", "error": e.to_string() }));
                }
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
pub async fn open_in_os_explorer(Json(payload): Json<OpenInExplorerRequest>) -> Json<Value> {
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

/// POST /api/v1/utilities/purge-trash — Permanently removes ALL trashed items'
/// app-side data (DB rows + derived thumbnail files). Media files on disk are
/// NEVER touched.
pub async fn purge_trash(State(state): State<Arc<AppState>>) -> Json<Value> {
    // Only the id is needed; materialising full rows (OCR text, embeddings,
    // bboxes) for a large trash would be a pure memory spike.
    let trashed_ids = sqlx::query_scalar::<_, i64>("SELECT id FROM photos WHERE is_trash = 1")
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();

    let mut purged: i64 = 0;
    for photo_id in &trashed_ids {
        if crate::routes::photos::purge_photo_app_data(
            &state.db,
            &state.config.thumbnails_dir,
            *photo_id,
        )
        .await
        .is_ok()
        {
            purged += 1;
        }
    }

    Json(json!({ "status": "success", "purged": purged }))
}
