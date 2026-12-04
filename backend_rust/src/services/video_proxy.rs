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

use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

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

fn registry() -> &'static Mutex<HashMap<String, ProxyJob>> {
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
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

/// Directory holding generated proxies. Kept under `temp_dir()/prism_proxies`
/// so the streaming allowlist (which already trusts that folder) can serve the
/// result without a database row.
pub fn proxy_dir() -> PathBuf {
    std::env::temp_dir().join("prism_proxies")
}

/// Deterministic proxy filename for a source + target height. Pure so the
/// "already exists" fast-path, the spawned encode, and the HTTP handler all
/// agree on the same path.
pub fn proxy_path_for(source_path: &str, height: u32) -> PathBuf {
    let stem = std::path::Path::new(source_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("proxy");
    // Flatten any path separators so proxies stay in a single flat directory.
    let safe_stem: String = stem.chars().filter(|c| *c != '/' && *c != '\\').collect();
    proxy_dir().join(format!("{}_proxy_{}p.mp4", safe_stem, height))
}

/// Result handed back to the HTTP layer: the job id to poll, an immediate
/// status, and the proxy path when it is already materialised.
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

    let job_id = uuid::Uuid::new_v4().to_string();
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
        let result =
            tokio::task::spawn_blocking(move || run_ffmpeg(&source, &spawn_target, height)).await;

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

/// Blocking ffmpeg invocation: scale to `height` (never upscale), H.264/AAC,
/// `+faststart` so the browser can stream-and-seek immediately.
/// Attempts detected hardware encoder first and automatically falls back to software `libx264`.
pub fn run_ffmpeg(source: &str, target: &PathBuf, height: u32) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("failed to create proxy dir: {e}"))?;
    }

    let encoder = detect_encoder();
    if encoder != H264Encoder::Libx264 {
        match run_ffmpeg_with_encoder(source, target, height, encoder) {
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
    run_ffmpeg_with_encoder(source, target, height, H264Encoder::Libx264)
}

fn run_ffmpeg_with_encoder(
    source: &str,
    target: &PathBuf,
    height: u32,
    encoder: H264Encoder,
) -> Result<(), String> {
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(["-nostdin", "-y"]);

    #[cfg(target_os = "linux")]
    if encoder == H264Encoder::Vaapi {
        cmd.args(["-vaapi_device", "/dev/dri/renderD128"]);
    }

    cmd.args(["-i", source]);

    // `-vf scale=-2:min(ih,height):force_original_aspect_ratio=decrease`
    // downscales only when the source is taller than `height` and keeps an
    // even width for H.264. The comma inside `min(...)` MUST be escaped —
    // ffmpeg's filter parser treats an unescaped comma as a graph separator
    // and exits with "Invalid argument" (status 234).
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
                "-pix_fmt",
                "yuv420p",
            ]);
        }
        H264Encoder::Nvenc => {
            cmd.args([
                "-c:v",
                "h264_nvenc",
                "-preset",
                "fast",
                "-cq",
                "26",
                "-pix_fmt",
                "yuv420p",
            ]);
        }
        H264Encoder::Vaapi => {
            cmd.args(["-c:v", "h264_vaapi", "-qp", "26"]);
        }
        H264Encoder::Libx264 => {
            cmd.args([
                "-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p",
            ]);
        }
    }

    cmd.args(["-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart"]);

    cmd.arg(target);

    let status = cmd
        .status()
        .map_err(|e| format!("failed to run ffmpeg: {e}"))?;

    if status.success() {
        Ok(())
    } else {
        // Best-effort cleanup so a failed encode doesn't leave a truncated file
        // that the reuse fast-path would then serve.
        let _ = std::fs::remove_file(target);
        Err(format!(
            "ffmpeg with {:?} exited with status {status}",
            encoder
        ))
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
        assert_eq!(name, "My Clip_proxy_720p.mp4");
        // Always an .mp4 (browser-native), never the source container.
        assert!(name.ends_with(".mp4"));
    }

    #[test]
    fn proxy_path_uses_basename_only() {
        // file_stem already drops directories, so a nested source still yields a
        // single flat filename with no path separators.
        let p = proxy_path_for("media/2024/a_b.mov", 480);
        assert_eq!(p.parent().unwrap(), proxy_dir());
        let name = p.file_name().unwrap().to_str().unwrap();
        assert_eq!(name, "a_b_proxy_480p.mp4");
        assert!(!name.contains('/') && !name.contains('\\'));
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
