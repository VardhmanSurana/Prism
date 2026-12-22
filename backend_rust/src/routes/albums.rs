use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

use crate::models::{Album, Photo};
use crate::routes::auth::OptPrincipal;
use crate::services::library_scope::PhotoScope;
use crate::AppState;

#[derive(Deserialize)]
pub struct CreateAlbumRequest {
    pub name: String,
    pub r#type: Option<String>,
    pub is_smart: Option<bool>,
    pub smart_rules: Option<String>,
}

#[derive(Deserialize)]
pub struct RenameAlbumRequest {
    pub name: String,
}

#[derive(Deserialize)]
pub struct AlbumPhotosRequest {
    pub photo_ids: Vec<Value>,
}

#[derive(Deserialize)]
pub struct SetCoverRequest {
    pub photo_id: Value,
}

/// find_album_by_id_or_uuid - Performs find album by id or uuid.
pub async fn find_album_by_id_or_uuid(
    db: &sqlx::SqlitePool,
    identifier: &str,
) -> Result<Album, (StatusCode, String)> {
    let mut album_opt = None;
    if let Ok(id_num) = identifier.parse::<i64>() {
        album_opt = sqlx::query_as::<_, Album>("SELECT * FROM albums WHERE id = ? OR uuid = ?")
            .bind(id_num)
            .bind(identifier)
            .fetch_optional(db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }
    if album_opt.is_none() {
        album_opt = sqlx::query_as::<_, Album>("SELECT * FROM albums WHERE uuid = ?")
            .bind(identifier)
            .fetch_optional(db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }

    album_opt.ok_or((StatusCode::NOT_FOUND, "Album not found".to_string()))
}

/// list_albums - Lists user-created (non-smart) albums.
pub async fn list_albums(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
) -> Result<Json<Vec<Album>>, (StatusCode, String)> {
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;
    let mut albums = if let Some(uid) = scope.owner_filter {
        // Keep an album visible when it is empty or holds at least one photo
        // the caller may see.
        sqlx::query_as::<_, Album>(
            "SELECT a.* FROM albums a WHERE COALESCE(a.is_smart, 0) = 0 \
             AND (NOT EXISTS (SELECT 1 FROM photo_albums pa WHERE pa.album_id = a.id) \
                  OR EXISTS (SELECT 1 FROM photo_albums pa JOIN photos p ON p.id = pa.photo_id \
                             WHERE pa.album_id = a.id AND p.is_trash = 0 \
                               AND (p.owner_id IS NULL OR p.owner_id = ?))) \
             ORDER BY a.name ASC",
        )
        .bind(uid)
        .fetch_all(&state.db)
        .await
    } else {
        sqlx::query_as::<_, Album>(
            "SELECT * FROM albums WHERE COALESCE(is_smart, 0) = 0 ORDER BY name ASC",
        )
        .fetch_all(&state.db)
        .await
    }
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    // Report only the photos the caller can see in each album.
    if let Some(uid) = scope.owner_filter {
        for album in &mut albums {
            album.photo_count = sqlx::query_scalar(
                "SELECT COUNT(*) FROM photo_albums pa JOIN photos p ON p.id = pa.photo_id \
                 WHERE pa.album_id = ? AND p.is_trash = 0 \
                   AND (p.owner_id IS NULL OR p.owner_id = ?)",
            )
            .bind(album.id)
            .bind(uid)
            .fetch_one(&state.db)
            .await
            .unwrap_or(0);
        }
    }

    Ok(Json(albums))
}

/// System smart album definitions — filters are evaluated against the photos table.
struct SystemSmartAlbum {
    key: &'static str,
    name: &'static str,
    filter: &'static str,
}

const SYSTEM_SMART_ALBUMS: &[SystemSmartAlbum] = &[
    SystemSmartAlbum {
        key: "favorites",
        name: "Favorites & Starred",
        filter: "is_favorite = 1",
    },
    SystemSmartAlbum {
        key: "videos",
        name: "Videos",
        filter: "mime_type {like} 'video/%'",
    },
    SystemSmartAlbum {
        key: "recent",
        name: "Recently Added",
        filter: "date(COALESCE(date_taken, date)) >= date('now', '-30 days')",
    },
    SystemSmartAlbum {
        key: "pets",
        name: "Pets",
        filter: "id IN (SELECT photo_id FROM photo_categories WHERE category = 'pets')",
    },
    SystemSmartAlbum {
        key: "food",
        name: "Food",
        filter: "id IN (SELECT photo_id FROM photo_categories WHERE category = 'food')",
    },
    SystemSmartAlbum {
        key: "selfies",
        name: "Selfies",
        filter: "id IN (SELECT photo_id FROM photo_categories WHERE category = 'selfies')",
    },
    SystemSmartAlbum {
        key: "nature",
        name: "Nature & Landscapes",
        filter: "id IN (SELECT photo_id FROM photo_categories WHERE category = 'nature')",
    },
    SystemSmartAlbum {
        key: "panoramas",
        name: "Panoramas & Ultra-Wide",
        filter: "aspect_ratio > 2.5",
    },
    SystemSmartAlbum {
        key: "screenshots",
        name: "Screenshots & Captures",
        filter: "(filename {like} '%creenshot%' OR filename {like} '%Screen Shot%')",
    },
    SystemSmartAlbum {
        key: "documents",
        name: "Receipts & Documents",
        filter: "(mime_type {like} 'application/%' OR filename {like} '%.pdf' \
                 OR LENGTH(ocr_text) > 300 \
                 OR id IN (SELECT photo_id FROM photo_categories WHERE category = 'documents'))",
    },
    SystemSmartAlbum {
        key: "places",
        name: "Places & Geotags",
        filter: "(latitude IS NOT NULL AND longitude IS NOT NULL)",
    },
];

/// smart_filter - Maps a smart album key to its SQL predicate, with the
/// case-insensitive match operator filled in for this database.
fn smart_filter(smart_type: &str) -> String {
    let filter = SYSTEM_SMART_ALBUMS
        .iter()
        .find(|def| def.key == smart_type)
        .map(|def| def.filter)
        .unwrap_or("1=1");
    filter.replace("{like}", crate::db::like())
}

/// photo_thumbnail_url - Builds the canonical thumbnail URL for a photo row.
fn photo_thumbnail_url(uuid: Option<&str>, id: i64) -> String {
    match uuid {
        Some(uuid) if !uuid.is_empty() => format!("/api/v1/photos/{}/thumbnail", uuid),
        _ => format!("/api/v1/photos/{}/thumbnail", id),
    }
}

/// list_smart_albums - Returns system smart albums with live counts and covers,
/// plus any user-defined smart albums stored in the database.
pub async fn list_smart_albums(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
) -> Result<Json<Vec<Value>>, (StatusCode, String)> {
    let mut albums: Vec<Value> = Vec::new();
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;

    for def in SYSTEM_SMART_ALBUMS.iter() {
        let filter = def.filter.replace("{like}", crate::db::like());
        let (count, cover): (i64, Option<(Option<String>, i64)>) =
            if let Some(uid) = scope.owner_filter {
                let count: i64 = sqlx::query_scalar(&format!(
                    "SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND COALESCE(is_locked, 0) = 0 AND ({filter}) \
                     AND (owner_id IS NULL OR owner_id = ?)"
                ))
                .bind(uid)
                .fetch_one(&state.db)
                .await
                .unwrap_or(0);
                let cover: Option<(Option<String>, i64)> = sqlx::query_as(&format!(
                    "SELECT uuid, id FROM photos WHERE is_trash = 0 AND COALESCE(is_locked, 0) = 0 AND ({filter}) \
                     AND (owner_id IS NULL OR owner_id = ?) \
                     ORDER BY date_taken DESC NULLS LAST, id DESC LIMIT 1"
                ))
                .bind(uid)
                .fetch_optional(&state.db)
                .await
                .unwrap_or(None);
                (count, cover)
            } else {
                let count: i64 = sqlx::query_scalar(&format!(
                    "SELECT COUNT(*) FROM photos WHERE is_trash = 0 AND COALESCE(is_locked, 0) = 0 AND ({filter})"
                ))
                .fetch_one(&state.db)
                .await
                .unwrap_or(0);
                let cover: Option<(Option<String>, i64)> = sqlx::query_as(&format!(
                    "SELECT uuid, id FROM photos WHERE is_trash = 0 AND COALESCE(is_locked, 0) = 0 AND ({filter}) \
                     ORDER BY date_taken DESC NULLS LAST, id DESC LIMIT 1"
                ))
                .fetch_optional(&state.db)
                .await
                .unwrap_or(None);
                (count, cover)
            };

        if count == 0 {
            continue;
        }

        albums.push(json!({
            "id": def.key,
            "uuid": Value::Null,
            "name": def.name,
            "type": "smart",
            "is_smart": true,
            "smart_type": def.key,
            "cover_url": cover.map(|(uuid, id)| photo_thumbnail_url(uuid.as_deref(), id)),
            "photo_count": count,
        }));
    }

    let stored =
        sqlx::query_as::<_, Album>("SELECT * FROM albums WHERE is_smart = 1 ORDER BY name ASC")
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();

    for album in stored {
        let key = album
            .smart_type
            .clone()
            .unwrap_or_else(|| album.name.clone());
        if SYSTEM_SMART_ALBUMS.iter().any(|def| def.key == key) {
            continue;
        }
        let visible_count = if let Some(uid) = scope.owner_filter {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM photo_albums pa JOIN photos p ON p.id = pa.photo_id \
                 WHERE pa.album_id = ? AND p.is_trash = 0 \
                   AND (p.owner_id IS NULL OR p.owner_id = ?)",
            )
            .bind(album.id)
            .bind(uid)
            .fetch_one(&state.db)
            .await
            .unwrap_or(0)
        } else {
            album.photo_count
        };
        if scope.owner_filter.is_some() && album.photo_count > 0 && visible_count == 0 {
            continue;
        }
        albums.push(json!({
            "id": album.uuid.clone().unwrap_or(key.clone()),
            "uuid": album.uuid,
            "name": album.name,
            "type": "smart",
            "is_smart": true,
            "smart_type": key,
            "cover_url": album.cover_url,
            "photo_count": visible_count,
        }));
    }

    albums.extend(event_albums(&state.db, &scope).await);

    Ok(Json(albums))
}

/// event_albums - Automatic trips & events as smart albums (`smart_type`
/// `event-<id>`, `category` "event"), newest first.
async fn event_albums(db: &sqlx::SqlitePool, scope: &PhotoScope) -> Vec<Value> {
    // (id, title, event_type, start, end, photo count, cover uuid, cover id)
    type EventRow = (
        i64,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        i64,
        Option<String>,
        Option<i64>,
    );
    let rows: Vec<EventRow> = if let Some(uid) = scope.owner_filter {
        sqlx::query_as(
            "SELECT e.id, e.title, e.event_type, CAST(e.start_date AS TEXT), CAST(e.end_date AS TEXT), \
                    COUNT(p.id), \
                    (SELECT c.uuid FROM photos c WHERE c.id = e.cover_photo_id \
                       AND (c.owner_id IS NULL OR c.owner_id = ?)), e.cover_photo_id \
             FROM events e JOIN photos p ON p.event_id = e.id \
             WHERE p.is_trash = 0 AND COALESCE(p.is_locked, 0) = 0 \
               AND (p.owner_id IS NULL OR p.owner_id = ?) \
             GROUP BY e.id ORDER BY e.start_date DESC",
        )
        .bind(uid)
        .bind(uid)
        .fetch_all(db)
        .await
        .unwrap_or_default()
    } else {
        sqlx::query_as(
            "SELECT e.id, e.title, e.event_type, CAST(e.start_date AS TEXT), CAST(e.end_date AS TEXT), \
                    COUNT(p.id), \
                    (SELECT c.uuid FROM photos c WHERE c.id = e.cover_photo_id), e.cover_photo_id \
             FROM events e JOIN photos p ON p.event_id = e.id \
             WHERE p.is_trash = 0 AND COALESCE(p.is_locked, 0) = 0 \
             GROUP BY e.id ORDER BY e.start_date DESC",
        )
        .fetch_all(db)
        .await
        .unwrap_or_default()
    };

    rows.into_iter()
        .map(|(id, title, kind, start, end, count, cover_uuid, cover_id)| {
            let key = format!("event-{id}");
            json!({
                "id": key,
                "uuid": Value::Null,
                "name": title,
                "type": "smart",
                "is_smart": true,
                "smart_type": key,
                "category": "event",
                "event_id": id,
                "event_type": kind,
                "start_date": start,
                "end_date": end,
                "cover_url": cover_id.map(|cid| photo_thumbnail_url(cover_uuid.as_deref(), cid)),
                "photo_count": count,
            })
        })
        .collect()
}

/// POST /api/v1/albums/smart/refresh — Rebuild trips & events and sort new
/// photos into content albums now, instead of waiting for the background run.
pub async fn refresh_auto_albums(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(crate::services::auto_albums::refresh(&state.db).await)
}

/// get_album_photos - Retrieves get album photos.
pub async fn get_album_photos(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    OptPrincipal(principal): OptPrincipal,
) -> Result<Json<Vec<Photo>>, (StatusCode, String)> {
    let album = find_album_by_id_or_uuid(&state.db, &id).await?;
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;

    let mut photos = if let Some(uid) = scope.owner_filter {
        sqlx::query_as::<_, Photo>(
            "SELECT p.* FROM photos p JOIN photo_albums pa ON p.id = pa.photo_id \
             WHERE pa.album_id = ? AND p.is_trash = 0 \
               AND (p.owner_id IS NULL OR p.owner_id = ?) \
             ORDER BY p.date_taken DESC",
        )
        .bind(album.id)
        .bind(uid)
        .fetch_all(&state.db)
        .await
    } else {
        sqlx::query_as::<_, Photo>(
            "SELECT p.* FROM photos p JOIN photo_albums pa ON p.id = pa.photo_id WHERE pa.album_id = ? AND p.is_trash = 0 ORDER BY p.date_taken DESC"
        )
        .bind(album.id)
        .fetch_all(&state.db)
        .await
    }
    .unwrap_or_default();

    for p in &mut photos {
        let p_key = p.uuid.as_deref().unwrap_or(&p.id.to_string()).to_string();
        if p.url.is_none() || p.url.as_deref().unwrap_or("").is_empty() {
            p.url = Some(format!("/api/v1/photos/{}/thumbnail", p_key));
        }
    }

    Ok(Json(photos))
}

/// get_memories_highlights - Retrieves get memories highlights.
pub async fn get_memories_highlights(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
) -> Result<Json<Vec<Value>>, (StatusCode, String)> {
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;
    let mut photos = if let Some(uid) = scope.owner_filter {
        sqlx::query_as::<_, Photo>(
            "SELECT * FROM photos WHERE is_trash = 0 AND (owner_id IS NULL OR owner_id = ?) \
             ORDER BY date_taken DESC LIMIT 20",
        )
        .bind(uid)
        .fetch_all(&state.db)
        .await
    } else {
        sqlx::query_as::<_, Photo>(
            "SELECT * FROM photos WHERE is_trash = 0 ORDER BY date_taken DESC LIMIT 20",
        )
        .fetch_all(&state.db)
        .await
    }
    .unwrap_or_default();

    for p in &mut photos {
        let p_key = p.uuid.as_deref().unwrap_or(&p.id.to_string()).to_string();
        if p.url.is_none() || p.url.as_deref().unwrap_or("").is_empty() {
            p.url = Some(format!("/api/v1/photos/{}/thumbnail", p_key));
        }
    }

    let mut highlights = Vec::new();
    if !photos.is_empty() {
        let cover_key = photos[0]
            .uuid
            .as_deref()
            .unwrap_or(&photos[0].id.to_string())
            .to_string();
        highlights.push(json!({
            "id": "otd_2025",
            "title": "On This Day",
            "subtitle": format!("{} photos from past moments", photos.len()),
            "type": "on_this_day",
            "photo_count": photos.len(),
            "cover_url": format!("/api/v1/photos/{}/thumbnail", cover_key),
            "photos": photos
        }));
    }

    Ok(Json(highlights))
}

/// create_album - Handles create album.
pub async fn create_album(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<CreateAlbumRequest>,
) -> Result<Json<Album>, (StatusCode, String)> {
    let album_type = payload.r#type.unwrap_or_else(|| "custom".to_string());
    let is_smart = payload.is_smart.unwrap_or(false);
    let new_uuid = Uuid::new_v4().to_string();

    let id_result = sqlx::query(
        "INSERT INTO albums (uuid, name, type, is_smart, smart_rules, photo_count) VALUES (?, ?, ?, ?, ?, 0)"
    )
    .bind(&new_uuid)
    .bind(&payload.name)
    .bind(&album_type)
    .bind(is_smart)
    .bind(&payload.smart_rules)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let id = crate::db::last_insert_id(&id_result);

    let album = sqlx::query_as::<_, Album>("SELECT * FROM albums WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    crate::services::webhooks::WebhookService::dispatch_event(
        &state.db,
        "album.created",
        serde_json::json!({
            "id": album.id,
            "uuid": album.uuid,
            "name": album.name,
            "type": album.r#type
        }),
    )
    .await;

    Ok(Json(album))
}

/// rename_album - Performs rename album.
pub async fn rename_album(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<RenameAlbumRequest>,
) -> Result<Json<Album>, (StatusCode, String)> {
    let album = find_album_by_id_or_uuid(&state.db, &id).await?;
    sqlx::query("UPDATE albums SET name = ? WHERE id = ?")
        .bind(&payload.name)
        .bind(album.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let updated = sqlx::query_as::<_, Album>("SELECT * FROM albums WHERE id = ?")
        .bind(album.id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(updated))
}

/// add_photos_to_album - Performs add photos to album.
pub async fn add_photos_to_album(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    OptPrincipal(principal): OptPrincipal,
    Json(payload): Json<AlbumPhotosRequest>,
) -> Result<Json<Album>, (StatusCode, String)> {
    let album = find_album_by_id_or_uuid(&state.db, &id).await?;
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;

    for item in payload.photo_ids {
        let pid_opt = if let Some(n) = item.as_i64() {
            Some(n)
        } else if let Some(s) = item.as_str() {
            if let Ok(photo) = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, s).await {
                Some(photo.id)
            } else {
                None
            }
        } else {
            None
        };

        if let Some(pid) = pid_opt {
            // A caller cannot pull another account's photo into their album.
            if scope.is_filtered() {
                let owner = match crate::services::library_scope::owner_of(
                    &state.db,
                    &pid.to_string(),
                )
                .await
                {
                    Ok(Some(owner)) => owner,
                    _ => continue,
                };
                if !scope.allows(owner) {
                    continue;
                }
            }
            sqlx::query(&crate::db::insert_ignore(
                "INSERT OR IGNORE INTO photo_albums (photo_id, album_id) VALUES (?, ?)",
            ))
            .bind(pid)
            .bind(album.id)
            .execute(&state.db)
            .await
            .ok();
        }
    }

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photo_albums WHERE album_id = ?")
        .bind(album.id)
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);

    sqlx::query("UPDATE albums SET photo_count = ? WHERE id = ?")
        .bind(count as i32)
        .bind(album.id)
        .execute(&state.db)
        .await
        .ok();

    let updated = sqlx::query_as::<_, Album>("SELECT * FROM albums WHERE id = ?")
        .bind(album.id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(updated))
}

/// remove_photos_from_album - Deletes remove photos from album.
pub async fn remove_photos_from_album(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<AlbumPhotosRequest>,
) -> Result<Json<Album>, (StatusCode, String)> {
    let album = find_album_by_id_or_uuid(&state.db, &id).await?;

    for item in payload.photo_ids {
        let pid_opt = if let Some(n) = item.as_i64() {
            Some(n)
        } else if let Some(s) = item.as_str() {
            if let Ok(photo) = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, s).await {
                Some(photo.id)
            } else {
                None
            }
        } else {
            None
        };

        if let Some(pid) = pid_opt {
            sqlx::query("DELETE FROM photo_albums WHERE album_id = ? AND photo_id = ?")
                .bind(album.id)
                .bind(pid)
                .execute(&state.db)
                .await
                .ok();
        }
    }

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photo_albums WHERE album_id = ?")
        .bind(album.id)
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);

    sqlx::query("UPDATE albums SET photo_count = ? WHERE id = ?")
        .bind(count as i32)
        .bind(album.id)
        .execute(&state.db)
        .await
        .ok();

    let updated = sqlx::query_as::<_, Album>("SELECT * FROM albums WHERE id = ?")
        .bind(album.id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(updated))
}

/// set_album_cover - Updates set album cover.
pub async fn set_album_cover(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<SetCoverRequest>,
) -> Result<Json<Album>, (StatusCode, String)> {
    let album = find_album_by_id_or_uuid(&state.db, &id).await?;

    let photo_key = if let Some(n) = payload.photo_id.as_i64() {
        n.to_string()
    } else if let Some(s) = payload.photo_id.as_str() {
        s.to_string()
    } else {
        return Err((StatusCode::BAD_REQUEST, "Invalid photo_id".to_string()));
    };

    let cover_url = format!("/api/v1/photos/{}/thumbnail", photo_key);

    sqlx::query("UPDATE albums SET cover_url = ? WHERE id = ?")
        .bind(&cover_url)
        .bind(album.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let updated = sqlx::query_as::<_, Album>("SELECT * FROM albums WHERE id = ?")
        .bind(album.id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(updated))
}

/// delete_album - Deletes delete album.
pub async fn delete_album(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let album = find_album_by_id_or_uuid(&state.db, &id).await?;

    sqlx::query("DELETE FROM photo_albums WHERE album_id = ?")
        .bind(album.id)
        .execute(&state.db)
        .await
        .ok();

    sqlx::query("DELETE FROM albums WHERE id = ?")
        .bind(album.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(
        json!({ "id": album.id, "uuid": album.uuid, "status": "deleted" }),
    ))
}

// ── Smart album photo retrieval (Python-only, TODO stubs) ──────────────────

/// GET /api/v1/albums/smart/photos — Get photos in a smart album by album_id query param.
pub async fn get_smart_album_photos_by_id(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Json<Value> {
    let album_id = params
        .get("album_id")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let limit: i64 = params
        .get("limit")
        .and_then(|s| s.parse().ok())
        .unwrap_or(100);
    let offset: i64 = params
        .get("offset")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;

    let photos = if let Some(uid) = scope.owner_filter {
        sqlx::query_as::<_, crate::models::Photo>(
            "SELECT p.* FROM photos p
             JOIN photo_albums pa ON pa.photo_id = p.id
             WHERE pa.album_id = ? AND p.is_trash = 0
               AND (p.owner_id IS NULL OR p.owner_id = ?)
             ORDER BY p.date_taken DESC NULLS LAST
             LIMIT ? OFFSET ?",
        )
        .bind(album_id)
        .bind(uid)
        .bind(limit)
        .bind(offset)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
    } else {
        sqlx::query_as::<_, crate::models::Photo>(
            "SELECT p.* FROM photos p
             JOIN photo_albums pa ON pa.photo_id = p.id
             WHERE pa.album_id = ? AND p.is_trash = 0
             ORDER BY p.date_taken DESC NULLS LAST
             LIMIT ? OFFSET ?",
        )
        .bind(album_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
    };

    Json(json!({
        "photos": photos.iter().map(|p| json!({
            "id": p.id, "uuid": p.uuid, "filename": p.filename, "path": p.path,
            "url": photo_thumbnail_url(p.uuid.as_deref(), p.id),
            "date_taken": p.date_taken, "width": p.width, "height": p.height,
        })).collect::<Vec<_>>(),
        "total": photos.len(),
        "offset": offset,
        "limit": limit,
        "album_id": album_id,
    }))
}

/// GET /api/v1/albums/smart/:smart_type/photos — Get photos in a fixed smart album.
pub async fn get_smart_album_photos(
    State(state): State<Arc<AppState>>,
    Path(smart_type): Path<String>,
    OptPrincipal(principal): OptPrincipal,
) -> Json<Value> {
    let limit: i64 = 1000;
    let event_id = smart_type
        .strip_prefix("event-")
        .and_then(|id| id.parse::<i64>().ok());
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;

    let photos = if let Some(event_id) = event_id {
        // Trips read in the order they happened.
        if let Some(uid) = scope.owner_filter {
            sqlx::query_as::<_, crate::models::Photo>(
                "SELECT * FROM photos WHERE is_trash = 0 AND COALESCE(is_locked, 0) = 0 AND event_id = ? \
                 AND (owner_id IS NULL OR owner_id = ?) \
                 ORDER BY date_taken ASC, id ASC LIMIT ?",
            )
            .bind(event_id)
            .bind(uid)
            .bind(limit)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default()
        } else {
            sqlx::query_as::<_, crate::models::Photo>(
                "SELECT * FROM photos WHERE is_trash = 0 AND COALESCE(is_locked, 0) = 0 AND event_id = ? \
                 ORDER BY date_taken ASC, id ASC LIMIT ?",
            )
            .bind(event_id)
            .bind(limit)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default()
        }
    } else if let Some(uid) = scope.owner_filter {
        sqlx::query_as::<_, crate::models::Photo>(&format!(
            "SELECT * FROM photos WHERE is_trash = 0 AND COALESCE(is_locked, 0) = 0 AND ({}) \
             AND (owner_id IS NULL OR owner_id = ?) \
             ORDER BY date_taken DESC NULLS LAST, id DESC LIMIT ?",
            smart_filter(&smart_type)
        ))
        .bind(uid)
        .bind(limit)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
    } else {
        sqlx::query_as::<_, crate::models::Photo>(&format!(
            "SELECT * FROM photos WHERE is_trash = 0 AND COALESCE(is_locked, 0) = 0 AND ({}) \
             ORDER BY date_taken DESC NULLS LAST, id DESC LIMIT ?",
            smart_filter(&smart_type)
        ))
        .bind(limit)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
    };

    Json(json!({
        "photos": photos.iter().map(|p| json!({
            "id": p.id, "uuid": p.uuid, "filename": p.filename, "path": p.path,
            "url": photo_thumbnail_url(p.uuid.as_deref(), p.id),
            "width": p.width, "height": p.height, "aspect_ratio": p.aspect_ratio,
            "date": p.date, "date_taken": p.date_taken, "mime_type": p.mime_type,
            "is_favorite": p.is_favorite,
        })).collect::<Vec<_>>(),
        "total": photos.len(),
        "smart_type": smart_type,
    }))
}

/// POST /api/v1/albums/smart/reclassify — Re-run content classification on all photos.
pub async fn reclassify_all_photos(State(state): State<Arc<AppState>>) -> Json<Value> {
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE is_trash = 0")
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);

    // ponytail: reclassification calls ML service for each photo without auto_tags
    let photos = sqlx::query_as::<_, crate::models::Photo>(
        "SELECT * FROM photos WHERE is_trash = 0 AND (auto_tags IS NULL OR auto_tags = '')",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut updated = 0;
    for photo in &photos {
        if let Ok(resp) = state.ml_client.get_vision_caption(&photo.path).await {
            if let Some(_tags) = resp.tags.first() {
                let tags_json = serde_json::to_string(&resp.tags).unwrap_or_default();
                sqlx::query("UPDATE photos SET auto_tags = ?, updated_at = ? WHERE id = ?")
                    .bind(&tags_json)
                    .bind(chrono::Utc::now())
                    .bind(photo.id)
                    .execute(&state.db)
                    .await
                    .ok();
                updated += 1;
            }
        }
    }

    Json(json!({
        "status": "success",
        "total": total,
        "updated": updated,
    }))
}
