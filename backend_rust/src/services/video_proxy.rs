//! Asynchronous browser-proxy transcode jobs.
//!
//! When [`crate::services::video_probe`] reports a codec the browser cannot
//! play, we transcode a lightweight **H.264 + AAC MP4 with `+faststart`** —
//! the one format every target platform decodes natively, and whose front-
//! loaded `moov` box lets the browser start playback (and seek) before the
//! whole file is written, served over the Range-capable `/nle/stream` route.
//!
//! ffmpeg is a long-running blocking process, so jobs run on the blocking pool
//! and report progress through a process-global registry keyed by job id — the
//! same lightweight pattern the router's rate limiter uses. This replaces the
//! previous synchronous `/nle/clips/proxy` handler that blocked a tokio worker
//! for the entire encode.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, RwLock};

const TRANSCODE_SETTINGS_KEY: &str = "video_transcode_settings";

/// User-configurable video transcoding & streaming preferences, persisted in
/// SQLite `settings` under `video_transcode_settings`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TranscodeSettings {
    /// When to transcode: "incompatible_only" | "higher_than_target" | "all" | "disabled"
    pub policy: String,
    /// Target height: "auto" | "480p" | "720p" | "1080p" | "1440p" | "2160p" | "original"
    pub target_resolution: String,
    /// Output video codec: "h264" | "hevc" | "vp9" | "av1"
    pub video_codec: String,
    /// Output audio codec: "aac" | "mp3" | "opus"
    pub audio_codec: String,
    /// Constant rate factor / quality (0..=51; typical 23 for H.264)
    pub crf: u32,
    /// Compression speed preset: "ultrafast" | "superfast" | "veryfast" | "faster" | "fast" | "medium" | "slow"
    pub preset: String,
    /// Optional max bitrate in kbps (0 = disabled)
    pub max_bitrate_kbps: u32,
    /// CPU threads (0 = auto)
    pub threads: u32,
    /// HDR -> SDR tone-mapping: "disabled" | "hable" | "mobius" | "reinhard"
    pub tone_mapping: String,
    /// Two-pass encoding (for offline proxy builds when max_bitrate_kbps > 0)
    pub two_pass: bool,
    /// Hardware acceleration preference: "auto" | "nvenc" | "vaapi" | "videotoolbox" | "cpu"
    pub hw_accel: String,
    /// Enable hardware decoding where supported
    pub hw_decode: bool,
    /// NVENC Temporal AQ
    pub temporal_aq: bool,
    /// Preferred DRI node for VAAPI on Linux
    pub vaapi_device: String,
    /// Max keyframe interval (-g, 0 = auto)
    pub keyframe_interval: u32,
    /// Pre-transcode incompatible library videos in the background
    pub background_prewarm: bool,
    /// Allow real-time fMP4 live transcoding during playback
    pub realtime_streaming: bool,
    /// Treat HEVC as natively playable (e.g. macOS Safari/WKWebView)
    pub allow_native_hevc: bool,
}

impl Default for TranscodeSettings {
    fn default() -> Self {
        Self {
            policy: "incompatible_only".to_string(),
            target_resolution: "auto".to_string(),
            video_codec: "h264".to_string(),
            audio_codec: "aac".to_string(),
            crf: 23,
            preset: "veryfast".to_string(),
            max_bitrate_kbps: 0,
            threads: 0,
            tone_mapping: "disabled".to_string(),
            two_pass: false,
            hw_accel: "auto".to_string(),
            hw_decode: false,
            temporal_aq: false,
            vaapi_device: "/dev/dri/renderD128".to_string(),
            keyframe_interval: 0,
            background_prewarm: true,
            realtime_streaming: true,
            allow_native_hevc: false,
        }
    }
}

static TRANSCODE_SETTINGS: OnceLock<RwLock<TranscodeSettings>> = OnceLock::new();

fn settings_lock() -> &'static RwLock<TranscodeSettings> {
    TRANSCODE_SETTINGS.get_or_init(|| RwLock::new(TranscodeSettings::default()))
}

pub fn get_transcode_settings() -> TranscodeSettings {
    settings_lock()
        .read()
        .map(|s| s.clone())
        .unwrap_or_default()
}

pub fn set_transcode_settings(settings: TranscodeSettings) {
    if let Ok(mut w) = settings_lock().write() {
        *w = settings;
    }
}

pub async fn load_transcode_settings_from_db(db: &crate::db::DbPool) -> TranscodeSettings {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(TRANSCODE_SETTINGS_KEY)
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    let parsed: TranscodeSettings = raw
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    set_transcode_settings(parsed.clone());
    parsed
}

pub async fn save_transcode_settings_to_db(
    db: &crate::db::DbPool,
    settings: TranscodeSettings,
) -> Result<TranscodeSettings, String> {
    let json = serde_json::to_string(&settings).map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(TRANSCODE_SETTINGS_KEY)
    .bind(json)
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    set_transcode_settings(settings.clone());
    notify_proxy_prewarm();
    Ok(settings)
}

/// Returns `(file_count, total_bytes)` for cached proxy videos in `proxy_dir()`.
pub fn proxy_cache_stats() -> (usize, u64) {
    let dir = proxy_dir();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut count = 0usize;
    let mut bytes = 0u64;
    for entry in entries.flatten() {
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                count += 1;
                bytes += meta.len();
            }
        }
    }
    (count, bytes)
}

/// Deletes all cached proxy videos in `proxy_dir()` (skipping active in-flight
/// temp files), returning `(deleted_files, freed_bytes)`.
pub fn clear_proxy_cache() -> (usize, u64) {
    let dir = proxy_dir();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut count = 0usize;
    let mut bytes = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            if name.contains(".part.") {
                continue;
            }
        }
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() && std::fs::remove_file(&p).is_ok() {
                count += 1;
                bytes += meta.len();
            }
        }
    }
    (count, bytes)
}

pub fn resolve_target_height(source_height: i64, settings: &TranscodeSettings) -> u32 {
    match settings.target_resolution.as_str() {
        "480p" => 480,
        "720p" => 720,
        "1080p" => 1080,
        "1440p" => 1440,
        "2160p" | "4k" => 2160,
        "original" => source_height.max(480) as u32,
        _ => {
            if source_height >= 1080 {
                1080
            } else {
                720
            }
        }
    }
}

/// Observable state of a proxy job.
#[derive(Debug, Clone, Serialize)]
pub struct ProxyJob {
    pub status: String, // "processing" | "ready" | "error"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

static JOBS: OnceLock<Mutex<HashMap<String, ProxyJob>>> = OnceLock::new();
static IN_FLIGHT: OnceLock<Mutex<HashMap<PathBuf, String>>> = OnceLock::new();

fn registry() -> &'static Mutex<HashMap<String, ProxyJob>> {
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn inflight() -> &'static Mutex<HashMap<PathBuf, String>> {
    IN_FLIGHT.get_or_init(|| Mutex::new(HashMap::new()))
}

fn set_job(job_id: &str, job: ProxyJob) {
    if let Ok(mut map) = registry().lock() {
        map.insert(job_id.to_string(), job);
    }
}

/// Look up a job's current state. `None` means the id is unknown (never
/// started, or the process restarted since).
pub fn job_status(job_id: &str) -> Option<ProxyJob> {
    registry().lock().ok().and_then(|m| m.get(job_id).cloned())
}

static CUSTOM_PROXY_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Configure a persistent proxy directory (e.g. `thumbnails/proxies`) at
/// server startup so cached proxies survive reboots and don't fill `/tmp`.
pub fn init_proxy_dir(dir: PathBuf) {
    let _ = CUSTOM_PROXY_DIR.set(dir);
}

/// Directory holding generated proxies. Uses the configured persistent proxy
/// directory when initialized, falling back to `temp_dir()/prism_proxies`.
pub fn proxy_dir() -> PathBuf {
    CUSTOM_PROXY_DIR
        .get()
        .cloned()
        .unwrap_or_else(|| std::env::temp_dir().join("prism_proxies"))
}

fn fnv1a_32(s: &str) -> u32 {
    let mut hash: u32 = 0x811c9dc5;
    for b in s.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    hash
}

/// Deterministic proxy filename for a source + target height. Includes a hash
/// of the full source path so identically named files in different folders
/// never collide, and the codec so changing the proxy codec setting produces a
/// new file instead of reusing one in the old codec.
pub fn proxy_path_for(source_path: &str, height: u32) -> PathBuf {
    let stem = std::path::Path::new(source_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("proxy");
    // Flatten any path separators so proxies stay in a single flat directory.
    let safe_stem: String = stem.chars().filter(|c| *c != '/' && *c != '\\').collect();
    let hash = fnv1a_32(source_path);
    let codec = ProxyCodec::from_setting(&get_transcode_settings().video_codec);
    proxy_dir().join(format!(
        "{}_{:08x}_proxy_{}p.{}",
        safe_stem,
        hash,
        height,
        codec.file_extension()
    ))
}

/// Result handed back to the HTTP layer: the job id to poll, an immediate
/// status, and the proxy path when it is already materialised.
/// Caps concurrent full-video proxy `ffmpeg` transcodes to 1 so background
/// pre-warming or multiple requests never peg CPU/NVENC and starve gallery thumbnails.
fn proxy_semaphore() -> &'static tokio::sync::Semaphore {
    static SEM: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    SEM.get_or_init(|| tokio::sync::Semaphore::new(1))
}

pub struct ProxyStart {
    pub job_id: String,
    pub status: &'static str,
    pub proxy_path: Option<String>,
}

/// Start (or reuse) an H.264 proxy encode.
///
/// If a usable proxy already exists it is returned synchronously with
/// `status = "ready"`. Otherwise a job is registered as `processing` and the
/// ffmpeg encode is spawned on the blocking pool; the caller polls
/// [`job_status`] with the returned `job_id`.
pub fn start_or_reuse(source_path: &str, height: u32) -> ProxyStart {
    let target = proxy_path_for(source_path, height);
    let target_str = target.to_string_lossy().to_string();

    // Reuse an existing, non-empty proxy.
    if let Ok(meta) = std::fs::metadata(&target) {
        if meta.len() > 0 {
            return ProxyStart {
                job_id: String::new(),
                status: "ready",
                proxy_path: Some(target_str),
            };
        }
    }

    // Coalesce concurrent requests for the same proxy target so two ffmpeg
    // processes never race on the same output file.
    let job_id = {
        let mut map = inflight().lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(meta) = std::fs::metadata(&target) {
            if meta.len() > 0 {
                return ProxyStart {
                    job_id: String::new(),
                    status: "ready",
                    proxy_path: Some(target_str),
                };
            }
        }
        if let Some(existing_id) = map.get(&target) {
            return ProxyStart {
                job_id: existing_id.clone(),
                status: "processing",
                proxy_path: None,
            };
        }
        let id = uuid::Uuid::new_v4().to_string();
        map.insert(target.clone(), id.clone());
        id
    };

    set_job(
        &job_id,
        ProxyJob {
            status: "processing".to_string(),
            proxy_path: None,
            error: None,
        },
    );

    let source = source_path.to_string();
    let spawn_target = target.clone();
    let spawn_job_id = job_id.clone();

    tokio::spawn(async move {
        let _permit = proxy_semaphore().acquire().await;
        let encode_target = spawn_target.clone();
        let result =
            tokio::task::spawn_blocking(move || run_ffmpeg(&source, &encode_target, height)).await;

        if let Ok(mut map) = inflight().lock() {
            map.remove(&spawn_target);
        }

        match result {
            Ok(Ok(())) => set_job(
                &spawn_job_id,
                ProxyJob {
                    status: "ready".to_string(),
                    proxy_path: Some(target_str.clone()),
                    error: None,
                },
            ),
            Ok(Err(msg)) => set_job(
                &spawn_job_id,
                ProxyJob {
                    status: "error".to_string(),
                    proxy_path: None,
                    error: Some(msg),
                },
            ),
            Err(join_err) => set_job(
                &spawn_job_id,
                ProxyJob {
                    status: "error".to_string(),
                    proxy_path: None,
                    error: Some(format!("proxy task panicked: {join_err}")),
                },
            ),
        }
    });

    ProxyStart {
        job_id,
        status: "processing",
        proxy_path: None,
    }
}

/// Supported H.264 video encoders, prioritized by hardware acceleration capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum H264Encoder {
    /// macOS VideoToolbox hardware acceleration.
    #[allow(dead_code)]
    VideoToolbox,
    /// NVIDIA NVENC hardware acceleration.
    Nvenc,
    /// Linux VA-API hardware acceleration.
    Vaapi,
    /// Software fallback using CPU libx264.
    Libx264,
}

#[allow(dead_code)]
impl H264Encoder {
    pub fn name(&self) -> &'static str {
        match self {
            Self::VideoToolbox => "h264_videotoolbox",
            Self::Nvenc => "h264_nvenc",
            Self::Vaapi => "h264_vaapi",
            Self::Libx264 => "libx264",
        }
    }
}

/// Probes whether a specific encoder is supported and functional with ffmpeg on this machine.
pub fn probe_encoder(encoder: H264Encoder) -> bool {
    match encoder {
        H264Encoder::VideoToolbox => {
            #[cfg(target_os = "macos")]
            {
                let status = std::process::Command::new("ffmpeg")
                    .args([
                        "-nostdin",
                        "-y",
                        "-f",
                        "lavfi",
                        "-i",
                        "testsrc=duration=1:size=256x256:rate=1",
                        "-c:v",
                        "h264_videotoolbox",
                        "-frames:v",
                        "1",
                        "-f",
                        "null",
                        "-",
                    ])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
                matches!(status, Ok(s) if s.success())
            }
            #[cfg(not(target_os = "macos"))]
            {
                false
            }
        }
        H264Encoder::Nvenc => {
            let status = std::process::Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc=duration=1:size=256x256:rate=1",
                    "-c:v",
                    "h264_nvenc",
                    "-frames:v",
                    "1",
                    "-f",
                    "null",
                    "-",
                ])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            matches!(status, Ok(s) if s.success())
        }
        H264Encoder::Vaapi => {
            #[cfg(target_os = "linux")]
            {
                let device = "/dev/dri/renderD128";
                if !std::path::Path::new(device).exists() {
                    return false;
                }
                let status = std::process::Command::new("ffmpeg")
                    .args([
                        "-nostdin",
                        "-y",
                        "-vaapi_device",
                        device,
                        "-f",
                        "lavfi",
                        "-i",
                        "testsrc=duration=1:size=256x256:rate=1",
                        "-vf",
                        "format=nv12,hwupload",
                        "-c:v",
                        "h264_vaapi",
                        "-frames:v",
                        "1",
                        "-f",
                        "null",
                        "-",
                    ])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
                matches!(status, Ok(s) if s.success())
            }
            #[cfg(not(target_os = "linux"))]
            {
                false
            }
        }
        H264Encoder::Libx264 => true,
    }
}

static DETECTED_ENCODER: OnceLock<H264Encoder> = OnceLock::new();

/// Detects the optimal available H.264 encoder, probing hardware encoders first
/// and cleanly falling back to software `libx264`. Result is memoized via `OnceLock`.
pub fn detect_encoder() -> H264Encoder {
    *DETECTED_ENCODER.get_or_init(|| {
        if let Ok(mode) = std::env::var("GPU_MODE") {
            if mode.trim().eq_ignore_ascii_case("cpu") {
                tracing::info!("[VideoProxy] GPU_MODE=cpu configured; selecting software libx264");
                return H264Encoder::Libx264;
            }
        }

        #[cfg(target_os = "macos")]
        {
            if probe_encoder(H264Encoder::VideoToolbox) {
                tracing::info!("[VideoProxy] Hardware encoder detected: h264_videotoolbox");
                return H264Encoder::VideoToolbox;
            }
        }

        #[cfg(not(target_os = "macos"))]
        {
            if probe_encoder(H264Encoder::Nvenc) {
                tracing::info!("[VideoProxy] Hardware encoder detected: h264_nvenc");
                return H264Encoder::Nvenc;
            }
            if probe_encoder(H264Encoder::Vaapi) {
                tracing::info!("[VideoProxy] Hardware encoder detected: h264_vaapi");
                return H264Encoder::Vaapi;
            }
        }

        tracing::info!("[VideoProxy] Using software encoder: libx264");
        H264Encoder::Libx264
    })
}

/// Video codec for generated proxies, from `TranscodeSettings::video_codec`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProxyCodec {
    H264,
    Hevc,
    Vp9,
    Av1,
}

impl ProxyCodec {
    fn from_setting(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "hevc" | "h265" => Self::Hevc,
            "vp9" => Self::Vp9,
            "av1" => Self::Av1,
            _ => Self::H264,
        }
    }

    /// Software encoder name (`-c:v`). H.264 also keeps the hardware paths in
    /// `run_ffmpeg_with_encoder`.
    fn software_encoder(&self) -> &'static str {
        match self {
            Self::H264 => "libx264",
            Self::Hevc => "libx265",
            Self::Vp9 => "libvpx-vp9",
            Self::Av1 => "libaom-av1",
        }
    }

    /// `Err` when the requested codec cannot be produced on this host, so the
    /// UI setting never silently degrades into a different codec.
    fn ensure_available(&self) -> Result<(), String> {
        if *self == Self::H264 {
            return Ok(());
        }
        let encoder = self.software_encoder();
        let listed = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains(encoder))
            .unwrap_or(false);
        if listed {
            Ok(())
        } else {
            Err(format!(
                "{encoder} is not available in this ffmpeg build; choose H.264 for proxies"
            ))
        }
    }

    fn file_extension(&self) -> &'static str {
        match self {
            Self::H264 | Self::Hevc | Self::Av1 => "mp4",
            Self::Vp9 => "webm",
        }
    }
}

fn choose_encoder(settings: &TranscodeSettings) -> H264Encoder {
    match settings.hw_accel.as_str() {
        "cpu" | "disabled" => H264Encoder::Libx264,
        "nvenc" => {
            if probe_encoder(H264Encoder::Nvenc) {
                H264Encoder::Nvenc
            } else {
                H264Encoder::Libx264
            }
        }
        "vaapi" => {
            if probe_encoder(H264Encoder::Vaapi) {
                H264Encoder::Vaapi
            } else {
                H264Encoder::Libx264
            }
        }
        "videotoolbox" => {
            if probe_encoder(H264Encoder::VideoToolbox) {
                H264Encoder::VideoToolbox
            } else {
                H264Encoder::Libx264
            }
        }
        _ => detect_encoder(),
    }
}

/// Blocking ffmpeg invocation: scale to `height` (never upscale), H.264/AAC,
/// `+faststart` so the browser can stream-and-seek immediately.
/// Attempts detected hardware encoder first and automatically falls back to software `libx264`.
pub fn run_ffmpeg(source: &str, target: &PathBuf, height: u32) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("failed to create proxy dir: {e}"))?;
    }

    let settings = get_transcode_settings();
    let encoder = choose_encoder(&settings);
    if encoder != H264Encoder::Libx264 {
        match run_ffmpeg_with_encoder(source, target, height, encoder, &settings) {
            Ok(()) => return Ok(()),
            Err(e) => {
                tracing::warn!(
                    "[VideoProxy] Hardware encoder {:?} failed for '{}': {}. Falling back to libx264.",
                    encoder,
                    source,
                    e
                );
                let _ = std::fs::remove_file(target);
            }
        }
    }

    // Software fallback / baseline path
    run_ffmpeg_with_encoder(source, target, height, H264Encoder::Libx264, &settings)
}

fn run_ffmpeg_with_encoder(
    source: &str,
    target: &PathBuf,
    height: u32,
    encoder: H264Encoder,
    settings: &TranscodeSettings,
) -> Result<(), String> {
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(["-nostdin", "-y"]);

    if settings.threads > 0 {
        cmd.args(["-threads", &settings.threads.to_string()]);
    }

    #[cfg(target_os = "linux")]
    if encoder == H264Encoder::Vaapi {
        let dev = if settings.vaapi_device.trim().is_empty() {
            "/dev/dri/renderD128"
        } else {
            settings.vaapi_device.trim()
        };
        cmd.args(["-vaapi_device", dev]);
    } else if settings.hw_decode && encoder == H264Encoder::Nvenc {
        cmd.args(["-hwaccel", "cuda"]);
    }

    cmd.args(["-i", source]);

    let scale_filter = format!(
        "scale=-2:min(ih\\,{}):force_original_aspect_ratio=decrease",
        height
    );
    let tonemap_filter = match settings.tone_mapping.as_str() {
        algo @ ("hable" | "mobius" | "reinhard") => format!(
            ",zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap={algo}:desat=0,zscale=t=bt709:m=bt709:r=tv"
        ),
        _ => String::new(),
    };

    let codec = ProxyCodec::from_setting(&settings.video_codec);
    if codec != ProxyCodec::H264 {
        // Non-H.264 proxies always take the software path: the hardware
        // encoders below are H.264-only.
        codec
            .ensure_available()
            .map_err(|e| format!("proxy codec unavailable: {e}"))?;
        cmd.arg("-vf")
            .arg(format!("{scale_filter}{tonemap_filter}"));
        let crf_str = settings.crf.clamp(10, 51).to_string();
        let preset = if settings.preset.is_empty() {
            "veryfast"
        } else {
            settings.preset.as_str()
        };
        cmd.args(["-c:v", codec.software_encoder()]);
        match codec {
            ProxyCodec::Vp9 => cmd.args(["-crf", &crf_str, "-b:v", "0", "-row-mt", "1"]),
            ProxyCodec::Av1 => cmd.args(["-crf", &crf_str, "-b:v", "0", "-cpu-used", "6"]),
            _ => cmd.args(["-crf", &crf_str, "-preset", preset, "-pix_fmt", "yuv420p"]),
        };
        match settings.audio_codec.as_str() {
            "opus" => cmd.args(["-c:a", "libopus", "-b:a", "128k"]),
            "mp3" => cmd.args(["-c:a", "libmp3lame", "-b:a", "128k"]),
            _ => cmd.args(["-c:a", "aac", "-b:a", "128k"]),
        };
        if settings.keyframe_interval > 0 {
            cmd.args(["-g", &settings.keyframe_interval.to_string()]);
        }
        if codec == ProxyCodec::Vp9 {
            // VP9 in WebM: no faststart flag.
            return finish_encode(cmd, target, codec.file_extension());
        }
        cmd.args(["-movflags", "+faststart"]);
        return finish_encode(cmd, target, codec.file_extension());
    }

    let filter = match encoder {
        H264Encoder::Vaapi => format!("{scale_filter}{tonemap_filter},format=nv12,hwupload"),
        _ => format!("{scale_filter}{tonemap_filter}"),
    };

    cmd.arg("-vf").arg(&filter);

    let crf_str = settings.crf.clamp(10, 51).to_string();
    let preset_str = if settings.preset.is_empty() {
        "veryfast"
    } else {
        settings.preset.as_str()
    };

    match encoder {
        H264Encoder::VideoToolbox => {
            cmd.args([
                "-c:v",
                "h264_videotoolbox",
                "-b:v",
                "2500k",
                "-pix_fmt",
                "yuv420p",
            ]);
        }
        H264Encoder::Nvenc => {
            cmd.args([
                "-c:v",
                "h264_nvenc",
                "-preset",
                "p1",
                "-cq",
                &crf_str,
                "-pix_fmt",
                "yuv420p",
            ]);
            if settings.temporal_aq {
                cmd.args(["-temporal-aq", "1"]);
            }
        }
        H264Encoder::Vaapi => {
            cmd.args(["-c:v", "h264_vaapi", "-qp", &crf_str]);
        }
        H264Encoder::Libx264 => {
            cmd.args([
                "-c:v", "libx264", "-preset", preset_str, "-crf", &crf_str, "-pix_fmt", "yuv420p",
            ]);
        }
    }

    if settings.max_bitrate_kbps > 0 {
        let maxrate = format!("{}k", settings.max_bitrate_kbps);
        let bufsize = format!("{}k", settings.max_bitrate_kbps * 2);
        cmd.args(["-maxrate", &maxrate, "-bufsize", &bufsize]);
    }

    if settings.keyframe_interval > 0 {
        cmd.args(["-g", &settings.keyframe_interval.to_string()]);
    }

    match settings.audio_codec.as_str() {
        "mp3" => cmd.args(["-c:a", "libmp3lame", "-b:a", "128k"]),
        "opus" => cmd.args(["-c:a", "libopus", "-b:a", "128k"]),
        _ => cmd.args(["-c:a", "aac", "-b:a", "128k"]),
    };

    cmd.args(["-movflags", "+faststart"]);

    finish_encode(cmd, target, "mp4")
}

/// Runs `cmd`, writing to a unique temp file and atomically renaming on success
/// so callers never see a half-written proxy before `+faststart` finishes.
fn finish_encode(
    mut cmd: std::process::Command,
    target: &PathBuf,
    extension: &str,
) -> Result<(), String> {
    let tmp_target = target.with_extension(format!("part.{}.{extension}", uuid::Uuid::new_v4()));
    cmd.arg(&tmp_target);

    let status = cmd
        .status()
        .map_err(|e| format!("failed to run ffmpeg: {e}"))?;

    if status.success() {
        std::fs::rename(&tmp_target, target).map_err(|e| {
            let _ = std::fs::remove_file(&tmp_target);
            format!("failed to finalize proxy file: {e}")
        })?;
        Ok(())
    } else {
        let _ = std::fs::remove_file(&tmp_target);
        Err(format!("ffmpeg exited with status {status}"))
    }
}

/// Spawn an `ffmpeg` process that transcodes `source` into a low-latency
/// fragmented MP4 piped directly to `stdout` (`kill_on_drop(true)`).
/// Allows `<video>` playback of HEVC / 10-bit / ProRes sources to start
/// rendering their first frame within ~300ms instead of waiting for a full-file
/// `+faststart` encode.
pub fn spawn_live_fmp4_stream(source: &str, height: u32) -> Result<tokio::process::Child, String> {
    let settings = get_transcode_settings();
    if !settings.realtime_streaming {
        return Err("Real-time transcoding is disabled in Video Transcoding Settings".to_string());
    }
    let encoder = choose_encoder(&settings);
    let mut cmd = tokio::process::Command::new("ffmpeg");
    cmd.kill_on_drop(true);
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::null());
    cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error"]);
    if settings.threads > 0 {
        cmd.args(["-threads", &settings.threads.to_string()]);
    }

    #[cfg(target_os = "linux")]
    if encoder == H264Encoder::Vaapi {
        let dev = if settings.vaapi_device.trim().is_empty() {
            "/dev/dri/renderD128"
        } else {
            settings.vaapi_device.trim()
        };
        cmd.args(["-vaapi_device", dev]);
    }

    cmd.args(["-i", source]);

    let scale_filter = format!(
        "scale=-2:min(ih\\,{}):force_original_aspect_ratio=decrease",
        height
    );
    let filter = match encoder {
        H264Encoder::Vaapi => format!("{scale_filter},format=nv12,hwupload"),
        _ => scale_filter,
    };
    cmd.arg("-vf").arg(&filter);

    match encoder {
        H264Encoder::VideoToolbox => {
            cmd.args([
                "-c:v",
                "h264_videotoolbox",
                "-b:v",
                "2500k",
                "-realtime",
                "1",
                "-g",
                "15",
                "-pix_fmt",
                "yuv420p",
            ]);
        }
        H264Encoder::Nvenc => {
            cmd.args([
                "-c:v",
                "h264_nvenc",
                "-preset",
                "p1",
                "-tune",
                "ull",
                "-cq",
                "26",
                "-g",
                "15",
                "-pix_fmt",
                "yuv420p",
            ]);
        }
        H264Encoder::Vaapi => {
            cmd.args(["-c:v", "h264_vaapi", "-qp", "26", "-g", "15"]);
        }
        H264Encoder::Libx264 => {
            cmd.args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-tune",
                "zerolatency",
                "-crf",
                "24",
                "-g",
                "15",
                "-pix_fmt",
                "yuv420p",
            ]);
        }
    }

    cmd.args([
        "-c:a",
        "aac",
        "-b:a",
        "128k",
        "-movflags",
        "frag_keyframe+empty_moov+default_base_moof",
        "-frag_duration",
        "200000",
        "-f",
        "mp4",
        "pipe:1",
    ]);

    cmd.spawn()
        .map_err(|e| format!("failed to spawn ffmpeg: {e}"))
}

pub fn is_incompatible_codec(codec: Option<&str>) -> bool {
    matches!(
        codec.map(|c| c.trim().to_ascii_lowercase()).as_deref(),
        Some("hevc" | "h265" | "hev1" | "hvc1" | "prores" | "dnxhd" | "mpeg2video" | "vc1")
    )
}

static PREWARM_NOTIFY: OnceLock<tokio::sync::Notify> = OnceLock::new();

fn prewarm_signal() -> &'static tokio::sync::Notify {
    PREWARM_NOTIFY.get_or_init(tokio::sync::Notify::new)
}

/// Wakes the background video metadata + proxy pre-warm worker after new
/// videos are uploaded or imported.
pub fn notify_proxy_prewarm() {
    prewarm_signal().notify_one();
}

/// Spawns a continuous, pause-aware background loop that:
/// 1. Backfills missing video probe metadata (`codec`, `duration`, `width`,
///    `height`, `fps`) so existing and newly added videos have accurate aspect
///    ratios, duration badges, and codec awareness.
/// 2. Pre-transcodes browser-incompatible videos (`hevc`, `h265`, `prores`, etc.)
///    sequentially into `thumbnails/proxies/`, pausing whenever active video
///    playback pauses background workers (`worker.paused`).
pub fn spawn_proxy_prewarm_loop(
    db: crate::db::DbPool,
    worker: std::sync::Arc<crate::services::worker::WorkerState>,
) {
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;

        loop {
            if !worker.paused.load(std::sync::atomic::Ordering::Relaxed) {
                run_prewarm_pass(&db, &worker).await;
            }

            tokio::select! {
                _ = prewarm_signal().notified() => {}
                _ = tokio::time::sleep(std::time::Duration::from_secs(60)) => {}
            }
        }
    });
}

async fn run_prewarm_pass(db: &crate::db::DbPool, worker: &crate::services::worker::WorkerState) {
    // Step 1: Backfill metadata for any videos missing `codec` or `duration`.
    let unprobed: Vec<(i64, String)> = sqlx::query_as(&format!(
        "SELECT id, path FROM photos \
         WHERE is_trash = 0 AND is_locked = 0 \
           AND (file_type = 'video' OR mime_type {} 'video/%') \
           AND COALESCE(is_live_video, 0) = 0 \
           AND (codec IS NULL OR codec = '' OR duration IS NULL) \
         ORDER BY date_taken DESC, id DESC \
         LIMIT 200",
        crate::db::like()
    ))
    .fetch_all(db)
    .await
    .unwrap_or_default();

    for (id, path) in unprobed {
        if worker.paused.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let p = std::path::Path::new(&path);
        if p.is_file() {
            let _ = crate::services::video_probe::probe_and_update_video_metadata(db, id, p).await;
        }
    }

    // Step 2: Pre-warm proxies according to TranscodeSettings.
    let settings = get_transcode_settings();
    if !settings.background_prewarm || settings.policy == "disabled" {
        return;
    }

    let rows: Vec<(String, i64, Option<String>)> = match sqlx::query_as(&format!(
        "SELECT path, height, codec FROM photos \
         WHERE is_trash = 0 AND is_locked = 0 \
           AND (file_type = 'video' OR mime_type {} 'video/%') \
           AND COALESCE(is_live_video, 0) = 0 \
         ORDER BY date_taken DESC, id DESC",
        crate::db::like()
    ))
    .fetch_all(db)
    .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("[VideoProxy] Prewarm query failed: {e}");
            return;
        }
    };

    let mut generated = 0usize;
    for (path, height, codec) in rows {
        if worker.paused.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        let target_height = resolve_target_height(height, &settings);
        let needs_transcode = match settings.policy.as_str() {
            "all" => true,
            "higher_than_target" => {
                is_incompatible_codec(codec.as_deref()) || (height > target_height as i64)
            }
            _ => is_incompatible_codec(codec.as_deref()),
        };
        if !needs_transcode {
            continue;
        }
        if !std::path::Path::new(&path).is_file() {
            continue;
        }
        let target = proxy_path_for(&path, target_height);
        if std::fs::metadata(&target)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
        {
            continue;
        }

        // Skip if a user request already has an encode in flight for this target.
        let already_inflight = inflight()
            .lock()
            .map(|m| m.contains_key(&target))
            .unwrap_or(false);
        if already_inflight {
            continue;
        }

        let _permit = proxy_semaphore().acquire().await;
        if worker.paused.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        let src = path.clone();
        let tgt = target.clone();
        if let Ok(Ok(())) =
            tokio::task::spawn_blocking(move || run_ffmpeg(&src, &tgt, target_height)).await
        {
            generated += 1;
        }
        // Yield briefly between files so interactive requests get priority.
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }

    if generated > 0 {
        tracing::info!(
            "[VideoProxy] Background pre-warmed {} video proxies for instant playback",
            generated
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_path_is_flat_mp4_under_proxy_dir() {
        let p = proxy_path_for("/some/media/My Clip.mov", 720);
        assert_eq!(p.parent().unwrap(), proxy_dir());
        let name = p.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("My Clip_"));
        assert!(name.ends_with("_proxy_720p.mp4"));
    }

    #[test]
    fn proxy_path_uses_basename_only() {
        // file_stem already drops directories, so a nested source still yields a
        // single flat filename with no path separators, and distinct paths don't collide.
        let p = proxy_path_for("media/2024/a_b.mov", 480);
        let p2 = proxy_path_for("media/2025/a_b.mov", 480);
        assert_eq!(p.parent().unwrap(), proxy_dir());
        let name = p.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("a_b_"));
        assert!(name.ends_with("_proxy_480p.mp4"));
        assert!(!name.contains('/') && !name.contains('\\'));
        assert_ne!(p, p2);
    }

    #[test]
    fn unknown_job_reports_none() {
        assert!(job_status("does-not-exist-uuid").is_none());
    }

    #[test]
    fn start_or_reuse_returns_ready_when_proxy_exists() {
        // Unique name so parallel test runs don't collide.
        let height = 360u32;
        let source = format!("/tmp/unit-test-src-{}.mp4", uuid::Uuid::new_v4());
        let target = proxy_path_for(&source, height);

        std::fs::create_dir_all(proxy_dir()).unwrap();
        std::fs::write(&target, b"pretend-proxy-bytes").unwrap();

        let start = start_or_reuse(&source, height);
        assert_eq!(start.status, "ready");
        assert_eq!(start.proxy_path.as_deref(), Some(target.to_str().unwrap()));

        let _ = std::fs::remove_file(&target);
    }

    #[test]
    fn test_detect_encoder_returns_valid_variant() {
        let enc = detect_encoder();
        assert!(matches!(
            enc,
            H264Encoder::VideoToolbox
                | H264Encoder::Nvenc
                | H264Encoder::Vaapi
                | H264Encoder::Libx264
        ));
        assert!(!enc.name().is_empty());
    }

    #[test]
    fn test_libx264_probe_always_true() {
        assert!(probe_encoder(H264Encoder::Libx264));
    }

    #[test]
    fn run_ffmpeg_fails_gracefully_on_missing_file() {
        let fake_target = proxy_dir().join(format!("fake_proxy_{}.mp4", uuid::Uuid::new_v4()));
        let res = run_ffmpeg("/path/does/not/exist_12345.mp4", &fake_target, 360);
        assert!(res.is_err());
        assert!(!fake_target.exists());
    }
}
