//! Linear timeline normalization and asynchronous FFmpeg project export.
//!
//! Accepts both `v2` linear documents (`schemaVersion: 2`, `spine`, `overlays`,
//! `audio`) and legacy `v1` `tracks` / Explore highlight payloads, validates every
//! referenced filesystem path through `services::media_stream`, probes input
//! streams via `services::video_probe` so silent inputs never fail on `:a`,
//! builds a deterministic filtergraph via [`build_ffmpeg_command_plan`], and runs
//! FFmpeg asynchronously with `-progress pipe:1` tracking and cancellation.

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::Notify;
use tracing::{info, warn};

use crate::services::media_stream::{ensure_streamable_path, resolve_media_path};
use crate::services::video_probe::probe_video_blocking;
use crate::services::video_proxy::{detect_encoder, H264Encoder};
use crate::AppState;

const JOB_RETENTION: Duration = Duration::from_secs(2 * 60 * 60);
const STDERR_TAIL_LIMIT: usize = 16 * 1024;

// ---------------------------------------------------------------------------
// Request & Unified Linear Timeline Types
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize)]
pub struct ExportProjectRequest {
    #[serde(default)]
    pub project_id: Option<Value>,
    #[serde(default)]
    pub project_json: Value,
    #[serde(default)]
    pub resolution: Option<[u32; 2]>,
    #[serde(default)]
    pub fps: Option<u32>,
    #[serde(default)]
    pub quality: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaType {
    Video,
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FitMode {
    Fit,
    Fill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlayKind {
    Text,
    Sticker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportQuality {
    Low,
    Medium,
    High,
}

impl ExportQuality {
    pub fn from_opt(raw: Option<&str>) -> Self {
        match raw.unwrap_or("high").trim().to_ascii_lowercase().as_str() {
            "low" => Self::Low,
            "medium" => Self::Medium,
            _ => Self::High,
        }
    }

    pub fn crf(self) -> u32 {
        match self {
            Self::Low => 28,
            Self::Medium => 23,
            Self::High => 18,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ClipEffects {
    pub brightness: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub temperature: f64,
    pub highlights: f64,
    pub shadows: f64,
    pub sharpness: f64,
    pub vignette: f64,
    pub noise_reduction: f64,
}

impl ClipEffects {
    pub fn is_default(&self) -> bool {
        self.brightness.abs() <= 1e-4
            && self.contrast.abs() <= 1e-4
            && self.saturation.abs() <= 1e-4
            && self.temperature.abs() <= 1e-4
            && self.highlights.abs() <= 1e-4
            && self.shadows.abs() <= 1e-4
            && self.sharpness.abs() <= 1e-4
            && self.vignette.abs() <= 1e-4
            && self.noise_reduction.abs() <= 1e-4
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClipTransform {
    pub x: f64,
    pub y: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    pub rotation: f64,
    pub opacity: f64,
}

impl Default for ClipTransform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            opacity: 1.0,
        }
    }
}

impl ClipTransform {
    pub fn is_identity(&self) -> bool {
        self.x.abs() <= 1e-3
            && self.y.abs() <= 1e-3
            && (self.scale_x - 1.0).abs() <= 1e-3
            && (self.scale_y - 1.0).abs() <= 1e-3
            && self.rotation.abs() <= 1e-3
            && (self.opacity - 1.0).abs() <= 1e-3
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ClipAudioEQ {
    pub low_gain: f64,
    pub mid_gain: f64,
    pub high_gain: f64,
    pub ducking: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    #[serde(rename = "type")]
    pub transition_type: String,
    pub duration: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct KeyerBackground {
    #[serde(rename = "type")]
    pub bg_type: String,
    pub color: Option<String>,
    pub image_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ClipKeyer {
    pub enabled: bool,
    pub matte_path: String,
    pub foreground_path: Option<String>,
    pub has_audio: bool,
    pub screen_color: String,
    pub despill: f32,
    pub despeckle: bool,
    pub background: Option<KeyerBackground>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpineClip {
    pub id: String,
    pub media_type: MediaType,
    pub source_path: String,
    pub source_duration: f64,
    pub start_frame: f64,
    pub duration_frames: f64,
    pub in_point: f64,
    pub out_point: f64,
    pub speed: f64,
    pub fit_mode: FitMode,
    pub volume: f64,
    pub muted: bool,
    pub fade_in: f64,
    pub fade_out: f64,
    pub effects: ClipEffects,
    pub transform: ClipTransform,
    pub eq: Option<ClipAudioEQ>,
    pub transition: Option<Transition>,
    pub keyer: Option<ClipKeyer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayItem {
    pub id: String,
    pub kind: OverlayKind,
    pub start_frame: f64,
    pub duration_frames: f64,
    pub text: String,
    pub sticker_id: Option<String>,
    pub font_size: f64,
    pub font_family: String,
    pub font_color: String,
    pub background_color: Option<String>,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotation: f64,
    pub opacity: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioClip {
    pub id: String,
    pub source_path: String,
    pub source_duration: f64,
    pub start_frame: f64,
    pub duration_frames: f64,
    pub in_point: f64,
    pub out_point: f64,
    pub volume: f64,
    pub muted: bool,
    pub fade_in: f64,
    pub fade_out: f64,
    pub eq: Option<ClipAudioEQ>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinearTimeline {
    pub spine: Vec<SpineClip>,
    pub overlays: Vec<OverlayItem>,
    pub audio: Vec<AudioClip>,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    #[serde(default = "default_source_height")]
    pub source_height: u32,
}

fn default_source_height() -> u32 {
    1080
}

// ---------------------------------------------------------------------------
// Normalization (v2 linear, v1 tracks, Explore highlight formats)
// ---------------------------------------------------------------------------

pub fn make_even(v: u32) -> u32 {
    let clamped = v.max(2);
    clamped - (clamped % 2)
}

fn is_image_extension(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif" | "tiff" | "tif" | "avif" | "heic" | "heif"
    )
}

fn val_f64(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<f64> {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(n) = v.as_f64() {
                if n.is_finite() {
                    return Some(n);
                }
            }
        }
    }
    None
}

fn val_str(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(s) = obj.get(*k).and_then(Value::as_str) {
            return Some(s.to_string());
        }
    }
    None
}

fn parse_effects(raw: Option<&Value>) -> ClipEffects {
    raw.and_then(|v| serde_json::from_value::<ClipEffects>(v.clone()).ok())
        .unwrap_or_default()
}

fn parse_transform(raw: Option<&Value>, fallback_opacity: Option<f64>) -> ClipTransform {
    if let Some(val) = raw {
        if let Ok(t) = serde_json::from_value::<ClipTransform>(val.clone()) {
            return t;
        }
    }
    ClipTransform {
        opacity: fallback_opacity.unwrap_or(1.0).clamp(0.0, 1.0),
        ..Default::default()
    }
}

fn parse_eq(raw: Option<&Value>) -> Option<ClipAudioEQ> {
    raw.and_then(|v| serde_json::from_value::<ClipAudioEQ>(v.clone()).ok())
}

fn parse_transition(raw: Option<&Value>) -> Option<Transition> {
    let val = raw?;
    let t = serde_json::from_value::<Transition>(val.clone()).ok()?;
    if t.transition_type.trim().is_empty() || !t.duration.is_finite() || t.duration <= 0.0 {
        return None;
    }
    Some(t)
}

fn parse_keyer(raw: Option<&Value>) -> Option<ClipKeyer> {
    let val = raw?;
    let keyer = serde_json::from_value::<ClipKeyer>(val.clone()).ok()?;
    if !keyer.enabled || keyer.matte_path.trim().is_empty() {
        return None;
    }
    Some(keyer)
}

fn clamp_spine_speed(speed: f64) -> f64 {
    if !speed.is_finite() {
        return 1.0;
    }
    if speed <= 0.0 {
        return 0.0;
    }
    speed.clamp(0.1, 8.0)
}

fn normalize_spine_clip(raw: &Value, fps: u32, idx: usize) -> Option<SpineClip> {
    let obj = raw.as_object()?;
    let source_path = val_str(obj, &["sourcePath", "path", "source_path"])
        .or_else(|| val_str(obj, &["proxyPath"]))
        .unwrap_or_default()
        .trim()
        .to_string();
    if source_path.is_empty() {
        return None;
    }

    let explicit_type = val_str(obj, &["mediaType", "type"])
        .unwrap_or_default()
        .to_ascii_lowercase();
    let media_type = if explicit_type == "image"
        || explicit_type == "photo"
        || (explicit_type != "video" && is_image_extension(&source_path))
    {
        MediaType::Image
    } else {
        MediaType::Video
    };

    let speed = clamp_spine_speed(val_f64(obj, &["speed"]).unwrap_or(1.0));
    let has_sec_timing = val_f64(obj, &["duration", "duration_sec"]).is_some()
        && !obj.contains_key("durationFrames");

    let in_point = if has_sec_timing {
        val_f64(obj, &["sourceStart", "inPoint", "trim_start"]).unwrap_or(0.0)
    } else {
        val_f64(obj, &["inPoint", "sourceStart", "trim_start"]).unwrap_or(0.0)
    }
    .max(0.0);

    let duration_frames = if has_sec_timing {
        let dur_sec = val_f64(obj, &["duration", "duration_sec"]).unwrap_or(5.0);
        (dur_sec * fps as f64).round().max(1.0)
    } else {
        val_f64(obj, &["durationFrames"])
            .unwrap_or(fps as f64 * 5.0)
            .round()
            .max(1.0)
    };

    let out_point = if has_sec_timing {
        val_f64(obj, &["outPoint"])
            .unwrap_or_else(|| in_point + val_f64(obj, &["duration"]).unwrap_or(5.0))
    } else {
        val_f64(obj, &["outPoint"]).unwrap_or_else(|| {
            let eff_speed = if speed == 0.0 { 1.0 } else { speed };
            in_point + (duration_frames / fps as f64) * eff_speed
        })
    };

    let source_duration = val_f64(obj, &["sourceDuration"])
        .unwrap_or_else(|| out_point.max(duration_frames / fps as f64))
        .max(0.1);

    let start_frame = val_f64(obj, &["startFrame"])
        .unwrap_or_else(|| val_f64(obj, &["startTime", "start_time"]).unwrap_or(0.0) * fps as f64)
        .max(0.0);

    let fit_mode = match val_str(obj, &["fitMode"])
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "fill" => FitMode::Fill,
        _ => FitMode::Fit,
    };

    let fallback_opacity = val_f64(obj, &["opacity"]);
    Some(SpineClip {
        id: val_str(obj, &["id"]).unwrap_or_else(|| format!("clip_{idx}")),
        media_type,
        source_path,
        source_duration,
        start_frame,
        duration_frames,
        in_point,
        out_point,
        speed,
        fit_mode,
        volume: val_f64(obj, &["volume"]).unwrap_or(1.0).clamp(0.0, 4.0),
        muted: obj.get("muted").and_then(Value::as_bool).unwrap_or(false),
        fade_in: val_f64(obj, &["fadeIn"]).unwrap_or(0.0).max(0.0),
        fade_out: val_f64(obj, &["fadeOut"]).unwrap_or(0.0).max(0.0),
        effects: parse_effects(obj.get("effects")),
        transform: parse_transform(obj.get("transform"), fallback_opacity),
        eq: parse_eq(obj.get("eq")),
        transition: parse_transition(obj.get("transition")),
        keyer: parse_keyer(obj.get("keyer")),
    })
}

fn normalize_overlay_item(raw: &Value, fps: u32, idx: usize) -> Option<OverlayItem> {
    let obj = raw.as_object()?;
    let kind_str = val_str(obj, &["kind"])
        .unwrap_or_default()
        .to_ascii_lowercase();
    let sticker_id = val_str(obj, &["stickerId"]).filter(|s| !s.trim().is_empty());

    let start_frame = val_f64(obj, &["startFrame"])
        .unwrap_or_else(|| val_f64(obj, &["startTime", "start_time"]).unwrap_or(0.0) * fps as f64)
        .max(0.0);
    let duration_frames = val_f64(obj, &["durationFrames"])
        .unwrap_or_else(|| val_f64(obj, &["duration"]).unwrap_or(5.0) * fps as f64)
        .max(1.0);

    if kind_str == "text" || kind_str == "sticker" {
        let kind = if kind_str == "sticker" {
            OverlayKind::Sticker
        } else {
            OverlayKind::Text
        };
        return Some(OverlayItem {
            id: val_str(obj, &["id"]).unwrap_or_else(|| format!("overlay_{idx}")),
            kind,
            start_frame,
            duration_frames,
            text: val_str(obj, &["text"]).unwrap_or_default(),
            sticker_id,
            font_size: val_f64(obj, &["fontSize"]).unwrap_or(36.0).max(8.0),
            font_family: val_str(obj, &["fontFamily"]).unwrap_or_else(|| "Sans".to_string()),
            font_color: val_str(obj, &["fontColor"]).unwrap_or_else(|| "#ffffff".to_string()),
            background_color: val_str(obj, &["backgroundColor"]),
            x: val_f64(obj, &["x"]).unwrap_or(0.0),
            y: val_f64(obj, &["y"]).unwrap_or(0.0),
            scale: val_f64(obj, &["scale"]).unwrap_or(1.0).max(0.05),
            rotation: val_f64(obj, &["rotation"]).unwrap_or(0.0),
            opacity: val_f64(obj, &["opacity"]).unwrap_or(1.0).clamp(0.0, 1.0),
        });
    }

    // Legacy v1 text/element clip
    let text_obj = obj.get("text").and_then(Value::as_object);
    let transform_obj = obj.get("transform").and_then(Value::as_object);
    let text_val = text_obj
        .and_then(|t| val_str(t, &["text"]))
        .or_else(|| val_str(obj, &["text"]))
        .unwrap_or_default();
    let kind = if sticker_id.is_some() {
        OverlayKind::Sticker
    } else {
        OverlayKind::Text
    };
    if kind == OverlayKind::Text && text_val.trim().is_empty() {
        return None;
    }

    Some(OverlayItem {
        id: val_str(obj, &["id"]).unwrap_or_else(|| format!("overlay_{idx}")),
        kind,
        start_frame,
        duration_frames,
        text: text_val,
        sticker_id,
        font_size: text_obj
            .and_then(|t| val_f64(t, &["fontSize"]))
            .unwrap_or(36.0)
            .max(8.0),
        font_family: text_obj
            .and_then(|t| val_str(t, &["fontFamily"]))
            .unwrap_or_else(|| "Sans".to_string()),
        font_color: text_obj
            .and_then(|t| val_str(t, &["fontColor"]))
            .unwrap_or_else(|| "#ffffff".to_string()),
        background_color: text_obj.and_then(|t| val_str(t, &["backgroundColor"])),
        x: text_obj
            .and_then(|t| val_f64(t, &["x"]))
            .or_else(|| transform_obj.and_then(|t| val_f64(t, &["x"])))
            .unwrap_or(0.0),
        y: text_obj
            .and_then(|t| val_f64(t, &["y"]))
            .or_else(|| transform_obj.and_then(|t| val_f64(t, &["y"])))
            .unwrap_or(0.0),
        scale: transform_obj
            .and_then(|t| val_f64(t, &["scaleX"]))
            .unwrap_or(1.0)
            .max(0.05),
        rotation: transform_obj
            .and_then(|t| val_f64(t, &["rotation"]))
            .unwrap_or(0.0),
        opacity: transform_obj
            .and_then(|t| val_f64(t, &["opacity"]))
            .or_else(|| val_f64(obj, &["opacity"]))
            .unwrap_or(1.0)
            .clamp(0.0, 1.0),
    })
}

fn normalize_audio_clip(
    raw: &Value,
    fps: u32,
    idx: usize,
    track_volume: f64,
    track_muted: bool,
) -> Option<AudioClip> {
    let obj = raw.as_object()?;
    let source_path = val_str(obj, &["sourcePath", "path", "source_path"])
        .unwrap_or_default()
        .trim()
        .to_string();
    if source_path.is_empty() {
        return None;
    }

    let start_frame = val_f64(obj, &["startFrame"])
        .unwrap_or_else(|| val_f64(obj, &["startTime", "start_time"]).unwrap_or(0.0) * fps as f64)
        .max(0.0);
    let duration_frames = val_f64(obj, &["durationFrames"])
        .unwrap_or_else(|| val_f64(obj, &["duration"]).unwrap_or(5.0) * fps as f64)
        .max(1.0);
    let in_point = val_f64(obj, &["inPoint", "sourceStart", "trim_start"])
        .unwrap_or(0.0)
        .max(0.0);
    let out_point =
        val_f64(obj, &["outPoint"]).unwrap_or_else(|| in_point + duration_frames / fps as f64);
    let source_duration = val_f64(obj, &["sourceDuration"])
        .unwrap_or_else(|| out_point.max(duration_frames / fps as f64))
        .max(0.1);

    let clip_vol = val_f64(obj, &["volume"]).unwrap_or(1.0).clamp(0.0, 4.0);
    let clip_muted = obj.get("muted").and_then(Value::as_bool).unwrap_or(false);

    Some(AudioClip {
        id: val_str(obj, &["id"]).unwrap_or_else(|| format!("audio_{idx}")),
        source_path,
        source_duration,
        start_frame,
        duration_frames,
        in_point,
        out_point,
        volume: (clip_vol * track_volume).clamp(0.0, 4.0),
        muted: clip_muted || track_muted,
        fade_in: val_f64(obj, &["fadeIn"]).unwrap_or(0.0).max(0.0),
        fade_out: val_f64(obj, &["fadeOut"]).unwrap_or(0.0).max(0.0),
        eq: parse_eq(obj.get("eq")),
    })
}

fn repack_spine(mut spine: Vec<SpineClip>, fps: u32) -> Vec<SpineClip> {
    let mut cursor = 0.0_f64;
    for clip in &mut spine {
        clip.speed = clamp_spine_speed(clip.speed);
        if clip.speed > 0.0 && clip.out_point > clip.in_point {
            clip.duration_frames = ((clip.out_point - clip.in_point) / clip.speed * fps as f64)
                .round()
                .max(1.0);
        } else {
            clip.duration_frames = clip.duration_frames.round().max(1.0);
            if clip.speed > 0.0 && clip.out_point <= clip.in_point {
                clip.out_point = clip.in_point + (clip.duration_frames / fps as f64) * clip.speed;
            }
        }
        clip.start_frame = cursor;
        cursor += clip.duration_frames;
    }

    let len = spine.len();
    for i in 0..len {
        if i + 1 >= len {
            spine[i].transition = None;
            continue;
        }
        let d_cur = spine[i].duration_frames / fps as f64;
        let d_next = spine[i + 1].duration_frames / fps as f64;
        let max_dur = 0.45 * d_cur.min(d_next);
        if let Some(ref mut tr) = spine[i].transition {
            tr.duration = tr.duration.clamp(0.0, max_dur);
            if tr.duration <= 0.01 {
                spine[i].transition = None;
            }
        }
    }
    spine
}

fn extract_doc_resolution(doc: &Value) -> (u32, u32) {
    if let Some(res) = doc.get("resolution") {
        if let Some(arr) = res.as_array() {
            if arr.len() >= 2 {
                let w = arr[0].as_u64().unwrap_or(1920) as u32;
                let h = arr[1].as_u64().unwrap_or(1080) as u32;
                return (w, h);
            }
        } else if let Some(obj) = res.as_object() {
            let w = obj
                .get("w")
                .or_else(|| obj.get("width"))
                .and_then(Value::as_u64)
                .unwrap_or(1920) as u32;
            let h = obj
                .get("h")
                .or_else(|| obj.get("height"))
                .and_then(Value::as_u64)
                .unwrap_or(1080) as u32;
            return (w, h);
        }
    }
    let w = doc.get("width").and_then(Value::as_u64).unwrap_or(1920) as u32;
    let h = doc.get("height").and_then(Value::as_u64).unwrap_or(1080) as u32;
    (w, h)
}

/// Normalize a `v2` linear document, `v1` `tracks` document, or Explore highlight
/// payload (provided either as JSON object or stringified JSON) into a unified
/// [`LinearTimeline`].
pub fn normalize_project_json(
    project_json: &Value,
    req_resolution: Option<[u32; 2]>,
    req_fps: Option<u32>,
) -> Result<LinearTimeline, String> {
    let parsed_storage: Value;
    let doc = match project_json {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err("Empty project_json".to_string());
            }
            parsed_storage =
                serde_json::from_str(trimmed).map_err(|e| format!("Invalid project_json: {e}"))?;
            &parsed_storage
        }
        Value::Object(_) => project_json,
        _ => return Err("project_json must be a JSON object or stringified JSON".to_string()),
    };

    let doc_fps = doc
        .get("fps")
        .and_then(Value::as_u64)
        .map(|f| f as u32)
        .unwrap_or(30);
    let fps = req_fps.unwrap_or(doc_fps).clamp(15, 60);

    let (doc_w, doc_h) = extract_doc_resolution(doc);
    let source_height = make_even(doc_h);
    let (raw_w, raw_h) = match req_resolution {
        Some([w, h]) if w > 0 && h > 0 => (w, h),
        _ => (doc_w, doc_h),
    };
    let width = make_even(raw_w);
    let height = make_even(raw_h);

    let is_v2 = doc.get("schemaVersion").and_then(Value::as_u64) == Some(2)
        || (doc.get("spine").and_then(Value::as_array).is_some()
            && doc.get("tracks").and_then(Value::as_array).is_none());

    if is_v2 {
        let spine_raw = doc
            .get("spine")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let overlays_raw = doc
            .get("overlays")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let audio_raw = doc
            .get("audio")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let spine_clips: Vec<SpineClip> = spine_raw
            .iter()
            .enumerate()
            .filter_map(|(i, v)| normalize_spine_clip(v, fps, i))
            .collect();
        let overlays: Vec<OverlayItem> = overlays_raw
            .iter()
            .enumerate()
            .filter_map(|(i, v)| normalize_overlay_item(v, fps, i))
            .collect();
        let audio: Vec<AudioClip> = audio_raw
            .iter()
            .enumerate()
            .filter_map(|(i, v)| normalize_audio_clip(v, fps, i, 1.0, false))
            .collect();

        return Ok(LinearTimeline {
            spine: repack_spine(spine_clips, fps),
            overlays,
            audio,
            width,
            height,
            fps,
            source_height,
        });
    }

    if let Some(tracks) = doc.get("tracks").and_then(Value::as_array) {
        let mut spine_candidates = Vec::new();
        let mut overlays = Vec::new();
        let mut audio = Vec::new();

        for track in tracks {
            let Some(track_obj) = track.as_object() else {
                continue;
            };
            let visible = track_obj
                .get("visible")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let track_type = val_str(track_obj, &["type"])
                .unwrap_or_else(|| "video".to_string())
                .to_ascii_lowercase();
            let track_muted = track_obj
                .get("muted")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let track_volume = val_f64(track_obj, &["volume"])
                .unwrap_or(1.0)
                .clamp(0.0, 4.0);
            let Some(clips) = track_obj.get("clips").and_then(Value::as_array) else {
                continue;
            };

            for (idx, clip) in clips.iter().enumerate() {
                let Some(clip_obj) = clip.as_object() else {
                    continue;
                };
                let src = val_str(clip_obj, &["sourcePath", "path", "source_path"])
                    .unwrap_or_default()
                    .trim()
                    .to_string();

                if track_type == "text" || track_type == "overlay" || src.is_empty() {
                    if visible {
                        if let Some(ov) = normalize_overlay_item(clip, fps, overlays.len() + idx) {
                            overlays.push(ov);
                        }
                    }
                } else if track_type == "audio" {
                    if let Some(ac) = normalize_audio_clip(
                        clip,
                        fps,
                        audio.len() + idx,
                        track_volume,
                        track_muted,
                    ) {
                        audio.push(ac);
                    }
                } else if visible {
                    if let Some(mut sc) =
                        normalize_spine_clip(clip, fps, spine_candidates.len() + idx)
                    {
                        if track_muted {
                            sc.muted = true;
                        }
                        sc.volume = (sc.volume * track_volume).clamp(0.0, 4.0);
                        spine_candidates.push(sc);
                    }
                }
            }
        }

        spine_candidates.sort_by(|a, b| a.start_frame.total_cmp(&b.start_frame));
        overlays.sort_by(|a, b| a.start_frame.total_cmp(&b.start_frame));
        audio.sort_by(|a, b| a.start_frame.total_cmp(&b.start_frame));

        return Ok(LinearTimeline {
            spine: repack_spine(spine_candidates, fps),
            overlays,
            audio,
            width,
            height,
            fps,
            source_height,
        });
    }

    if let Some(clips) = doc.get("clips").and_then(Value::as_array) {
        let mut spine_candidates: Vec<SpineClip> = clips
            .iter()
            .enumerate()
            .filter_map(|(i, v)| normalize_spine_clip(v, fps, i))
            .collect();
        spine_candidates.sort_by(|a, b| a.start_frame.total_cmp(&b.start_frame));
        return Ok(LinearTimeline {
            spine: repack_spine(spine_candidates, fps),
            overlays: Vec::new(),
            audio: Vec::new(),
            width,
            height,
            fps,
            source_height,
        });
    }

    Err("Unsupported project_json format: expected 'spine' or 'tracks'".to_string())
}

// ---------------------------------------------------------------------------
// FFmpeg Command Plan Builder (Pure / Unit-Testable)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum ScratchAsset {
    TextFile {
        path: PathBuf,
        content: String,
    },
    StickerPng {
        path: PathBuf,
        sticker_id: String,
        color: String,
        size: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct FfmpegCommandPlan {
    pub args: Vec<String>,
    pub filter_complex: String,
    pub total_duration: f64,
    pub encoder_name: String,
    pub has_audio: bool,
    pub scratch_files: Vec<ScratchAsset>,
}

/// Locate a standard system sans-serif TTF/TTC font for `drawtext`.
pub fn find_sans_font() -> Option<PathBuf> {
    const CANDIDATES: &[&str] = &[
        // Linux
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/freefont/FreeSans.ttf",
        "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
        // macOS
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
        "/Library/Fonts/Arial.ttf",
        // Windows
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
    ];
    CANDIDATES.iter().map(PathBuf::from).find(|p| p.is_file())
}

fn map_transition_name(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "dissolve" => "dissolve",
        "dip-to-black" => "fadeblack",
        "dip-to-white" => "fadewhite",
        "wipe-left" => "wipeleft",
        "wipe-right" => "wiperight",
        "slide-left" => "slideleft",
        "slide-right" => "slideright",
        "zoom-in" | "zoom" => "zoomin",
        _ => "fade",
    }
}

fn build_atempo_chain(speed: f64) -> Vec<String> {
    let mut stages = Vec::new();
    if (speed - 1.0).abs() <= 1e-4 || speed <= 0.0 {
        return stages;
    }
    let mut rem = speed;
    while rem > 2.0 {
        stages.push("atempo=2.0".to_string());
        rem /= 2.0;
    }
    while rem < 0.5 {
        stages.push("atempo=0.5".to_string());
        rem /= 0.5;
    }
    if (rem - 1.0).abs() > 1e-4 {
        stages.push(format!("atempo={rem:.6}"));
    }
    stages
}

fn build_fit_fill_filters(w: u32, h: u32, fit_mode: FitMode, transparent_pad: bool) -> String {
    match fit_mode {
        FitMode::Fill => format!(
            "scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}:(iw-{w})/2:(ih-{h})/2,setsar=1"
        ),
        FitMode::Fit => {
            let pad_color = if transparent_pad {
                "0x00000000"
            } else {
                "black"
            };
            format!(
                "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:{pad_color},setsar=1"
            )
        }
    }
}

fn build_color_grading_filters(effects: &ClipEffects) -> Vec<String> {
    let mut parts = Vec::new();
    if effects.is_default() {
        return parts;
    }

    let has_eq = effects.brightness.abs() > 1e-3
        || effects.contrast.abs() > 1e-3
        || effects.saturation.abs() > 1e-3
        || effects.highlights.abs() > 1e-3
        || effects.shadows.abs() > 1e-3;
    if has_eq {
        let b = (effects.brightness / 100.0 + effects.highlights / 400.0).clamp(-1.0, 1.0);
        let c = (1.0 + effects.contrast / 100.0 + effects.shadows / 200.0).clamp(0.0, 3.0);
        let s = (1.0 + effects.saturation / 100.0).clamp(0.0, 3.0);
        parts.push(format!(
            "eq=brightness={b:.4}:contrast={c:.4}:saturation={s:.4}"
        ));
    }

    if effects.temperature.abs() > 1e-3 {
        let t = (effects.temperature / 100.0).clamp(-1.0, 1.0) * 0.35;
        parts.push(format!(
            "colorbalance=rs={t:.4}:gs=0:bs={nt:.4}:rm={ht:.4}:bm={nht:.4}",
            nt = -t,
            ht = t * 0.5,
            nht = -t * 0.5
        ));
    }

    if effects.noise_reduction > 1e-3 {
        let luma = (effects.noise_reduction / 100.0 * 6.0).clamp(0.1, 10.0);
        let chroma = (luma * 0.75).clamp(0.1, 10.0);
        parts.push(format!(
            "hqdn3d={luma:.2}:{chroma:.2}:{tluma:.2}:{tchroma:.2}",
            tluma = luma * 0.8,
            tchroma = chroma * 0.8
        ));
    }

    if effects.sharpness > 1e-3 {
        let amount = (effects.sharpness / 100.0 * 1.5).clamp(0.05, 2.0);
        parts.push(format!("unsharp=5:5:{amount:.3}:5:5:0.0"));
    }

    if effects.vignette > 1e-3 {
        let angle = ((effects.vignette / 100.0).clamp(0.0, 1.0) * (PI / 4.0)).clamp(0.08, 1.2);
        parts.push(format!("vignette=angle={angle:.4}"));
    }

    parts
}

fn append_audio_eq_filters(parts: &mut Vec<String>, eq: Option<&ClipAudioEQ>) {
    let Some(eq) = eq else {
        return;
    };
    if eq.low_gain.abs() > 1e-3 {
        parts.push(format!(
            "lowshelf=f=320:g={:.2}",
            eq.low_gain.clamp(-12.0, 12.0)
        ));
    }
    if eq.mid_gain.abs() > 1e-3 {
        parts.push(format!(
            "equalizer=f=1000:t=q:w=1:g={:.2}",
            eq.mid_gain.clamp(-12.0, 12.0)
        ));
    }
    if eq.high_gain.abs() > 1e-3 {
        parts.push(format!(
            "highshelf=f=3200:g={:.2}",
            eq.high_gain.clamp(-12.0, 12.0)
        ));
    }
}

fn parse_rgba_hex(raw: &str) -> (u8, u8, u8, u8) {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix('#') {
        match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).unwrap_or(15) * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).unwrap_or(15) * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).unwrap_or(15) * 17;
                return (r, g, b, 255);
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(255);
                let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(255);
                let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(255);
                return (r, g, b, 255);
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(255);
                let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(255);
                let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(255);
                let a = u8::from_str_radix(&hex[6..8], 16).unwrap_or(255);
                return (r, g, b, a);
            }
            _ => {}
        }
    }
    match s.to_ascii_lowercase().as_str() {
        "black" => (0, 0, 0, 255),
        "red" => (239, 68, 68, 255),
        "green" => (34, 197, 94, 255),
        "blue" => (59, 130, 246, 255),
        "yellow" => (234, 179, 8, 255),
        _ => (255, 255, 255, 255),
    }
}

fn format_ffmpeg_color(raw: &str, opacity: f64) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("transparent")
        || trimmed.eq_ignore_ascii_case("none")
    {
        return None;
    }
    let (r, g, b, a) = parse_rgba_hex(trimmed);
    let eff_alpha = ((a as f64 / 255.0) * opacity).clamp(0.0, 1.0);
    if eff_alpha <= 0.005 {
        return None;
    }
    if (eff_alpha - 1.0).abs() <= 1e-3 {
        Some(format!("0x{r:02x}{g:02x}{b:02x}"))
    } else {
        Some(format!("0x{r:02x}{g:02x}{b:02x}@{eff_alpha:.2}"))
    }
}

fn escape_filter_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .replace(':', "\\:")
        .replace('\'', "\\'")
}

fn signed_offset(val: f64) -> String {
    if val.abs() <= 1e-3 {
        String::new()
    } else if val >= 0.0 {
        format!("+{val:.1}")
    } else {
        format!("{val:.1}")
    }
}

fn apply_transform_to_rgba(
    input_label: &str,
    transform: &ClipTransform,
    w: u32,
    h: u32,
    out_label: &str,
    filters: &mut Vec<String>,
) {
    let mut chain = vec!["format=rgba".to_string()];
    if (transform.scale_x - 1.0).abs() > 1e-3 || (transform.scale_y - 1.0).abs() > 1e-3 {
        let sw = make_even((w as f64 * transform.scale_x.clamp(0.05, 8.0)).round() as u32);
        let sh = make_even((h as f64 * transform.scale_y.clamp(0.05, 8.0)).round() as u32);
        chain.push(format!("scale={sw}:{sh}"));
    }
    if transform.rotation.abs() > 1e-3 {
        let rad = transform.rotation * PI / 180.0;
        chain.push(format!(
            "rotate={rad:.6}:ow=rotw({rad:.6}):oh=roth({rad:.6}):fillcolor=black@0"
        ));
    }
    if (transform.opacity - 1.0).abs() > 1e-3 {
        let op = transform.opacity.clamp(0.0, 1.0);
        chain.push(format!("colorchannelmixer=aa={op:.4}"));
    }
    filters.push(format!("[{input_label}]{}[{out_label}]", chain.join(",")));
}

/// Build the complete FFmpeg CLI argument vector and filtergraph for a normalized
/// [`LinearTimeline`]. Pure function — performs no disk I/O or process spawns.
pub fn build_ffmpeg_command_plan(
    timeline: &LinearTimeline,
    job_dir: &Path,
    output_path: &Path,
    quality: ExportQuality,
    encoder: H264Encoder,
    media_has_audio: &HashMap<String, bool>,
    sans_font: Option<&Path>,
) -> Result<FfmpegCommandPlan, String> {
    if timeline.spine.is_empty() {
        return Err("No clips to export".to_string());
    }

    let w = make_even(timeline.width);
    let h = make_even(timeline.height);
    let fps = timeline.fps.clamp(15, 60);
    let res_scale = (h as f64 / timeline.source_height.max(1) as f64).clamp(0.25, 4.0);

    let mut args = vec!["-nostdin".to_string(), "-y".to_string()];
    #[cfg(target_os = "linux")]
    if encoder == H264Encoder::Vaapi {
        args.push("-vaapi_device".to_string());
        args.push("/dev/dri/renderD128".to_string());
    }

    let mut input_idx: usize = 0;
    let mut filters: Vec<String> = Vec::new();
    let mut scratch_files: Vec<ScratchAsset> = Vec::new();

    // Track per-spine-clip output pads and durations
    let mut spine_v_pads: Vec<String> = Vec::with_capacity(timeline.spine.len());
    let mut spine_a_pads: Vec<String> = Vec::with_capacity(timeline.spine.len());
    let mut spine_durs: Vec<f64> = Vec::with_capacity(timeline.spine.len());

    // Helper closure to add an input and advance index
    let push_input =
        |args: &mut Vec<String>, idx: &mut usize, pre_args: &[String], path: &str| -> usize {
            for a in pre_args {
                args.push(a.clone());
            }
            args.push("-i".to_string());
            args.push(path.to_string());
            let assigned = *idx;
            *idx += 1;
            assigned
        };

    // -----------------------------------------------------------------------
    // 1. Spine clips (video + audio per clip)
    // -----------------------------------------------------------------------
    for (i, clip) in timeline.spine.iter().enumerate() {
        let clip_dur = (clip.duration_frames / fps as f64).max(0.04);
        spine_durs.push(clip_dur);
        let in_point = clip.in_point.max(0.0);
        let is_image = clip.media_type == MediaType::Image;
        let is_freeze = !is_image && clip.speed <= 0.0;
        let speed = if is_freeze || is_image {
            1.0
        } else {
            clip.speed.clamp(0.1, 8.0)
        };
        let raw_dur = clip_dur * speed;

        let grading = build_color_grading_filters(&clip.effects);

        // Determine whether CorridorKey is active on this clip
        let active_keyer = clip
            .keyer
            .as_ref()
            .filter(|k| k.enabled && !k.matte_path.trim().is_empty());

        let (primary_video_path, primary_seek) = if let Some(keyer) = active_keyer {
            if let Some(ref fg_path) = keyer.foreground_path {
                if !fg_path.trim().is_empty() {
                    (fg_path.as_str(), 0.0_f64)
                } else {
                    (clip.source_path.as_str(), in_point)
                }
            } else {
                (clip.source_path.as_str(), in_point)
            }
        } else {
            (clip.source_path.as_str(), in_point)
        };

        // Add primary media input
        let main_idx = if is_image {
            push_input(
                &mut args,
                &mut input_idx,
                &[
                    "-loop".to_string(),
                    "1".to_string(),
                    "-t".to_string(),
                    format!("{clip_dur:.6}"),
                ],
                primary_video_path,
            )
        } else if is_freeze {
            let safe_seek = if clip.source_duration > 0.05 {
                primary_seek.min((clip.source_duration - 0.04).max(0.0))
            } else {
                primary_seek
            };
            let mut pre = Vec::new();
            if safe_seek > 0.0 {
                pre.push("-ss".to_string());
                pre.push(format!("{safe_seek:.6}"));
            }
            pre.push("-t".to_string());
            pre.push("1.0".to_string());
            push_input(&mut args, &mut input_idx, &pre, primary_video_path)
        } else {
            let mut pre = Vec::new();
            if primary_seek > 0.0 {
                pre.push("-ss".to_string());
                pre.push(format!("{primary_seek:.6}"));
            }
            pre.push("-t".to_string());
            pre.push(format!("{raw_dur:.6}"));
            push_input(&mut args, &mut input_idx, &pre, primary_video_path)
        };

        let sv_pad = format!("sv{i}");
        let sa_pad = format!("sa{i}");

        // Build video filter for clip i
        if let Some(keyer) = active_keyer {
            // Matte input is always trimmed starting at 0 by CorridorKey
            let matte_idx = if is_freeze {
                push_input(
                    &mut args,
                    &mut input_idx,
                    &["-t".to_string(), "1.0".to_string()],
                    &keyer.matte_path,
                )
            } else {
                push_input(
                    &mut args,
                    &mut input_idx,
                    &["-t".to_string(), format!("{raw_dur:.6}")],
                    &keyer.matte_path,
                )
            };

            let mut fg_chain = Vec::new();
            let mut mat_chain = Vec::new();

            if is_freeze {
                let freeze_expr = format!(
                    "trim=end_frame=1,setpts=PTS-STARTPTS,tpad=stop_mode=clone:stop_duration={clip_dur:.6},trim=duration={clip_dur:.6},setpts=PTS-STARTPTS,fps={fps}"
                );
                fg_chain.push(freeze_expr.clone());
                mat_chain.push(freeze_expr);
            } else if !is_image && (speed - 1.0).abs() > 1e-4 {
                let pts = format!("setpts=PTS/{speed:.6},fps={fps}");
                fg_chain.push(pts.clone());
                mat_chain.push(pts);
            } else {
                fg_chain.push(format!("fps={fps}"));
                mat_chain.push(format!("fps={fps}"));
            }

            let bg_type = keyer
                .background
                .as_ref()
                .map(|b| b.bg_type.to_ascii_lowercase())
                .unwrap_or_else(|| "black".to_string());
            let need_split_blur = bg_type == "blur"
                && keyer
                    .foreground_path
                    .as_deref()
                    .map(|p| p.trim().is_empty())
                    .unwrap_or(true);

            let fg_source_pad = if need_split_blur {
                let s_fg = format!("ksrc_fg_{i}");
                let s_bg = format!("ksrc_bg_{i}");
                filters.push(format!("[{main_idx}:v]split=2[{s_fg}][{s_bg}]"));
                s_fg
            } else {
                format!("{main_idx}:v")
            };

            fg_chain.push(build_fit_fill_filters(w, h, clip.fit_mode, true));
            fg_chain.extend(grading.clone());
            fg_chain.push("format=rgba".to_string());

            mat_chain.push(build_fit_fill_filters(w, h, clip.fit_mode, false));
            mat_chain.push("format=gray".to_string());

            let fg_pre = format!("kfg_pre_{i}");
            let mat_pre = format!("kmat_pre_{i}");
            let keyed_rgba = format!("keyed_rgba_{i}");
            filters.push(format!("[{fg_source_pad}]{}[{fg_pre}]", fg_chain.join(",")));
            filters.push(format!("[{matte_idx}:v]{}[{mat_pre}]", mat_chain.join(",")));
            filters.push(format!("[{fg_pre}][{mat_pre}]alphamerge[{keyed_rgba}]"));

            // Apply optional transform on the keyed RGBA foreground before compositing over backdrop
            let fg_final = if clip.transform.is_identity() {
                keyed_rgba
            } else {
                let xf_pad = format!("keyed_xf_{i}");
                apply_transform_to_rgba(&keyed_rgba, &clip.transform, w, h, &xf_pad, &mut filters);
                xf_pad
            };

            // Build backdrop canvas
            let bg_pad = format!("kbg_{i}");
            match bg_type.as_str() {
                "color" => {
                    let color_val = keyer
                        .background
                        .as_ref()
                        .and_then(|b| b.color.as_deref())
                        .and_then(|c| format_ffmpeg_color(c, 1.0))
                        .unwrap_or_else(|| "black".to_string());
                    filters.push(format!(
                        "color=c={color_val}:s={w}x{h}:r={fps}:d={clip_dur:.6}[{bg_pad}]"
                    ));
                }
                "blur" => {
                    let blur_src_pad = if need_split_blur {
                        format!("ksrc_bg_{i}")
                    } else {
                        let mut pre = Vec::new();
                        if in_point > 0.0 {
                            pre.push("-ss".to_string());
                            pre.push(format!("{in_point:.6}"));
                        }
                        if is_freeze {
                            pre.push("-t".to_string());
                            pre.push("1.0".to_string());
                        } else {
                            pre.push("-t".to_string());
                            pre.push(format!("{raw_dur:.6}"));
                        }
                        let blur_idx =
                            push_input(&mut args, &mut input_idx, &pre, &clip.source_path);
                        format!("{blur_idx}:v")
                    };
                    let mut blur_chain = Vec::new();
                    if is_freeze {
                        blur_chain.push(format!(
                            "trim=end_frame=1,setpts=PTS-STARTPTS,tpad=stop_mode=clone:stop_duration={clip_dur:.6},trim=duration={clip_dur:.6},setpts=PTS-STARTPTS,fps={fps}"
                        ));
                    } else if (speed - 1.0).abs() > 1e-4 {
                        blur_chain.push(format!("setpts=PTS/{speed:.6},fps={fps}"));
                    } else {
                        blur_chain.push(format!("fps={fps}"));
                    }
                    blur_chain.push(build_fit_fill_filters(w, h, FitMode::Fill, false));
                    blur_chain.push("gblur=sigma=24".to_string());
                    filters.push(format!(
                        "[{blur_src_pad}]{}[{bg_pad}]",
                        blur_chain.join(",")
                    ));
                }
                "image" => {
                    if let Some(img_path) = keyer
                        .background
                        .as_ref()
                        .and_then(|b| b.image_path.as_deref())
                        .filter(|p| !p.trim().is_empty())
                    {
                        let img_idx = push_input(
                            &mut args,
                            &mut input_idx,
                            &[
                                "-loop".to_string(),
                                "1".to_string(),
                                "-t".to_string(),
                                format!("{clip_dur:.6}"),
                            ],
                            img_path,
                        );
                        filters.push(format!(
                            "[{img_idx}:v]{},fps={fps}[{bg_pad}]",
                            build_fit_fill_filters(w, h, FitMode::Fill, false)
                        ));
                    } else {
                        filters.push(format!(
                            "color=c=black:s={w}x{h}:r={fps}:d={clip_dur:.6}[{bg_pad}]"
                        ));
                    }
                }
                _ => {
                    filters.push(format!(
                        "color=c=black:s={w}x{h}:r={fps}:d={clip_dur:.6}[{bg_pad}]"
                    ));
                }
            }

            let dx = signed_offset(clip.transform.x);
            let dy = signed_offset(clip.transform.y);
            filters.push(format!(
                "[{bg_pad}][{fg_final}]overlay=x=(W-w)/2{dx}:y=(H-h)/2{dy}:shortest=1,fps={fps},settb=AVTB,setpts=PTS-STARTPTS,format=yuv420p[{sv_pad}]"
            ));
        } else {
            // Standard non-keyed video / image / freeze frame clip
            let mut v_chain = Vec::new();
            if is_freeze {
                v_chain.push(format!(
                    "trim=end_frame=1,setpts=PTS-STARTPTS,tpad=stop_mode=clone:stop_duration={clip_dur:.6},trim=duration={clip_dur:.6},setpts=PTS-STARTPTS,fps={fps}"
                ));
            } else if !is_image && (speed - 1.0).abs() > 1e-4 {
                v_chain.push(format!("setpts=PTS/{speed:.6},fps={fps}"));
            } else {
                v_chain.push(format!("fps={fps}"));
            }
            v_chain.push(build_fit_fill_filters(w, h, clip.fit_mode, false));
            v_chain.extend(grading);

            if clip.transform.is_identity() {
                v_chain.push(format!(
                    "fps={fps},settb=AVTB,setpts=PTS-STARTPTS,format=yuv420p"
                ));
                filters.push(format!("[{main_idx}:v]{}[{sv_pad}]", v_chain.join(",")));
            } else {
                let graded_pad = format!("vgraded_{i}");
                let xf_pad = format!("vxf_{i}");
                let bg_pad = format!("vbg_{i}");
                filters.push(format!("[{main_idx}:v]{}[{graded_pad}]", v_chain.join(",")));
                apply_transform_to_rgba(&graded_pad, &clip.transform, w, h, &xf_pad, &mut filters);
                filters.push(format!(
                    "color=c=black:s={w}x{h}:r={fps}:d={clip_dur:.6}[{bg_pad}]"
                ));
                let dx = signed_offset(clip.transform.x);
                let dy = signed_offset(clip.transform.y);
                filters.push(format!(
                    "[{bg_pad}][{xf_pad}]overlay=x=(W-w)/2{dx}:y=(H-h)/2{dy}:shortest=1,fps={fps},settb=AVTB,setpts=PTS-STARTPTS,format=yuv420p[{sv_pad}]"
                ));
            }
        }
        spine_v_pads.push(sv_pad);

        // Build audio filter for clip i (probed `has_audio` prevents `:a` crashes)
        let source_has_audio = !is_image
            && !is_freeze
            && media_has_audio
                .get(primary_video_path)
                .copied()
                .unwrap_or(false);
        if source_has_audio && !clip.muted && clip.volume > 0.0 {
            let mut a_chain = vec![
                "asetpts=PTS-STARTPTS".to_string(),
                "aformat=sample_rates=48000:channel_layouts=stereo".to_string(),
            ];
            a_chain.extend(build_atempo_chain(speed));
            a_chain.push(format!("atrim=duration={clip_dur:.6}"));
            if (clip.volume - 1.0).abs() > 1e-3 {
                a_chain.push(format!("volume={:.4}", clip.volume));
            }
            if clip.fade_in > 1e-3 {
                a_chain.push(format!(
                    "afade=t=in:st=0:d={:.4}",
                    clip.fade_in.min(clip_dur)
                ));
            }
            if clip.fade_out > 1e-3 {
                let fo = clip.fade_out.min(clip_dur);
                let st = (clip_dur - fo).max(0.0);
                a_chain.push(format!("afade=t=out:st={st:.4}:d={fo:.4}"));
            }
            append_audio_eq_filters(&mut a_chain, clip.eq.as_ref());
            a_chain.push("asetpts=PTS-STARTPTS".to_string());
            filters.push(format!("[{main_idx}:a]{}[{sa_pad}]", a_chain.join(",")));
        } else {
            filters.push(format!(
                "anullsrc=channel_layout=stereo:sample_rate=48000,atrim=duration={clip_dur:.6},asetpts=PTS-STARTPTS[{sa_pad}]"
            ));
        }
        spine_a_pads.push(sa_pad);
    }

    // -----------------------------------------------------------------------
    // 2. Chain spine clips (concat at hard cuts, xfade + acrossfade at transitions)
    // -----------------------------------------------------------------------
    let (mut cur_v, mut cur_a, mut total_duration) = (
        spine_v_pads[0].clone(),
        spine_a_pads[0].clone(),
        spine_durs[0],
    );

    let mut i = 0;
    while i + 1 < timeline.spine.len() {
        if let Some(ref tr) = timeline.spine[i].transition {
            let next_v = &spine_v_pads[i + 1];
            let next_a = &spine_a_pads[i + 1];
            let d_next = spine_durs[i + 1];
            let td = tr
                .duration
                .min(spine_durs[i] * 0.45)
                .min(d_next * 0.45)
                .min(total_duration * 0.45)
                .max(0.04);
            let offset = (total_duration - td).max(0.0);
            let xfade_name = map_transition_name(&tr.transition_type);

            let out_v = format!("vx_{i}");
            let out_a = format!("ax_{i}");
            filters.push(format!(
                "[{cur_v}][{next_v}]xfade=transition={xfade_name}:duration={td:.6}:offset={offset:.6}[{out_v}]"
            ));
            filters.push(format!(
                "[{cur_a}][{next_a}]acrossfade=d={td:.6}:c1=tri:c2=tri[{out_a}]"
            ));

            cur_v = out_v;
            cur_a = out_a;
            total_duration = (total_duration + d_next - td).max(0.04);
            i += 1;
        } else {
            // Batch consecutive hard cuts into a single concat node
            let mut batch_end = i + 1;
            while batch_end + 1 < timeline.spine.len()
                && timeline.spine[batch_end].transition.is_none()
            {
                batch_end += 1;
            }
            let count = (batch_end - i) + 1;
            let mut concat_inputs = format!("[{cur_v}][{cur_a}]");
            for j in (i + 1)..=batch_end {
                concat_inputs.push_str(&format!("[{}][{}]", spine_v_pads[j], spine_a_pads[j]));
                total_duration += spine_durs[j];
            }
            let raw_vc = format!("vc_raw_{i}");
            let out_v = format!("vc_{i}");
            let out_a = format!("ac_{i}");
            filters.push(format!(
                "{concat_inputs}concat=n={count}:v=1:a=1[{raw_vc}][{out_a}]"
            ));
            filters.push(format!("[{raw_vc}]settb=AVTB[{out_v}]"));
            cur_v = out_v;
            cur_a = out_a;
            i = batch_end;
        }
    }

    // -----------------------------------------------------------------------
    // 3. Overlays (text via textfile + drawtext, stickers via RGBA PNG + overlay)
    // -----------------------------------------------------------------------
    for (ov_idx, ov) in timeline.overlays.iter().enumerate() {
        let start_sec = (ov.start_frame / fps as f64).max(0.0);
        let dur_sec = (ov.duration_frames / fps as f64).max(0.04);
        let end_sec = start_sec + dur_sec;
        if end_sec <= start_sec {
            continue;
        }

        let dx = signed_offset(ov.x * res_scale);
        let dy = signed_offset(ov.y * res_scale);

        match ov.kind {
            OverlayKind::Text => {
                if ov.text.trim().is_empty() {
                    continue;
                }
                let text_file = job_dir.join(format!("overlay_text_{ov_idx}.txt"));
                scratch_files.push(ScratchAsset::TextFile {
                    path: text_file.clone(),
                    content: ov.text.clone(),
                });

                let fontsize = (ov.font_size * ov.scale.max(0.1) * res_scale)
                    .round()
                    .clamp(8.0, 500.0) as u32;
                let fontcolor = format_ffmpeg_color(&ov.font_color, ov.opacity)
                    .unwrap_or_else(|| "white".to_string());
                let font_opt = match sans_font {
                    Some(p) => format!("fontfile='{}'", escape_filter_path(p)),
                    None => "font=Sans".to_string(),
                };
                let box_opt = ov
                    .background_color
                    .as_deref()
                    .and_then(|c| format_ffmpeg_color(c, ov.opacity))
                    .map(|bc| format!(":box=1:boxcolor={bc}:boxborderw=10"))
                    .unwrap_or_default();

                let out_v = format!("ov_t_{ov_idx}");
                filters.push(format!(
                    "[{cur_v}]drawtext={font_opt}:textfile='{text_path}':fontsize={fontsize}:fontcolor={fontcolor}{box_opt}:x=(w-text_w)/2{dx}:y=(h-text_h)/2{dy}:enable='between(t,{start_sec:.3},{end_sec:.3})'[{out_v}]",
                    text_path = escape_filter_path(&text_file),
                ));
                cur_v = out_v;
            }
            OverlayKind::Sticker => {
                let sticker_id = ov
                    .sticker_id
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("star")
                    .to_string();
                let base_size = if ov.font_size > 16.0 {
                    ov.font_size * 1.35
                } else {
                    140.0
                };
                let size = (base_size * ov.scale.max(0.1) * res_scale)
                    .round()
                    .clamp(24.0, 800.0) as u32;
                let sticker_path = job_dir.join(format!("sticker_{ov_idx}.png"));
                scratch_files.push(ScratchAsset::StickerPng {
                    path: sticker_path.clone(),
                    sticker_id,
                    color: ov.font_color.clone(),
                    size,
                });

                let st_idx = push_input(
                    &mut args,
                    &mut input_idx,
                    &[],
                    &sticker_path.to_string_lossy(),
                );
                let mut st_chain = vec!["format=rgba".to_string()];
                if ov.rotation.abs() > 1e-3 {
                    let rad = ov.rotation * PI / 180.0;
                    st_chain.push(format!(
                        "rotate={rad:.6}:ow=rotw({rad:.6}):oh=roth({rad:.6}):fillcolor=black@0"
                    ));
                }
                if (ov.opacity - 1.0).abs() > 1e-3 {
                    let op = ov.opacity.clamp(0.0, 1.0);
                    st_chain.push(format!("colorchannelmixer=aa={op:.4}"));
                }
                let st_pad = format!("st_{ov_idx}");
                filters.push(format!("[{st_idx}:v]{}[{st_pad}]", st_chain.join(",")));

                let out_v = format!("ov_s_{ov_idx}");
                filters.push(format!(
                    "[{cur_v}][{st_pad}]overlay=x=(W-w)/2{dx}:y=(H-h)/2{dy}:eof_action=repeat:enable='between(t,{start_sec:.3},{end_sec:.3})'[{out_v}]"
                ));
                cur_v = out_v;
            }
        }
    }

    // -----------------------------------------------------------------------
    // 4. Audio lane (trim, volume, afade, 3-band EQ, adelay, optional ducking)
    // -----------------------------------------------------------------------
    let active_audio: Vec<&AudioClip> = timeline
        .audio
        .iter()
        .filter(|a| {
            !a.muted
                && a.volume > 0.0
                && !a.source_path.trim().is_empty()
                && media_has_audio
                    .get(&a.source_path)
                    .copied()
                    .unwrap_or(false)
        })
        .collect();

    let mut duck_count = 0usize;
    for ac in &active_audio {
        if ac.eq.as_ref().is_some_and(|e| e.ducking) {
            duck_count += 1;
        }
    }

    let final_a = if active_audio.is_empty() {
        cur_a
    } else {
        let spine_mix_pad = if duck_count > 0 {
            let mut split_labels = String::from("[spine_a_mix]");
            for k in 0..duck_count {
                split_labels.push_str(&format!("[spine_a_sc_{k}]"));
            }
            filters.push(format!("[{cur_a}]asplit={}{split_labels}", 1 + duck_count));
            "spine_a_mix".to_string()
        } else {
            cur_a
        };

        let mut mix_pads = vec![spine_mix_pad];
        let mut sc_idx = 0usize;

        for (k, ac) in active_audio.iter().enumerate() {
            let clip_dur = (ac.duration_frames / fps as f64).max(0.04);
            let start_sec = (ac.start_frame / fps as f64).max(0.0);
            let in_point = ac.in_point.max(0.0);

            let mut pre = Vec::new();
            if in_point > 0.0 {
                pre.push("-ss".to_string());
                pre.push(format!("{in_point:.6}"));
            }
            pre.push("-t".to_string());
            pre.push(format!("{clip_dur:.6}"));
            let a_idx = push_input(&mut args, &mut input_idx, &pre, &ac.source_path);

            let mut a_chain = vec![
                "asetpts=PTS-STARTPTS".to_string(),
                "aformat=sample_rates=48000:channel_layouts=stereo".to_string(),
                format!("atrim=duration={clip_dur:.6}"),
            ];
            if (ac.volume - 1.0).abs() > 1e-3 {
                a_chain.push(format!("volume={:.4}", ac.volume));
            }
            if ac.fade_in > 1e-3 {
                a_chain.push(format!("afade=t=in:st=0:d={:.4}", ac.fade_in.min(clip_dur)));
            }
            if ac.fade_out > 1e-3 {
                let fo = ac.fade_out.min(clip_dur);
                let st = (clip_dur - fo).max(0.0);
                a_chain.push(format!("afade=t=out:st={st:.4}:d={fo:.4}"));
            }
            append_audio_eq_filters(&mut a_chain, ac.eq.as_ref());
            if start_sec > 1e-3 {
                let delay_ms = (start_sec * 1000.0).round() as u64;
                a_chain.push(format!("adelay={delay_ms}|{delay_ms}"));
            }
            a_chain.push("asetpts=PTS-STARTPTS".to_string());

            let raw_pad = format!("alane_{k}");
            filters.push(format!("[{a_idx}:a]{}[{raw_pad}]", a_chain.join(",")));

            if ac.eq.as_ref().is_some_and(|e| e.ducking) {
                let ducked_pad = format!("alane_duck_{k}");
                let sc_pad = format!("spine_a_sc_{sc_idx}");
                sc_idx += 1;
                filters.push(format!(
                    "[{raw_pad}][{sc_pad}]sidechaincompress=threshold=0.03:ratio=6:attack=50:release=400[{ducked_pad}]"
                ));
                mix_pads.push(ducked_pad);
            } else {
                mix_pads.push(raw_pad);
            }
        }

        let mixed_pad = "outa_mixed".to_string();
        let inputs_str: String = mix_pads.iter().map(|p| format!("[{p}]")).collect();
        filters.push(format!(
            "{inputs_str}amix=inputs={}:duration=first:dropout_transition=0:normalize=0[{mixed_pad}]",
            mix_pads.len()
        ));
        mixed_pad
    };

    // Final video format adjustment (and VAAPI hwupload if selected)
    let final_v = "outv_final".to_string();
    if encoder == H264Encoder::Vaapi {
        filters.push(format!("[{cur_v}]format=nv12,hwupload[{final_v}]"));
    } else {
        filters.push(format!("[{cur_v}]format=yuv420p[{final_v}]"));
    }

    let filter_complex = filters.join(";");
    args.push("-filter_complex".to_string());
    args.push(filter_complex.clone());
    args.push("-map".to_string());
    args.push(format!("[{final_v}]"));
    args.push("-map".to_string());
    args.push(format!("[{final_a}]"));

    let crf = quality.crf().to_string();
    match encoder {
        H264Encoder::VideoToolbox => {
            args.extend([
                "-c:v".to_string(),
                "h264_videotoolbox".to_string(),
                "-b:v".to_string(),
                match quality {
                    ExportQuality::Low => "3000k",
                    ExportQuality::Medium => "6000k",
                    ExportQuality::High => "12000k",
                }
                .to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
        H264Encoder::Nvenc => {
            args.extend([
                "-c:v".to_string(),
                "h264_nvenc".to_string(),
                "-preset".to_string(),
                "p4".to_string(),
                "-cq".to_string(),
                crf,
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
        H264Encoder::Vaapi => {
            args.extend([
                "-c:v".to_string(),
                "h264_vaapi".to_string(),
                "-qp".to_string(),
                crf,
            ]);
        }
        H264Encoder::Libx264 => {
            args.extend([
                "-c:v".to_string(),
                "libx264".to_string(),
                "-preset".to_string(),
                "medium".to_string(),
                "-crf".to_string(),
                crf,
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
    }

    args.extend([
        "-c:a".to_string(),
        "aac".to_string(),
        "-b:a".to_string(),
        "192k".to_string(),
        "-movflags".to_string(),
        "+faststart".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        output_path.to_string_lossy().to_string(),
    ]);

    Ok(FfmpegCommandPlan {
        args,
        filter_complex,
        total_duration,
        encoder_name: encoder.name().to_string(),
        has_audio: true,
        scratch_files,
    })
}

// ---------------------------------------------------------------------------
// Sticker PNG Rasterization (Anti-Aliased RGBA via `image` crate)
// ---------------------------------------------------------------------------

fn point_in_polygon(px: f64, py: f64, verts: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = verts.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = verts[i];
        let (xj, yj) = verts[j];
        let intersects =
            ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / ((yj - yi) + 1e-12) + xi);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn star_vertices() -> Vec<(f64, f64)> {
    let mut verts = Vec::with_capacity(10);
    for k in 0..10 {
        let angle = -PI / 2.0 + (k as f64) * PI / 5.0;
        let r = if k % 2 == 0 { 0.86 } else { 0.36 };
        verts.push((r * angle.cos(), r * angle.sin()));
    }
    verts
}

fn point_in_sticker(shape: &str, nx: f64, ny: f64) -> bool {
    match shape.trim().to_ascii_lowercase().as_str() {
        "circle" => (nx * nx + ny * ny) <= 0.82 * 0.82,
        "square" => {
            // Rounded square
            let ax = (nx.abs() - 0.64).max(0.0);
            let ay = (ny.abs() - 0.64).max(0.0);
            (ax * ax + ay * ay) <= 0.14 * 0.14
        }
        "triangle" => point_in_polygon(nx, ny, &[(0.0, -0.82), (0.80, 0.72), (-0.80, 0.72)]),
        "star" => point_in_polygon(nx, ny, &star_vertices()),
        "heart" => {
            let hx = nx * 1.25;
            let hy = -ny * 1.25 + 0.12;
            let a = hx * hx + hy * hy - 1.0;
            a * a * a - hx * hx * hy * hy * hy <= 0.0
        }
        "diamond" => (nx.abs() / 0.72 + ny.abs() / 0.86) <= 1.0,
        "arrow" => point_in_polygon(
            nx,
            ny,
            &[
                (-0.82, -0.26),
                (0.12, -0.26),
                (0.12, -0.62),
                (0.86, 0.0),
                (0.12, 0.62),
                (0.12, 0.26),
                (-0.82, 0.26),
            ],
        ),
        "sparkle" => (nx.abs().powf(0.62) + ny.abs().powf(0.62)) <= 0.88_f64.powf(0.62),
        "badge" => {
            let r = (nx * nx + ny * ny).sqrt();
            let theta = ny.atan2(nx);
            r <= 0.76 + 0.08 * (12.0 * theta).cos()
        }
        _ => (nx * nx + ny * ny) <= 0.82 * 0.82,
    }
}

/// Render an anti-aliased built-in sticker shape to an RGBA PNG file using the
/// `image` crate (`RgbaImage`) with 4x4 subpixel supersampling.
pub fn render_sticker_png(
    sticker_id: &str,
    color_hex: &str,
    size: u32,
    out_path: &Path,
) -> Result<(), String> {
    let dim = size.clamp(16, 1024);
    let (r, g, b, base_a) = parse_rgba_hex(color_hex);
    let mut img = RgbaImage::new(dim, dim);
    let inv_dim = 2.0 / dim as f64;
    const SUB: usize = 4;
    let sub_step = 1.0 / SUB as f64;

    for y in 0..dim {
        for x in 0..dim {
            let mut hits = 0u32;
            for sy in 0..SUB {
                let ny = (y as f64 + (sy as f64 + 0.5) * sub_step) * inv_dim - 1.0;
                for sx in 0..SUB {
                    let nx = (x as f64 + (sx as f64 + 0.5) * sub_step) * inv_dim - 1.0;
                    if point_in_sticker(sticker_id, nx, ny) {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                let coverage = hits as f64 / (SUB * SUB) as f64;
                let alpha = ((base_a as f64) * coverage).round().clamp(0.0, 255.0) as u8;
                img.put_pixel(x, y, Rgba([r, g, b, alpha]));
            }
        }
    }

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create sticker directory: {e}"))?;
    }
    img.save(out_path)
        .map_err(|e| format!("failed to save sticker PNG: {e}"))
}

// ---------------------------------------------------------------------------
// Async Job Registry & Background FFmpeg Execution
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct ExportJob {
    pub job_id: String,
    pub status: String,
    pub stage: String,
    pub progress: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

struct ExportJobState {
    job_id: String,
    status: String,
    stage: String,
    progress: f32,
    error: Option<String>,
    size: Option<u64>,
    job_dir: PathBuf,
    output_path: PathBuf,
    cancel: Arc<AtomicBool>,
    notify: Arc<Notify>,
    started_at: Instant,
}

static EXPORT_JOBS: OnceLock<Mutex<HashMap<String, ExportJobState>>> = OnceLock::new();

fn registry() -> &'static Mutex<HashMap<String, ExportJobState>> {
    EXPORT_JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn export_root() -> PathBuf {
    std::env::temp_dir()
}

fn snapshot(job: &ExportJobState) -> ExportJob {
    ExportJob {
        job_id: job.job_id.clone(),
        status: job.status.clone(),
        stage: job.stage.clone(),
        progress: job.progress,
        error: job.error.clone(),
        size: job.size,
    }
}

fn with_job<F: FnOnce(&mut ExportJobState)>(id: &str, f: F) {
    if let Ok(mut jobs) = registry().lock() {
        if let Some(job) = jobs.get_mut(id) {
            f(job);
        }
    }
}

fn prune_old_jobs() {
    let mut expired_dirs = Vec::new();
    if let Ok(mut jobs) = registry().lock() {
        let now = Instant::now();
        jobs.retain(|_, job| {
            let running = job.status == "queued" || job.status == "processing";
            let keep = running || now.duration_since(job.started_at) < JOB_RETENTION;
            if !keep {
                expired_dirs.push(job.job_dir.clone());
            }
            keep
        });
    }
    for dir in expired_dirs {
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn register_job(job_dir: PathBuf, output_path: PathBuf) -> String {
    prune_old_jobs();
    let id = uuid::Uuid::new_v4().to_string();
    if let Ok(mut jobs) = registry().lock() {
        jobs.insert(
            id.clone(),
            ExportJobState {
                job_id: id.clone(),
                status: "queued".to_string(),
                stage: "Queued".to_string(),
                progress: 0.0,
                error: None,
                size: None,
                job_dir,
                output_path,
                cancel: Arc::new(AtomicBool::new(false)),
                notify: Arc::new(Notify::new()),
                started_at: Instant::now(),
            },
        );
    }
    id
}

fn job_handles(id: &str) -> Result<(Arc<AtomicBool>, Arc<Notify>), String> {
    let jobs = registry()
        .lock()
        .map_err(|_| "export registry unavailable".to_string())?;
    let job = jobs
        .get(id)
        .ok_or_else(|| "unknown export job".to_string())?;
    Ok((job.cancel.clone(), job.notify.clone()))
}

pub fn job_snapshot(job_id: &str) -> Option<ExportJob> {
    registry()
        .lock()
        .ok()
        .and_then(|jobs| jobs.get(job_id).map(snapshot))
}

pub fn cancel_export_job(job_id: &str) -> Result<(), String> {
    let jobs = registry()
        .lock()
        .map_err(|_| "export registry unavailable".to_string())?;
    let job = jobs
        .get(job_id)
        .ok_or_else(|| "unknown export job".to_string())?;
    if job.status != "queued" && job.status != "processing" {
        return Err("export job already finished".to_string());
    }
    job.cancel.store(true, Ordering::SeqCst);
    job.notify.notify_one();
    Ok(())
}

pub fn output_file_path(job_id: &str) -> Option<PathBuf> {
    registry().lock().ok().and_then(|jobs| {
        let job = jobs.get(job_id)?;
        if job.status == "ready" && job.output_path.is_file() {
            Some(job.output_path.clone())
        } else {
            None
        }
    })
}

async fn validate_and_canonicalize_path(
    raw_path: &str,
    state: &AppState,
) -> Result<String, (StatusCode, String)> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Empty media path".to_string()));
    }
    let canonical = resolve_media_path(trimmed).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            format!("Media file not found: {trimmed}"),
        )
    })?;
    ensure_streamable_path(&canonical, trimmed, state).await?;
    Ok(canonical.to_string_lossy().to_string())
}

async fn validate_timeline_paths(
    timeline: &mut LinearTimeline,
    state: &AppState,
) -> Result<(), (StatusCode, String)> {
    for clip in &mut timeline.spine {
        clip.source_path = validate_and_canonicalize_path(&clip.source_path, state).await?;
        if let Some(ref mut keyer) = clip.keyer {
            if keyer.enabled {
                keyer.matte_path = validate_and_canonicalize_path(&keyer.matte_path, state).await?;
                if let Some(ref mut fg) = keyer.foreground_path {
                    if !fg.trim().is_empty() {
                        *fg = validate_and_canonicalize_path(fg, state).await?;
                    }
                }
                if let Some(ref mut bg) = keyer.background {
                    if bg.bg_type.eq_ignore_ascii_case("image") {
                        if let Some(ref mut img) = bg.image_path {
                            if !img.trim().is_empty() {
                                *img = validate_and_canonicalize_path(img, state).await?;
                            }
                        }
                    }
                }
            }
        }
    }

    for ac in &mut timeline.audio {
        ac.source_path = validate_and_canonicalize_path(&ac.source_path, state).await?;
    }

    Ok(())
}

async fn load_project_from_db(
    state: &AppState,
    project_id: &Value,
) -> Result<(Value, Option<[u32; 2]>, Option<u32>), (StatusCode, String)> {
    let id_str = match project_id {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => return Err((StatusCode::BAD_REQUEST, "Invalid project_id".to_string())),
    };
    let proj = crate::routes::nle::find_project_by_id_or_uuid(&state.db, &id_str).await?;
    let json_val = match proj.project_json {
        Some(s) if !s.trim().is_empty() => Value::String(s),
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                "Project timeline is empty".to_string(),
            ))
        }
    };
    let res = if proj.width > 0 && proj.height > 0 {
        Some([proj.width as u32, proj.height as u32])
    } else {
        None
    };
    let fps = (proj.fps > 0).then_some(proj.fps as u32);
    Ok((json_val, res, fps))
}

async fn probe_timeline_audio(timeline: &LinearTimeline) -> HashMap<String, bool> {
    let mut paths_to_probe: HashSet<String> = HashSet::new();
    for clip in &timeline.spine {
        if clip.media_type == MediaType::Video && clip.speed > 0.0 {
            if let Some(ref keyer) = clip.keyer {
                if keyer.enabled {
                    if let Some(ref fg) = keyer.foreground_path {
                        if !fg.trim().is_empty() {
                            paths_to_probe.insert(fg.clone());
                            continue;
                        }
                    }
                }
            }
            paths_to_probe.insert(clip.source_path.clone());
        }
    }
    for ac in &timeline.audio {
        if !ac.muted && ac.volume > 0.0 {
            paths_to_probe.insert(ac.source_path.clone());
        }
    }

    let paths: Vec<String> = paths_to_probe.into_iter().collect();
    tokio::task::spawn_blocking(move || {
        let mut map = HashMap::with_capacity(paths.len());
        for p in paths {
            let has_audio = probe_video_blocking(&p)
                .map(|info| !info.audio_codec.trim().is_empty())
                .unwrap_or(false);
            map.insert(p, has_audio);
        }
        map
    })
    .await
    .unwrap_or_default()
}

/// Start an asynchronous FFmpeg export job for a linear or legacy project payload.
pub async fn start_export_job(
    state: &AppState,
    request: ExportProjectRequest,
) -> Result<ExportJob, (StatusCode, String)> {
    let (raw_project_json, db_res, db_fps) = match (&request.project_json, &request.project_id) {
        (Value::Null, Some(pid)) => load_project_from_db(state, pid).await?,
        (Value::Object(map), Some(pid)) if map.is_empty() => {
            load_project_from_db(state, pid).await?
        }
        _ => (request.project_json.clone(), None, None),
    };

    let mut timeline = normalize_project_json(
        &raw_project_json,
        request.resolution.or(db_res),
        request.fps.or(db_fps),
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    if timeline.spine.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "No clips to export".to_string()));
    }

    validate_timeline_paths(&mut timeline, state).await?;

    let media_has_audio = probe_timeline_audio(&timeline).await;
    let quality = ExportQuality::from_opt(request.quality.as_deref());

    let job_uuid = uuid::Uuid::new_v4();
    let job_dir = export_root().join(format!("prism_export_{job_uuid}"));
    let output_path = job_dir.join("output.mp4");
    tokio::fs::create_dir_all(&job_dir)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let job_id = register_job(job_dir.clone(), output_path.clone());
    let spawn_id = job_id.clone();

    tokio::spawn(async move {
        with_job(&spawn_id, |job| {
            job.status = "processing".to_string();
            job.stage = "Preparing export".to_string();
            job.progress = 2.0;
        });

        let sans_font = tokio::task::spawn_blocking(find_sans_font)
            .await
            .ok()
            .flatten();
        let detected_encoder = tokio::task::spawn_blocking(detect_encoder)
            .await
            .unwrap_or(H264Encoder::Libx264);

        let part_output = job_dir.join("output.part.mp4");
        let plan_result = build_ffmpeg_command_plan(
            &timeline,
            &job_dir,
            &part_output,
            quality,
            detected_encoder,
            &media_has_audio,
            sans_font.as_deref(),
        );

        let plan = match plan_result {
            Ok(p) => p,
            Err(e) => {
                cleanup_dir(&job_dir).await;
                finish_error(&spawn_id, e);
                return;
            }
        };

        if let Err(e) = materialize_scratch_assets(&plan.scratch_files).await {
            cleanup_dir(&job_dir).await;
            finish_error(&spawn_id, e);
            return;
        }

        with_job(&spawn_id, |job| {
            job.stage = format!("Encoding ({})", plan.encoder_name);
            job.progress = 3.0;
        });

        let mut run_result = run_ffmpeg_plan(&spawn_id, &plan).await;

        // Fall back to software libx264 if a hardware encoder fails at runtime
        if run_result.is_err()
            && detected_encoder != H264Encoder::Libx264
            && !is_cancelled(&spawn_id)
        {
            warn!(
                "Export {} failed with {:?}, falling back to libx264",
                spawn_id, detected_encoder
            );
            let _ = tokio::fs::remove_file(&part_output).await;
            if let Ok(fallback_plan) = build_ffmpeg_command_plan(
                &timeline,
                &job_dir,
                &part_output,
                quality,
                H264Encoder::Libx264,
                &media_has_audio,
                sans_font.as_deref(),
            ) {
                with_job(&spawn_id, |job| {
                    job.stage = "Encoding (libx264 fallback)".to_string();
                    job.progress = 3.0;
                });
                run_result = run_ffmpeg_plan(&spawn_id, &fallback_plan).await;
            }
        }

        match run_result {
            Ok(()) => {
                if let Err(e) = tokio::fs::rename(&part_output, &output_path).await {
                    cleanup_dir(&job_dir).await;
                    finish_error(&spawn_id, format!("Failed to finalize output MP4: {e}"));
                    return;
                }
                cleanup_scratch_assets(&plan.scratch_files).await;
                let size = tokio::fs::metadata(&output_path)
                    .await
                    .ok()
                    .map(|m| m.len());
                with_job(&spawn_id, |job| {
                    job.status = "ready".to_string();
                    job.stage = "Complete".to_string();
                    job.progress = 100.0;
                    job.error = None;
                    job.size = size;
                });
                info!("NLE export {} completed ({:?} bytes)", spawn_id, size);
            }
            Err(msg) => {
                cleanup_dir(&job_dir).await;
                if is_cancelled(&spawn_id) {
                    finish_cancelled(&spawn_id);
                } else {
                    finish_error(&spawn_id, msg);
                }
            }
        }
    });

    job_snapshot(&job_id).ok_or((
        StatusCode::INTERNAL_SERVER_ERROR,
        "export job disappeared".to_string(),
    ))
}

fn is_cancelled(job_id: &str) -> bool {
    job_handles(job_id)
        .map(|(cancel, _)| cancel.load(Ordering::SeqCst))
        .unwrap_or(false)
}

fn finish_error(id: &str, message: String) {
    with_job(id, |job| {
        job.status = "error".to_string();
        job.stage = "Failed".to_string();
        job.error = Some(message);
    });
}

fn finish_cancelled(id: &str) {
    with_job(id, |job| {
        job.status = "cancelled".to_string();
        job.stage = "Cancelled".to_string();
        job.progress = 0.0;
    });
}

async fn materialize_scratch_assets(assets: &[ScratchAsset]) -> Result<(), String> {
    let assets = assets.to_vec();
    tokio::task::spawn_blocking(move || {
        for asset in &assets {
            match asset {
                ScratchAsset::TextFile { path, content } => {
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent)
                            .map_err(|e| format!("failed to create text dir: {e}"))?;
                    }
                    std::fs::write(path, content)
                        .map_err(|e| format!("failed to write text file: {e}"))?;
                }
                ScratchAsset::StickerPng {
                    path,
                    sticker_id,
                    color,
                    size,
                } => {
                    render_sticker_png(sticker_id, color, *size, path)?;
                }
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("scratch asset task failed: {e}"))?
}

async fn cleanup_scratch_assets(assets: &[ScratchAsset]) {
    for asset in assets {
        let p = match asset {
            ScratchAsset::TextFile { path, .. } | ScratchAsset::StickerPng { path, .. } => path,
        };
        let _ = tokio::fs::remove_file(p).await;
    }
}

async fn cleanup_dir(path: &Path) {
    let path = path.to_path_buf();
    let _ = tokio::task::spawn_blocking(move || {
        if path.exists() {
            std::fs::remove_dir_all(path)
        } else {
            Ok(())
        }
    })
    .await;
}

async fn run_ffmpeg_plan(job_id: &str, plan: &FfmpegCommandPlan) -> Result<(), String> {
    let (cancel, notify) = job_handles(job_id)?;
    if cancel.load(Ordering::SeqCst) {
        return Err("cancelled".to_string());
    }

    let mut cmd = Command::new("ffmpeg");
    cmd.args(&plan.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to start ffmpeg: {e}"))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "ffmpeg stdout unavailable".to_string())?;
    let stderr_task = child
        .stderr
        .take()
        .map(|stderr| tokio::spawn(read_tail(stderr, STDERR_TAIL_LIMIT)));

    let progress_id = job_id.to_string();
    let total_dur = plan.total_duration.max(0.1);
    let stdout_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let line = line.trim();
            if let Some(us_str) = line.strip_prefix("out_time_us=") {
                if let Ok(us) = us_str.parse::<u64>() {
                    let sec = us as f64 / 1_000_000.0;
                    let pct = ((sec / total_dur) * 95.0 + 3.0).clamp(3.0, 99.0) as f32;
                    with_job(&progress_id, |job| {
                        job.progress = pct;
                    });
                }
            } else if line == "progress=end" {
                with_job(&progress_id, |job| {
                    job.progress = 99.0;
                });
            }
        }
    });

    if cancel.load(Ordering::SeqCst) {
        let _ = child.start_kill();
    }

    let status = tokio::select! {
        status = child.wait() => status.map_err(|e| format!("ffmpeg wait failed: {e}"))?,
        _ = notify.notified() => {
            let _ = child.start_kill();
            child.wait().await.map_err(|e| format!("ffmpeg wait failed: {e}"))?
        }
    };

    let _ = stdout_task.await;
    let stderr = match stderr_task {
        Some(task) => task.await.unwrap_or_default(),
        None => String::new(),
    };

    if status.success() {
        return Ok(());
    }
    if cancel.load(Ordering::SeqCst) {
        return Err("cancelled".to_string());
    }
    Err(format!(
        "ffmpeg exited with {status}: {}",
        tail_hint(&stderr)
    ))
}

async fn read_tail<R: AsyncRead + Unpin>(mut reader: R, limit: usize) -> String {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => {
                buffer.extend_from_slice(&chunk[..n]);
                if buffer.len() > limit {
                    let excess = buffer.len() - limit;
                    buffer.drain(..excess);
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buffer).trim().to_string()
}

fn tail_hint(stderr: &str) -> String {
    let trimmed = stderr.trim();
    if trimmed.is_empty() {
        return "no stderr output".to_string();
    }
    let lines: Vec<&str> = trimmed.lines().collect();
    let start = lines.len().saturating_sub(12);
    lines[start..].join(" | ")
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalize_v2_linear_project_object_and_stringified() {
        let v2_obj = json!({
            "schemaVersion": 2,
            "fps": 30,
            "resolution": { "w": 1921, "h": 1081 },
            "spine": [
                {
                    "id": "s1",
                    "mediaType": "video",
                    "sourcePath": "/media/intro.mp4",
                    "sourceDuration": 10.0,
                    "startFrame": 0,
                    "durationFrames": 90,
                    "inPoint": 1.0,
                    "outPoint": 4.0,
                    "speed": 1.0,
                    "fitMode": "fill",
                    "volume": 0.8,
                    "muted": false,
                    "fadeIn": 0.2,
                    "fadeOut": 0.3,
                    "effects": { "brightness": 10, "sharpness": 50 },
                    "transform": { "x": 10, "y": -5, "scaleX": 1.0, "scaleY": 1.0, "rotation": 0, "opacity": 1.0 },
                    "transition": { "type": "crossfade", "duration": 0.5 }
                },
                {
                    "id": "s2",
                    "mediaType": "image",
                    "sourcePath": "/media/photo.jpg",
                    "sourceDuration": 4.0,
                    "startFrame": 90,
                    "durationFrames": 120,
                    "inPoint": 0.0,
                    "outPoint": 4.0,
                    "speed": 1.0,
                    "fitMode": "fit"
                }
            ],
            "overlays": [
                {
                    "id": "ov1",
                    "kind": "text",
                    "startFrame": 15,
                    "durationFrames": 60,
                    "text": "Hello Prism",
                    "fontSize": 48,
                    "fontFamily": "Arial",
                    "fontColor": "#ffffff",
                    "backgroundColor": "#000000",
                    "x": 0,
                    "y": -200,
                    "scale": 1.25,
                    "rotation": 0,
                    "opacity": 0.9
                },
                {
                    "id": "ov2",
                    "kind": "sticker",
                    "startFrame": 30,
                    "durationFrames": 60,
                    "text": "",
                    "stickerId": "star",
                    "fontSize": 80,
                    "fontFamily": "Sans",
                    "fontColor": "#e5a93c",
                    "x": 100,
                    "y": 100,
                    "scale": 1.0,
                    "rotation": 15,
                    "opacity": 1.0
                }
            ],
            "audio": [
                {
                    "id": "a1",
                    "sourcePath": "/media/music.mp3",
                    "sourceDuration": 60.0,
                    "startFrame": 30,
                    "durationFrames": 180,
                    "inPoint": 5.0,
                    "outPoint": 11.0,
                    "volume": 0.6,
                    "muted": false,
                    "fadeIn": 0.5,
                    "fadeOut": 1.0,
                    "eq": { "lowGain": 3.0, "midGain": -2.0, "highGain": 4.0, "ducking": true }
                }
            ]
        });

        let tl = normalize_project_json(&v2_obj, None, Some(120)).unwrap();
        assert_eq!(tl.width, 1920); // rounded down to even
        assert_eq!(tl.height, 1080);
        assert_eq!(tl.fps, 60); // clamped 15..=60
        assert_eq!(tl.spine.len(), 2);
        assert_eq!(tl.spine[0].fit_mode, FitMode::Fill);
        assert_eq!(tl.spine[1].media_type, MediaType::Image);
        assert!(tl.spine[1].transition.is_none()); // last clip transition cleared
        assert_eq!(tl.overlays.len(), 2);
        assert_eq!(tl.overlays[0].kind, OverlayKind::Text);
        assert_eq!(tl.overlays[1].kind, OverlayKind::Sticker);
        assert_eq!(tl.audio.len(), 1);
        assert!(tl.audio[0].eq.as_ref().unwrap().ducking);

        // Stringified JSON also works identically
        let stringified = Value::String(v2_obj.to_string());
        let tl2 = normalize_project_json(&stringified, Some([1281, 721]), Some(24)).unwrap();
        assert_eq!(tl2.width, 1280);
        assert_eq!(tl2.height, 720);
        assert_eq!(tl2.fps, 24);
        assert_eq!(tl2.spine.len(), 2);
    }

    #[test]
    fn normalize_v1_tracks_and_explore_highlight_format() {
        let v1_obj = json!({
            "fps": 30,
            "width": 1920,
            "height": 1080,
            "tracks": [
                {
                    "id": "track-video-main",
                    "type": "video",
                    "muted": false,
                    "clips": [
                        {
                            "id": "clip-hl-1-0",
                            "photoId": 1,
                            "path": "/uploads/sunset.jpg",
                            "type": "image",
                            "startTime": 0.0,
                            "duration": 4.0,
                            "sourceStart": 0.0,
                            "sourceDuration": 4.0,
                            "opacity": 1.0,
                            "transition": { "type": "dip-to-black", "duration": 0.5 }
                        },
                        {
                            "id": "clip-v1-2",
                            "sourcePath": "/uploads/clip.mp4",
                            "startFrame": 120,
                            "durationFrames": 90,
                            "inPoint": 0.0,
                            "outPoint": 3.0,
                            "speed": 1.0
                        },
                        {
                            "id": "el-inline",
                            "sourcePath": "",
                            "startFrame": 15,
                            "durationFrames": 60,
                            "stickerId": "heart",
                            "text": { "text": "♥", "fontSize": 90, "fontColor": "#ec4899" },
                            "transform": { "x": 50, "y": -40, "scaleX": 1.2, "rotation": 10, "opacity": 0.9 }
                        }
                    ]
                },
                {
                    "id": "track-text-1",
                    "type": "text",
                    "clips": [
                        {
                            "id": "txt-1",
                            "startFrame": 10,
                            "durationFrames": 75,
                            "text": {
                                "text": "Vacation 2026",
                                "fontSize": 64,
                                "fontFamily": "Helvetica",
                                "fontColor": "#ffffff",
                                "backgroundColor": "#111111",
                                "x": 0,
                                "y": 240
                            }
                        }
                    ]
                },
                {
                    "id": "track-audio-1",
                    "type": "audio",
                    "volume": 0.5,
                    "clips": [
                        {
                            "id": "aud-1",
                            "sourcePath": "/uploads/bgm.mp3",
                            "startFrame": 0,
                            "durationFrames": 210,
                            "inPoint": 2.0,
                            "outPoint": 9.0,
                            "volume": 0.8
                        }
                    ]
                }
            ]
        });

        let tl = normalize_project_json(&v1_obj, None, None).unwrap();
        assert_eq!(tl.spine.len(), 2);
        assert_eq!(tl.spine[0].media_type, MediaType::Image);
        assert_eq!(tl.spine[0].start_frame, 0.0);
        assert_eq!(tl.spine[0].duration_frames, 120.0);
        assert_eq!(tl.spine[1].media_type, MediaType::Video);
        assert_eq!(tl.spine[1].start_frame, 120.0);
        assert_eq!(tl.overlays.len(), 2);
        assert_eq!(tl.overlays[0].kind, OverlayKind::Text);
        assert_eq!(tl.overlays[0].text, "Vacation 2026");
        assert_eq!(tl.overlays[1].kind, OverlayKind::Sticker);
        assert_eq!(tl.overlays[1].sticker_id.as_deref(), Some("heart"));
        assert_eq!(tl.audio.len(), 1);
        assert!((tl.audio[0].volume - 0.4).abs() < 1e-6);
    }

    #[test]
    fn build_plan_handles_silent_video_photo_freeze_and_transitions() {
        let tl = LinearTimeline {
            width: 1920,
            height: 1080,
            fps: 30,
            source_height: 1080,
            spine: vec![
                SpineClip {
                    id: "c0".into(),
                    media_type: MediaType::Video,
                    source_path: "/media/silent.mp4".into(),
                    source_duration: 10.0,
                    start_frame: 0.0,
                    duration_frames: 90.0,
                    in_point: 1.0,
                    out_point: 7.0,
                    speed: 2.0,
                    fit_mode: FitMode::Fill,
                    volume: 1.0,
                    muted: false,
                    fade_in: 0.0,
                    fade_out: 0.0,
                    effects: ClipEffects {
                        temperature: 25.0,
                        vignette: 40.0,
                        sharpness: 30.0,
                        noise_reduction: 20.0,
                        ..Default::default()
                    },
                    transform: ClipTransform::default(),
                    eq: None,
                    transition: Some(Transition {
                        transition_type: "zoom-in".into(),
                        duration: 0.5,
                    }),
                    keyer: None,
                },
                SpineClip {
                    id: "c1".into(),
                    media_type: MediaType::Image,
                    source_path: "/media/still.jpg".into(),
                    source_duration: 3.0,
                    start_frame: 90.0,
                    duration_frames: 90.0,
                    in_point: 0.0,
                    out_point: 3.0,
                    speed: 1.0,
                    fit_mode: FitMode::Fit,
                    volume: 1.0,
                    muted: false,
                    fade_in: 0.0,
                    fade_out: 0.0,
                    effects: ClipEffects::default(),
                    transform: ClipTransform::default(),
                    eq: None,
                    transition: None, // hard cut to c2
                    keyer: None,
                },
                SpineClip {
                    id: "c2".into(),
                    media_type: MediaType::Video,
                    source_path: "/media/talk.mp4".into(),
                    source_duration: 8.0,
                    start_frame: 180.0,
                    duration_frames: 60.0,
                    in_point: 2.5,
                    out_point: 2.5,
                    speed: 0.0, // freeze frame!
                    fit_mode: FitMode::Fit,
                    volume: 1.0,
                    muted: false,
                    fade_in: 0.0,
                    fade_out: 0.0,
                    effects: ClipEffects::default(),
                    transform: ClipTransform::default(),
                    eq: None,
                    transition: None,
                    keyer: None,
                },
            ],
            overlays: vec![],
            audio: vec![],
        };

        let mut has_audio = HashMap::new();
        has_audio.insert("/media/silent.mp4".into(), false);
        has_audio.insert("/media/talk.mp4".into(), true);

        let plan = build_ffmpeg_command_plan(
            &tl,
            Path::new("/tmp/job1"),
            Path::new("/tmp/job1/out.mp4"),
            ExportQuality::High,
            H264Encoder::Libx264,
            &has_audio,
            None,
        )
        .unwrap();

        // Silent video + freeze frame + image must NOT reference :a
        assert!(!plan.filter_complex.contains("[0:a]"));
        assert!(!plan.filter_complex.contains("[1:a]"));
        assert!(!plan.filter_complex.contains("[2:a]"));
        assert!(plan.filter_complex.contains("anullsrc="));
        assert!(plan.filter_complex.contains("colorbalance="));
        assert!(plan.filter_complex.contains("vignette="));
        assert!(plan.filter_complex.contains("unsharp="));
        assert!(plan.filter_complex.contains("hqdn3d="));
        assert!(plan.filter_complex.contains("setpts=PTS/2.000000"));
        assert!(plan.filter_complex.contains("trim=end_frame=1"));
        assert!(plan
            .filter_complex
            .contains("tpad=stop_mode=clone:stop_duration=2.000000"));
        assert!(plan.filter_complex.contains("xfade=transition=zoomin"));
        assert!(plan.filter_complex.contains("acrossfade="));
        assert!(plan.filter_complex.contains("concat=n=2:v=1:a=1"));
        assert!(plan.args.contains(&"-loop".to_string()));
        assert!(plan.args.contains(&"-movflags".to_string()));
        assert!(plan.args.contains(&"+faststart".to_string()));
        assert!(plan.args.contains(&"18".to_string())); // high quality CRF
        assert!(plan.args.contains(&"-progress".to_string()));
        assert!((plan.total_duration - 7.5).abs() < 1e-4); // 3 + 3 - 0.5 + 2 = 7.5
    }

    #[test]
    fn build_plan_corridorkey_overlays_and_audio_ducking() {
        let tl = LinearTimeline {
            width: 1280,
            height: 720,
            fps: 30,
            source_height: 1080,
            spine: vec![SpineClip {
                id: "k0".into(),
                media_type: MediaType::Video,
                source_path: "/media/green_screen.mp4".into(),
                source_duration: 10.0,
                start_frame: 0.0,
                duration_frames: 150.0,
                in_point: 2.0,
                out_point: 7.0,
                speed: 4.0, // exercises chained atempo=2.0,atempo=2.0
                fit_mode: FitMode::Fit,
                volume: 1.0,
                muted: false,
                fade_in: 0.2,
                fade_out: 0.3,
                effects: ClipEffects::default(),
                transform: ClipTransform::default(),
                eq: Some(ClipAudioEQ {
                    low_gain: -3.0,
                    mid_gain: 4.0,
                    high_gain: 2.0,
                    ducking: false,
                }),
                transition: None,
                keyer: Some(ClipKeyer {
                    enabled: true,
                    matte_path: "/tmp/prism_keyer/abc/matte.mp4".into(),
                    foreground_path: Some("/tmp/prism_keyer/abc/fg.mp4".into()),
                    has_audio: true,
                    screen_color: "green".into(),
                    despill: 0.8,
                    despeckle: true,
                    background: Some(KeyerBackground {
                        bg_type: "blur".into(),
                        color: None,
                        image_path: None,
                    }),
                }),
            }],
            overlays: vec![
                OverlayItem {
                    id: "t1".into(),
                    kind: OverlayKind::Text,
                    start_frame: 15.0,
                    duration_frames: 60.0,
                    text: "Keyed Speaker".into(),
                    sticker_id: None,
                    font_size: 48.0,
                    font_family: "Arial".into(),
                    font_color: "#ffffff".into(),
                    background_color: Some("#000000".into()),
                    x: 0.0,
                    y: 200.0,
                    scale: 1.0,
                    rotation: 0.0,
                    opacity: 0.9,
                },
                OverlayItem {
                    id: "st1".into(),
                    kind: OverlayKind::Sticker,
                    start_frame: 0.0,
                    duration_frames: 90.0,
                    text: "".into(),
                    sticker_id: Some("sparkle".into()),
                    font_size: 100.0,
                    font_family: "Sans".into(),
                    font_color: "#e5a93c".into(),
                    background_color: None,
                    x: -300.0,
                    y: -150.0,
                    scale: 1.0,
                    rotation: 15.0,
                    opacity: 0.85,
                },
            ],
            audio: vec![AudioClip {
                id: "bg1".into(),
                source_path: "/media/bgm.mp3".into(),
                source_duration: 30.0,
                start_frame: 30.0,
                duration_frames: 120.0,
                in_point: 0.0,
                out_point: 4.0,
                volume: 0.5,
                muted: false,
                fade_in: 0.5,
                fade_out: 0.5,
                eq: Some(ClipAudioEQ {
                    low_gain: 2.0,
                    mid_gain: -4.0,
                    high_gain: 1.0,
                    ducking: true,
                }),
            }],
        };

        let mut has_audio = HashMap::new();
        has_audio.insert("/tmp/prism_keyer/abc/fg.mp4".into(), true);
        has_audio.insert("/media/bgm.mp3".into(), true);

        let plan = build_ffmpeg_command_plan(
            &tl,
            Path::new("/tmp/job2"),
            Path::new("/tmp/job2/out.mp4"),
            ExportQuality::Medium,
            H264Encoder::Libx264,
            &has_audio,
            Some(Path::new("/usr/share/fonts/TTF/DejaVuSans.ttf")),
        )
        .unwrap();

        // Foreground starts at 0 (no -ss before fg.mp4), while sourcePath for blur starts at inPoint (2.0)
        assert!(plan.filter_complex.contains("alphamerge"));
        assert!(plan.filter_complex.contains("gblur=sigma=24"));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w[0] == "-ss" && w[1] == "2.000000"));
        assert!(plan.filter_complex.contains("atempo=2.0,atempo=2.0"));
        assert!(plan.filter_complex.contains("lowshelf=f=320"));
        assert!(plan.filter_complex.contains("equalizer=f=1000:t=q:w=1"));
        assert!(plan.filter_complex.contains("highshelf=f=3200"));
        assert!(plan.filter_complex.contains("adelay=1000|1000"));
        assert!(plan.filter_complex.contains("sidechaincompress="));
        assert!(plan
            .filter_complex
            .contains("amix=inputs=2:duration=first:dropout_transition=0:normalize=0"));
        assert!(plan.filter_complex.contains("drawtext="));
        assert!(plan
            .filter_complex
            .contains("textfile='/tmp/job2/overlay_text_0.txt'"));
        assert!(plan.filter_complex.contains("box=1:boxcolor="));
        assert!(plan
            .filter_complex
            .contains("enable='between(t,0.500,2.500)'"));
        assert!(plan
            .filter_complex
            .contains("enable='between(t,0.000,3.000)'"));
        assert_eq!(plan.scratch_files.len(), 2);
        assert!(plan.args.contains(&"23".to_string())); // medium CRF
    }

    #[test]
    fn render_sticker_png_all_shapes_antialiased() {
        let dir = tempfile::tempdir().unwrap();
        let shapes = [
            "circle", "square", "triangle", "star", "heart", "diamond", "arrow", "sparkle", "badge",
        ];

        for shape in shapes {
            let out = dir.path().join(format!("{shape}.png"));
            render_sticker_png(shape, "#e5a93c", 96, &out).unwrap();
            assert!(out.is_file(), "{shape}.png was not written");

            let decoded = image::open(&out).unwrap().to_rgba8();
            assert_eq!(decoded.dimensions(), (96, 96));

            let opaque_count = decoded.pixels().filter(|p| p[3] == 255).count();
            let transparent_count = decoded.pixels().filter(|p| p[3] == 0).count();
            let edge_aa_count = decoded.pixels().filter(|p| p[3] > 0 && p[3] < 255).count();

            assert!(opaque_count > 100, "{shape} had too few opaque pixels");
            assert!(
                transparent_count > 100,
                "{shape} had too few transparent pixels"
            );
            assert!(edge_aa_count > 0, "{shape} had no anti-aliased edge pixels");
        }
    }
}
