//! CorridorKey neural keying jobs.
//!
//! The engine is a Python sidecar installed at runtime (never redistributed
//! with Prism). This module owns the pieces the editor needs:
//!
//! * runtime detection (`uv`/`git`, engine checkout, torch backend),
//! * an install job that clones CorridorKey and runs `uv sync`,
//! * a content-addressed cache of rendered matte/foreground videos,
//! * a cancellable worker job that emits JSONL progress on stdout.
//!
//! Worker output lives under `temp_dir()/prism_keyer/<hash>` and is served by
//! `/nle/stream` (see `services::media_stream`).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::Notify;
use tracing::{info, warn};

use crate::config::Config;
use crate::AppState;

const PLUGIN_ID: &str = "corridorkey-keyer";
const CORRIDORKEY_REPO: &str = "https://github.com/nikopueringer/CorridorKey";
const JOB_RETENTION: Duration = Duration::from_secs(60 * 60);
const STDERR_TAIL_LIMIT: usize = 16 * 1024;

/// Observable state of the local keyer engine.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyerRuntime {
    pub platform_supported: bool,
    pub installed: bool,
    pub uv_available: bool,
    pub engine_dir: Option<String>,
    pub torch_backend: Option<String>,
    pub detail: Option<String>,
}

/// Result persisted on `Clip.keyer` in the project document.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipKeyer {
    pub enabled: bool,
    pub matte_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground_path: Option<String>,
    pub has_audio: bool,
    pub screen_color: String,
    pub despill: f32,
    pub despeckle: bool,
    pub generated_at: String,
    pub source_hash: String,
}

/// Serializable snapshot returned by the job routes.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyerJob {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub stage: String,
    pub progress: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyer: Option<ClipKeyer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime: Option<KeyerRuntime>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobKind {
    Install,
    Key,
}

impl JobKind {
    fn as_str(self) -> &'static str {
        match self {
            JobKind::Install => "install",
            JobKind::Key => "key",
        }
    }
}

struct JobState {
    id: String,
    kind: JobKind,
    status: String,
    stage: String,
    progress: f32,
    error: Option<String>,
    keyer: Option<ClipKeyer>,
    runtime: Option<KeyerRuntime>,
    cancel: Arc<AtomicBool>,
    notify: Arc<Notify>,
    started_at: Instant,
}

static JOBS: OnceLock<Mutex<HashMap<String, JobState>>> = OnceLock::new();

fn registry() -> &'static Mutex<HashMap<String, JobState>> {
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn with_job<F: FnOnce(&mut JobState)>(id: &str, f: F) {
    if let Ok(mut jobs) = registry().lock() {
        if let Some(job) = jobs.get_mut(id) {
            f(job);
        }
    }
}

fn register_job(kind: JobKind) -> String {
    prune_finished_jobs();
    let id = uuid::Uuid::new_v4().to_string();
    if let Ok(mut jobs) = registry().lock() {
        jobs.insert(
            id.clone(),
            JobState {
                id: id.clone(),
                kind,
                status: "queued".to_string(),
                stage: "Queued".to_string(),
                progress: 0.0,
                error: None,
                keyer: None,
                runtime: None,
                cancel: Arc::new(AtomicBool::new(false)),
                notify: Arc::new(Notify::new()),
                started_at: Instant::now(),
            },
        );
    }
    id
}

fn prune_finished_jobs() {
    if let Ok(mut jobs) = registry().lock() {
        let now = Instant::now();
        jobs.retain(|_, job| {
            let running = job.status == "queued" || job.status == "processing";
            running || now.duration_since(job.started_at) < JOB_RETENTION
        });
    }
}

fn snapshot(job: &JobState) -> KeyerJob {
    KeyerJob {
        id: job.id.clone(),
        kind: job.kind.as_str().to_string(),
        status: job.status.clone(),
        stage: job.stage.clone(),
        progress: job.progress,
        error: job.error.clone(),
        keyer: job.keyer.clone(),
        runtime: job.runtime.clone(),
    }
}

fn finish_ready(id: &str, keyer: Option<ClipKeyer>, runtime: Option<KeyerRuntime>, stage: &str) {
    with_job(id, |job| {
        job.status = "ready".to_string();
        job.stage = stage.to_string();
        job.progress = 100.0;
        job.error = None;
        job.keyer = keyer;
        job.runtime = runtime;
    });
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

/// Look up a job's current state. `None` means the id is unknown (never
/// started, or pruned after the retention window).
pub fn job_snapshot(id: &str) -> Option<KeyerJob> {
    registry()
        .lock()
        .ok()
        .and_then(|jobs| jobs.get(id).map(snapshot))
}

/// Request cancellation. The worker task kills its child process and marks
/// the job `cancelled`.
pub fn cancel_job(id: &str) -> Result<(), String> {
    let jobs = registry()
        .lock()
        .map_err(|_| "job registry unavailable".to_string())?;
    let job = jobs
        .get(id)
        .ok_or_else(|| "unknown keyer job".to_string())?;
    if job.status != "queued" && job.status != "processing" {
        return Err("job already finished".to_string());
    }
    job.cancel.store(true, Ordering::SeqCst);
    job.notify.notify_one();
    Ok(())
}

fn job_handles(id: &str) -> Result<(Arc<AtomicBool>, Arc<Notify>), String> {
    let jobs = registry()
        .lock()
        .map_err(|_| "job registry unavailable".to_string())?;
    let job = jobs
        .get(id)
        .ok_or_else(|| "unknown keyer job".to_string())?;
    Ok((job.cancel.clone(), job.notify.clone()))
}

// ---------------------------------------------------------------------------
// Runtime detection
// ---------------------------------------------------------------------------

pub fn engine_root(config: &Config) -> PathBuf {
    config.models_dir.join("corridorkey")
}

fn command_available(program: &str, arg: &str) -> bool {
    std::process::Command::new(program)
        .arg(arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn is_installed(root: &Path) -> bool {
    root.join("pyproject.toml").is_file()
        && root.join("backend").join("service.py").is_file()
        && venv_python(root).is_file()
}

fn venv_python(root: &Path) -> PathBuf {
    if cfg!(windows) {
        root.join(".venv").join("Scripts").join("python.exe")
    } else {
        root.join(".venv").join("bin").join("python")
    }
}

fn worker_script(config: &Config) -> Option<PathBuf> {
    let configured = config
        .plugins_dir
        .join(PLUGIN_ID)
        .join("engine")
        .join("worker.py");
    if configured.is_file() {
        return configured.canonicalize().ok().or(Some(configured));
    }
    let dev = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("plugins")
        .join(PLUGIN_ID)
        .join("engine")
        .join("worker.py");
    if dev.is_file() {
        return dev.canonicalize().ok().or(Some(dev));
    }
    None
}

/// Map Prism's resolved GPU mode onto a CorridorKey extras group.
fn torch_extra(config: &Config) -> Option<&'static str> {
    match config.gpu_mode.as_str() {
        "cuda" => Some("cuda"),
        "rocm" => Some("rocm"),
        "metal" => Some("mlx"),
        "cpu" if cfg!(all(target_os = "macos", target_arch = "aarch64")) => Some("mlx"),
        _ => None,
    }
}

fn torch_backend(config: &Config) -> String {
    match torch_extra(config) {
        Some("cuda") => "cuda",
        Some("rocm") => "rocm",
        Some("mlx") => "mlx",
        _ => "cpu",
    }
    .to_string()
}

/// Current engine status for the panel and install gate.
///
/// `runtime_status` shells out to `uv`/`git`, so async callers should use
/// [`runtime_status_async`] to keep the probe off the tokio core.
pub fn runtime_status(config: &Config) -> KeyerRuntime {
    let root = engine_root(config);
    let installed = is_installed(&root);
    let uv_available = command_available("uv", "--version");
    let git_available = command_available("git", "--version");
    let backend = torch_backend(config);

    let detail = if installed {
        Some(format!("CorridorKey engine ready ({backend} backend)."))
    } else if !uv_available {
        Some("uv is required to install the engine (https://docs.astral.sh/uv/).".to_string())
    } else if !git_available {
        Some("git is required to install the engine.".to_string())
    } else {
        Some(format!(
            "Engine will install into {}. First run downloads several GB of model weights.",
            root.display()
        ))
    };

    KeyerRuntime {
        platform_supported: cfg!(any(
            target_os = "linux",
            target_os = "macos",
            target_os = "windows"
        )),
        installed,
        uv_available,
        engine_dir: Some(root.to_string_lossy().to_string()),
        torch_backend: Some(backend),
        detail,
    }
}

/// Blocking-safe wrapper around [`runtime_status`].
pub async fn runtime_status_async(config: Config) -> KeyerRuntime {
    match tokio::task::spawn_blocking(move || runtime_status(&config)).await {
        Ok(runtime) => runtime,
        Err(_) => KeyerRuntime {
            platform_supported: false,
            installed: false,
            uv_available: false,
            engine_dir: None,
            torch_backend: None,
            detail: Some("failed to inspect keyer runtime".to_string()),
        },
    }
}

// ---------------------------------------------------------------------------
// Install job
// ---------------------------------------------------------------------------

/// Start (or short-circuit) a CorridorKey engine install.
pub async fn start_install_job(
    state: &AppState,
) -> Result<KeyerJob, (axum::http::StatusCode, String)> {
    use axum::http::StatusCode;

    let runtime = runtime_status_async(state.config.clone()).await;
    let job_id = register_job(JobKind::Install);

    if runtime.installed {
        finish_ready(&job_id, None, Some(runtime), "Engine ready");
        return job_snapshot(&job_id).ok_or((
            StatusCode::INTERNAL_SERVER_ERROR,
            "job disappeared".to_string(),
        ));
    }
    if !runtime.platform_supported {
        let message = "Neural keying is only available on desktop platforms.".to_string();
        finish_error(&job_id, message.clone());
        return Err((StatusCode::PRECONDITION_FAILED, message));
    }
    if !runtime.uv_available {
        let message = "uv is not installed or not on PATH.".to_string();
        finish_error(&job_id, message.clone());
        return Err((StatusCode::PRECONDITION_FAILED, message));
    }
    if !command_available("git", "--version") {
        let message = "git is not installed or not on PATH.".to_string();
        finish_error(&job_id, message.clone());
        return Err((StatusCode::PRECONDITION_FAILED, message));
    }

    let engine = engine_root(&state.config);
    let extra = torch_extra(&state.config);
    let config = state.config.clone();
    let spawn_id = job_id.clone();

    tokio::spawn(async move {
        with_job(&spawn_id, |job| {
            job.status = "processing".to_string();
            job.stage = "Preparing install".to_string();
            job.progress = 2.0;
        });

        match run_install(&spawn_id, &engine, extra).await {
            Ok(()) => {
                let runtime = runtime_status_async(config).await;
                finish_ready(&spawn_id, None, Some(runtime), "Engine installed");
            }
            Err(message) => {
                let cancelled = job_handles(&spawn_id)
                    .map(|(cancel, _)| cancel.load(Ordering::SeqCst))
                    .unwrap_or(false);
                if cancelled {
                    finish_cancelled(&spawn_id);
                } else {
                    finish_error(&spawn_id, message);
                }
            }
        }
    });

    job_snapshot(&job_id).ok_or((
        StatusCode::INTERNAL_SERVER_ERROR,
        "job disappeared".to_string(),
    ))
}

async fn run_install(job_id: &str, engine: &Path, extra: Option<&str>) -> Result<(), String> {
    let parent = engine
        .parent()
        .ok_or_else(|| "invalid engine path".to_string())?;
    tokio::fs::create_dir_all(parent)
        .await
        .map_err(|e| format!("failed to create models directory: {e}"))?;

    let partial = parent.join(format!(".corridorkey-install-{}", uuid::Uuid::new_v4()));
    let (cancel, notify) = job_handles(job_id)?;

    with_job(job_id, |job| {
        job.stage = "Cloning CorridorKey".to_string();
        job.progress = 5.0;
    });

    let mut git = Command::new("git");
    git.args(["clone", "--depth", "1", CORRIDORKEY_REPO])
        .arg(&partial)
        .env("GIT_TERMINAL_PROMPT", "0");
    let (status, stderr) = run_command_cancellable(git, &cancel, &notify).await?;
    if cancel.load(Ordering::SeqCst) {
        cleanup_dir(&partial).await;
        return Err("install cancelled".to_string());
    }
    if !status.success() {
        cleanup_dir(&partial).await;
        return Err(format!("git clone failed: {}", tail_hint(&stderr)));
    }

    with_job(job_id, |job| {
        job.stage = "Installing Python dependencies (first run downloads several GB)".to_string();
        job.progress = 35.0;
    });

    let mut uv = Command::new("uv");
    uv.arg("sync").current_dir(&partial);
    if let Some(extra) = extra {
        uv.args(["--extra", extra]);
    }
    let (status, stderr) = run_command_cancellable(uv, &cancel, &notify).await?;
    if cancel.load(Ordering::SeqCst) {
        cleanup_dir(&partial).await;
        return Err("install cancelled".to_string());
    }
    if !status.success() {
        cleanup_dir(&partial).await;
        return Err(format!("uv sync failed: {}", tail_hint(&stderr)));
    }

    // A previous interrupted install may have left a directory behind. Only
    // replace it after the new checkout is fully synced.
    if engine.exists() {
        cleanup_dir(engine).await;
    }
    tokio::fs::rename(&partial, engine)
        .await
        .map_err(|e| format!("failed to move engine into {}: {e}", engine.display()))?;

    info!("CorridorKey engine installed at {}", engine.display());
    Ok(())
}

async fn run_command_cancellable(
    mut cmd: Command,
    cancel: &Arc<AtomicBool>,
    notify: &Arc<Notify>,
) -> Result<(std::process::ExitStatus, String), String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to start process: {e}"))?;
    let stderr_task = child
        .stderr
        .take()
        .map(|stderr| tokio::spawn(read_tail(stderr, STDERR_TAIL_LIMIT)));

    if cancel.load(Ordering::SeqCst) {
        let _ = child.start_kill();
    }

    let status = tokio::select! {
        status = child.wait() => status.map_err(|e| format!("process wait failed: {e}"))?,
        _ = notify.notified() => {
            let _ = child.start_kill();
            child.wait().await.map_err(|e| format!("process wait failed: {e}"))?
        }
    };

    let stderr = match stderr_task {
        Some(task) => task.await.unwrap_or_default(),
        None => String::new(),
    };
    Ok((status, stderr))
}

// ---------------------------------------------------------------------------
// Key jobs
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyClipRequest {
    pub source_path: String,
    pub in_point: f64,
    pub out_point: f64,
    pub fps: f64,
    pub screen_color: String,
    pub despill: f32,
    pub despeckle: bool,
    pub despeckle_size: i32,
    pub refiner_scale: f32,
}

fn validate_request(req: KeyClipRequest) -> Result<KeyClipRequest, String> {
    if req.source_path.trim().is_empty() {
        return Err("source path is required".to_string());
    }
    if !req.in_point.is_finite() || !req.out_point.is_finite() || !req.fps.is_finite() {
        return Err("timing values must be finite".to_string());
    }
    if req.in_point < 0.0 {
        return Err("in point cannot be negative".to_string());
    }
    if req.out_point <= req.in_point {
        return Err("out point must be after in point".to_string());
    }
    let screen_color = match req.screen_color.as_str() {
        "" | "auto" => "auto",
        "green" => "green",
        "blue" => "blue",
        other => return Err(format!("invalid screen color: {other}")),
    };
    Ok(KeyClipRequest {
        screen_color: screen_color.to_string(),
        fps: req.fps.clamp(1.0, 240.0),
        despill: req.despill.clamp(0.0, 1.0),
        despeckle_size: req.despeckle_size.clamp(1, 8192),
        refiner_scale: req.refiner_scale.clamp(0.1, 1.0),
        ..req
    })
}

pub fn cache_root() -> PathBuf {
    std::env::temp_dir().join("prism_keyer")
}

fn cache_key(canonical: &Path, req: &KeyClipRequest) -> String {
    let meta = std::fs::metadata(canonical).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string_lossy().as_bytes());
    hasher.update(size.to_le_bytes());
    hasher.update(mtime.to_le_bytes());
    hasher.update(req.in_point.to_bits().to_le_bytes());
    hasher.update(req.out_point.to_bits().to_le_bytes());
    hasher.update(req.fps.to_bits().to_le_bytes());
    hasher.update(req.screen_color.as_bytes());
    hasher.update(req.despill.to_bits().to_le_bytes());
    hasher.update([req.despeckle as u8]);
    hasher.update(req.despeckle_size.to_le_bytes());
    hasher.update(req.refiner_scale.to_bits().to_le_bytes());
    format!("{:x}", hasher.finalize())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkerMeta {
    matte: String,
    #[serde(default)]
    foreground: Option<String>,
    #[serde(default)]
    has_audio: bool,
    #[serde(default)]
    generated_at: Option<String>,
}

fn inside_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    let candidate = dir.join(name);
    let canonical = candidate.canonicalize().ok()?;
    let root = dir.canonicalize().ok()?;
    canonical.starts_with(&root).then_some(canonical)
}

fn cached_keyer(cache_dir: &Path, hash: &str, req: &KeyClipRequest) -> Option<ClipKeyer> {
    let meta_raw = std::fs::read_to_string(cache_dir.join("meta.json")).ok()?;
    let meta: WorkerMeta = serde_json::from_str(&meta_raw).ok()?;

    let matte = inside_dir(cache_dir, &meta.matte)?;
    if std::fs::metadata(&matte).map(|m| m.len()).unwrap_or(0) == 0 {
        return None;
    }
    let foreground = meta
        .foreground
        .as_deref()
        .and_then(|name| inside_dir(cache_dir, name));

    Some(ClipKeyer {
        enabled: true,
        matte_path: matte.to_string_lossy().to_string(),
        foreground_path: foreground.map(|p| p.to_string_lossy().to_string()),
        has_audio: meta.has_audio,
        screen_color: req.screen_color.clone(),
        despill: req.despill,
        despeckle: req.despeckle,
        generated_at: meta
            .generated_at
            .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
        source_hash: hash.to_string(),
    })
}

/// Start (or reuse) a keying job for one clip range.
pub async fn start_key_job(
    state: &AppState,
    request: KeyClipRequest,
) -> Result<KeyerJob, (axum::http::StatusCode, String)> {
    use axum::http::StatusCode;

    let req = validate_request(request).map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    let runtime = runtime_status_async(state.config.clone()).await;
    if !runtime.installed {
        return Err((
            StatusCode::PRECONDITION_FAILED,
            "CorridorKey engine is not installed".to_string(),
        ));
    }

    let worker = worker_script(&state.config).ok_or((
        StatusCode::INTERNAL_SERVER_ERROR,
        "CorridorKey worker script is missing".to_string(),
    ))?;
    let engine = engine_root(&state.config);
    let python = venv_python(&engine);
    if !python.is_file() {
        return Err((
            StatusCode::PRECONDITION_FAILED,
            "CorridorKey virtualenv is incomplete; reinstall the engine".to_string(),
        ));
    }

    let canonical = crate::services::media_stream::resolve_media_path(&req.source_path)
        .ok_or((StatusCode::NOT_FOUND, "Source video not found".to_string()))?;
    crate::services::media_stream::ensure_streamable_path(&canonical, &req.source_path, state)
        .await?;

    let hash = cache_key(&canonical, &req);
    let cache_dir = cache_root().join(&hash);

    if let Some(keyer) = cached_keyer(&cache_dir, &hash, &req) {
        let job_id = register_job(JobKind::Key);
        finish_ready(&job_id, Some(keyer), None, "Ready (cached)");
        return job_snapshot(&job_id).ok_or((
            StatusCode::INTERNAL_SERVER_ERROR,
            "job disappeared".to_string(),
        ));
    }

    tokio::fs::create_dir_all(&cache_dir)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let job_id = register_job(JobKind::Key);
    let spawn_id = job_id.clone();
    let spawn_req = req.clone();
    let spawn_cache = cache_dir.clone();
    let spawn_hash = hash.clone();

    tokio::spawn(async move {
        with_job(&spawn_id, |job| {
            job.status = "processing".to_string();
            job.stage = "Waiting for GPU".to_string();
            job.progress = 1.0;
        });

        // CorridorKey loads its own torch model; serialize with Prism's ONNX
        // jobs so the two never fight over VRAM.
        let _slot = crate::services::inference_slot::acquire("corridorkey").await;

        let result = run_worker(
            &spawn_id,
            &python,
            &worker,
            &engine,
            &canonical,
            &spawn_req,
            &spawn_cache,
        )
        .await;

        match result {
            Ok(()) => match cached_keyer(&spawn_cache, &spawn_hash, &spawn_req) {
                Some(keyer) => finish_ready(&spawn_id, Some(keyer), None, "Key complete"),
                None => {
                    cleanup_dir(&spawn_cache).await;
                    finish_error(
                        &spawn_id,
                        "worker finished without producing a matte".to_string(),
                    );
                }
            },
            Err(message) => {
                let cancelled = job_handles(&spawn_id)
                    .map(|(cancel, _)| cancel.load(Ordering::SeqCst))
                    .unwrap_or(false);
                if cancelled {
                    cleanup_dir(&spawn_cache).await;
                    finish_cancelled(&spawn_id);
                } else {
                    cleanup_dir(&spawn_cache).await;
                    finish_error(&spawn_id, message);
                }
            }
        }
    });

    job_snapshot(&job_id).ok_or((
        StatusCode::INTERNAL_SERVER_ERROR,
        "job disappeared".to_string(),
    ))
}

async fn run_worker(
    job_id: &str,
    python: &Path,
    worker: &Path,
    engine: &Path,
    source: &Path,
    req: &KeyClipRequest,
    output: &Path,
) -> Result<(), String> {
    let (cancel, notify) = job_handles(job_id)?;

    let mut cmd = Command::new(python);
    cmd.arg(worker)
        .arg("--engine-dir")
        .arg(engine)
        .arg("--source")
        .arg(source)
        .arg("--start")
        .arg(format!("{:.6}", req.in_point))
        .arg("--end")
        .arg(format!("{:.6}", req.out_point))
        .arg("--fps")
        .arg(format!("{:.6}", req.fps))
        .arg("--out")
        .arg(output)
        .arg("--screen-color")
        .arg(&req.screen_color)
        .arg("--despill")
        .arg(format!("{:.4}", req.despill))
        .arg("--despeckle-size")
        .arg(req.despeckle_size.to_string())
        .arg("--refiner-scale")
        .arg(format!("{:.4}", req.refiner_scale))
        .arg(if req.despeckle {
            "--despeckle"
        } else {
            "--no-despeckle"
        })
        .current_dir(engine)
        .env("PYTHONUNBUFFERED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to start CorridorKey worker: {e}"))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "worker stdout unavailable".to_string())?;
    let stderr_task = child
        .stderr
        .take()
        .map(|stderr| tokio::spawn(read_tail(stderr, STDERR_TAIL_LIMIT)));

    let progress_id = job_id.to_string();
    let stdout_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            if value.get("type").and_then(|v| v.as_str()) != Some("progress") {
                continue;
            }
            let stage = value
                .get("stage")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let progress = value
                .get("progress")
                .and_then(|v| v.as_f64())
                .map(|p| p as f32);
            with_job(&progress_id, |job| {
                if let Some(stage) = stage {
                    job.stage = stage;
                }
                if let Some(progress) = progress {
                    job.progress = progress.clamp(0.0, 99.0);
                }
            });
        }
    });

    if cancel.load(Ordering::SeqCst) {
        let _ = child.start_kill();
    }

    let status = tokio::select! {
        status = child.wait() => status.map_err(|e| format!("worker wait failed: {e}"))?,
        _ = notify.notified() => {
            let _ = child.start_kill();
            child.wait().await.map_err(|e| format!("worker wait failed: {e}"))?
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
        "CorridorKey worker exited with {}: {}",
        status,
        tail_hint(&stderr)
    ))
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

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

fn tail_hint(stderr: &str) -> String {
    let trimmed = stderr.trim();
    if trimmed.is_empty() {
        return "no stderr output".to_string();
    }
    let lines: Vec<&str> = trimmed.lines().collect();
    let start = lines.len().saturating_sub(12);
    warn!("CorridorKey stderr tail: {}", lines[start..].join(" | "));
    lines[start..].join(" | ")
}
