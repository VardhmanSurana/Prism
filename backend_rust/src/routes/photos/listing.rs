use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{Json, Response},
};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::fs::File;
use tokio_util::io::ReaderStream;

use super::find_photo_by_id_or_uuid;
use crate::models::Photo;
use crate::services::thumbnail::{
    generate_cached_preview, generate_thumbnail, generate_vault_thumbnail,
};
use crate::services::video_thumb::{
    generate_animated_preview, generate_video_thumbnail_with_duration,
};
use crate::AppState;

/// Cached availability of the FTS5 trigram index (mirrors `utilities::fused_search`).
static FTS_AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

#[derive(Deserialize)]
pub struct PhotoQuery {
    pub page: Option<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub is_favorite: Option<bool>,
    pub is_trash: Option<bool>,
    pub is_locked: Option<bool>,
    pub search: Option<String>,
}

/// list_photos - Retrieves list photos.
pub async fn list_photos(
    State(state): State<Arc<AppState>>,
    crate::routes::auth::OptPrincipal(principal): crate::routes::auth::OptPrincipal,
    Query(query): Query<PhotoQuery>,
) -> Result<Json<Vec<Photo>>, (StatusCode, String)> {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let offset = query.offset.unwrap_or_else(|| {
        let page = query.page.unwrap_or(1).max(1);
        (page - 1) * limit
    });

    let is_trash = query.is_trash.unwrap_or(false);
    let is_locked = query.is_locked.unwrap_or(false);

    if is_locked {
        let vault_initialized: Option<String> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'vault_initialized'")
                .fetch_optional(&state.db)
                .await
                .ok()
                .flatten();

        if vault_initialized.as_deref() == Some("true")
            && !crate::services::vault_crypto::get_vault().is_unlocked()
        {
            return Err((
                StatusCode::LOCKED,
                "Vault is locked. Unlock the vault to view locked photos.".to_string(),
            ));
        }
    }

    let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!(
        "SELECT {} FROM photos WHERE is_trash = ",
        crate::models::PHOTO_LIST_COLUMNS
    ));
    qb.push_bind(is_trash);
    qb.push(" AND COALESCE(is_live_video, 0) = 0");
    qb.push(" AND is_locked = ").push_bind(is_locked);

    // Per-user libraries: a signed-in account sees shared photos plus its own.
    // Shared mode (the default) adds nothing.
    let scope =
        crate::services::library_scope::PhotoScope::for_principal(&state.db, principal.as_ref())
            .await;
    if let (Some(user_id), Some(predicate)) = (scope.owner_filter, scope.sql_filter()) {
        qb.push(predicate).push_bind(user_id);
    }

    // `is_favorite=false` must exclude favorites too; previously it was ignored.
    if let Some(fav) = query.is_favorite {
        qb.push(" AND is_favorite = ").push_bind(fav);
    }

    if let Some(term) = query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        if FTS_AVAILABLE.get().is_none() {
            let exists: i64 = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'photos_fts')",
            )
            .fetch_one(&state.db)
            .await
            .unwrap_or(0);
            let _ = FTS_AVAILABLE.set(exists == 1);
        }
        let use_fts = FTS_AVAILABLE.get().copied().unwrap_or(false);
        let escaped = format!(
            "%{}%",
            term.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );

        qb.push(" AND (");
        if use_fts {
            // Trigram FTS table: LIKE is served from the index instead of
            // scanning every photo row (same strategy as utilities::fused_search).
            qb.push(format!(
                "(id IN (SELECT rowid FROM photos_fts WHERE photos_fts.filename {} ",
                crate::db::like()
            ))
            .push_bind(escaped.clone())
            .push(format!(
                " ESCAPE '\\' OR photos_fts.caption {} ",
                crate::db::like()
            ))
            .push_bind(escaped.clone())
            .push(format!(
                " ESCAPE '\\' OR photos_fts.ai_summary {} ",
                crate::db::like()
            ))
            .push_bind(escaped.clone())
            .push(format!(
                " ESCAPE '\\' OR photos_fts.auto_tags {} ",
                crate::db::like()
            ))
            .push_bind(escaped.clone())
            .push(format!(
                " ESCAPE '\\' OR photos_fts.ocr_text {} ",
                crate::db::like()
            ))
            .push_bind(escaped)
            .push(" ESCAPE '\\'))");
        } else {
            qb.push(format!("(filename {} ", crate::db::like()))
                .push_bind(escaped.clone())
                .push(format!(" ESCAPE '\\' OR caption {} ", crate::db::like()))
                .push_bind(escaped.clone())
                .push(format!(" ESCAPE '\\' OR ai_summary {} ", crate::db::like()))
                .push_bind(escaped.clone())
                .push(format!(" ESCAPE '\\' OR auto_tags {} ", crate::db::like()))
                .push_bind(escaped.clone())
                .push(format!(" ESCAPE '\\' OR ocr_text {} ", crate::db::like()))
                .push_bind(escaped)
                .push(" ESCAPE '\\')");
        }
        qb.push(")");
    }

    qb.push(" ORDER BY date_taken DESC, id DESC LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);

    let mut photos = qb
        .build_query_as::<Photo>()
        .fetch_all(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    for p in &mut photos {
        p.normalize_display_fields();
    }

    Ok(Json(photos))
}

/// get_photo - Retrieves get photo.
pub async fn get_photo(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Photo>, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    super::ensure_photo_access_allowed(&state.db, &photo).await?;
    Ok(Json(photo))
}

/// get_photo_metadata - Retrieves photo metadata enriched with recognized people.
pub async fn get_photo_metadata(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let Json(photo) = get_photo(State(state.clone()), Path(id)).await?;

    #[derive(serde::Serialize, sqlx::FromRow)]
    struct PhotoPersonRow {
        id: i64,
        uuid: Option<String>,
        name: String,
        cover_face_thumbnail: Option<String>,
        face_box_json: Option<String>,
    }

    let people: Vec<PhotoPersonRow> = sqlx::query_as(
        r#"
        SELECT
            p.id,
            p.uuid,
            p.name,
            COALESCE(
                NULLIF(p.cover_face_thumbnail, ''),
                CASE
                    WHEN ph.uuid IS NOT NULL AND ph.uuid <> ''
                    THEN '/api/v1/photos/' || ph.uuid || '/thumbnail'
                    ELSE '/api/v1/photos/' || ph.id || '/thumbnail'
                END
            ) AS cover_face_thumbnail,
            pp.face_box_json
        FROM photo_people pp
        JOIN people p ON p.id = pp.person_id
        JOIN photos ph ON ph.id = pp.photo_id
        WHERE pp.photo_id = ?
        ORDER BY pp.confidence DESC, p.name ASC
        "#,
    )
    .bind(photo.id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut value = serde_json::to_value(&photo)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if let Some(obj) = value.as_object_mut() {
        obj.insert(
            "people".to_string(),
            serde_json::to_value(&people).unwrap_or_else(|_| serde_json::json!([])),
        );
    }

    Ok(Json(value))
}

// ponytail: canonicalize a user-supplied path to resolve `..` / symlinks.
// Returns Err if the path is invalid or doesn't exist.
/// safe_resolve - Performs safe resolve.
pub fn safe_resolve(path: &str) -> Result<PathBuf, (StatusCode, String)> {
    let raw = PathBuf::from(path);
    let canonical = raw
        .canonicalize()
        .map_err(|_| (StatusCode::BAD_REQUEST, format!("Invalid path: {}", path)))?;
    if !canonical.exists() {
        return Err((StatusCode::NOT_FOUND, "File not found".to_string()));
    }
    Ok(canonical)
}

// ponytail: ensure resolved path stays under an allowed directory root.
/// safe_resolve_under - Performs safe resolve under.
pub fn safe_resolve_under(
    path: &str,
    root: &std::path::Path,
) -> Result<PathBuf, (StatusCode, String)> {
    let resolved = safe_resolve(path)?;
    let canonical_root = root.canonicalize().map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            "Invalid root directory".to_string(),
        )
    })?;
    if !resolved.starts_with(&canonical_root) {
        return Err((
            StatusCode::FORBIDDEN,
            "Access denied: path traversal detected".to_string(),
        ));
    }
    Ok(resolved)
}

/// Resolve and validate a local file path against allowed library and upload roots to prevent path traversal attacks.
pub async fn safe_resolve_library_path(
    path: &str,
    state: &AppState,
) -> Result<PathBuf, (StatusCode, String)> {
    let canonical = safe_resolve(path)?;

    // Reject sensitive internal files (SQLite DBs, vault keys, encrypted blobs, dotfiles, source files)
    let file_name = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if file_name.starts_with('.')
        || file_name.ends_with(".db")
        || file_name.ends_with(".db-wal")
        || file_name.ends_with(".db-shm")
        || file_name.ends_with(".key")
        || file_name.ends_with(".prism_enc")
        || file_name.ends_with(".thumb_enc")
        || file_name.ends_with(".env")
        || file_name.ends_with(".toml")
        || file_name.ends_with(".rs")
    {
        return Err((
            StatusCode::FORBIDDEN,
            "Access denied: sensitive file type".to_string(),
        ));
    }

    // 1. Check configured media root directories (upload_dir, thumbnails_dir — never cwd)
    let allowed_roots = [
        state.config.upload_dir.clone(),
        state.config.thumbnails_dir.clone(),
    ];
    for root in &allowed_roots {
        if let Ok(canonical_root) = root.canonicalize() {
            if canonical.starts_with(&canonical_root) {
                return Ok(canonical);
            }
        }
    }

    // 2. Check registered external locations
    if let Ok(external_paths) = sqlx::query_scalar::<_, String>(
        "SELECT mount_path FROM external_locations WHERE enabled = 1",
    )
    .fetch_all(&state.db)
    .await
    {
        for ext in external_paths {
            if let Ok(canonical_ext) = PathBuf::from(ext).canonicalize() {
                if canonical.starts_with(&canonical_ext) {
                    return Ok(canonical);
                }
            }
        }
    }

    // 3. Check registered unlocked photos in database
    let raw_str = path.to_string();
    let canonical_str = canonical.to_string_lossy().to_string();
    let exists_in_db: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM photos WHERE (path = ? OR path = ?) AND is_locked = 0)",
    )
    .bind(&raw_str)
    .bind(&canonical_str)
    .fetch_one(&state.db)
    .await
    .unwrap_or(false);

    if exists_in_db {
        return Ok(canonical);
    }

    Err((
        StatusCode::FORBIDDEN,
        "Access denied: path is outside allowed library directories".to_string(),
    ))
}

fn is_previewable_media_ext(path: &std::path::Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "webp"
            | "gif"
            | "bmp"
            | "tiff"
            | "tif"
            | "heic"
            | "heif"
            | "avif"
            | "mp4"
            | "mov"
            | "m4v"
            | "avi"
            | "mkv"
            | "webm"
            | "3gp"
    )
}

fn is_in_browsable_user_root(canonical: &std::path::Path) -> bool {
    // Reject any hidden path component (e.g. .ssh, .config, .gnupg, .git)
    let has_hidden_component = canonical.components().any(|c| {
        if let std::path::Component::Normal(s) = c {
            s.to_str().is_some_and(|name| name.starts_with('.'))
        } else {
            false
        }
    });
    if has_hidden_component {
        return false;
    }

    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        if let Ok(canonical_home) = home.canonicalize() {
            if canonical.starts_with(&canonical_home) {
                return true;
            }
        }
    }

    let media_roots = ["/mnt", "/media", "/run/media", "/Volumes"];
    for root in &media_roots {
        if let Ok(canonical_root) = PathBuf::from(root).canonicalize() {
            if canonical.starts_with(&canonical_root) {
                return true;
            }
        }
    }

    false
}

/// Resolves a local file path for `/local` previews: allows anything in
/// `safe_resolve_library_path`, plus non-hidden image/video files under `$HOME`
/// or removable media mounts (`/mnt`, `/media`, `/run/media`, `/Volumes`) so
/// the upload file browser can preview files before they are imported.
pub async fn safe_resolve_preview_media_path(
    path: &str,
    state: &AppState,
) -> Result<PathBuf, (StatusCode, String)> {
    match safe_resolve_library_path(path, state).await {
        Ok(p) => Ok(p),
        Err(err) => {
            let canonical = safe_resolve(path)?;
            if is_previewable_media_ext(&canonical) && is_in_browsable_user_root(&canonical) {
                Ok(canonical)
            } else {
                Err(err)
            }
        }
    }
}

/// resolve_photo_path - Performs resolve photo path.
pub fn resolve_photo_path(raw_path: &str) -> Option<PathBuf> {
    let path = PathBuf::from(raw_path);
    if path.exists() {
        return Some(path);
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let alt1 = cwd.join(raw_path);
    if alt1.exists() {
        return Some(alt1);
    }
    let filename = PathBuf::from(raw_path)
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default();
    let alt2 = cwd.join("uploads").join(&filename);
    if alt2.exists() {
        return Some(alt2);
    }
    None
}

/// Resolution outcome for a photo's content location.
///
/// Vaulted photos keep their ciphertext at `<original>.prism_enc` after the
/// plaintext original is shredded on lock, so path resolution must consider
/// both siblings at every candidate location.
pub struct ResolvedPhotoContentPaths {
    /// Plaintext original if it exists on disk.
    pub plaintext: Option<PathBuf>,
    /// `.prism_enc` ciphertext if it exists on disk.
    pub encrypted: Option<PathBuf>,
}

/// Resolves a photo path to its plaintext and/or `.prism_enc` ciphertext.
///
/// Mirrors `resolve_photo_path`'s candidate strategy (raw path, cwd-relative,
/// uploads-relative), but accepts the `<candidate>.prism_enc` sibling when the
/// plaintext itself is gone — the steady state for photos locked into the
/// encrypted vault.
pub fn resolve_photo_content_paths(raw_path: &str) -> ResolvedPhotoContentPaths {
    let raw = PathBuf::from(raw_path);
    let filename = raw
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    let candidates = [
        raw.clone(),
        cwd.join(raw_path),
        cwd.join("uploads").join(&filename),
    ];

    for candidate in candidates {
        let enc = PathBuf::from(format!("{}.prism_enc", candidate.display()));
        if candidate.exists() {
            return ResolvedPhotoContentPaths {
                plaintext: Some(candidate),
                encrypted: enc.exists().then_some(enc),
            };
        }
        if enc.exists() {
            return ResolvedPhotoContentPaths {
                plaintext: None,
                encrypted: Some(enc),
            };
        }
    }

    ResolvedPhotoContentPaths {
        plaintext: None,
        encrypted: None,
    }
}

/// Content source for serving a photo, transparently decrypting vaulted files.
///
/// For locked photos the plaintext original has been shredded and replaced by
/// `<path>.prism_enc` ciphertext. Instead of writing decrypted data to disk
/// (zero-knowledge requirement), the ciphertext is decrypted into memory and
/// returned as full bytes for direct streaming in the response.
enum PhotoContent {
    /// Plaintext file on disk — stream it.
    File(PathBuf),
    /// Decrypted-in-memory bytes from a `.prism_enc` vault file.
    DecryptedBytes(Vec<u8>, String),
}

async fn resolve_photo_content(
    state: &AppState,
    photo_path: &str,
    is_locked: bool,
) -> Result<PhotoContent, (StatusCode, String)> {
    let resolved = resolve_photo_content_paths(photo_path);
    if resolved.plaintext.is_none() && resolved.encrypted.is_none() {
        return Err((StatusCode::NOT_FOUND, "Source file missing".to_string()));
    }

    // Vaulted photo: prefer decrypting the ciphertext so plaintext is never
    // re-materialized on disk. Legacy pre-vault locked photos (DB flag only,
    // no ciphertext) fall through to plaintext serving.
    if is_locked {
        if let Some(enc_path) = resolved.encrypted {
            let key = crate::routes::settings::vault_key_with_timeout(
                crate::routes::settings::vault_idle_timeout_secs(&state).await,
            )
            .ok_or((
                StatusCode::LOCKED,
                "Vault is locked. Unlock the vault to view this photo.".to_string(),
            ))?;
            let base = resolved.plaintext.clone().unwrap_or_else(|| {
                PathBuf::from(enc_path.to_string_lossy().trim_end_matches(".prism_enc"))
            });
            let bytes = tokio::task::spawn_blocking(move || {
                crate::services::vault_crypto::VaultManager::decrypt_file(
                    std::path::Path::new(&enc_path),
                    &key,
                )
            })
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .map_err(|e| (StatusCode::UNAUTHORIZED, e))?;
            let mime = mime_guess::from_path(&base)
                .first_or_octet_stream()
                .to_string();
            return Ok(PhotoContent::DecryptedBytes(bytes, mime));
        }
    }

    let real_path = resolved
        .plaintext
        .ok_or((StatusCode::NOT_FOUND, "Source file missing".to_string()))?;
    Ok(PhotoContent::File(real_path))
}

/// get_photo_file - Retrieves get photo file.
///
/// Plaintext originals go through the shared seekable responder so the route
/// advertises `Accept-Ranges` and answers `Range` with 206 — without it a
/// browser cannot seek into video and must buffer the whole file first.
/// Vault media is decrypted in memory, so it stays a whole-body response.
pub async fn get_photo_file(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;

    match resolve_photo_content(&state, &photo.path, photo.is_locked).await? {
        PhotoContent::File(file_path) => {
            crate::services::media_stream::serve_seekable_file(&headers, file_path).await
        }
        PhotoContent::DecryptedBytes(bytes, mime) => Ok(Response::builder()
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .header(header::CONTENT_LENGTH, bytes.len())
            .body(axum::body::Body::from(bytes))
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?),
    }
}

#[derive(Deserialize)]
pub struct ThumbnailQuery {
    pub size: Option<u32>,
}

/// Minimal row needed to serve a cached thumbnail. Fetching the full `Photo`
/// here would drag `ocr_bboxes`, `adjustments_json`, and the embedding payload
/// through SQLite for every grid tile — 50 times per page load.
#[derive(sqlx::FromRow)]
struct ThumbnailMeta {
    id: i64,
    hash: Option<String>,
    path: String,
    is_locked: bool,
    file_type: String,
    mime_type: String,
    duration: Option<f64>,
}

impl ThumbnailMeta {
    fn is_video(&self) -> bool {
        self.file_type == "video" || self.mime_type.starts_with("video/")
    }
}

async fn find_thumbnail_meta(
    db: &sqlx::SqlitePool,
    identifier: &str,
) -> Result<ThumbnailMeta, (StatusCode, String)> {
    const COLUMNS: &str = "id, hash, path, is_locked, file_type, mime_type, duration";
    let row = if let Ok(id_num) = identifier.parse::<i64>() {
        sqlx::query_as::<_, ThumbnailMeta>(&format!(
            "SELECT {COLUMNS} FROM photos WHERE id = ? OR uuid = ?"
        ))
        .bind(id_num)
        .bind(identifier)
        .fetch_optional(db)
        .await
    } else {
        sqlx::query_as::<_, ThumbnailMeta>(&format!("SELECT {COLUMNS} FROM photos WHERE uuid = ?"))
            .bind(identifier)
            .fetch_optional(db)
            .await
    }
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    row.ok_or((StatusCode::NOT_FOUND, "Photo not found".to_string()))
}

/// Streams a cached plaintext thumbnail with ETag / 304 handling.
async fn serve_cached_thumbnail(
    thumb_path: &std::path::Path,
    photo_id: i64,
    max_dim: u32,
    thumb_format: crate::services::thumbnail::ThumbFormat,
    hash: Option<&str>,
    headers: &HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let etag = format!(
        "\"thumb-{}-{}-{}-{}\"",
        photo_id,
        max_dim,
        thumb_format.as_str(),
        hash.unwrap_or("0")
    );
    if let Some(if_none_match) = headers.get(header::IF_NONE_MATCH) {
        if if_none_match == etag.as_str() {
            return Ok(Response::builder()
                .status(StatusCode::NOT_MODIFIED)
                .header(header::ETAG, etag)
                .header(
                    header::CACHE_CONTROL,
                    "private, max-age=86400, stale-while-revalidate=604800",
                )
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                .body(axum::body::Body::empty())
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?);
        }
    }

    let file = File::open(thumb_path)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Response::builder()
        .header(header::CONTENT_TYPE, thumb_format.content_type())
        .header(header::ETAG, etag)
        .header(
            header::CACHE_CONTROL,
            "private, max-age=86400, stale-while-revalidate=604800",
        )
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(axum::body::Body::from_stream(ReaderStream::new(file)))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?)
}

/// Decrypts a cached encrypted thumbnail and serves it from memory.
async fn serve_vault_thumbnail(
    state: &AppState,
    enc_thumb_path: &std::path::Path,
    thumb_format: crate::services::thumbnail::ThumbFormat,
) -> Result<Response, (StatusCode, String)> {
    let key = crate::routes::settings::vault_key_with_timeout(
        crate::routes::settings::vault_idle_timeout_secs(&state).await,
    )
    .ok_or((
        StatusCode::LOCKED,
        "Vault is locked. Unlock the vault to view this photo.".to_string(),
    ))?;
    let path = enc_thumb_path.to_path_buf();
    let plain = tokio::task::spawn_blocking(move || {
        crate::services::vault_crypto::VaultManager::decrypt_file(&path, &key)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Response::builder()
        .header(header::CONTENT_TYPE, thumb_format.content_type())
        .header(header::CACHE_CONTROL, "no-store, no-cache, must-revalidate")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(axum::body::Body::from(plain))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?)
}

/// get_photo_thumbnail - Retrieves photo thumbnail.
/// Implements fast-path cache hits (bypassing content resolution), conditional ETag matching,
/// fast single-pass video thumbnailing, and explicit dimension respect.
pub async fn get_photo_thumbnail(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<ThumbnailQuery>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let meta = find_thumbnail_meta(&state.db, &id).await?;

    let default_dim = match state.config.thumb_quality.as_str() {
        "fast" => 256,
        "quality" => 800,
        _ => 400,
    };
    let max_dim = query.size.unwrap_or(default_dim).clamp(64, 2048);
    let thumbnails_dir = state.config.thumbnails_dir.clone();
    let photo_id = meta.id;
    let thumb_quality = state.config.thumb_quality.clone();
    let is_video = meta.is_video();
    let video_duration = meta.duration;
    let thumb_format = if is_video {
        crate::services::thumbnail::ThumbFormat::Jpeg
    } else {
        crate::services::thumbnail::runtime_thumb_format()
    };

    let thumb_filename =
        crate::services::thumbnail::thumb_filename(photo_id, max_dim, thumb_format);
    let thumb_path = thumbnails_dir.join(&thumb_filename);

    // ── Fast path: Plaintext thumbnail already exists on disk ─────────
    if !meta.is_locked && thumb_path.exists() {
        return serve_cached_thumbnail(
            &thumb_path,
            photo_id,
            max_dim,
            thumb_format,
            meta.hash.as_deref(),
            &headers,
        )
        .await;
    }

    // ── Vault fast path: cached encrypted thumbnail exists ─────────────
    let enc_thumb_path = if meta.is_locked {
        let enc_thumb_filename =
            crate::services::thumbnail::vault_thumb_filename(photo_id, max_dim, thumb_format);
        Some(thumbnails_dir.join(&enc_thumb_filename))
    } else {
        None
    };
    if let Some(enc_thumb_path) = &enc_thumb_path {
        if enc_thumb_path.exists() {
            return serve_vault_thumbnail(&state, enc_thumb_path, thumb_format).await;
        }
    }

    // ── Cache miss: coalesce concurrent generations, then generate ─────
    // A miss costs a full read + decode of the original. The lightbox, its
    // neighbor prefetch and the grid can all request the same (photo, size)
    // at once, so late arrivals wait on the winner and then re-serve the
    // freshly written cache file instead of repeating the decode.
    let generation_lock = {
        let mut inflight = state.thumb_inflight.lock();
        inflight
            .entry((photo_id, max_dim))
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    };
    let _generation_guard = generation_lock.lock().await;

    // Double-check: another request may have finished generation while we waited.
    if !meta.is_locked && thumb_path.exists() {
        return serve_cached_thumbnail(
            &thumb_path,
            photo_id,
            max_dim,
            thumb_format,
            meta.hash.as_deref(),
            &headers,
        )
        .await;
    }
    if let Some(enc_thumb_path) = &enc_thumb_path {
        if enc_thumb_path.exists() {
            return serve_vault_thumbnail(&state, enc_thumb_path, thumb_format).await;
        }
    }

    let content = resolve_photo_content(&state, &meta.path, meta.is_locked).await?;

    let (target_path, thumb_bytes) = match content {
        PhotoContent::File(source_path) if is_video => {
            let target = tokio::task::spawn_blocking(move || {
                generate_video_thumbnail_with_duration(
                    &source_path,
                    &thumbnails_dir,
                    photo_id,
                    max_dim,
                    Some(&thumb_quality),
                    video_duration,
                )
            })
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            (target, None)
        }
        PhotoContent::File(source_path) => {
            let source_path_clone = source_path.clone();
            let target = tokio::task::spawn_blocking(move || {
                generate_thumbnail(
                    &source_path_clone,
                    &thumbnails_dir,
                    photo_id,
                    max_dim,
                    Some(&thumb_quality),
                )
            })
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .unwrap_or_else(|_| source_path.clone());
            (target, None)
        }
        PhotoContent::DecryptedBytes(bytes, _) => {
            let key = crate::routes::settings::vault_key_with_timeout(
                crate::routes::settings::vault_idle_timeout_secs(&state).await,
            )
            .ok_or((
                StatusCode::LOCKED,
                "Vault is locked. Unlock the vault to view this photo.".to_string(),
            ))?;
            let enc_thumb = tokio::task::spawn_blocking(move || {
                generate_vault_thumbnail(
                    &bytes,
                    &thumbnails_dir,
                    photo_id,
                    max_dim,
                    &key,
                    Some(&thumb_quality),
                )
            })
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            let enc_thumb_clone = enc_thumb.clone();
            let plain = tokio::task::spawn_blocking(move || {
                crate::services::vault_crypto::VaultManager::decrypt_file(
                    std::path::Path::new(&enc_thumb_clone),
                    &key,
                )
            })
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            (enc_thumb, Some(plain))
        }
    };

    // Drop the coalescing entry once no other request is queued on it, so the
    // map does not grow with every generated size.
    if Arc::strong_count(&generation_lock) == 1 {
        state.thumb_inflight.lock().remove(&(photo_id, max_dim));
    }

    if let Some(bytes) = thumb_bytes {
        Ok(Response::builder()
            .header(header::CONTENT_TYPE, thumb_format.content_type())
            .header(header::CACHE_CONTROL, "no-store, no-cache, must-revalidate")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(axum::body::Body::from(bytes))
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?)
    } else {
        let content_type = if target_path.extension().and_then(|e| e.to_str()) == Some("webp") {
            "image/webp"
        } else {
            "image/jpeg"
        };
        let etag = format!(
            "\"thumb-{}-{}-{}-{}\"",
            photo_id,
            max_dim,
            thumb_format.as_str(),
            meta.hash.as_deref().unwrap_or("0")
        );
        let file = File::open(&target_path)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        Ok(Response::builder()
            .header(header::CONTENT_TYPE, content_type)
            .header(header::ETAG, etag)
            .header(
                header::CACHE_CONTROL,
                "private, max-age=86400, stale-while-revalidate=604800",
            )
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(axum::body::Body::from_stream(ReaderStream::new(file)))
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?)
    }
}

#[derive(Debug, Deserialize)]
pub struct FaceCropQuery {
    #[serde(rename = "box")]
    pub face_box: Option<String>,
    pub size: Option<u32>,
}

/// get_photo_face_crop - Serves a padded square face-crop thumbnail for a photo,
/// caching the cropped JPEG on disk. Falls back to `get_photo_thumbnail` when
/// no valid bounding box is provided or for videos.
pub async fn get_photo_face_crop(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<FaceCropQuery>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let parsed_box = query.face_box.as_deref().and_then(|raw| {
        let parts: Vec<i64> = raw
            .split(',')
            .filter_map(|s| s.trim().parse::<i64>().ok())
            .collect();
        if parts.len() == 4 && parts[2] > 0 && parts[3] > 0 {
            Some([parts[0], parts[1], parts[2], parts[3]])
        } else {
            None
        }
    });

    let Some([bx, by, bw, bh]) = parsed_box else {
        return get_photo_thumbnail(
            State(state),
            Path(id),
            Query(ThumbnailQuery { size: query.size }),
            headers,
        )
        .await;
    };

    let meta = find_thumbnail_meta(&state.db, &id).await?;
    if meta.is_video() || meta.is_locked {
        return get_photo_thumbnail(
            State(state),
            Path(id),
            Query(ThumbnailQuery { size: query.size }),
            headers,
        )
        .await;
    }

    let target_size = query.size.unwrap_or(320).clamp(64, 640);
    let cache_filename = format!(
        "face_crop_{}_{}_{}_{}_{}_{}.jpg",
        meta.id, bx, by, bw, bh, target_size
    );
    let cache_path = state.config.thumbnails_dir.join(&cache_filename);

    if cache_path.exists() {
        let file = File::open(&cache_path)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        return Ok(Response::builder()
            .header(header::CONTENT_TYPE, "image/jpeg")
            .header(
                header::CACHE_CONTROL,
                "private, max-age=86400, stale-while-revalidate=604800",
            )
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(axum::body::Body::from_stream(ReaderStream::new(file)))
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?);
    }

    let source_path = match resolve_photo_content(&state, &meta.path, false).await {
        Ok(PhotoContent::File(path)) => path,
        _ => {
            return get_photo_thumbnail(
                State(state),
                Path(id),
                Query(ThumbnailQuery { size: query.size }),
                headers,
            )
            .await;
        }
    };

    let cache_path_clone = cache_path.clone();
    let jpeg_bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let img = crate::services::image_decode::decode_file(&source_path)?;
        let img_w = img.width() as i64;
        let img_h = img.height() as i64;
        if img_w <= 0 || img_h <= 0 {
            return Err("Empty image dimensions".to_string());
        }

        // Expand face box by ~75% (37.5% padding per side) into a square crop
        let side = ((bw.max(bh) as f32) * 1.75).round() as i64;
        let side = side.clamp(32, img_w.min(img_h).max(32));
        let cx = bx + bw / 2;
        let cy = by + bh / 2;
        let crop_x = (cx - side / 2).clamp(0, (img_w - side).max(0));
        let crop_y = (cy - side / 2).clamp(0, (img_h - side).max(0));
        let crop_w = side.min(img_w - crop_x).max(1) as u32;
        let crop_h = side.min(img_h - crop_y).max(1) as u32;

        let cropped = img.crop_imm(crop_x as u32, crop_y as u32, crop_w, crop_h);
        let resized = cropped.resize_to_fill(
            target_size,
            target_size,
            image::imageops::FilterType::Triangle,
        );

        let mut buf = std::io::Cursor::new(Vec::new());
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 86);
        encoder
            .encode_image(&resized.to_rgb8())
            .map_err(|e| format!("Failed to encode face crop JPEG: {e}"))?;
        let bytes = buf.into_inner();
        let _ = std::fs::write(&cache_path_clone, &bytes);
        Ok(bytes)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    match jpeg_bytes {
        Ok(bytes) => Ok(Response::builder()
            .header(header::CONTENT_TYPE, "image/jpeg")
            .header(
                header::CACHE_CONTROL,
                "private, max-age=86400, stale-while-revalidate=604800",
            )
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(axum::body::Body::from(bytes))
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?),
        Err(_) => {
            get_photo_thumbnail(
                State(state),
                Path(id),
                Query(ThumbnailQuery { size: query.size }),
                headers,
            )
            .await
        }
    }
}

/// get_photo_animated - Serves the short animated WebP hover preview for a
/// video, generating and caching it on first request.
pub async fn get_photo_animated(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Response, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    if !photo.is_video() {
        return Err((
            StatusCode::NOT_FOUND,
            "Animated previews exist only for videos".to_string(),
        ));
    }

    let source_path = match resolve_photo_content(&state, &photo.path, photo.is_locked).await? {
        PhotoContent::File(path) => path,
        // Locked media never writes plaintext derivatives to disk.
        PhotoContent::DecryptedBytes(..) => {
            return Err((
                StatusCode::NOT_FOUND,
                "Animated previews are unavailable for locked media".to_string(),
            ));
        }
    };

    let thumbnails_dir = state.config.thumbnails_dir.clone();
    let photo_id = photo.id;
    let preview_path = tokio::task::spawn_blocking(move || {
        generate_animated_preview(&source_path, &thumbnails_dir, photo_id)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let file = File::open(&preview_path)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "image/webp")
        .header(header::CACHE_CONTROL, "private, max-age=86400")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(axum::body::Body::from_stream(ReaderStream::new(file)))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?)
}

/// get_photo_motion - Streams the embedded or paired motion video for a Motion/Live Photo.
pub async fn get_photo_motion(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Response, (StatusCode, String)> {
    let photo = find_photo_by_id_or_uuid(&state.db, &id).await?;
    if !photo.is_motion_photo {
        return Err((
            StatusCode::NOT_FOUND,
            "Not a motion or live photo".to_string(),
        ));
    }

    let motion_path = photo
        .motion_video_path
        .as_deref()
        .filter(|p| !p.is_empty())
        .ok_or((
            StatusCode::NOT_FOUND,
            "Motion video path not found".to_string(),
        ))?;

    let resolved =
        resolve_photo_path(motion_path).unwrap_or_else(|| std::path::PathBuf::from(motion_path));

    let file = File::open(&resolved).await.map_err(|e| {
        (
            StatusCode::NOT_FOUND,
            format!("Motion video unavailable: {}", e),
        )
    })?;

    let content_type = if resolved
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("mov"))
        .unwrap_or(false)
    {
        "video/quicktime"
    } else {
        "video/mp4"
    };

    Ok(Response::builder()
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "private, max-age=86400")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(axum::body::Body::from_stream(ReaderStream::new(file)))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?)
}

#[derive(Deserialize)]
pub struct ServeLocalQuery {
    pub path: String,
    pub thumbnail: Option<bool>,
    pub size: Option<u32>,
}

/// serve_local_file - Performs serve local file.
pub async fn serve_local_file(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Query(query): Query<ServeLocalQuery>,
) -> Result<Response, (StatusCode, String)> {
    let file_path = safe_resolve_preview_media_path(&query.path, &state).await?;

    if query.thumbnail.unwrap_or(false) {
        let max_dim = query.size.unwrap_or(480).clamp(96, 768);
        let thumb_dir = state.config.thumbnails_dir.clone();
        let source_path = file_path.clone();
        let preview_path = tokio::task::spawn_blocking(move || {
            generate_cached_preview(&source_path, &thumb_dir, max_dim)
        })
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        let file = File::open(&preview_path)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        return Response::builder()
            .header(header::CONTENT_TYPE, "image/jpeg")
            .header(header::CACHE_CONTROL, "private, max-age=86400")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(axum::body::Body::from_stream(ReaderStream::new(file)))
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
    }

    serve_file_by_path(headers, file_path).await
}

/// serve_sample_image - Performs serve sample image.
pub async fn serve_sample_image(
    headers: axum::http::HeaderMap,
    Path(filename): Path<String>,
) -> Result<Response, (StatusCode, String)> {
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return Err((
            StatusCode::FORBIDDEN,
            "Access denied: invalid sample filename".to_string(),
        ));
    }

    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let candidates = [
        cwd.join("frontend/public/sample_images"),
        cwd.join("../frontend/public/sample_images"),
        cwd.join("sample_images"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../frontend/public/sample_images"),
    ];

    for sample_dir in &candidates {
        if sample_dir.exists() {
            if let Ok(p) =
                safe_resolve_under(&sample_dir.join(&filename).to_string_lossy(), sample_dir)
            {
                if p.exists() {
                    return serve_file_by_path(headers, p).await;
                }
            }
        }
    }

    Err((
        StatusCode::NOT_FOUND,
        format!("Sample image '{}' not found", filename),
    ))
}

/// serve_file_by_path - Performs serve file by path.
async fn serve_file_by_path(
    headers: axum::http::HeaderMap,
    file_path: PathBuf,
) -> Result<Response, (StatusCode, String)> {
    crate::services::media_stream::serve_seekable_file(&headers, file_path).await
}
