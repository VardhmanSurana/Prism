//! Auto albums for everyday users.
//!
//! * **Trips & events** — photos are grouped by capture time into sessions; busy
//!   sessions become events, and busy sessions on neighbouring days merge into
//!   one multi-day trip. Rows live in `events` (`is_auto = 1`) with membership in
//!   `photos.event_id`. Rebuilds keep event ids (and any story summary) stable
//!   and only write rows that changed. Manual events (`is_auto = 0`) and their
//!   photos are never touched.
//! * **Content categories** — each stored image embedding is compared with a few
//!   short text prompts per category ("a photo of a dog", "a receipt", ...) and
//!   against generic background prompts. A photo joins at most one category, in
//!   `photo_categories`; `photo_category_scan` records which photos were scored
//!   with which embedding engine so each photo is scored once.
//!
//! Everything runs locally, re-uses embeddings the worker already made, and is
//! safe to re-run at any time.

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime};
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tracing::{debug, info, warn};

use crate::services::{embeddings, inference_slot};

/// A new session starts after this long without a photo.
pub const SESSION_GAP_SECS: i64 = 12 * 3600;
/// Busy sessions this close together become one multi-day trip.
pub const TRIP_MERGE_GAP_SECS: i64 = 48 * 3600;
/// A session needs at least this many photos to count as an event.
pub const MIN_EVENT_PHOTOS: usize = 8;

// ── Capture times ────────────────────────────────────────────────────────────

/// parse_db_datetime - Parses the date formats found in `photos.date_taken`,
/// keeping the wall-clock time the photo was taken at.
pub fn parse_db_datetime(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.naive_local());
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y:%m:%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(dt);
        }
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(12, 0, 0))
}

/// filename_timestamp - Reads a capture time from phone-style file names such
/// as `20250604_171830.mp4`, `VID_20240101_101010.mp4` or `IMG-20240101-WA0003.jpg`.
pub fn filename_timestamp(filename: &str) -> Option<NaiveDateTime> {
    static FULL: OnceLock<Regex> = OnceLock::new();
    static DATE: OnceLock<Regex> = OnceLock::new();
    let full = FULL.get_or_init(|| {
        Regex::new(r"(?:^|\D)((?:19|20)\d{2})(\d{2})(\d{2})[_\-T ]?(\d{2})(\d{2})(\d{2})(?:\D|$)")
            .expect("valid regex")
    });
    let date = DATE.get_or_init(|| {
        Regex::new(r"(?:^|\D)((?:19|20)\d{2})(\d{2})(\d{2})(?:\D|$)").expect("valid regex")
    });
    let num = |c: &regex::Captures, i: usize| c[i].parse::<u32>().ok();
    if let Some(c) = full.captures(filename) {
        let day = NaiveDate::from_ymd_opt(c[1].parse().ok()?, num(&c, 2)?, num(&c, 3)?)?;
        return day.and_hms_opt(num(&c, 4)?, num(&c, 5)?, num(&c, 6)?);
    }
    let c = date.captures(filename)?;
    NaiveDate::from_ymd_opt(c[1].parse().ok()?, num(&c, 2)?, num(&c, 3)?)?.and_hms_opt(12, 0, 0)
}

/// effective_capture_time - When the photo was really taken.
///
/// The importer stores the import time in `date_taken` when a file has no
/// EXIF date (most videos), which is then identical to `upload_date`. Such a
/// value says nothing about when the photo was taken, so the file name is
/// used instead, and the photo is left out when that has no date either.
pub fn effective_capture_time(
    date_taken: Option<&str>,
    upload_date: Option<&str>,
    filename: &str,
) -> Option<NaiveDateTime> {
    let import_time = matches!(
        (date_taken, upload_date),
        (Some(t), Some(u)) if !t.trim().is_empty() && t.trim() == u.trim()
    );
    if !import_time {
        if let Some(t) = date_taken.and_then(parse_db_datetime) {
            return Some(t);
        }
    }
    filename_timestamp(filename)
}

// ── Trips & events ───────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct TimedPhoto {
    pub id: i64,
    pub at: NaiveDateTime,
    pub current_event: Option<i64>,
    pub place: Option<String>,
    pub is_favorite: bool,
}

/// group_events - Splits photos into sessions at long gaps, keeps the busy
/// ones, and merges busy sessions on neighbouring days into one trip (with
/// the quieter photos taken in between). Each group is in time order.
pub fn group_events(mut photos: Vec<TimedPhoto>) -> Vec<Vec<TimedPhoto>> {
    photos.sort_by(|a, b| a.at.cmp(&b.at).then(a.id.cmp(&b.id)));

    let mut sessions: Vec<Vec<TimedPhoto>> = Vec::new();
    for p in photos {
        let starts_new = match sessions.last() {
            Some(s) => (p.at - s[s.len() - 1].at).num_seconds() > SESSION_GAP_SECS,
            None => true,
        };
        if starts_new {
            sessions.push(Vec::new());
        }
        if let Some(s) = sessions.last_mut() {
            s.push(p);
        }
    }

    let mut events: Vec<Vec<TimedPhoto>> = Vec::new();
    // Quiet sessions since the last event; folded in if the trip continues.
    let mut between: Vec<TimedPhoto> = Vec::new();
    for s in sessions {
        if s.len() < MIN_EVENT_PHOTOS {
            if !events.is_empty() {
                between.extend(s);
            }
            continue;
        }
        let continues = events
            .last()
            .map(|e| (s[0].at - e[e.len() - 1].at).num_seconds() <= TRIP_MERGE_GAP_SECS)
            .unwrap_or(false);
        match events.last_mut() {
            Some(e) if continues => {
                e.append(&mut between);
                e.extend(s);
            }
            _ => {
                between.clear();
                events.push(s);
            }
        }
    }
    events
}

/// event_title - "Goa · Mar 2024", "26–27 Dec 2024" or "Thursday, 26 Dec 2024".
pub fn event_title(start: NaiveDateTime, end: NaiveDateTime, place: Option<&str>) -> String {
    let (sd, ed) = (start.date(), end.date());
    if let Some(p) = place.map(str::trim).filter(|p| !p.is_empty()) {
        return format!("{} · {}", p, sd.format("%b %Y"));
    }
    if sd == ed {
        sd.format("%A, %-d %b %Y").to_string()
    } else if sd.year() == ed.year() && sd.month() == ed.month() {
        format!("{}–{} {}", sd.day(), ed.day(), sd.format("%b %Y"))
    } else if sd.year() == ed.year() {
        format!(
            "{} – {} {}",
            sd.format("%-d %b"),
            ed.format("%-d %b"),
            sd.year()
        )
    } else {
        format!("{} – {}", sd.format("%-d %b %Y"), ed.format("%-d %b %Y"))
    }
}

fn most_common_place(group: &[TimedPhoto]) -> Option<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for p in group {
        if let Some(place) = p.place.as_deref() {
            *counts.entry(place).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
        .map(|(p, _)| p.to_string())
}

#[derive(Debug, Default, Serialize)]
pub struct EventStats {
    pub events: usize,
    pub trips: usize,
    pub photos_in_events: usize,
    pub photos_without_date: usize,
    pub photos_updated: usize,
    pub events_removed: usize,
}

/// rebuild_events - Recomputes automatic trips & events for the whole library.
pub async fn rebuild_events(db: &SqlitePool) -> Result<EventStats, String> {
    let err = |e: sqlx::Error| e.to_string();
    let rows = sqlx::query(
        "SELECT id, filename, CAST(date_taken AS TEXT) AS taken, CAST(upload_date AS TEXT) AS uploaded, \
                event_id, COALESCE(NULLIF(TRIM(location), ''), NULLIF(TRIM(city), '')) AS place, \
                COALESCE(is_favorite, 0) AS fav \
         FROM photos WHERE is_trash = 0 AND COALESCE(is_locked, 0) = 0",
    )
    .fetch_all(db)
    .await
    .map_err(err)?;

    let manual: HashSet<i64> =
        sqlx::query_scalar::<_, i64>("SELECT id FROM events WHERE COALESCE(is_auto, 0) = 0")
            .fetch_all(db)
            .await
            .map_err(err)?
            .into_iter()
            .collect();
    let old_auto: HashSet<i64> =
        sqlx::query_scalar::<_, i64>("SELECT id FROM events WHERE is_auto = 1")
            .fetch_all(db)
            .await
            .map_err(err)?
            .into_iter()
            .collect();

    let mut stats = EventStats::default();
    let mut current_of: HashMap<i64, Option<i64>> = HashMap::new();
    let mut candidates = Vec::new();
    for r in &rows {
        let id: i64 = r.try_get("id").map_err(err)?;
        let current: Option<i64> = r.try_get("event_id").ok().flatten();
        if current.map(|c| manual.contains(&c)).unwrap_or(false) {
            continue;
        }
        current_of.insert(id, current);
        let filename: String = r.try_get("filename").unwrap_or_default();
        let taken: Option<String> = r.try_get("taken").ok().flatten();
        let uploaded: Option<String> = r.try_get("uploaded").ok().flatten();
        match effective_capture_time(taken.as_deref(), uploaded.as_deref(), &filename) {
            Some(at) => candidates.push(TimedPhoto {
                id,
                at,
                current_event: current,
                place: r.try_get("place").ok().flatten(),
                is_favorite: r.try_get::<i64, _>("fav").unwrap_or(0) != 0,
            }),
            None => stats.photos_without_date += 1,
        }
    }

    let groups = group_events(candidates);
    let mut tx = db.begin().await.map_err(err)?;
    let mut claimed: HashSet<i64> = HashSet::new();
    let mut desired: HashMap<i64, i64> = HashMap::new();
    let ts = |t: NaiveDateTime| t.format("%Y-%m-%d %H:%M:%S").to_string();

    for group in &groups {
        // Keep the id of the old event most of these photos already belong to.
        let mut votes: HashMap<i64, usize> = HashMap::new();
        for p in group {
            if let Some(c) = p.current_event {
                if old_auto.contains(&c) && !claimed.contains(&c) {
                    *votes.entry(c).or_default() += 1;
                }
            }
        }
        let reuse = votes
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
            .map(|(id, _)| id);

        let (start, end) = (group[0].at, group[group.len() - 1].at);
        let place = most_common_place(group);
        let title = event_title(start, end, place.as_deref());
        let kind = if start.date() == end.date() {
            "day"
        } else {
            "trip"
        };
        let cover = group
            .iter()
            .find(|p| p.is_favorite)
            .unwrap_or(&group[group.len() / 2])
            .id;

        let event_id = match reuse {
            Some(id) => {
                sqlx::query(
                    "UPDATE events SET title = ?, event_type = ?, start_date = ?, end_date = ?, \
                     location = ?, cover_photo_id = ? WHERE id = ?",
                )
                .bind(&title)
                .bind(kind)
                .bind(ts(start))
                .bind(ts(end))
                .bind(&place)
                .bind(cover)
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(err)?;
                id
            }
            None => sqlx::query(
                "INSERT INTO events (title, event_type, start_date, end_date, location, cover_photo_id, is_auto) \
                 VALUES (?, ?, ?, ?, ?, ?, 1)",
            )
            .bind(&title)
            .bind(kind)
            .bind(ts(start))
            .bind(ts(end))
            .bind(&place)
            .bind(cover)
            .execute(&mut *tx)
            .await
            .map_err(err)?
            .last_insert_rowid(),
        };
        claimed.insert(event_id);
        for p in group {
            desired.insert(p.id, event_id);
        }
        stats.events += 1;
        stats.photos_in_events += group.len();
        if kind == "trip" {
            stats.trips += 1;
        }
    }

    for (photo_id, current) in &current_of {
        let want = desired.get(photo_id).copied();
        if want != *current {
            sqlx::query("UPDATE photos SET event_id = ? WHERE id = ?")
                .bind(want)
                .bind(photo_id)
                .execute(&mut *tx)
                .await
                .map_err(err)?;
            stats.photos_updated += 1;
        }
    }
    // Trashed or locked photos never belong to an automatic event.
    sqlx::query(
        "UPDATE photos SET event_id = NULL WHERE (is_trash = 1 OR COALESCE(is_locked, 0) = 1) \
         AND event_id IN (SELECT id FROM events WHERE is_auto = 1)",
    )
    .execute(&mut *tx)
    .await
    .map_err(err)?;
    for stale in old_auto.difference(&claimed) {
        sqlx::query("UPDATE photos SET event_id = NULL WHERE event_id = ?")
            .bind(stale)
            .execute(&mut *tx)
            .await
            .map_err(err)?;
        sqlx::query("DELETE FROM events WHERE id = ? AND is_auto = 1")
            .bind(stale)
            .execute(&mut *tx)
            .await
            .map_err(err)?;
        stats.events_removed += 1;
    }
    tx.commit().await.map_err(err)?;
    Ok(stats)
}

// ── Content categories ───────────────────────────────────────────────────────

pub struct ContentCategory {
    pub key: &'static str,
    pub prompts: &'static [&'static str],
}

/// Categories offered as smart albums. Keys match `SYSTEM_SMART_ALBUMS`.
pub const CONTENT_CATEGORIES: &[ContentCategory] = &[
    ContentCategory {
        key: "pets",
        prompts: &[
            "a photo of a dog",
            "a photo of a cat",
            "a photo of a pet animal",
        ],
    },
    ContentCategory {
        key: "food",
        prompts: &[
            "a photo of food",
            "a plate of food on a table",
            "a photo of a meal",
        ],
    },
    ContentCategory {
        key: "documents",
        prompts: &[
            "a photo of a receipt",
            "a photo of a printed document",
            "a photo of an identity card",
            "a photo of a page of text",
        ],
    },
    ContentCategory {
        key: "selfies",
        prompts: &["a selfie", "a close-up selfie of a person's face"],
    },
    ContentCategory {
        key: "nature",
        prompts: &[
            "a landscape photo of nature",
            "a photo of mountains",
            "a photo of a beach",
            "a photo of a forest",
            "a photo of a sunset",
        ],
    },
];

/// Everyday scenes that belong to no category; a category must beat these.
const BACKGROUND_PROMPTS: &[&str] = &[
    "a photo",
    "a photo of people",
    "a photo of a person",
    "a group photo of friends",
    "a photo of a building",
    "a photo of a room",
    "a photo of a street",
    "a photo of a car",
    "a photo of an object",
    "a photo of a plant",
];

/// Minimum cosine similarity to the winning category's best prompt.
pub const MIN_CATEGORY_SCORE: f32 = 0.05;
/// How far the winning category must beat the best background prompt.
/// Tuned on a real SigLIP 2 library (Dec 2026): 0.0 put ~1 in 3 photos in a
/// category; 0.015 keeps only clear matches. Precision over recall — a wrong
/// photo in "Pets" is worse than a missing one.
pub const MIN_CATEGORY_MARGIN: f32 = 0.015;

pub struct PromptBank {
    pub categories: Vec<(&'static str, Vec<Vec<f32>>)>,
    pub background: Vec<Vec<f32>>,
    pub dim: usize,
}

fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
    v.iter_mut().for_each(|x| *x /= norm);
    v
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn best(img: &[f32], prompts: &[Vec<f32>]) -> f32 {
    prompts.iter().map(|t| dot(img, t)).fold(f32::MIN, f32::max)
}

/// category_scores - (best category, its score, best background score).
pub fn category_scores(img: &[f32], bank: &PromptBank) -> Option<(&'static str, f32, f32)> {
    let img = normalize(img.to_vec());
    let background = best(&img, &bank.background);
    bank.categories
        .iter()
        .map(|(key, prompts)| (*key, best(&img, prompts)))
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(Ordering::Equal))
        .map(|(key, score)| (key, score, background))
}

/// classify_embedding - The category a photo belongs to, if any.
pub fn classify_embedding(img: &[f32], bank: &PromptBank) -> Option<(&'static str, f32)> {
    let (key, score, background) = category_scores(img, bank)?;
    (score >= MIN_CATEGORY_SCORE && score - background >= MIN_CATEGORY_MARGIN)
        .then_some((key, score))
}

pub fn decode_embedding(blob: &[u8]) -> Vec<f32> {
    let (chunks, _) = blob.as_chunks::<4>();
    chunks.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

/// build_prompt_bank - Embeds every prompt with the active text model (blocking).
pub fn build_prompt_bank() -> Result<PromptBank, String> {
    let mut categories = Vec::with_capacity(CONTENT_CATEGORIES.len());
    for c in CONTENT_CATEGORIES {
        let mut vecs = Vec::with_capacity(c.prompts.len());
        for p in c.prompts {
            vecs.push(normalize(embeddings::embed_text_query(p)?));
        }
        categories.push((c.key, vecs));
    }
    let background = BACKGROUND_PROMPTS
        .iter()
        .map(|p| embeddings::embed_text_query(p).map(normalize))
        .collect::<Result<Vec<_>, _>>()?;
    let dim = background.first().map(Vec::len).unwrap_or(0);
    Ok(PromptBank {
        categories,
        background,
        dim,
    })
}

/// The prompt bank for one embedding engine, kept for the life of the process.
type PromptCache = Mutex<Option<(String, Arc<PromptBank>)>>;

async fn prompt_bank(engine: &str) -> Result<Arc<PromptBank>, String> {
    static CACHE: OnceLock<PromptCache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    {
        let guard = cache
            .lock()
            .map_err(|_| "prompt cache poisoned".to_string())?;
        if let Some((cached_engine, bank)) = guard.as_ref() {
            if cached_engine == engine {
                return Ok(Arc::clone(bank));
            }
        }
    }
    let _slot = inference_slot::acquire("auto_albums").await;
    let bank = tokio::task::spawn_blocking(build_prompt_bank)
        .await
        .map_err(|e| e.to_string())??;
    let bank = Arc::new(bank);
    *cache
        .lock()
        .map_err(|_| "prompt cache poisoned".to_string())? =
        Some((engine.to_string(), Arc::clone(&bank)));
    Ok(bank)
}

/// classify_new_photos - Scores every photo that has an embedding but has not
/// been scored with the current engine yet.
pub async fn classify_new_photos(db: &SqlitePool) -> Result<Value, String> {
    let err = |e: sqlx::Error| e.to_string();
    let engine = embeddings::active_engine().as_str();
    const PENDING: &str = "FROM photos p WHERE p.embedding_blob IS NOT NULL AND NOT EXISTS \
        (SELECT 1 FROM photo_category_scan s WHERE s.photo_id = p.id AND s.engine = ?)";

    let pending: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) {PENDING}"))
        .bind(engine)
        .fetch_one(db)
        .await
        .map_err(err)?;
    if pending == 0 {
        return Ok(json!({ "engine": engine, "classified": 0 }));
    }

    let bank = prompt_bank(engine).await?;
    let mut classified = 0usize;
    let mut found: HashMap<&str, usize> = HashMap::new();
    loop {
        let rows = sqlx::query(&format!(
            "SELECT p.id, p.embedding_blob {PENDING} LIMIT 500"
        ))
        .bind(engine)
        .fetch_all(db)
        .await
        .map_err(err)?;
        if rows.is_empty() {
            break;
        }
        let mut tx = db.begin().await.map_err(err)?;
        for r in rows {
            let photo_id: i64 = r.try_get("id").map_err(err)?;
            let blob: Vec<u8> = r.try_get("embedding_blob").unwrap_or_default();
            let embedding = decode_embedding(&blob);
            let hit = (embedding.len() == bank.dim)
                .then(|| classify_embedding(&embedding, &bank))
                .flatten();
            sqlx::query("DELETE FROM photo_categories WHERE photo_id = ?")
                .bind(photo_id)
                .execute(&mut *tx)
                .await
                .map_err(err)?;
            if let Some((key, score)) = hit {
                sqlx::query(
                    "INSERT INTO photo_categories (photo_id, category, score) VALUES (?, ?, ?)",
                )
                .bind(photo_id)
                .bind(key)
                .bind(score)
                .execute(&mut *tx)
                .await
                .map_err(err)?;
                *found.entry(key).or_default() += 1;
            }
            sqlx::query(
                "INSERT INTO photo_category_scan (photo_id, engine, scanned_at) VALUES (?, ?, CURRENT_TIMESTAMP) \
                 ON CONFLICT(photo_id) DO UPDATE SET engine = excluded.engine, scanned_at = excluded.scanned_at",
            )
            .bind(photo_id)
            .bind(engine)
            .execute(&mut *tx)
            .await
            .map_err(err)?;
            classified += 1;
        }
        tx.commit().await.map_err(err)?;
    }
    Ok(json!({ "engine": engine, "classified": classified, "found": found }))
}

// ── Running ──────────────────────────────────────────────────────────────────

/// refresh - Rebuilds trips & events and scores new photos; reports both.
pub async fn refresh(db: &SqlitePool) -> Value {
    let events = match rebuild_events(db).await {
        Ok(stats) => json!(stats),
        Err(e) => {
            warn!("[AutoAlbums] event rebuild failed: {}", e);
            json!({ "error": e })
        }
    };
    let categories = match classify_new_photos(db).await {
        Ok(v) => v,
        Err(e) => {
            // Usually just "no embedding model installed"; trips still work.
            debug!("[AutoAlbums] categories skipped: {}", e);
            json!({ "skipped": e })
        }
    };
    json!({ "events": events, "categories": categories })
}

/// spawn_auto_album_loop - Refreshes auto albums shortly after startup and
/// then every 30 minutes. Cheap when nothing changed.
pub fn spawn_auto_album_loop(db: SqlitePool) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(90)).await;
        loop {
            let report = refresh(&db).await;
            info!("[AutoAlbums] refreshed: {}", report);
            tokio::time::sleep(Duration::from_secs(30 * 60)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        parse_db_datetime(s).unwrap()
    }

    fn photos(start: &str, count: usize, step_mins: i64, first_id: i64) -> Vec<TimedPhoto> {
        (0..count)
            .map(|i| TimedPhoto {
                id: first_id + i as i64,
                at: at(start) + chrono::Duration::minutes(step_mins * i as i64),
                current_event: None,
                place: None,
                is_favorite: false,
            })
            .collect()
    }

    #[test]
    fn parses_library_date_formats() {
        assert_eq!(at("2024-12-26 08:10:57").to_string(), "2024-12-26 08:10:57");
        assert_eq!(
            at("2026-12-13T19:29:18.910153809+00:00").to_string(),
            "2026-12-13 19:29:18.910153809"
        );
        assert!(parse_db_datetime("not a date").is_none());
    }

    #[test]
    fn import_time_is_replaced_by_filename_date() {
        let t = "2026-12-13T19:29:18.910153809+00:00";
        assert_eq!(
            effective_capture_time(Some(t), Some(t), "20260604_171830.mp4")
                .unwrap()
                .to_string(),
            "2026-06-04 17:18:30"
        );
        assert!(effective_capture_time(Some(t), Some(t), "DSCN4309.MP4").is_none());
        assert_eq!(
            effective_capture_time(Some("2024-12-26 08:10:57"), Some(t), "DSCN4362.JPG")
                .unwrap()
                .to_string(),
            "2024-12-26 08:10:57"
        );
        assert_eq!(
            filename_timestamp("IMG-20240101-WA0003.jpg")
                .unwrap()
                .to_string(),
            "2024-01-01 12:00:00"
        );
        assert!(filename_timestamp("DSCN4309.JPG").is_none());
    }

    #[test]
    fn busy_neighbouring_days_merge_into_a_trip() {
        let mut all = photos("2024-12-26 08:00:00", 10, 5, 1);
        all.extend(photos("2024-12-26 20:00:00", 2, 5, 100)); // quiet evening
        all.extend(photos("2024-12-27 11:00:00", 10, 5, 200));
        all.extend(photos("2025-01-04 15:00:00", 3, 5, 300)); // too few
        all.extend(photos("2025-02-01 09:00:00", 9, 5, 400));
        let groups = group_events(all);
        assert_eq!(groups.len(), 2);
        assert_eq!(
            groups[0].len(),
            22,
            "trip keeps the quiet evening in between"
        );
        assert_eq!(groups[1].len(), 9);
    }

    #[test]
    fn titles_read_naturally() {
        assert_eq!(
            event_title(at("2024-12-26 08:00:00"), at("2024-12-26 18:00:00"), None),
            "Thursday, 26 Dec 2024"
        );
        assert_eq!(
            event_title(at("2024-12-26 08:00:00"), at("2024-12-27 18:00:00"), None),
            "26–27 Dec 2024"
        );
        assert_eq!(
            event_title(at("2024-12-30 08:00:00"), at("2025-01-02 18:00:00"), None),
            "30 Dec 2024 – 2 Jan 2025"
        );
        assert_eq!(
            event_title(
                at("2024-03-02 08:00:00"),
                at("2024-03-04 18:00:00"),
                Some("Goa")
            ),
            "Goa · Mar 2024"
        );
    }

    #[test]
    fn category_needs_to_beat_background() {
        let bank = PromptBank {
            categories: vec![("pets", vec![vec![1.0, 0.0, 0.0]])],
            background: vec![vec![0.0, 1.0, 0.0]],
            dim: 3,
        };
        assert_eq!(
            classify_embedding(&[0.9, 0.1, 0.0], &bank).map(|h| h.0),
            Some("pets")
        );
        assert!(classify_embedding(&[0.1, 0.9, 0.0], &bank).is_none());
    }

    async fn insert_photo(db: &SqlitePool, name: &str, taken: &str) -> i64 {
        sqlx::query(
            "INSERT INTO photos (filename, path, width, height, aspect_ratio, date_taken, upload_date, is_trash, is_locked) \
             VALUES (?, ?, 100, 100, 1.0, ?, '2026-12-13 10:00:00', 0, 0)",
        )
        .bind(name)
        .bind(format!("/uploads/{name}"))
        .bind(taken)
        .execute(db)
        .await
        .unwrap()
        .last_insert_rowid()
    }

    #[tokio::test]
    async fn rebuild_is_stable_and_respects_trash_and_manual_events() {
        let db = crate::db::init_db("sqlite::memory:").await.unwrap();
        let mut ids = Vec::new();
        for i in 0..10 {
            ids.push(
                insert_photo(
                    &db,
                    &format!("a{i}.jpg"),
                    &format!("2024-12-26 08:{:02}:00", i * 5),
                )
                .await,
            );
        }
        let first = rebuild_events(&db).await.unwrap();
        assert_eq!((first.events, first.photos_in_events), (1, 10));
        let event_id: i64 = sqlx::query_scalar("SELECT id FROM events WHERE is_auto = 1")
            .fetch_one(&db)
            .await
            .unwrap();

        // Second run changes nothing and keeps the id.
        let second = rebuild_events(&db).await.unwrap();
        assert_eq!((second.events, second.photos_updated), (1, 0));
        let again: i64 = sqlx::query_scalar("SELECT id FROM events WHERE is_auto = 1")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(event_id, again);

        // Trashing photos below the minimum dissolves the event.
        sqlx::query("UPDATE photos SET is_trash = 1 WHERE id IN (?, ?, ?)")
            .bind(ids[0])
            .bind(ids[1])
            .bind(ids[2])
            .execute(&db)
            .await
            .unwrap();
        let third = rebuild_events(&db).await.unwrap();
        assert_eq!((third.events, third.events_removed), (0, 1));
        let assigned: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE event_id IS NOT NULL")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(assigned, 0);

        // Photos in a manual event are left alone.
        let manual = sqlx::query("INSERT INTO events (title, is_auto) VALUES ('Wedding', 0)")
            .execute(&db)
            .await
            .unwrap()
            .last_insert_rowid();
        sqlx::query("UPDATE photos SET event_id = ? WHERE id = ?")
            .bind(manual)
            .bind(ids[5])
            .execute(&db)
            .await
            .unwrap();
        rebuild_events(&db).await.unwrap();
        let kept: Option<i64> = sqlx::query_scalar("SELECT event_id FROM photos WHERE id = ?")
            .bind(ids[5])
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(kept, Some(manual));
    }

    /// Prints category scores for a real library so thresholds can be tuned:
    /// `PRISM_TUNE_DB=/path/copy.db cargo test tune_categories -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn tune_categories() {
        let Ok(path) = std::env::var("PRISM_TUNE_DB") else {
            return;
        };
        let db = SqlitePool::connect(&format!("sqlite://{path}?mode=ro"))
            .await
            .unwrap();
        let bank = tokio::task::spawn_blocking(build_prompt_bank)
            .await
            .unwrap()
            .unwrap();
        let rows = sqlx::query(
            "SELECT id, filename, file_type, COALESCE(LENGTH(ocr_text), 0) AS ocr, embedding_blob \
             FROM photos WHERE is_trash = 0 AND embedding_blob IS NOT NULL",
        )
        .fetch_all(&db)
        .await
        .unwrap();
        for r in rows {
            let blob: Vec<u8> = r.get("embedding_blob");
            let v = decode_embedding(&blob);
            if v.len() != bank.dim {
                continue;
            }
            let (key, score, bg) = category_scores(&v, &bank).unwrap();
            println!(
                "TUNE\t{}\t{}\t{}\t{}\t{key}\t{score:.4}\t{bg:.4}",
                r.get::<i64, _>("id"),
                r.get::<String, _>("filename"),
                r.get::<String, _>("file_type"),
                r.get::<i64, _>("ocr"),
            );
        }
    }
}
