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
    let safe_stem: String = stem
        .chars()
        .filter(|c| *c != '/' && *c != '\\')
        .collect();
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
        let result = tokio::task::spawn_blocking(move || {
            run_ffmpeg(&source, &spawn_target, height)
        })
        .await;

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

/// Blocking ffmpeg invocation: scale to `height` (never upscale), H.264/AAC,
/// `+faststart` so the browser can stream-and-seek immediately.
fn run_ffmpeg(source: &str, target: &PathBuf, height: u32) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create proxy dir: {e}"))?;
    }

    // `-vf scale=-2:min(ih,height):force_original_aspect_ratio=decrease`
    // downscales only when the source is taller than `height` and keeps an
    // even width for H.264. The comma inside `min(...)` MUST be escaped —
    // ffmpeg's filter parser treats an unescaped comma as a graph separator
    // and exits with "Invalid argument" (status 234).
    let filter = format!(
        "scale=-2:min(ih\\,{}):force_original_aspect_ratio=decrease",
        height
    );

    let status = std::process::Command::new("ffmpeg")
        .args(["-nostdin", "-y", "-i", source])
        .arg("-vf")
        .arg(&filter)
        .args([
            "-c:v", "libx264",
            "-preset", "veryfast",
            "-crf", "23",
            "-pix_fmt", "yuv420p",
            "-c:a", "aac",
            "-b:a", "128k",
            "-movflags", "+faststart",
        ])
        .arg(target)
        .status()
        .map_err(|e| format!("failed to run ffmpeg: {e}"))?;

    if status.success() {
        Ok(())
    } else {
        // Best-effort cleanup so a failed encode doesn't leave a truncated file
        // that the reuse fast-path would then serve.
        let _ = std::fs::remove_file(target);
        Err(format!("ffmpeg exited with status {status}"))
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
}

