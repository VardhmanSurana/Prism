use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

use crate::models::Photo;
use crate::routes::auth::OptPrincipal;
use crate::services::library_scope::PhotoScope;
use crate::AppState;

#[derive(Deserialize)]
pub struct ExploreQuery {
    pub query: Option<String>,
    pub city: Option<String>,
    pub country: Option<String>,
    pub camera_make: Option<String>,
    pub limit: Option<i64>,
}

/// explore_photos - Performs explore photos.
pub async fn explore_photos(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
    Query(params): Query<ExploreQuery>,
) -> Result<Json<Vec<Photo>>, (StatusCode, String)> {
    let limit = params.limit.unwrap_or(50).clamp(1, 200);
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;

    let mut sql = format!(
        "SELECT {} FROM photos WHERE is_trash = 0 AND is_locked = 0",
        crate::models::PHOTO_LIST_COLUMNS
    );
    if scope.is_filtered() {
        sql.push_str(" AND (owner_id IS NULL OR owner_id = ?)");
    }
    if params.query.is_some() {
        sql.push_str(&format!(
            " AND (caption {l} ? OR location {l} ? OR auto_tags {l} ?)",
            l = crate::db::like()
        ));
    }
    if params.city.is_some() {
        sql.push_str(" AND city = ?");
    }
    if params.country.is_some() {
        sql.push_str(" AND country = ?");
    }
    if params.camera_make.is_some() {
        sql.push_str(" AND exif_make = ?");
    }

    sql.push_str(" ORDER BY date_taken DESC LIMIT ?");

    let mut query = sqlx::query_as::<_, Photo>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    if let Some(ref q) = params.query {
        let pattern = format!("%{}%", q);
        query = query
            .bind(pattern.clone())
            .bind(pattern.clone())
            .bind(pattern);
    }
    if let Some(ref c) = params.city {
        query = query.bind(c);
    }
    if let Some(ref co) = params.country {
        query = query.bind(co);
    }
    if let Some(ref make) = params.camera_make {
        query = query.bind(make);
    }
    query = query.bind(limit);

    let start_time = std::time::Instant::now();
    let mut photos = query
        .fetch_all(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    for p in &mut photos {
        p.normalize_display_fields();
    }

    let duration_ms = start_time.elapsed().as_secs_f64() * 1000.0;
    let meta = json!({
        "query": params.query.as_deref().unwrap_or(""),
        "results_count": photos.len(),
        "city": params.city.as_deref(),
        "country": params.country.as_deref(),
        "camera_make": params.camera_make.as_deref()
    })
    .to_string();

    let _ = state
        .telemetry
        .log_event(
            "backend",
            None,
            "search_query",
            Some("explore"),
            Some("search"),
            Some(&meta),
            Some("ok"),
            Some(duration_ms),
        )
        .await;

    Ok(Json(photos))
}

/// explore_insights - Performs explore insights.
pub async fn explore_insights(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
) -> Result<Json<Value>, (StatusCode, String)> {
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;
    let mut sql = format!(
        "SELECT {} FROM photos WHERE is_trash = 0 AND is_locked = 0",
        crate::models::PHOTO_LIST_COLUMNS
    );
    if scope.is_filtered() {
        sql.push_str(" AND (owner_id IS NULL OR owner_id = ?)");
    }
    let mut query = sqlx::query_as::<_, Photo>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    let photos = query.fetch_all(&state.db).await.unwrap_or_default();

    let mut cameras: HashMap<String, usize> = HashMap::new();
    let mut locations: HashMap<String, usize> = HashMap::new();
    let mut focal_lengths = Vec::new();
    let mut isos = Vec::new();

    for p in &photos {
        if let Some(ref make) = p.exif_make {
            if !make.trim().is_empty() {
                let model = p.exif_model.as_deref().unwrap_or("");
                let label = if !model.is_empty()
                    && !model.to_lowercase().starts_with(&make.to_lowercase())
                {
                    format!("{} {}", make, model)
                } else if !model.is_empty() {
                    model.to_string()
                } else {
                    make.clone()
                };
                *cameras.entry(label).or_insert(0) += 1;
            }
        }

        let loc = p
            .city
            .as_deref()
            .or(p.country.as_deref())
            .unwrap_or("")
            .trim();
        if !loc.is_empty() {
            *locations.entry(loc.to_string()).or_insert(0) += 1;
        }

        if let Some(f) = p.exif_focal_length {
            if f > 0.0 {
                focal_lengths.push(f);
            }
        }
        if let Some(iso) = p.exif_iso {
            if iso > 0 {
                isos.push(iso);
            }
        }
    }

    let mut cam_ranked: Vec<Value> = cameras
        .into_iter()
        .map(|(label, count)| json!({ "label": label, "count": count }))
        .collect();
    cam_ranked.sort_by(|a, b| b["count"].as_u64().cmp(&a["count"].as_u64()));
    cam_ranked.truncate(3);

    let mut loc_ranked: Vec<Value> = locations
        .into_iter()
        .map(|(label, count)| json!({ "label": label, "count": count }))
        .collect();
    loc_ranked.sort_by(|a, b| b["count"].as_u64().cmp(&a["count"].as_u64()));
    loc_ranked.truncate(3);

    let avg_iso = if !isos.is_empty() {
        Some(isos.iter().map(|&x| x as i64).sum::<i64>() / isos.len() as i64)
    } else {
        None
    };

    let avg_focal = if !focal_lengths.is_empty() {
        Some((focal_lengths.iter().sum::<f64>() / focal_lengths.len() as f64 * 10.0).round() / 10.0)
    } else {
        None
    };

    Ok(Json(json!({
        "photo_count": photos.len(),
        "cameras": cam_ranked,
        "locations": loc_ranked,
        "average_iso": avg_iso,
        "average_focal_length": avg_focal,
        "favorite_focal_length": avg_focal,
        "metadata_coverage": {
            "camera": photos.iter().filter(|p| p.exif_make.is_some()).count(),
            "focal_length": focal_lengths.len(),
            "iso": isos.len(),
            "location": photos.iter().filter(|p| p.city.is_some() || p.country.is_some()).count(),
        }
    })))
}

/// explore_themes - Performs explore themes.
pub async fn explore_themes(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
) -> Result<Json<Value>, (StatusCode, String)> {
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;
    let mut sql = format!(
        "SELECT {} FROM photos WHERE is_trash = 0 AND auto_tags IS NOT NULL AND auto_tags != ''",
        crate::models::PHOTO_LIST_COLUMNS
    );
    if scope.is_filtered() {
        sql.push_str(" AND (owner_id IS NULL OR owner_id = ?)");
    }
    let mut query = sqlx::query_as::<_, Photo>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    let photos = query.fetch_all(&state.db).await.unwrap_or_default();

    let mut tag_map: HashMap<String, Vec<Photo>> = HashMap::new();
    for p in photos {
        if let Some(ref json_str) = p.auto_tags {
            if let Ok(tags) = serde_json::from_str::<Vec<String>>(json_str) {
                for t in tags {
                    let clean = t.trim().to_lowercase();
                    if !clean.is_empty() {
                        tag_map.entry(clean).or_default().push(p.clone());
                    }
                }
            }
        }
    }

    let mut themes = Vec::new();
    for (tag, tag_photos) in tag_map {
        if tag_photos.len() >= 1 {
            themes.push(json!({
                "tag": tag,
                "count": tag_photos.len(),
                "photos": tag_photos.into_iter().take(6).collect::<Vec<_>>()
            }));
        }
    }

    themes.sort_by(|a, b| b["count"].as_u64().cmp(&a["count"].as_u64()));
    themes.truncate(12);

    Ok(Json(json!({ "themes": themes })))
}

/// explore_on_this_day - Photos taken on this calendar day in earlier years.
pub async fn explore_on_this_day(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
) -> Result<Json<Value>, (StatusCode, String)> {
    let now = chrono::Utc::now();
    let month_day = now.format("%m-%d").to_string();
    let year = now.format("%Y").to_string();
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;

    // ponytail: string-slice date match — stored timestamps are RFC3339 text ('T' + offset),
    // avoids SQLite datetime parsing quirks entirely
    let mut sql = String::from(
        "SELECT * FROM photos WHERE is_trash = 0 AND date_taken IS NOT NULL \
         AND substr(date_taken, 6, 5) = ? AND substr(date_taken, 1, 4) < ?",
    );
    if scope.is_filtered() {
        sql.push_str(" AND (owner_id IS NULL OR owner_id = ?)");
    }
    sql.push_str(" ORDER BY date_taken DESC LIMIT 60");
    let mut query = sqlx::query_as::<_, Photo>(&sql).bind(&month_day).bind(&year);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    let photos = query.fetch_all(&state.db).await.unwrap_or_default();

    let mut by_year: std::collections::BTreeMap<i32, Vec<Photo>> =
        std::collections::BTreeMap::new();
    for p in photos {
        if let Some(dt) = p.date_taken {
            let y = dt.format("%Y").to_string().parse().unwrap_or(0);
            by_year.entry(y).or_default().push(p);
        }
    }

    let items: Vec<Value> = by_year
        .into_iter()
        .rev()
        .map(|(y, photos)| {
            json!({
                "year": y,
                "photo_count": photos.len(),
                "photos": photos,
            })
        })
        .collect();

    Ok(Json(json!({ "items": items })))
}

/// explore_rediscover_prompts - Performs explore rediscover prompts.
pub async fn explore_rediscover_prompts(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
) -> Result<Json<Value>, (StatusCode, String)> {
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;
    let mut sql = String::from("SELECT * FROM photos WHERE is_trash = 0");
    if scope.is_filtered() {
        sql.push_str(" AND (owner_id IS NULL OR owner_id = ?)");
    }
    sql.push_str(" ORDER BY id DESC LIMIT 4");
    let mut query = sqlx::query_as::<_, Photo>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    let photos = query.fetch_all(&state.db).await.unwrap_or_default();

    let like = crate::db::like();
    let unnamed_count: i64 = if scope.is_filtered() {
        let sql = format!(
            "SELECT COUNT(DISTINCT p.id) FROM people p \
             JOIN photo_people pp ON pp.person_id = p.id \
             JOIN photos ph ON ph.id = pp.photo_id \
             WHERE (p.name IS NULL OR p.name {like} 'Person %' OR p.name = '') \
               AND (ph.owner_id IS NULL OR ph.owner_id = ?)"
        );
        sqlx::query_scalar(&sql)
            .bind(scope.owner_filter)
            .fetch_one(&state.db)
            .await
            .unwrap_or(0)
    } else {
        sqlx::query_scalar(&format!(
            "SELECT COUNT(*) FROM people WHERE name IS NULL OR name {like} 'Person %' OR name = ''"
        ))
        .fetch_one(&state.db)
        .await
        .unwrap_or(0)
    };

    Ok(Json(json!({
        "unnamed_faces_count": unnamed_count,
        "unalbumed_count": photos.len(),
        "blurry_count": 0,
        "missing_location_count": photos.iter().filter(|p| p.latitude.is_none()).count(),
        "sample_photos": photos
    })))
}

// ── Explore endpoints (Python-only, TODO stubs) ────────────────────────────

/// GET /api/v1/explore/timeline — Event-based timeline with cover photos.
pub async fn explore_timeline(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
) -> Json<Value> {
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;
    let mut sql = String::from("SELECT e.* FROM events e");
    if scope.is_filtered() {
        sql.push_str(
            " WHERE EXISTS (SELECT 1 FROM photos p WHERE p.event_id = e.id \
             AND (p.owner_id IS NULL OR p.owner_id = ?))",
        );
    }
    sql.push_str(" ORDER BY e.start_date DESC NULLS LAST");
    let mut query = sqlx::query_as::<_, crate::models::Event>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    let events = query.fetch_all(&state.db).await.unwrap_or_default();

    let mut timeline = Vec::new();
    for e in &events {
        let cover_url: Option<String> = if let Some(pid) = e.cover_photo_id {
            let cover_sql = if scope.is_filtered() {
                "SELECT path FROM photos WHERE id = ? AND (owner_id IS NULL OR owner_id = ?)"
            } else {
                "SELECT path FROM photos WHERE id = ?"
            };
            let mut cover_query = sqlx::query_scalar::<_, String>(cover_sql).bind(pid);
            if let Some(user_id) = scope.owner_filter {
                cover_query = cover_query.bind(user_id);
            }
            cover_query
                .fetch_optional(&state.db)
                .await
                .ok()
                .flatten()
        } else {
            None
        };

        timeline.push(json!({
            "id": e.id,
            "title": e.title,
            "event_type": e.event_type,
            "start_date": e.start_date,
            "end_date": e.end_date,
            "location": e.location,
            "summary": e.summary,
            "cover_url": cover_url,
        }));
    }

    Json(json!({ "events": timeline }))
}

/// GET /api/v1/explore/seasons — Seasonal photo grouping.
pub async fn explore_seasons(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
) -> Json<Value> {
    let season_map = json!({
        "3": "spring", "4": "spring", "5": "spring",
        "6": "summer", "7": "summer", "8": "summer",
        "9": "autumn", "10": "autumn", "11": "autumn",
        "12": "winter", "1": "winter", "2": "winter",
    });
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;

    let mut sql = format!(
        "SELECT {} FROM photos WHERE is_trash = 0 AND date_taken IS NOT NULL",
        crate::models::PHOTO_LIST_COLUMNS
    );
    if scope.is_filtered() {
        sql.push_str(" AND (owner_id IS NULL OR owner_id = ?)");
    }
    sql.push_str(" ORDER BY date_taken DESC");
    let mut query = sqlx::query_as::<_, crate::models::Photo>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    let photos = query.fetch_all(&state.db).await.unwrap_or_default();

    let mut buckets: std::collections::HashMap<String, Vec<Value>> =
        std::collections::HashMap::new();
    for photo in &photos {
        if let Some(ref dt) = photo.date_taken {
            let month = dt.format("%m").to_string().parse::<i32>().unwrap_or(1);
            let season = season_map
                .get(&month.to_string())
                .and_then(|v| v.as_str())
                .unwrap_or("unknown");
            let year = dt.format("%Y").to_string();
            let key = format!("{}_{}", season, year);
            buckets.entry(key).or_default().push(json!({
                "id": photo.id,
                "filename": photo.filename,
                "path": photo.path,
                "date_taken": photo.date_taken,
            }));
        }
    }

    let seasons: Vec<Value> = buckets
        .into_iter()
        .map(|(key, photos)| {
            let parts: Vec<&str> = key.split('_').collect();
            let season = parts.first().copied().unwrap_or("unknown");
            let year = parts.get(1).copied().unwrap_or("0");
            // Capitalise the first character without assuming the bucket key is
            // non-empty (it is derived from user-facing dates, not validated).
            let mut chars = season.chars();
            let label = match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            };
            json!({
                "label": format!("{label} {year}"),
                "season": season,
                "year": year.parse::<i32>().unwrap_or(0),
                "photo_count": photos.len(),
                "photos": photos.into_iter().take(6).collect::<Vec<_>>(),
            })
        })
        .collect();

    Json(json!({ "seasons": seasons }))
}

/// GET /api/v1/explore/activity — Recent activity timeline.
pub async fn explore_activity(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
) -> Json<Value> {
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;
    let mut sql = String::from("SELECT * FROM photos WHERE is_trash = 0");
    if scope.is_filtered() {
        sql.push_str(" AND (owner_id IS NULL OR owner_id = ?)");
    }
    sql.push_str(" ORDER BY id DESC LIMIT 12");
    let mut query = sqlx::query_as::<_, crate::models::Photo>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    let recent_photos = query.fetch_all(&state.db).await.unwrap_or_default();

    let mut activities = Vec::new();

    if !recent_photos.is_empty() {
        let locations: Vec<&str> = recent_photos
            .iter()
            .filter_map(|p| p.city.as_deref().or(p.country.as_deref()))
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .take(3)
            .collect();

        activities.push(json!({
            "id": "import-latest",
            "type": "import",
            "title": format!("Imported {} photos", recent_photos.len()),
            "subtitle": if locations.is_empty() { format!("{} new items", recent_photos.len()) } else { locations.join(", ") },
            "timestamp": recent_photos[0].upload_date,
            "photo_count": recent_photos.len(),
        }));
    }

    Json(json!({ "activities": activities }))
}

#[derive(Deserialize)]
pub struct CaptureActivityQuery {
    pub days: Option<i64>,
}

/// explore_capture_activity - Daily capture counts for the activity heatmap.
pub async fn explore_capture_activity(
    State(state): State<Arc<AppState>>,
    OptPrincipal(principal): OptPrincipal,
    Query(params): Query<CaptureActivityQuery>,
) -> Json<Value> {
    let days = params.days.unwrap_or(0).clamp(0, 3650);
    let scope = PhotoScope::for_principal(&state.db, principal.as_ref()).await;

    let mut sql = String::from(
        "SELECT substr(COALESCE(date_taken, upload_date), 1, 10), COUNT(*) FROM photos WHERE is_trash = 0",
    );
    if scope.is_filtered() {
        sql.push_str(" AND (owner_id IS NULL OR owner_id = ?)");
    }
    if days > 0 {
        // days is a clamped i64 interpolated below via bind — format! here builds the bind value only
        sql.push_str(" AND substr(COALESCE(date_taken, upload_date), 1, 10) >= date('now', ?)");
    }
    sql.push_str(" GROUP BY 1 ORDER BY 1");

    let mut query = sqlx::query_as::<_, (String, i64)>(&sql);
    if let Some(user_id) = scope.owner_filter {
        query = query.bind(user_id);
    }
    if days > 0 {
        query = query.bind(format!("-{} days", days));
    }
    let buckets = query.fetch_all(&state.db).await.unwrap_or_default();

    Json(json!({
        "days": days,
        "buckets": buckets.iter().map(|(d, c)| json!({ "date": d, "count": c })).collect::<Vec<_>>(),
        "total": buckets.iter().map(|(_, c)| c).sum::<i64>(),
    }))
}
