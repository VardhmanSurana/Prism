//! One gentle memory a day.
//!
//! Picks a single memory for a given local date, in this order:
//!
//! 1. **On this day** — photos taken on the same day in an earlier year
//!    ("3 years ago today"). The year with the most photos wins.
//! 2. **Trip anniversary** — a trip or event that started within a few days of
//!    this date in an earlier year ("Your trip, 1 year ago").
//! 3. **Rediscover** — an older trip or event, chosen by the date so the same
//!    one is shown all day and a different one tomorrow.
//!
//! Trashed and locked photos never appear. Memories the user hides are stored
//! in `memory_hidden` and never come back.

use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use sqlx::{Row, SqlitePool};

use crate::services::auto_albums::parse_db_datetime;

/// How many days either side of the date a trip anniversary may fall on.
pub const ANNIVERSARY_WINDOW_DAYS: i64 = 3;
/// A rediscovered event must be at least this old.
pub const REDISCOVER_MIN_AGE_DAYS: i64 = 60;
/// On-this-day needs this many photos to be worth showing.
pub const MIN_ON_THIS_DAY_PHOTOS: i64 = 3;
const MAX_PHOTOS: i64 = 60;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MemoryPhoto {
    pub id: i64,
    pub uuid: Option<String>,
    pub filename: String,
    pub url: String,
    pub date_taken: Option<String>,
    pub mime_type: Option<String>,
    pub width: i64,
    pub height: i64,
    pub is_favorite: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Memory {
    /// Stable id; pass it to `POST /memories/hide`.
    pub key: String,
    /// `on_this_day` | `trip_anniversary` | `rediscover`
    pub kind: &'static str,
    pub title: String,
    pub subtitle: String,
    pub years_ago: Option<i32>,
    pub event_id: Option<i64>,
    pub photo_count: usize,
    pub cover_url: Option<String>,
    pub photos: Vec<MemoryPhoto>,
}

fn years_ago_label(n: i32) -> String {
    if n == 1 {
        "1 year ago".to_string()
    } else {
        format!("{n} years ago")
    }
}

fn thumb(uuid: Option<&str>, id: i64) -> String {
    match uuid {
        Some(u) if !u.is_empty() => format!("/api/v1/photos/{u}/thumbnail"),
        _ => format!("/api/v1/photos/{id}/thumbnail"),
    }
}

const VISIBLE: &str = "is_trash = 0 AND COALESCE(is_locked, 0) = 0";

/// Extra predicate for per-user libraries; binds the owner id first.
fn owner_predicate(owner: Option<i64>) -> &'static str {
    if owner.is_some() {
        " AND (owner_id IS NULL OR owner_id = ?)"
    } else {
        ""
    }
}

async fn count_where(
    db: &SqlitePool,
    owner: Option<i64>,
    filter: &str,
    bind: &[String],
) -> usize {
    let sql = format!(
        "SELECT COUNT(*) FROM photos WHERE {VISIBLE}{} AND ({filter})",
        owner_predicate(owner)
    );
    let mut q = sqlx::query_scalar::<_, i64>(&sql);
    if let Some(user_id) = owner {
        q = q.bind(user_id);
    }
    for b in bind {
        q = q.bind(b);
    }
    q.fetch_one(db).await.unwrap_or(0).max(0) as usize
}

async fn photos_where(
    db: &SqlitePool,
    owner: Option<i64>,
    filter: &str,
    bind: &[String],
) -> Vec<MemoryPhoto> {
    let sql = format!(
        "SELECT id, uuid, filename, CAST(date_taken AS TEXT) AS taken, mime_type, width, height, \
                COALESCE(is_favorite, 0) AS fav \
         FROM photos WHERE {VISIBLE}{} AND ({filter}) ORDER BY date_taken ASC, id ASC LIMIT {MAX_PHOTOS}",
        owner_predicate(owner)
    );
    let mut q = sqlx::query(&sql);
    if let Some(user_id) = owner {
        q = q.bind(user_id);
    }
    for b in bind {
        q = q.bind(b);
    }
    q.fetch_all(db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            let id: i64 = r.get("id");
            let uuid: Option<String> = r.try_get("uuid").ok().flatten();
            MemoryPhoto {
                id,
                url: thumb(uuid.as_deref(), id),
                uuid,
                filename: r.try_get("filename").unwrap_or_default(),
                date_taken: r.try_get("taken").ok().flatten(),
                mime_type: r.try_get("mime_type").ok().flatten(),
                width: r.try_get("width").unwrap_or(0),
                height: r.try_get("height").unwrap_or(0),
                is_favorite: r.try_get::<i64, _>("fav").unwrap_or(0) != 0,
            }
        })
        .collect()
}

fn cover(photos: &[MemoryPhoto]) -> Option<String> {
    photos
        .iter()
        .find(|p| p.is_favorite && !is_video(p))
        .or_else(|| photos.iter().find(|p| !is_video(p)))
        .or(photos.first())
        .map(|p| p.url.clone())
}

fn is_video(p: &MemoryPhoto) -> bool {
    p.mime_type
        .as_deref()
        .is_some_and(|m| m.starts_with("video/"))
}

async fn hidden(db: &SqlitePool, key: &str) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM memory_hidden WHERE key = ?")
        .bind(key)
        .fetch_one(db)
        .await
        .unwrap_or(0)
        > 0
}

async fn on_this_day(db: &SqlitePool, day: NaiveDate, owner: Option<i64>) -> Option<Memory> {
    let month_day = day.format("%m-%d").to_string();
    let years_sql = format!(
        "SELECT substr(date_taken, 1, 4) AS y, COUNT(*) FROM photos \
         WHERE {VISIBLE}{} AND date_taken IS NOT NULL \
           AND substr(date_taken, 6, 5) = ? AND CAST(substr(date_taken, 1, 4) AS INTEGER) < ? \
         GROUP BY y HAVING COUNT(*) >= ? ORDER BY COUNT(*) DESC, y DESC",
        owner_predicate(owner)
    );
    let mut years_q = sqlx::query_as::<_, (String, i64)>(&years_sql);
    if let Some(user_id) = owner {
        years_q = years_q.bind(user_id);
    }
    let years: Vec<(String, i64)> = years_q
        .bind(&month_day)
        .bind(day.year())
        .bind(MIN_ON_THIS_DAY_PHOTOS)
        .fetch_all(db)
        .await
        .unwrap_or_default();

    for (year, _) in years {
        let key = format!("otd-{year}-{month_day}");
        if hidden(db, &key).await {
            continue;
        }
        let date = format!("{year}-{month_day}");
        let date_key = date.clone();
        let photos = photos_where(
            db,
            owner,
            "substr(date_taken, 1, 10) = ?",
            std::slice::from_ref(&date),
        )
        .await;
        if photos.is_empty() {
            continue;
        }
        let n = day.year() - year.parse::<i32>().unwrap_or(day.year());
        let when = NaiveDate::parse_from_str(&date, "%Y-%m-%d")
            .map(|d| d.format("%A, %-d %B %Y").to_string())
            .unwrap_or(date);
        return Some(Memory {
            key,
            kind: "on_this_day",
            title: format!("{} today", years_ago_label(n)),
            subtitle: when,
            years_ago: Some(n),
            event_id: None,
            photo_count: count_where(
                db,
                owner,
                "substr(date_taken, 1, 10) = ?",
                std::slice::from_ref(&date_key),
            )
            .await,
            cover_url: cover(&photos),
            photos,
        });
    }
    None
}

struct EventRow {
    id: i64,
    title: String,
    kind: Option<String>,
    start: NaiveDate,
}

async fn past_events(db: &SqlitePool, day: NaiveDate, owner: Option<i64>) -> Vec<EventRow> {
    let sql = format!(
        "SELECT e.id, e.title, e.event_type, CAST(e.start_date AS TEXT) AS start \
         FROM events e WHERE e.start_date IS NOT NULL \
           AND EXISTS (SELECT 1 FROM photos p WHERE p.event_id = e.id \
                       AND p.is_trash = 0 AND COALESCE(p.is_locked, 0) = 0{}) \
         ORDER BY e.start_date ASC, e.id ASC",
        if owner.is_some() {
            " AND (p.owner_id IS NULL OR p.owner_id = ?)"
        } else {
            ""
        }
    );
    let mut query = sqlx::query(&sql);
    if let Some(user_id) = owner {
        query = query.bind(user_id);
    }
    query
        .fetch_all(db)
        .await
        .unwrap_or_default()
    .into_iter()
    .filter_map(|r| {
        let start = parse_db_datetime(&r.try_get::<String, _>("start").ok()?)?.date();
        (start < day).then(|| EventRow {
            id: r.get("id"),
            title: r.try_get("title").unwrap_or_default(),
            kind: r.try_get("event_type").ok().flatten(),
            start,
        })
    })
    .collect()
}

async fn event_memory(
    db: &SqlitePool,
    e: &EventRow,
    kind: &'static str,
    day: NaiveDate,
    owner: Option<i64>,
) -> Option<Memory> {
    let photos = photos_where(db, owner, "event_id = ?", &[e.id.to_string()]).await;
    if photos.is_empty() {
        return None;
    }
    let n = day.year() - e.start.year();
    let noun = if e.kind.as_deref() == Some("trip") {
        "trip"
    } else {
        "day out"
    };
    let title = match kind {
        "trip_anniversary" => format!("Your {noun}, {}", years_ago_label(n.max(1))),
        _ => "Remember this?".to_string(),
    };
    Some(Memory {
        key: format!("event-{}", e.id),
        kind,
        title,
        subtitle: e.title.clone(),
        years_ago: (n > 0).then_some(n),
        event_id: Some(e.id),
        photo_count: count_where(db, owner, "event_id = ?", &[e.id.to_string()]).await,
        cover_url: cover(&photos),
        photos,
    })
}

/// days_from_anniversary - How far `start`'s anniversary in `day`'s year is
/// from `day`, in days (never across a year boundary for simplicity).
fn days_from_anniversary(start: NaiveDate, day: NaiveDate) -> Option<i64> {
    if start.year() >= day.year() {
        return None;
    }
    let anniversary = NaiveDate::from_ymd_opt(day.year(), start.month(), start.day())
        .or_else(|| NaiveDate::from_ymd_opt(day.year(), start.month(), start.day() - 1))?;
    Some((day - anniversary).num_days().abs())
}

/// memory_for - Today's memory for `day`, or `None` when there is nothing to show.
pub async fn memory_for(db: &SqlitePool, day: NaiveDate) -> Option<Memory> {
    memory_for_scoped(db, day, None).await
}

/// memory_for_scoped - Like `memory_for`, restricted to shared photos plus
/// `owner`'s own photos when per-user libraries are on.
pub async fn memory_for_scoped(
    db: &SqlitePool,
    day: NaiveDate,
    owner: Option<i64>,
) -> Option<Memory> {
    if let Some(m) = on_this_day(db, day, owner).await {
        return Some(m);
    }
    let events = past_events(db, day, owner).await;

    let mut anniversaries: Vec<(&EventRow, i64)> = events
        .iter()
        .filter_map(|e| Some((e, days_from_anniversary(e.start, day)?)))
        .filter(|(_, d)| *d <= ANNIVERSARY_WINDOW_DAYS)
        .collect();
    anniversaries.sort_by_key(|(e, d)| (*d, std::cmp::Reverse(e.start)));
    for (e, _) in anniversaries {
        if !hidden(db, &format!("event-{}", e.id)).await {
            if let Some(m) = event_memory(db, e, "trip_anniversary", day, owner).await {
                return Some(m);
            }
        }
    }

    let mut old: Vec<&EventRow> = Vec::new();
    for e in events
        .iter()
        .filter(|e| (day - e.start).num_days() >= REDISCOVER_MIN_AGE_DAYS)
    {
        if !hidden(db, &format!("event-{}", e.id)).await {
            old.push(e);
        }
    }
    if old.is_empty() {
        return None;
    }
    // Same pick all day, a different one tomorrow.
    let pick = old[(day.num_days_from_ce() as usize) % old.len()];
    event_memory(db, pick, "rediscover", day, owner).await
}

/// hide_memory - Never show this memory again.
pub async fn hide_memory(db: &SqlitePool, key: &str) -> Result<(), String> {
    sqlx::query(&crate::db::insert_ignore(
        "INSERT OR IGNORE INTO memory_hidden (key) VALUES (?)",
    ))
    .bind(key)
    .execute(db)
    .await
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// hidden_count - How many memories the user has hidden.
pub async fn hidden_count(db: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM memory_hidden")
        .fetch_one(db)
        .await
        .unwrap_or(0)
}

/// restore_hidden - Bring every hidden memory back. Returns how many.
pub async fn restore_hidden(db: &SqlitePool) -> Result<u64, String> {
    sqlx::query("DELETE FROM memory_hidden")
        .execute(db)
        .await
        .map(|r| r.rows_affected())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    async fn photo(db: &SqlitePool, taken: &str, event: Option<i64>, trash: bool) -> i64 {
        let insert_result = sqlx::query(
            "INSERT INTO photos (filename, path, width, height, aspect_ratio, date_taken, event_id, is_trash, is_locked) \
             VALUES ('p.jpg', '/p.jpg', 1, 1, 1.0, ?, ?, ?, 0)",
        )
        .bind(taken)
        .bind(event)
        .bind(trash)
        .execute(db)
        .await
        .unwrap();
        crate::db::last_insert_id(&insert_result)
    }

    async fn event(db: &SqlitePool, title: &str, kind: &str, start: &str) -> i64 {
        let insert_result = sqlx::query(
            "INSERT INTO events (title, event_type, start_date, is_auto) VALUES (?, ?, ?, 1)",
        )
        .bind(title)
        .bind(kind)
        .bind(start)
        .execute(db)
        .await
        .unwrap();
        crate::db::last_insert_id(&insert_result)
    }

    #[test]
    fn anniversary_distance() {
        assert_eq!(
            days_from_anniversary(d("2024-12-26"), d("2026-12-24")),
            Some(2)
        );
        assert_eq!(
            days_from_anniversary(d("2026-12-01"), d("2026-12-24")),
            None
        );
        assert_eq!(
            days_from_anniversary(d("2024-02-29"), d("2025-02-28")),
            Some(0)
        );
    }

    #[tokio::test]
    async fn picks_on_this_day_then_anniversary_then_rediscover() {
        let db = crate::db::init_db("sqlite::memory:").await.unwrap();

        // Nothing yet.
        assert!(memory_for(&db, d("2026-12-14")).await.is_none());

        // A trip two years ago, starting 26 Dec.
        let trip = event(&db, "26–27 Dec 2024", "trip", "2024-12-26 08:00:00").await;
        for h in 8..12 {
            photo(&db, &format!("2024-12-26 {h:02}:00:00"), Some(trip), false).await;
        }

        // Far from the anniversary: rediscover it.
        let m = memory_for(&db, d("2026-06-01")).await.unwrap();
        assert_eq!((m.kind, m.title.as_str()), ("rediscover", "Remember this?"));

        // Two days before: it is an anniversary.
        let m = memory_for(&db, d("2026-12-24")).await.unwrap();
        assert_eq!(m.kind, "trip_anniversary");
        assert_eq!(m.title, "Your trip, 2 years ago");
        assert_eq!(m.photo_count, 4);

        // Photos on this exact day last year win, but only when there are enough.
        photo(&db, "2025-12-24T10:00:00+00:00", None, false).await;
        photo(&db, "2025-12-24 11:00:00", None, false).await;
        photo(&db, "2025-12-24 12:00:00", None, true).await; // trashed: ignored
        assert_eq!(
            memory_for(&db, d("2026-12-24")).await.unwrap().kind,
            "trip_anniversary"
        );
        photo(&db, "2025-12-24 13:00:00", None, false).await;
        let m = memory_for(&db, d("2026-12-24")).await.unwrap();
        assert_eq!(m.kind, "on_this_day");
        assert_eq!(m.title, "1 year ago today");
        assert_eq!(m.subtitle, "Wednesday, 24 December 2025");
        assert_eq!(m.photo_count, 3);

        // Hiding it falls back to the trip, and hiding that leaves nothing.
        hide_memory(&db, &m.key).await.unwrap();
        let m = memory_for(&db, d("2026-12-24")).await.unwrap();
        assert_eq!(m.kind, "trip_anniversary");
        hide_memory(&db, &m.key).await.unwrap();
        assert!(memory_for(&db, d("2026-12-24")).await.is_none());

        // Restoring brings them back.
        assert_eq!(hidden_count(&db).await, 2);
        assert_eq!(restore_hidden(&db).await.unwrap(), 2);
        assert_eq!(hidden_count(&db).await, 0);
        assert_eq!(
            memory_for(&db, d("2026-12-24")).await.unwrap().kind,
            "on_this_day"
        );
    }
}
