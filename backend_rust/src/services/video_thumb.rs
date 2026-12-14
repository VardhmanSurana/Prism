//! Video thumbnails and hover previews via `ffmpeg`.
//!
//! The `image` crate cannot decode video containers, which is why video rows
//! previously had no thumbnail at all: the thumbnail route handed the raw
//! `.mp4` back with an `image/jpeg` content type and the grid showed
//! "LOAD ERROR". Stills are now extracted with `ffmpeg` and re-encoded through
//! the shared JPEG quality presets; hover previews are short, silent, looping
//! animated WebPs — the format the grid's `<img>` preview already expects
//! (`animated_url`).
//!
//! Both artefacts live in the thumbnails directory next to the still
//! thumbnails, so repeated requests are a filesystem stat. Generation is
//! blocking (process spawn + decode) and must be called from
//! `tokio::task::spawn_blocking`.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::services::thumbnail::quality_preset;
use crate::services::video_probe::probe_video_blocking;

/// Caps concurrent `ffmpeg` still-thumbnail processes so batch imports stay
/// responsive without blocking on slow animated hover previews.
const MAX_CONCURRENT_STILL_THUMBS: usize = 4;
/// Caps concurrent `ffmpeg` animated WebP hover preview encodes (slow multi-frame
/// transcodes) so they never starve still thumbnails or saturate the CPU.
const MAX_CONCURRENT_ANIM_PREVIEWS: usize = 1;

struct FfmpegSlot {
    active: Mutex<usize>,
    max_concurrent: usize,
    cv: Condvar,
}

impl FfmpegSlot {
    fn acquire(&self) -> FfmpegSlotGuard<'_> {
        let mut count = self.active.lock().unwrap_or_else(|e| e.into_inner());
        while *count >= self.max_concurrent {
            count = self.cv.wait(count).unwrap_or_else(|e| e.into_inner());
        }
        *count += 1;
        FfmpegSlotGuard(self)
    }
}

struct FfmpegSlotGuard<'a>(&'a FfmpegSlot);
impl Drop for FfmpegSlotGuard<'_> {
    fn drop(&mut self) {
        let mut count = self.0.active.lock().unwrap_or_else(|e| e.into_inner());
        *count = count.saturating_sub(1);
        self.0.cv.notify_one();
    }
}

fn still_thumb_slot() -> &'static FfmpegSlot {
    static SLOT: OnceLock<FfmpegSlot> = OnceLock::new();
    SLOT.get_or_init(|| FfmpegSlot {
        active: Mutex::new(0),
        max_concurrent: MAX_CONCURRENT_STILL_THUMBS,
        cv: Condvar::new(),
    })
}

fn anim_preview_slot() -> &'static FfmpegSlot {
    static SLOT: OnceLock<FfmpegSlot> = OnceLock::new();
    SLOT.get_or_init(|| FfmpegSlot {
        active: Mutex::new(0),
        max_concurrent: MAX_CONCURRENT_ANIM_PREVIEWS,
        cv: Condvar::new(),
    })
}

fn thumb_inflight_lock(key: (i64, u32, bool)) -> Arc<parking_lot::Mutex<()>> {
    static INFLIGHT: OnceLock<
        parking_lot::Mutex<HashMap<(i64, u32, bool), Arc<parking_lot::Mutex<()>>>>,
    > = OnceLock::new();
    let map = INFLIGHT.get_or_init(|| parking_lot::Mutex::new(HashMap::new()));
    let mut guard = map.lock();
    if guard.len() > 2048 {
        guard.retain(|_, v| Arc::strong_count(v) > 1);
    }
    guard
        .entry(key)
        .or_insert_with(|| Arc::new(parking_lot::Mutex::new(())))
        .clone()
}

/// Width cap for hover previews; keeps a ~2.5s loop under ~200 KB.
const PREVIEW_MAX_WIDTH: u32 = 400;
/// Frame rate of the hover loop — enough motion, few enough frames to stay small.
const PREVIEW_FPS: u32 = 8;
/// Maximum hover-loop length in seconds.
const PREVIEW_SECONDS: f64 = 2.5;
/// WebP quality (0–100) for the hover loop.
const PREVIEW_QUALITY: u32 = 45;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Thumbnail filename matching `services::thumbnail` so cache lookups agree.
fn thumb_filename(photo_id: i64, max_dim: u32) -> String {
    if max_dim == 400 {
        format!("{photo_id}_thumb.jpg")
    } else {
        format!("{photo_id}_thumb_{max_dim}.jpg")
    }
}

/// Frame timestamp for the still thumbnail: 10% into the clip, clamped to
/// 0.5–5s so it is past any fade-in but still representative. Unknown
/// durations fall back to 1s; short clips are clamped inside their runtime.
pub(crate) fn thumb_timestamp(duration: f64) -> f64 {
    if !duration.is_finite() || duration <= 0.0 {
        return 1.0;
    }
    let tenth = (duration * 0.1).clamp(0.5, 5.0);
    tenth.min((duration - 0.05).max(0.0))
}

/// `(start, length)` of the hover loop inside `duration`. Very short clips
/// start at zero so the loop still has frames to show.
pub(crate) fn preview_window(duration: f64) -> (f64, f64) {
    if !duration.is_finite() || duration <= 0.0 {
        return (0.0, PREVIEW_SECONDS);
    }
    let start = (duration * 0.1).min(1.0);
    let remaining = duration - start;
    if remaining < 0.2 {
        return (0.0, duration.min(PREVIEW_SECONDS));
    }
    (start, remaining.min(PREVIEW_SECONDS))
}

/// probe_duration - Duration in seconds, or 0.0 when ffprobe cannot read it.
fn probe_duration(source: &Path) -> f64 {
    probe_video_blocking(&source.to_string_lossy())
        .map(|info| info.duration)
        .unwrap_or(0.0)
}

/// A unique temp path inside `dir` so concurrent requests cannot collide.
fn temp_path(dir: &Path, photo_id: i64, tag: &str, ext: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    dir.join(format!(".{photo_id}_{tag}_{pid}_{seq}_{nanos}.{ext}"))
}

/// run_ffmpeg - Executes a prepared ffmpeg command, surfacing the stderr tail.
fn run_ffmpeg(cmd: &mut Command) -> Result<(), String> {
    let output = cmd
        .output()
        .map_err(|e| format!("failed to run ffmpeg: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    let tail = lines[lines.len().saturating_sub(3)..].join(" | ");
    Err(format!(
        "ffmpeg exited with {}: {}",
        output.status,
        tail.trim()
    ))
}

/// generate_video_thumbnail - Extracts a representative frame as a JPEG
/// thumbnail. Cached at `<id>_thumb[_<dim>].jpg`; no-op when it already exists.
pub fn generate_video_thumbnail(
    source_path: &Path,
    thumb_dir: &Path,
    photo_id: i64,
    max_dim: u32,
    quality: Option<&str>,
) -> Result<PathBuf, String> {
    generate_video_thumbnail_with_duration(source_path, thumb_dir, photo_id, max_dim, quality, None)
}

/// generate_video_thumbnail_with_duration - Extracts a representative frame with an optional
/// pre-probed duration, skipping ffprobe when duration is already known.
/// Uses a high-performance single-pass ffmpeg command (seek -> scale -> JPEG) with automatic fallback.
pub fn generate_video_thumbnail_with_duration(
    source_path: &Path,
    thumb_dir: &Path,
    photo_id: i64,
    max_dim: u32,
    quality: Option<&str>,
    known_duration: Option<f64>,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(thumb_dir).map_err(|e| e.to_string())?;

    let (jpeg_quality, preset_dim) = match quality {
        Some(q) => quality_preset(q),
        None => (85, 400),
    };
    let effective_max_dim = if max_dim > 0 { max_dim } else { preset_dim };
    let thumb_path = thumb_dir.join(thumb_filename(photo_id, effective_max_dim));
    if thumb_path.exists() {
        return Ok(thumb_path);
    }

    // Coalesce concurrent callers for the same (photo_id, dim) and cap parallel ffmpeg runs.
    let key_lock = thumb_inflight_lock((photo_id, effective_max_dim, false));
    let _key_guard = key_lock.lock();
    if thumb_path.exists() {
        return Ok(thumb_path);
    }
    let _slot_guard = still_thumb_slot().acquire();

    let duration = match known_duration {
        Some(d) if d > 0.0 => d,
        _ => probe_duration(source_path),
    };
    let timestamp = thumb_timestamp(duration);
    let temp_jpg = temp_path(thumb_dir, photo_id, "vthumb", "jpg");

    // Fast-path: single-pass ffmpeg seek, scale, and direct JPEG encoding.
    // ffmpeg -q:v maps 1 (best) to 31 (worst).
    let ffmpeg_q = match jpeg_quality {
        q if q >= 90 => "2",
        q if q >= 80 => "3",
        q if q >= 70 => "4",
        _ => "6",
    };
    let filter = format!("scale=min({effective_max_dim}\\,iw):-2:flags=fast_bilinear");

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-y", "-ss"])
        .arg(format!("{timestamp:.3}"))
        .arg("-i")
        .arg(source_path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &filter,
            "-q:v",
            ffmpeg_q,
            "-f",
            "image2",
        ])
        .arg(&temp_jpg);

    let ffmpeg_res = run_ffmpeg(&mut cmd);
    if ffmpeg_res.is_ok()
        && temp_jpg.exists()
        && std::fs::metadata(&temp_jpg)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    {
        if let Err(_e) = std::fs::rename(&temp_jpg, &thumb_path) {
            let _ = std::fs::copy(&temp_jpg, &thumb_path);
            let _ = std::fs::remove_file(&temp_jpg);
        }
        return Ok(thumb_path);
    }

    let _ = std::fs::remove_file(&temp_jpg);

    // Fallback: extract single frame as PNG and resize with image crate
    let frame_path = temp_path(thumb_dir, photo_id, "frame", "png");
    let mut fallback_cmd = Command::new("ffmpeg");
    fallback_cmd
        .args(["-nostdin", "-y", "-ss"])
        .arg(format!("{timestamp:.3}"))
        .arg("-i")
        .arg(source_path)
        .args(["-frames:v", "1", "-f", "image2"])
        .arg(&frame_path);

    if let Err(err) = run_ffmpeg(&mut fallback_cmd) {
        let _ = std::fs::remove_file(&frame_path);
        return Err(err);
    }

    let decoded =
        image::open(&frame_path).map_err(|e| format!("could not decode extracted frame: {e}"));
    let _ = std::fs::remove_file(&frame_path);

    let resized = decoded?.thumbnail(effective_max_dim, effective_max_dim);
    let mut jpeg_buf = Cursor::new(Vec::new());
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg_buf, jpeg_quality);
    resized
        .write_with_encoder(encoder)
        .map_err(|e| e.to_string())?;

    let temp_fallback = temp_path(thumb_dir, photo_id, "vfallback", "jpg");
    std::fs::write(&temp_fallback, jpeg_buf.into_inner()).map_err(|e| e.to_string())?;
    if let Err(_e) = std::fs::rename(&temp_fallback, &thumb_path) {
        let _ = std::fs::copy(&temp_fallback, &thumb_path);
        let _ = std::fs::remove_file(&temp_fallback);
    }
    Ok(thumb_path)
}

/// generate_animated_preview - Builds a short, silent, looping animated WebP
/// for grid hover previews. Cached at `<id>_anim.webp`.
pub fn generate_animated_preview(
    source_path: &Path,
    thumb_dir: &Path,
    photo_id: i64,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(thumb_dir).map_err(|e| e.to_string())?;

    let preview_path = thumb_dir.join(format!("{photo_id}_anim.webp"));
    if let Ok(meta) = std::fs::metadata(&preview_path) {
        if meta.len() > 0 {
            return Ok(preview_path);
        }
    }

    let key_lock = thumb_inflight_lock((photo_id, 0, true));
    let _key_guard = key_lock.lock();
    if let Ok(meta) = std::fs::metadata(&preview_path) {
        if meta.len() > 0 {
            return Ok(preview_path);
        }
    }
    let _slot_guard = anim_preview_slot().acquire();

    let (start, length) = preview_window(probe_duration(source_path));
    let temp_preview = temp_path(thumb_dir, photo_id, "anim", "webp");

    // The comma inside `min(...)` must be escaped — ffmpeg's filter parser
    // treats an unescaped comma as a graph separator (exit status 234).
    let filter = format!("fps={PREVIEW_FPS},scale=min({PREVIEW_MAX_WIDTH}\\,iw):-2:flags=lanczos");

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-y", "-ss"])
        .arg(format!("{start:.3}"))
        .args(["-t"])
        .arg(format!("{length:.3}"))
        .arg("-i")
        .arg(source_path)
        .arg("-an")
        .args(["-vf"])
        .arg(&filter)
        .args([
            "-c:v",
            "libwebp_anim",
            "-lossless",
            "0",
            "-quality",
            &PREVIEW_QUALITY.to_string(),
            "-loop",
            "0",
        ])
        .arg(&temp_preview);

    if let Err(err) = run_ffmpeg(&mut cmd) {
        let _ = std::fs::remove_file(&temp_preview);
        return Err(err);
    }

    if std::fs::rename(&temp_preview, &preview_path).is_err() {
        // Different filesystem (or a concurrent writer): copy then clean up.
        let bytes = std::fs::read(&temp_preview)
            .map_err(|e| format!("could not read generated preview: {e}"))?;
        std::fs::write(&preview_path, bytes).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&temp_preview);
    }

    Ok(preview_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_duration_uses_one_second_frame() {
        assert!((thumb_timestamp(0.0) - 1.0).abs() < 1e-9);
        assert!((thumb_timestamp(f64::NAN) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn thumb_time_is_past_fade_in_and_inside_the_clip() {
        assert!((thumb_timestamp(6.4) - 0.64).abs() < 1e-9);
        assert!((thumb_timestamp(120.0) - 5.0).abs() < 1e-9);
        // Short clips clamp inside their runtime so ffmpeg still finds a frame.
        assert!(thumb_timestamp(0.3) <= 0.3);
    }

    #[test]
    fn preview_window_stays_inside_short_clips() {
        let duration = 0.4;
        let (start, length) = preview_window(duration);
        assert!(start >= 0.0 && start < duration);
        assert!(length > 0.0 && start + length <= duration + 1e-9);

        // Clips shorter than the minimum lead-in start at the very first frame.
        let (start, length) = preview_window(0.15);
        assert_eq!(start, 0.0);
        assert!((length - 0.15).abs() < 1e-9);
    }

    #[test]
    fn preview_window_caps_long_clips() {
        let (start, length) = preview_window(120.0);
        assert!((start - 1.0).abs() < 1e-9);
        assert!((length - PREVIEW_SECONDS).abs() < 1e-9);
    }
}
