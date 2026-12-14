//! When a photo or video was really taken.
//!
//! Photos usually carry an EXIF `DateTimeOriginal`. Videos and messaging-app
//! images often don't, and the importer used to store the *import* time
//! instead, which put whole folders of old videos on the day they were copied.
//! This module finds a better date, in this order:
//!
//! 1. EXIF (handled by `exif.rs`, images only)
//! 2. a timestamp in the file name (`20250604_171830.mp4`, `IMG-20240101-WA0003.jpg`,
//!    `Screenshot_2021-12-18-14-23-53.jpg`)
//! 3. the video container's own date (`creation_time` and friends)
//!
//! All dates are kept as the wall-clock time where the photo was taken,
//! labelled `+00:00` — the same convention `exif.rs` uses for EXIF dates.

use chrono::{DateTime, FixedOffset, Local, NaiveDate, NaiveDateTime, Utc};
use regex::Regex;
use serde_json::{json, Map, Value};
use sqlx::{Row, SqlitePool};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use tracing::info;

/// Container dates before this are an unset clock (1904/1970 epochs).
const EARLIEST_YEAR: i32 = 1990;

fn plausible(t: NaiveDateTime) -> bool {
    use chrono::Datelike;
    t.year() >= EARLIEST_YEAR && t <= Utc::now().naive_utc() + chrono::Duration::days(1)
}

/// as_db - The stored form of a wall-clock capture time.
pub fn as_db(t: NaiveDateTime) -> String {
    t.and_utc().to_rfc3339()
}

/// filename_timestamp - Reads a capture time from phone-style file names such
/// as `20250604_171830.mp4`, `VID_20240101_101010.mp4`,
/// `Screenshot_2021-12-18-14-23-53-448.jpg` or `IMG-20240101-WA0003.jpg`
/// (date only: noon that day).
pub fn filename_timestamp(filename: &str) -> Option<NaiveDateTime> {
    static FULL: OnceLock<Regex> = OnceLock::new();
    static DATE: OnceLock<Regex> = OnceLock::new();
    let full = FULL.get_or_init(|| {
        Regex::new(
            r"(?:^|\D)((?:19|20)\d{2})[-_.]?(\d{2})[-_.]?(\d{2})[_\-T. ]?(\d{2})[-_.]?(\d{2})[-_.]?(\d{2})(?:\D|$)",
        )
        .expect("valid regex")
    });
    let date = DATE.get_or_init(|| {
        Regex::new(r"(?:^|\D)((?:19|20)\d{2})[-_.]?(\d{2})[-_.]?(\d{2})(?:\D|$)")
            .expect("valid regex")
    });
    let num = |c: &regex::Captures, i: usize| c[i].parse::<u32>().ok();
    let found = if let Some(c) = full.captures(filename) {
        NaiveDate::from_ymd_opt(c[1].parse().ok()?, num(&c, 2)?, num(&c, 3)?)?.and_hms_opt(
            num(&c, 4)?,
            num(&c, 5)?,
            num(&c, 6)?,
        )
    } else {
        let c = date.captures(filename)?;
        NaiveDate::from_ymd_opt(c[1].parse().ok()?, num(&c, 2)?, num(&c, 3)?)?.and_hms_opt(12, 0, 0)
    };
    found.filter(|t| plausible(*t))
}

fn tag<'a>(tags: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    tags.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// video_capture_time - The wall-clock time a video was recorded, from its
/// container tags (ffprobe `format.tags`).
///
/// Phones write `creation_time` in real UTC; cameras such as Nikon write the
/// camera's local clock and just label it `Z`. So the value is only converted
/// to local time when the file shows it came from a phone.
pub fn video_capture_time(tags: &Map<String, Value>) -> Option<NaiveDateTime> {
    // Apple: full local time with its offset.
    if let Some(t) = tag(tags, "com.apple.quicktime.creationdate").and_then(|s| {
        DateTime::parse_from_rfc3339(s)
            .or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%z"))
            .ok()
    }) {
        return Some(t.naive_local()).filter(|t| plausible(*t));
    }
    let created = DateTime::parse_from_rfc3339(tag(tags, "creation_time")?).ok()?;
    let utc = created.with_timezone(&Utc);

    let local =
        if let Some(offset) = tag(tags, "com.samsung.android.utc_offset").and_then(parse_offset) {
            utc.with_timezone(&offset).naive_local()
        } else if tags
            .keys()
            .any(|k| k.starts_with("com.android.") || k == "location")
        {
            utc.with_timezone(&Local).naive_local()
        } else {
            // Camera clock: already local wall-clock time.
            created.naive_local()
        };
    Some(local).filter(|t| plausible(*t))
}

/// "+0530" / "-08:00" → offset.
fn parse_offset(s: &str) -> Option<FixedOffset> {
    let s = s.replace(':', "");
    let (sign, rest) = match s.as_bytes().first()? {
        b'+' => (1, &s[1..]),
        b'-' => (-1, &s[1..]),
        _ => (1, s.as_str()),
    };
    if rest.len() != 4 {
        return None;
    }
    let hours: i32 = rest[..2].parse().ok()?;
    let mins: i32 = rest[2..].parse().ok()?;
    FixedOffset::east_opt(sign * (hours * 3600 + mins * 60))
}

/// iso6709_location - "+21.1818+081.2766/" → (lat, lon).
pub fn iso6709_location(s: &str) -> Option<(f64, f64)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^([+-]\d+(?:\.\d+)?)([+-]\d+(?:\.\d+)?)").expect("valid regex")
    });
    let c = re.captures(s.trim())?;
    let (lat, lon): (f64, f64) = (c[1].parse().ok()?, c[2].parse().ok()?);
    let valid = (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon);
    (valid && !(lat == 0.0 && lon == 0.0)).then_some((lat, lon))
}

/// video_location - GPS position recorded by the phone, if any.
pub fn video_location(tags: &Map<String, Value>) -> Option<(f64, f64)> {
    [
        "com.apple.quicktime.location.ISO6709",
        "location",
        "location-eng",
    ]
    .iter()
    .find_map(|k| tag(tags, k).and_then(iso6709_location))
}

/// ffprobe_format_tags_for - Container tags of a video file (blocking).
pub fn ffprobe_format_tags_for(path: &std::path::Path) -> Option<Map<String, Value>> {
    ffprobe_format_tags(&path.to_string_lossy())
}

fn ffprobe_format_tags(path: &str) -> Option<Map<String, Value>> {
    let out = std::process::Command::new("ffprobe")
        .args(["-v", "quiet", "-print_format", "json", "-show_format"])
        .arg(path)
        .output()
        .ok()?;
    let raw: Value = serde_json::from_slice(&out.stdout).ok()?;
    raw.get("format")?.get("tags")?.as_object().cloned()
}

/// repair_placeholder_dates - Gives a real capture date to every photo whose
/// `date_taken` is still the moment it was imported. Safe to run repeatedly:
/// fixed rows no longer match, and files with no date anywhere are tried once
/// per process.
pub async fn repair_placeholder_dates(db: &SqlitePool) -> Value {
    static TRIED: OnceLock<Mutex<HashSet<i64>>> = OnceLock::new();
    let tried = TRIED.get_or_init(|| Mutex::new(HashSet::new()));

    let rows = sqlx::query(
        "SELECT id, filename, path, file_type, mime_type, latitude FROM photos \
         WHERE date_taken IS NULL OR date_taken = upload_date",
    )
    .fetch_all(db)
    .await
    .unwrap_or_default();

    let (mut fixed, mut located, mut no_date) = (0usize, 0usize, 0usize);
    for r in rows {
        let id: i64 = r.try_get("id").unwrap_or_default();
        if !tried.lock().map(|mut t| t.insert(id)).unwrap_or(false) {
            continue;
        }
        let filename: String = r.try_get("filename").unwrap_or_default();
        let path: String = r.try_get("path").unwrap_or_default();
        let file_type: Option<String> = r.try_get("file_type").ok().flatten();
        let mime: Option<String> = r.try_get("mime_type").ok().flatten();
        let has_location = r
            .try_get::<Option<f64>, _>("latitude")
            .ok()
            .flatten()
            .is_some();
        let is_video = file_type.as_deref() == Some("video")
            || mime.as_deref().is_some_and(|m| m.starts_with("video/"));

        let tags = if is_video {
            tokio::task::spawn_blocking(move || ffprobe_format_tags(&path))
                .await
                .ok()
                .flatten()
        } else {
            None
        };
        let when =
            filename_timestamp(&filename).or_else(|| tags.as_ref().and_then(video_capture_time));

        if let Some(t) = when {
            let s = as_db(t);
            if sqlx::query("UPDATE photos SET date_taken = ?, date = ? WHERE id = ?")
                .bind(&s)
                .bind(&s)
                .bind(id)
                .execute(db)
                .await
                .is_ok()
            {
                fixed += 1;
            }
        } else {
            no_date += 1;
        }
        if let (false, Some((lat, lon))) = (has_location, tags.as_ref().and_then(video_location)) {
            if sqlx::query(
                "UPDATE photos SET latitude = ?, longitude = ? WHERE id = ? AND latitude IS NULL",
            )
            .bind(lat)
            .bind(lon)
            .bind(id)
            .execute(db)
            .await
            .is_ok()
            {
                located += 1;
            }
        }
    }
    if fixed + located > 0 {
        info!("[CaptureDates] fixed {fixed} dates, added {located} video locations");
    }
    json!({ "dates_fixed": fixed, "locations_added": located, "still_without_date": no_date })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn file_names() {
        let s = |n: &str| filename_timestamp(n).map(|t| t.to_string());
        assert_eq!(
            s("20260604_171830.mp4").as_deref(),
            Some("2026-06-04 17:18:30")
        );
        assert_eq!(
            s("VID_20240101_101010.mp4").as_deref(),
            Some("2024-01-01 10:10:10")
        );
        assert_eq!(
            s("Screenshot_2021-12-18-14-23-53-448_com.whatsapp.jpg").as_deref(),
            Some("2021-12-18 14:23:53")
        );
        assert_eq!(
            s("IMG-20240101-WA0003.jpg").as_deref(),
            Some("2024-01-01 12:00:00")
        );
        assert_eq!(s("DSCN4309.JPG"), None);
        assert_eq!(s("20991231_101010.mp4"), None, "future dates are ignored");
        assert_eq!(
            s("20241345_101010.mp4"),
            None,
            "impossible dates are ignored"
        );
    }

    #[test]
    fn samsung_video_uses_its_offset() {
        let t = tags(json!({
            "creation_time": "2026-06-04T11:48:40.000000Z",
            "com.android.version": "16",
            "com.samsung.android.utc_offset": "+0530",
            "location": "+21.1818+081.2766/"
        }));
        assert_eq!(
            video_capture_time(&t).unwrap().to_string(),
            "2026-06-04 17:18:40"
        );
        assert_eq!(video_location(&t), Some((21.1818, 81.2766)));
    }

    #[test]
    fn camera_clock_is_already_local() {
        let t = tags(json!({
            "major_brand": "qt",
            "compatible_brands": "qtniko",
            "creation_time": "2025-07-13T16:57:27.000000Z"
        }));
        assert_eq!(
            video_capture_time(&t).unwrap().to_string(),
            "2025-07-13 16:57:27"
        );
        assert_eq!(video_location(&t), None);
    }

    #[test]
    fn apple_and_unset_clocks() {
        let apple = tags(json!({
            "creation_time": "2024-03-02T04:00:00.000000Z",
            "com.apple.quicktime.creationdate": "2024-03-02T09:30:00+0530"
        }));
        assert_eq!(
            video_capture_time(&apple).unwrap().to_string(),
            "2024-03-02 09:30:00"
        );
        let epoch = tags(json!({ "creation_time": "1904-01-01T00:00:00.000000Z" }));
        assert_eq!(video_capture_time(&epoch), None);
        assert_eq!(iso6709_location("+00.0000+000.0000/"), None);
    }

    #[tokio::test]
    async fn repair_uses_file_names_and_leaves_real_dates() {
        let db = crate::db::init_db("sqlite::memory:").await.unwrap();
        let import = "2026-12-13T19:29:18+00:00";
        for (name, taken) in [
            ("IMG-20241213-WA0001.jpg", import),
            ("DSCN4362.JPG", "2024-12-26 08:10:57"),
            ("DSCN4507.JPG", import),
        ] {
            sqlx::query(
                "INSERT INTO photos (filename, path, width, height, aspect_ratio, date_taken, upload_date, file_type) \
                 VALUES (?, ?, 1, 1, 1.0, ?, ?, 'image')",
            )
            .bind(name)
            .bind(format!("/nowhere/{name}"))
            .bind(taken)
            .bind(import)
            .execute(&db)
            .await
            .unwrap();
        }
        let report = repair_placeholder_dates(&db).await;
        assert_eq!(report["dates_fixed"], 1);
        assert_eq!(report["still_without_date"], 1);
        let dates: Vec<(String, String)> =
            sqlx::query_as("SELECT filename, CAST(date_taken AS TEXT) FROM photos ORDER BY id")
                .fetch_all(&db)
                .await
                .unwrap();
        assert!(dates[0].1.starts_with("2024-12-13T12:00:00"));
        assert_eq!(dates[1].1, "2024-12-26 08:10:57");
        assert_eq!(dates[2].1, import);
    }
}
