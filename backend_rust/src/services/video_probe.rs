//! Video codec probing via `ffprobe`.
//!
//! The lightbox and NLE need to know, before handing a file to a `<video>`
//! element, whether the browser can actually decode it. `<video>` plays a
//! narrow set of codecs natively (H.264/VP8/VP9/AV1 video in an MP4 or WebM
//! container); HEVC, ProRes, MPEG-2 and the rest fail with
//! `MEDIA_ERR_SRC_NOT_SUPPORTED` — and, unlike a real error, fail silently
//! (no frame, no event on some platforms). This module runs `ffprobe`, extracts
//! the key stream facts, and reports whether a transcode proxy is warranted.
//!
//! Parsing is a pure function over the `ffprobe` JSON so it can be unit-tested
//! without the binary present.

use serde::Serialize;
use serde_json::Value;

/// Facts extracted from a media file's first video stream.
#[derive(Debug, Clone, Serialize)]
pub struct VideoProbeInfo {
    /// Container-level codec name (e.g. "h264", "hevc", "vp9").
    pub codec: String,
    /// Pixel format of the video stream (e.g. "yuv420p", "yuv420p10le").
    pub pix_fmt: String,
    /// Codec of the first audio stream; empty when the file has no audio.
    pub audio_codec: String,
    pub width: u32,
    pub height: u32,
    /// Duration in seconds; 0.0 when neither the stream nor container reports it.
    pub duration: f64,
    /// Average frame rate; 0.0 when unparseable.
    pub fps: f64,
    /// True when a browser `<video>` element can decode this file natively, so
    /// no proxy is needed. False means the caller should request an H.264 proxy.
    pub browser_compatible: bool,
    /// Absolute path of the probed file, echoed back for the client's convenience.
    pub path: String,
}

/// Which video codecs Chromium, Firefox, Safari and the Tauri WebView can play
/// natively in an `<video>` element.
///
/// HEVC is deliberately excluded: Chromium only decodes it when the *OS*
/// supplies a hardware decoder (absent on Linux and most Windows installs
/// without the paid extension), and Firefox reports it unsupported even on
/// capable GPUs. For a local-first app that must behave identically across
/// platforms, HEVC is treated as needing a proxy.
pub fn codec_is_browser_compatible(codec: &str) -> bool {
    matches!(
        codec.trim().to_ascii_lowercase().as_str(),
        "h264" | "avc" | "avc1" | "vp8" | "vp9" | "av1"
    )
}

/// H.264 is only playable when it is 8-bit 4:2:0; Main10 (yuv420p10le) and
/// 4:2:2/4:4:4 variants decode to nothing in every mainstream browser.
/// VP9/AV1 profiles 1–3 (up to 12-bit 4:4:4) are broadly supported, so the
/// pixel-format check only applies to H.264.
pub fn pix_fmt_is_playable(codec: &str, pix_fmt: &str) -> bool {
    if !matches!(
        codec.trim().to_ascii_lowercase().as_str(),
        "h264" | "avc" | "avc1"
    ) {
        return true;
    }
    match pix_fmt.trim() {
        "" => true, // some containers omit it; give the benefit of the doubt
        "yuv420p" | "yuvj420p" => true,
        _ => false,
    }
}

/// Audio codecs a browser `<video>` element can decode alongside the video.
/// AC-3/E-AC3/DTS/TrueHD (common in camera and DVD rips) are not — the file
/// plays silently or fails outright, so it needs an AAC proxy too.
pub fn audio_is_browser_compatible(codec: &str) -> bool {
    let c = codec.trim().to_ascii_lowercase();
    if c.is_empty() {
        return true; // no audio stream at all
    }
    matches!(
        c.as_str(),
        "aac" | "mp3" | "opus" | "vorbis" | "flac" | "alac" | "pcm_s16le" | "pcm_f32le"
    )
}

/// Parse `avg_frame_rate` ("30000/1001", "25/1", "0/0") into a float.
fn parse_rate(rate: &str) -> f64 {
    let (num, den) = rate.split_once('/').unwrap_or((rate, "1"));
    let n: f64 = num.trim().parse().unwrap_or(0.0);
    let d: f64 = den.trim().parse().unwrap_or(0.0);
    if d > 0.0 {
        n / d
    } else {
        0.0
    }
}

fn parse_f64(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// Turn raw `ffprobe -print_format json -show_streams -show_format` output into
/// [`VideoProbeInfo`]. Pure — no I/O — so it is unit-testable.
pub fn parse_ffprobe_json(raw: &Value, path: &str) -> VideoProbeInfo {
    let streams = raw.get("streams").and_then(Value::as_array);

    let video = streams
        .and_then(|arr| {
            arr.iter()
                .find(|s| s.get("codec_type").and_then(Value::as_str) == Some("video"))
        })
        .or_else(|| streams.and_then(|arr| arr.first()));

    let codec = video
        .and_then(|s| s.get("codec_name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let pix_fmt = video
        .and_then(|s| s.get("pix_fmt"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let audio_codec = streams
        .and_then(|arr| {
            arr.iter()
                .find(|s| s.get("codec_type").and_then(Value::as_str) == Some("audio"))
        })
        .and_then(|s| s.get("codec_name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let width = video
        .and_then(|s| s.get("width"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let height = video
        .and_then(|s| s.get("height"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;

    // Duration may live on the stream or the container format block.
    let stream_dur = video.and_then(|s| s.get("duration"));
    let mut duration = parse_f64(stream_dur);
    if duration == 0.0 {
        duration = parse_f64(raw.get("format").and_then(|f| f.get("duration")));
    }

    let mut fps = video
        .and_then(|s| s.get("avg_frame_rate"))
        .and_then(Value::as_str)
        .map(parse_rate)
        .unwrap_or(0.0);
    if fps == 0.0 {
        fps = video
            .and_then(|s| s.get("r_frame_rate"))
            .and_then(Value::as_str)
            .map(parse_rate)
            .unwrap_or(0.0);
    }

    VideoProbeInfo {
        browser_compatible: !codec.is_empty()
            && codec_is_browser_compatible(&codec)
            && pix_fmt_is_playable(&codec, &pix_fmt)
            && audio_is_browser_compatible(&audio_codec),
        codec,
        pix_fmt,
        audio_codec,
        width,
        height,
        duration,
        fps,
        path: path.to_string(),
    }
}

/// Run `ffprobe` on `path` (blocking) and return parsed stream info.
///
/// Offload to `spawn_blocking` from async callers. Returns `Err` when ffprobe
/// is missing, the file is unreadable, or the JSON cannot be parsed.
pub fn probe_video_blocking(path: &str) -> Result<VideoProbeInfo, String> {
    let output = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_streams",
            "-show_format",
        ])
        .arg(path)
        .output()
        .map_err(|e| format!("ffprobe failed to run: {}", e))?;

    if !output.status.success() {
        return Err(format!(
            "ffprobe exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    let raw: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("could not parse ffprobe JSON: {}", e))?;

    Ok(parse_ffprobe_json(&raw, path))
}

/// Probes `path` via `ffprobe` on the blocking pool and persists `width`,
/// `height`, `aspect_ratio`, `duration`, `fps`, `codec`, and `audio_codec`
/// onto the matching `photos` row. Returns the probe info when successful.
pub async fn probe_and_update_video_metadata(
    db: &crate::db::DbPool,
    photo_id: i64,
    path: &std::path::Path,
) -> Option<VideoProbeInfo> {
    let path_str = path.to_string_lossy().to_string();
    let info = tokio::task::spawn_blocking(move || probe_video_blocking(&path_str))
        .await
        .ok()?
        .ok()?;

    let w = if info.width > 0 {
        info.width as i64
    } else {
        1920
    };
    let h = if info.height > 0 {
        info.height as i64
    } else {
        1080
    };
    let ar = if h > 0 { w as f64 / h as f64 } else { 1.77 };
    let dur = if info.duration > 0.0 {
        Some(info.duration)
    } else {
        None
    };
    let fps = if info.fps > 0.0 { Some(info.fps) } else { None };
    let codec = if info.codec.is_empty() {
        None
    } else {
        Some(info.codec.as_str())
    };
    let audio_codec = if info.audio_codec.is_empty() {
        None
    } else {
        Some(info.audio_codec.as_str())
    };

    let _ = sqlx::query(
        "UPDATE photos SET width = ?, height = ?, aspect_ratio = ?, duration = ?, fps = ?, codec = ?, audio_codec = ? WHERE id = ?",
    )
    .bind(w)
    .bind(h)
    .bind(ar)
    .bind(dur)
    .bind(fps)
    .bind(codec)
    .bind(audio_codec)
    .bind(photo_id)
    .execute(db)
    .await;

    // Videos rarely have EXIF, so the importer may have stored the import
    // time as the capture date. Replace it with the container's own date, and
    // add the phone's GPS position when the row has none.
    let tag_path = path.to_path_buf();
    if let Some(tags) = tokio::task::spawn_blocking(move || {
        crate::services::capture_dates::ffprobe_format_tags_for(&tag_path)
    })
    .await
    .ok()
    .flatten()
    {
        if let Some(t) = crate::services::capture_dates::video_capture_time(&tags) {
            let s = crate::services::capture_dates::as_db(t);
            let _ = sqlx::query(
                "UPDATE photos SET date_taken = ?, date = ? \
                 WHERE id = ? AND (date_taken IS NULL OR date_taken = upload_date)",
            )
            .bind(&s)
            .bind(&s)
            .bind(photo_id)
            .execute(db)
            .await;
        }
        if let Some((lat, lon)) = crate::services::capture_dates::video_location(&tags) {
            let _ = sqlx::query(
                "UPDATE photos SET latitude = ?, longitude = ? WHERE id = ? AND latitude IS NULL",
            )
            .bind(lat)
            .bind(lon)
            .bind(photo_id)
            .execute(db)
            .await;
        }
    }

    Some(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codec_compat_matrix() {
        assert!(codec_is_browser_compatible("h264"));
        assert!(codec_is_browser_compatible("AVC1"));
        assert!(codec_is_browser_compatible("vp9"));
        assert!(codec_is_browser_compatible("av1"));
        // HEVC is excluded on purpose: no reliable cross-platform decode.
        assert!(!codec_is_browser_compatible("hevc"));
        assert!(!codec_is_browser_compatible("hvc1"));
        assert!(!codec_is_browser_compatible("prores"));
        assert!(!codec_is_browser_compatible("mpeg2video"));
        assert!(!codec_is_browser_compatible(""));
    }

    #[test]
    fn pix_fmt_gate_only_applies_to_h264() {
        assert!(pix_fmt_is_playable("h264", "yuv420p"));
        assert!(pix_fmt_is_playable("h264", "")); // unknown → benefit of the doubt
        assert!(!pix_fmt_is_playable("h264", "yuv420p10le")); // Main10
        assert!(!pix_fmt_is_playable("h264", "yuv422p"));
        // VP9/AV1 high profiles are broadly supported in browsers.
        assert!(pix_fmt_is_playable("vp9", "yuv420p10le"));
        assert!(pix_fmt_is_playable("av1", "yuv444p12le"));
    }

    #[test]
    fn audio_compat_gate() {
        assert!(audio_is_browser_compatible("")); // silent video is fine
        assert!(audio_is_browser_compatible("aac"));
        assert!(audio_is_browser_compatible("opus"));
        assert!(!audio_is_browser_compatible("ac3"));
        assert!(!audio_is_browser_compatible("eac3"));
        assert!(!audio_is_browser_compatible("dts"));
    }

    #[test]
    fn ten_bit_h264_requires_proxy() {
        let raw = json!({
            "streams": [
                { "codec_type": "audio", "codec_name": "aac" },
                { "codec_type": "video", "codec_name": "h264", "pix_fmt": "yuv420p10le", "width": 1920, "height": 1080, "duration": "4" }
            ],
            "format": {}
        });
        let info = parse_ffprobe_json(&raw, "/media/main10.mp4");
        assert_eq!(info.pix_fmt, "yuv420p10le");
        assert!(!info.browser_compatible);
    }

    #[test]
    fn ac3_audio_requires_proxy_even_with_h264_video() {
        let raw = json!({
            "streams": [
                { "codec_type": "audio", "codec_name": "ac3" },
                { "codec_type": "video", "codec_name": "h264", "pix_fmt": "yuv420p", "width": 1920, "height": 1080, "duration": "4" }
            ],
            "format": {}
        });
        let info = parse_ffprobe_json(&raw, "/media/dvd_rip.mkv");
        assert_eq!(info.audio_codec, "ac3");
        assert!(!info.browser_compatible);
    }

    #[test]
    fn parses_h264_stream_and_marks_compatible() {
        let raw = json!({
            "streams": [
                {
                    "codec_type": "audio",
                    "codec_name": "aac"
                },
                {
                    "codec_type": "video",
                    "codec_name": "h264",
                    "pix_fmt": "yuv420p",
                    "width": 1920,
                    "height": 1080,
                    "avg_frame_rate": "30000/1001",
                    "r_frame_rate": "30000/1001",
                    "duration": "12.5"
                }
            ],
            "format": { "duration": "12.5" }
        });

        let info = parse_ffprobe_json(&raw, "/media/clip.mp4");
        assert_eq!(info.codec, "h264");
        assert_eq!(info.audio_codec, "aac");
        assert_eq!(info.width, 1920);
        assert_eq!(info.height, 1080);
        assert!((info.duration - 12.5).abs() < 1e-6);
        assert!((info.fps - 29.97002997002997).abs() < 1e-3);
        assert!(info.browser_compatible);
        assert_eq!(info.path, "/media/clip.mp4");
    }

    #[test]
    fn hevc_stream_is_flagged_incompatible() {
        let raw = json!({
            "streams": [
                { "codec_type": "video", "codec_name": "hevc", "width": 3840, "height": 2160, "avg_frame_rate": "60/1" }
            ],
            "format": { "duration": "8" }
        });
        let info = parse_ffprobe_json(&raw, "/media/dash.mp4");
        assert_eq!(info.codec, "hevc");
        assert!(!info.browser_compatible);
        assert!((info.duration - 8.0).abs() < 1e-6);
    }

    #[test]
    fn falls_back_to_format_duration_and_r_frame_rate() {
        let raw = json!({
            "streams": [
                {
                    "codec_type": "video",
                    "codec_name": "vp9",
                    "width": 1280,
                    "height": 720,
                    "avg_frame_rate": "0/0",
                    "r_frame_rate": "25/1"
                }
            ],
            "format": { "duration": "42" }
        });
        let info = parse_ffprobe_json(&raw, "/media/clip.webm");
        // Stream has no duration → container format duration used.
        assert!((info.duration - 42.0).abs() < 1e-6);
        // avg_frame_rate "0/0" → r_frame_rate fallback.
        assert!((info.fps - 25.0).abs() < 1e-6);
    }
}
