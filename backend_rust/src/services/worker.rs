/// AI Job Scheduler — decides *which* analyzers to run based on system state.
///
/// Instead of a dumb FIFO queue, the scheduler polls:
///   - CPU load (sysinfo)
///   - Battery status + charge level
///   - External drive connectivity
///   - GPU load (nvidia-smi, best-effort)
///   - User activity (recent file edits in uploads/)
///
/// Each analyzer has a cost profile. The scheduler picks the highest-priority
/// analyzer that the current system can handle, then runs it.
use async_trait::async_trait;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Notify;
use tokio::time::sleep;
use tracing::{info, warn};

use crate::db::DbPool;
use crate::services::ml_client::MlClient;

// ─── Config ────────────────────────────────────────────────────────────────

const MAX_RETRIES: u32 = 5;
const BASE_RETRY_DELAY_SECS: u64 = 30;
const MAX_RETRY_DELAY_SECS: u64 = 600;

/// Stages an ordinary `sequential_analysis` job runs. Captioning (Gemma vision
/// + Florence-2) is the most expensive pair of stages by far, so it is opt-in:
/// it only runs for explicit `ai_caption` jobs enqueued from Utilities.
pub const DEFAULT_PIPELINE: &[&str] = &["siglip", "face", "ocr_bbox"];
pub const CAPTION_PIPELINE: &[&str] = &["vision", "florence2"];
pub const AI_CAPTION_JOB: &str = "ai_caption";

/// Analyzer stages a given job type is allowed to run.
fn pipeline_for(job_type: &str) -> &'static [&'static str] {
    if job_type == AI_CAPTION_JOB {
        CAPTION_PIPELINE
    } else {
        DEFAULT_PIPELINE
    }
}

const CPU_THRESHOLD_HIGH: f32 = 85.0;
const CPU_THRESHOLD_MED: f32 = 65.0;
const BATTERY_LOW: u32 = 20;
const BATTERY_MEDIUM: u32 = 50;
const MONITOR_INTERVAL_SECS: u64 = 10;
const JOB_POLL_INTERVAL_SECS: u64 = 2;

/// How many analysis jobs the worker may run at the same time. Overridable via
/// WORKER_CONCURRENCY; clamped to 1..=8. Each job runs a whole analyzer
/// pipeline, so this bounds concurrent ML inference and SQLite writers.
fn worker_concurrency() -> usize {
    std::env::var("WORKER_CONCURRENCY")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(2)
        .clamp(1, 8)
}

// ─── Analyzer Trait ───────────────────────────────────────────────────────

/// Minimal photo data needed by analyzers for pre-flight checks.
pub struct PhotoRecord {
    pub id: i64,
    pub path: String,
    pub is_video: bool,
    pub has_embedding: bool,
    pub has_faces: bool,
    pub has_summary: bool,
    pub has_ocr: bool,
    pub ocr_attempted: bool,
}

/// Plugin trait for AI analysis stages.
#[async_trait]
pub trait Analyzer: Send + Sync {
    /// name - Performs name.
    fn name(&self) -> &'static str;
    /// resource_need - Performs resource need.
    fn resource_need(&self) -> ResourceNeed;
    /// priority - Performs priority.
    fn priority(&self) -> u32;
    /// should_run - Performs should run.
    fn should_run(&self, photo: &PhotoRecord) -> bool;
    /// execute - Performs execute.
    async fn execute(
        &self,
        ml_client: &MlClient,
        db: &DbPool,
        worker: &WorkerState,
        photo_id: i64,
        photo_path: &str,
    ) -> bool;
}

// ─── System Monitor ────────────────────────────────────────────────────────

/// Point-in-time snapshot of what the machine is doing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SystemState {
    pub cpu_usage: f32,
    pub on_battery: bool,
    pub battery_percent: u32,
    pub external_disconnected: bool,
    pub gpu_busy: bool,
    pub user_active: bool,
    pub cpu_temp_c: f32,
    pub disk_free_bytes: u64,
    pub disk_free_gb: f32,
    pub disk_total_bytes: u64,
    pub disk_total_gb: f32,
}

/// Polls the OS for resource usage. Cheap — spawns no threads, just reads sysinfo on demand.
pub struct SystemMonitor {
    last_check: std::sync::atomic::AtomicU64,
    uploads_dir: std::path::PathBuf,
    sys: parking_lot::Mutex<sysinfo::System>,
    last_cpu_refresh: parking_lot::Mutex<std::time::Instant>,
    last_cpu_usage: parking_lot::Mutex<f32>,
}

impl SystemMonitor {
    /// new - Performs new.
    pub fn new(uploads_dir: std::path::PathBuf) -> Self {
        use sysinfo::{CpuRefreshKind, RefreshKind, System};
        let mut sys = System::new_with_specifics(
            RefreshKind::nothing().with_cpu(CpuRefreshKind::everything()),
        );
        sys.refresh_cpu_usage();
        Self {
            last_check: std::sync::atomic::AtomicU64::new(0),
            uploads_dir,
            sys: parking_lot::Mutex::new(sys),
            last_cpu_refresh: parking_lot::Mutex::new(std::time::Instant::now()),
            last_cpu_usage: parking_lot::Mutex::new(0.0),
        }
    }

    /// Returns cached state if checked recently, otherwise re-polls the OS.
    pub fn snapshot(&self, cached: &SystemState) -> SystemState {
        let now = epoch_secs();
        let last = self.last_check.load(Ordering::Relaxed);
        if now.saturating_sub(last) < MONITOR_INTERVAL_SECS {
            return cached.clone();
        }
        self.last_check.store(now, Ordering::Relaxed);
        self.poll()
    }

    /// Always re-polls the OS.
    pub fn poll(&self) -> SystemState {
        let mut state = SystemState::default();

        // ── CPU ──
        {
            let mut sys = self.sys.lock();
            let mut last_refresh = self.last_cpu_refresh.lock();
            let mut last_usage = self.last_cpu_usage.lock();
            let now = std::time::Instant::now();
            if now.duration_since(*last_refresh) >= sysinfo::MINIMUM_CPU_UPDATE_INTERVAL {
                sys.refresh_cpu_usage();
                *last_usage = sys.global_cpu_usage();
                *last_refresh = now;
            }
            state.cpu_usage = *last_usage;
        }

        // ── CPU Temperature ──
        let mut max_temp = 0.0f32;
        if let Ok(entries) = std::fs::read_dir("/sys/class/thermal") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name.to_string_lossy().starts_with("thermal_zone") {
                    if let Ok(temp_str) = std::fs::read_to_string(entry.path().join("temp")) {
                        if let Ok(temp_milli) = temp_str.trim().parse::<f32>() {
                            let deg = temp_milli / 1000.0;
                            if deg > max_temp {
                                max_temp = deg;
                            }
                        }
                    }
                }
            }
        }
        if max_temp == 0.0 {
            if let Ok(hwmons) = std::fs::read_dir("/sys/class/hwmon") {
                for hwmon in hwmons.flatten() {
                    if let Ok(files) = std::fs::read_dir(hwmon.path()) {
                        for f in files.flatten() {
                            let fname = f.file_name();
                            let fname_str = fname.to_string_lossy();
                            if fname_str.starts_with("temp") && fname_str.ends_with("_input") {
                                if let Ok(content) = std::fs::read_to_string(f.path()) {
                                    if let Ok(milli) = content.trim().parse::<f32>() {
                                        let deg = milli / 1000.0;
                                        if deg > max_temp {
                                            max_temp = deg;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        state.cpu_temp_c = max_temp;

        // ── Available Disk Space ──
        {
            use sysinfo::Disks;
            let disks = Disks::new_with_refreshed_list();
            let mut free_bytes = 0u64;
            let mut total_bytes = 0u64;
            for disk in disks.list() {
                let mnt = disk.mount_point();
                if self.uploads_dir.starts_with(mnt) || free_bytes == 0 {
                    free_bytes = disk.available_space();
                    total_bytes = disk.total_space();
                }
            }
            state.disk_free_bytes = free_bytes;
            state.disk_free_gb = free_bytes as f32 / (1024.0 * 1024.0 * 1024.0);
            state.disk_total_bytes = total_bytes;
            state.disk_total_gb = total_bytes as f32 / (1024.0 * 1024.0 * 1024.0);
        }

        // ── Battery ──
        if let Ok(path) = std::fs::read_dir("/sys/class/power_supply") {
            for entry in path.flatten() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if name_str.starts_with("BAT") || name_str.starts_with("battery") {
                    let base = entry.path();
                    let status = std::fs::read_to_string(base.join("status"))
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    let capacity = std::fs::read_to_string(base.join("capacity"))
                        .ok()
                        .and_then(|s| s.trim().parse::<u32>().ok())
                        .unwrap_or(100);
                    state.on_battery = status == "Discharging";
                    state.battery_percent = capacity;
                    break;
                }
            }
        }

        // ── External drives: check if /media, /mnt, /run/media have mounted volumes ──
        // ponytail: O(1) check — just see if mount points exist, don't enumerate
        'mount_scan: for mount_base in &["/media", "/mnt", "/run/media"] {
            if let Ok(entries) = std::fs::read_dir(mount_base) {
                for entry in entries.flatten() {
                    if entry.path().is_dir() {
                        // Check if it's a real mount (has files)
                        if let Ok(mut files) = std::fs::read_dir(entry.path()) {
                            if files.next().is_some() {
                                state.external_disconnected = false;
                                break 'mount_scan; // found a mounted drive; continue to GPU & activity checks
                            }
                        }
                    }
                }
            }
        }

        // ── GPU load (nvidia-smi, best-effort) ──
        if let Ok((stdout, _)) = run_cmd(
            "nvidia-smi",
            &[
                "--query-gpu=utilization.gpu",
                "--format=csv,noheader,nounits",
            ],
        ) {
            if let Some(first_line) = stdout.lines().next() {
                if let Ok(gpu_pct) = first_line.trim().parse::<f32>() {
                    state.gpu_busy = gpu_pct > 70.0;
                }
            }
        }

        // ── User activity: check if any file in uploads/ was modified in last 60s ──
        if let Ok(meta) = std::fs::metadata(&self.uploads_dir) {
            if meta.is_dir() {
                let cutoff = SystemTime::now()
                    .checked_sub(Duration::from_secs(60))
                    .unwrap_or(UNIX_EPOCH);
                if let Ok(entries) = std::fs::read_dir(&self.uploads_dir) {
                    for entry in entries.flatten() {
                        if let Ok(m) = entry.metadata() {
                            if let Ok(modified) = m.modified() {
                                if modified > cutoff {
                                    state.user_active = true;
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }

        state
    }
}

/// run_cmd - Executes run cmd.
fn run_cmd(cmd: &str, args: &[&str]) -> Result<(String, String), std::io::Error> {
    let output = std::process::Command::new(cmd).args(args).output()?;
    Ok((
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    ))
}

/// epoch_secs - Performs epoch secs.
fn epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

// ─── Analyzer Cost Model ──────────────────────────────────────────────────

/// Each analyzer declares what resources it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceNeed {
    Gpu,
    CpuHeavy,
    CpuLight,
}

// ─── Analyzer Registry ────────────────────────────────────────────────────

/// Holds all registered analyzers and plans which to run.
pub struct AnalyzerRegistry {
    analyzers: Vec<Box<dyn Analyzer>>,
}

impl AnalyzerRegistry {
    /// Create registry with all built-in analyzers.
    pub fn new() -> Self {
        use crate::services::analyzers::{
            FaceAnalyzer, Florence2Analyzer, OcrBboxAnalyzer, SiglipAnalyzer, VisionAnalyzer,
        };

        let mut analyzers: Vec<Box<dyn Analyzer>> = vec![
            Box::new(SiglipAnalyzer),
            Box::new(FaceAnalyzer),
            Box::new(VisionAnalyzer),
            Box::new(Florence2Analyzer),
            Box::new(OcrBboxAnalyzer),
        ];
        // Higher priority first — determines execution order
        analyzers.sort_by(|a, b| b.priority().cmp(&a.priority()));
        Self { analyzers }
    }

    /// Names of all registered analyzers, in priority order.
    pub fn names(&self) -> Vec<&'static str> {
        self.analyzers.iter().map(|a| a.name()).collect()
    }

    /// Plan which analyzers should run on this photo given current system state.
    /// `stages` narrows the registry to the pipeline of the job being processed;
    /// the rest is filtered by `should_run(photo)` + `can_run()`.
    pub fn plan<'a>(
        &'a self,
        photo: &PhotoRecord,
        state: &SystemState,
        stages: &[&str],
    ) -> Vec<&'a dyn Analyzer> {
        self.analyzers
            .iter()
            .filter(|a| stages.contains(&a.name()))
            .filter(|a| a.should_run(photo))
            .filter(|a| can_run(a.resource_need(), state))
            .map(|a| a.as_ref())
            .collect()
    }

    /// True when at least one analyzer in `stages` still has work for this photo.
    pub fn wants(&self, photo: &PhotoRecord, stages: &[&str]) -> bool {
        self.analyzers
            .iter()
            .any(|a| stages.contains(&a.name()) && a.should_run(photo))
    }
}

// ─── Scheduler ─────────────────────────────────────────────────────────────

/// The scheduler's verdict on what to do next.
#[derive(Debug, Clone)]
pub enum ScheduleDecision {
    /// Run these specific analyzers on the given photo.
    RunAnalyzers {
        /// Kept for callers/tests that match on the decision; the worker loop
        /// reads the id from the fetched job.
        #[allow(dead_code)]
        photo_id: i64,
        analyzers: Vec<&'static str>,
    },
    /// Throttle — system under pressure, sleep and retry later.
    Throttle {
        reason: &'static str,
        sleep_secs: u64,
    },
}

pub struct JobScheduler {
    monitor: SystemMonitor,
    pub thumbnails_dir: std::path::PathBuf,
}

impl JobScheduler {
    /// new - Performs new.
    pub fn new(uploads_dir: std::path::PathBuf, thumbnails_dir: std::path::PathBuf) -> Arc<Self> {
        Arc::new(Self {
            monitor: SystemMonitor::new(uploads_dir),
            thumbnails_dir,
        })
    }

    /// Resolves the effective image path for AI analyzers.
    /// For still photos, returns the original photo_path.
    /// For video files, returns the path to the extracted representative frame thumbnail ({id}_thumb.jpg),
    /// generating it via ffmpeg if not already present on disk.
    pub async fn resolve_media_image_path(
        &self,
        photo_id: i64,
        photo_path: &str,
        is_video: bool,
    ) -> Option<String> {
        if !is_video {
            return Some(photo_path.to_string());
        }

        let thumb_path = self.thumbnails_dir.join(format!("{}_thumb.jpg", photo_id));
        if thumb_path.exists() {
            return Some(thumb_path.to_string_lossy().to_string());
        }

        // Generate the thumbnail frame asynchronously for video analysis
        let src = std::path::PathBuf::from(photo_path);
        if !src.exists() {
            return None;
        }

        let tdir = self.thumbnails_dir.clone();
        match tokio::task::spawn_blocking(move || {
            crate::services::video_thumb::generate_video_thumbnail(&src, &tdir, photo_id, 400, None)
        })
        .await
        {
            Ok(Ok(p)) => Some(p.to_string_lossy().to_string()),
            Ok(Err(e)) => {
                warn!(
                    "[Scheduler] Failed to extract video thumbnail for photo_id={}: {}",
                    photo_id, e
                );
                None
            }
            Err(e) => {
                warn!(
                    "[Scheduler] Video thumbnail task panicked for photo_id={}: {}",
                    photo_id, e
                );
                None
            }
        }
    }

    /// Creates a temporary downscaled copy shared by every analyzer for one job.
    ///
    /// Without this, siglip/face/vision/florence2/ocr each decode the original
    /// full-resolution file independently. Returns `None` on decode failure so
    /// callers can fall back to the original path rather than skipping work.
    pub async fn create_working_copy(
        &self,
        photo_id: i64,
        photo_path: &str,
    ) -> Option<std::path::PathBuf> {
        const WORKING_DIM: u32 = 2048;
        let src = std::path::PathBuf::from(photo_path);
        if !src.exists() {
            return None;
        }
        let dir = self.thumbnails_dir.clone();
        match tokio::task::spawn_blocking(move || {
            crate::services::thumbnail::generate_working_copy(&src, &dir, photo_id, WORKING_DIM)
        })
        .await
        {
            Ok(Ok(path)) => Some(path),
            Ok(Err(e)) => {
                warn!(
                    "[Scheduler] Working copy failed for photo_id={}: {}. Using original.",
                    photo_id, e
                );
                None
            }
            Err(e) => {
                warn!(
                    "[Scheduler] Working copy task failed for photo_id={}: {}",
                    photo_id, e
                );
                None
            }
        }
    }

    /// Check system-level constraints (sync, cheap). Returns throttle reason or None.
    pub fn check_system(&self, state: &mut SystemState) -> Option<(&'static str, u64)> {
        *state = self.monitor.snapshot(state);

        if state.cpu_usage > CPU_THRESHOLD_HIGH {
            return Some(("cpu_overloaded", 10));
        }
        if state.on_battery && state.battery_percent < BATTERY_LOW {
            return Some(("battery_critical", 30));
        }
        if state.disk_free_bytes > 0 && state.disk_free_bytes < 2 * 1024 * 1024 * 1024 {
            return Some(("low_disk_space", 30));
        }
        None
    }

    /// Evaluates system metrics and returns a plain-language pause reason if throttled/paused.
    pub fn get_pause_reason(&self, worker_paused: bool, state: &SystemState) -> Option<String> {
        if worker_paused {
            return Some("Paused by user".to_string());
        }
        if state.on_battery && state.battery_percent < BATTERY_LOW {
            return Some(format!(
                "Paused: Battery below {}% ({}%)",
                BATTERY_LOW, state.battery_percent
            ));
        }
        if state.disk_free_bytes > 0 && state.disk_free_bytes < 2 * 1024 * 1024 * 1024 {
            return Some(format!(
                "Paused: Low disk space (< 2 GB, {:.1} GB free)",
                state.disk_free_gb
            ));
        }
        if state.cpu_usage > CPU_THRESHOLD_HIGH {
            return Some(format!("Paused: CPU overloaded ({:.0}%)", state.cpu_usage));
        }
        None
    }

    /// Given a pending job and current system state, decide which analyzers to run.
    pub(crate) fn plan_analyzers(
        job: &PendingJob,
        state: &SystemState,
        registry: &AnalyzerRegistry,
    ) -> ScheduleDecision {
        let photo = job.photo_record();
        let stages = pipeline_for(&job.job_type);

        let any_needed = registry.wants(&photo, stages);
        if !any_needed {
            return ScheduleDecision::RunAnalyzers {
                photo_id: job.photo_id,
                analyzers: Vec::new(),
            };
        }

        let allowed: Vec<&str> = registry
            .plan(&photo, state, stages)
            .iter()
            .map(|a| a.name())
            .collect();

        if allowed.is_empty() {
            return ScheduleDecision::Throttle {
                reason: "resources_unavailable",
                sleep_secs: 15,
            };
        }

        ScheduleDecision::RunAnalyzers {
            photo_id: job.photo_id,
            analyzers: allowed,
        }
    }

    /// get_system_state - Retrieves system state.
    pub fn get_system_state(&self) -> SystemState {
        self.monitor.poll()
    }
}

/// Checks if an analyzer can run given the current system state.
fn can_run(resource: ResourceNeed, state: &SystemState) -> bool {
    match resource {
        ResourceNeed::Gpu => !state.gpu_busy && state.cpu_usage < CPU_THRESHOLD_MED,
        ResourceNeed::CpuHeavy => {
            state.cpu_usage < CPU_THRESHOLD_MED
                && !(state.on_battery && state.battery_percent < BATTERY_MEDIUM)
        }
        ResourceNeed::CpuLight => {
            state.cpu_usage < CPU_THRESHOLD_HIGH
                && !(state.on_battery && state.battery_percent < BATTERY_LOW)
        }
    }
}

// ─── Shared Worker State (backward-compatible) ────────────────────────────

pub struct WorkerState {
    pub paused: AtomicBool,
    pub notify: Notify,
    pub completed: AtomicU64,
    pub failed: AtomicU64,
    pub currently_processing: AtomicBool,
    /// Jobs currently running in parallel; `currently_processing` is just its
    /// derived boolean (`in_flight > 0`) used by the status API and backup swap.
    in_flight: AtomicU64,
    pub paused_stages: RwLock<HashSet<String>>,
    /// Per-analyzer completion counters, keyed by analyzer name.
    analyzer_counters: HashMap<String, Arc<AtomicU64>>,
}

impl WorkerState {
    /// new - Performs new.
    pub fn new(analyzer_names: &[&str]) -> Arc<Self> {
        let analyzer_counters = analyzer_names
            .iter()
            .map(|name| (name.to_string(), Arc::new(AtomicU64::new(0))))
            .collect();

        Arc::new(Self {
            paused: AtomicBool::new(false),
            notify: Notify::new(),
            completed: AtomicU64::new(0),
            failed: AtomicU64::new(0),
            currently_processing: AtomicBool::new(false),
            in_flight: AtomicU64::new(0),
            paused_stages: RwLock::new(HashSet::new()),
            analyzer_counters,
        })
    }

    /// pause_stage - Pause an individual analysis stage.
    pub fn pause_stage(&self, stage: &str) {
        self.paused_stages
            .write()
            .insert(stage.trim().to_lowercase());
    }

    /// resume_stage - Resume an individual analysis stage.
    pub fn resume_stage(&self, stage: &str) {
        self.paused_stages
            .write()
            .remove(&stage.trim().to_lowercase());
    }

    /// is_stage_paused - Checks if an analysis stage is paused.
    pub fn is_stage_paused(&self, stage: &str) -> bool {
        let paused = self.paused_stages.read();
        let s = stage.trim().to_lowercase();
        if paused.contains(&s) {
            return true;
        }
        match s.as_str() {
            "siglip" | "embedding" | "embeddings" => {
                paused.contains("siglip")
                    || paused.contains("embedding")
                    || paused.contains("embeddings")
            }
            "face" | "faces" | "face_detection" | "face_id" => {
                paused.contains("face")
                    || paused.contains("faces")
                    || paused.contains("face_detection")
                    || paused.contains("face_id")
            }
            "vision" | "gemma" | "summary" | "florence2" | "caption" | "captions" => {
                paused.contains("vision")
                    || paused.contains("gemma")
                    || paused.contains("summary")
                    || paused.contains("florence2")
                    || paused.contains("caption")
                    || paused.contains("captions")
            }
            "ocr" | "rapid_ocr" | "ocr_bbox" => {
                paused.contains("ocr")
                    || paused.contains("rapid_ocr")
                    || paused.contains("ocr_bbox")
            }
            "thumbnail" | "thumbnails" => {
                paused.contains("thumbnail") || paused.contains("thumbnails")
            }
            _ => false,
        }
    }

    /// get_paused_stages - Returns active list of paused stages.
    pub fn get_paused_stages(&self) -> Vec<String> {
        self.paused_stages.read().iter().cloned().collect()
    }

    /// increment_counter - Performs increment counter.
    pub fn increment_counter(&self, name: &str) {
        if let Some(counter) = self.analyzer_counters.get(name) {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// get_counter - Retrieves counter.
    pub fn get_counter(&self, name: &str) -> u64 {
        self.analyzer_counters
            .get(name)
            .map(|c| c.load(Ordering::Relaxed))
            .unwrap_or(0)
    }

    /// mark_job_started - Records one more job in flight.
    pub fn mark_job_started(&self) {
        self.in_flight.fetch_add(1, Ordering::Relaxed);
        self.currently_processing.store(true, Ordering::Relaxed);
    }

    /// mark_job_finished - Records one job leaving flight.
    pub fn mark_job_finished(&self) {
        let remaining = self
            .in_flight
            .fetch_sub(1, Ordering::Relaxed)
            .saturating_sub(1);
        if remaining == 0 {
            self.currently_processing.store(false, Ordering::Relaxed);
        }
    }

    /// in_flight - Number of jobs currently running.
    pub fn in_flight(&self) -> u64 {
        self.in_flight.load(Ordering::Relaxed)
    }

    /// reset - Performs reset.
    pub fn reset(&self) {
        self.completed.store(0, Ordering::Relaxed);
        self.failed.store(0, Ordering::Relaxed);
        self.in_flight.store(0, Ordering::Relaxed);
        self.currently_processing.store(false, Ordering::Relaxed);
        for counter in self.analyzer_counters.values() {
            counter.store(0, Ordering::Relaxed);
        }
    }

    /// status_snapshot_with_scheduler - Snapshot with live hardware telemetry.
    pub fn status_snapshot_with_scheduler(&self, scheduler: &JobScheduler) -> WorkerStatusSnapshot {
        let sys = scheduler.get_system_state();
        let is_paused = self.paused.load(Ordering::Relaxed);
        let pause_reason = scheduler.get_pause_reason(is_paused, &sys);
        let paused_stages = self.get_paused_stages();

        let analyzer_counts: HashMap<String, u64> = self
            .analyzer_counters
            .iter()
            .map(|(name, counter)| (name.clone(), counter.load(Ordering::Relaxed)))
            .collect();

        let is_throttled = pause_reason.is_some() && !is_paused;

        let hardware = HardwareMetricsSnapshot {
            cpu_usage: sys.cpu_usage,
            on_battery: sys.on_battery,
            battery_percent: sys.battery_percent,
            cpu_temp_c: sys.cpu_temp_c,
            disk_free_bytes: sys.disk_free_bytes,
            disk_free_gb: sys.disk_free_gb,
            disk_total_bytes: sys.disk_total_bytes,
            disk_total_gb: sys.disk_total_gb,
            gpu_busy: sys.gpu_busy,
            external_disconnected: sys.external_disconnected,
            user_active: sys.user_active,
            is_throttled,
        };

        WorkerStatusSnapshot {
            paused: is_paused,
            is_processing: self.currently_processing.load(Ordering::Relaxed),
            completed: self.completed.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
            analyzer_counts,
            pause_reason,
            paused_stages,
            hardware,
        }
    }

    /// status_snapshot - Performs status snapshot.
    pub fn status_snapshot(&self) -> WorkerStatusSnapshot {
        let analyzer_counts: HashMap<String, u64> = self
            .analyzer_counters
            .iter()
            .map(|(name, counter)| (name.clone(), counter.load(Ordering::Relaxed)))
            .collect();

        let is_paused = self.paused.load(Ordering::Relaxed);
        let pause_reason = if is_paused {
            Some("Paused by user".to_string())
        } else {
            None
        };

        WorkerStatusSnapshot {
            paused: is_paused,
            is_processing: self.currently_processing.load(Ordering::Relaxed),
            completed: self.completed.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
            analyzer_counts,
            pause_reason,
            paused_stages: self.get_paused_stages(),
            hardware: HardwareMetricsSnapshot {
                cpu_usage: 0.0,
                on_battery: false,
                battery_percent: 100,
                cpu_temp_c: 0.0,
                disk_free_bytes: 0,
                disk_free_gb: 0.0,
                disk_total_bytes: 0,
                disk_total_gb: 0.0,
                gpu_busy: false,
                external_disconnected: false,
                user_active: false,
                is_throttled: false,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareMetricsSnapshot {
    pub cpu_usage: f32,
    pub on_battery: bool,
    pub battery_percent: u32,
    pub cpu_temp_c: f32,
    pub disk_free_bytes: u64,
    pub disk_free_gb: f32,
    #[serde(default)]
    pub disk_total_bytes: u64,
    #[serde(default)]
    pub disk_total_gb: f32,
    pub gpu_busy: bool,
    pub external_disconnected: bool,
    pub user_active: bool,
    pub is_throttled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerStatusSnapshot {
    pub paused: bool,
    pub is_processing: bool,
    pub completed: u64,
    pub failed: u64,
    pub analyzer_counts: HashMap<String, u64>,
    pub pause_reason: Option<String>,
    pub paused_stages: Vec<String>,
    pub hardware: HardwareMetricsSnapshot,
}

#[allow(dead_code)]
pub type WorkerStatus = WorkerStatusSnapshot;

// ─── Worker Loop (scheduler-driven) ───────────────────────────────────────

/// spawn_worker_loop - Spawns worker loop worker/task.
/// spawn_worker_loop - Spawns the scheduler-driven worker loop.
///
/// The loop dispatches up to `worker_concurrency()` jobs at once (each as its
/// own tokio task) and only blocks when every slot is busy. All work is under
/// the `tokio` runtime, so analyzers' `spawn_blocking` ONNX inference uses the
/// blocking pool and does not starve the dispatcher.
pub fn spawn_worker_loop(
    worker: Arc<WorkerState>,
    ml_client: MlClient,
    db: DbPool,
    scheduler: Arc<JobScheduler>,
    registry: Arc<AnalyzerRegistry>,
) {
    tokio::spawn(async move {
        info!("[Scheduler] AI Job Scheduler started");

        reset_interrupted_jobs(&db).await;

        let max_concurrency = worker_concurrency();
        info!(
            "[Scheduler] Running up to {} jobs in parallel",
            max_concurrency
        );
        let mut in_flight = tokio::task::JoinSet::new();
        let mut system_state = SystemState::default();
        let mut poll_deadline = tokio::time::Instant::now();

        loop {
            // Reap finished jobs and keep capacity for new dispatches.
            while let Some(finished) = in_flight.try_join_next() {
                if let Err(e) = finished {
                    warn!("[Scheduler] Job task panicked or was cancelled: {}", e);
                    worker.mark_job_finished();
                }
            }
            let capacity = max_concurrency.saturating_sub(in_flight.len());

            // Sleep until the next poll or until woken by an enqueue. Each
            // poll can dispatch up to `capacity` jobs, so a short interval
            // fills every free slot.
            let _ = tokio::time::timeout_at(poll_deadline, worker.notify.notified()).await;
            poll_deadline =
                tokio::time::Instant::now() + Duration::from_secs(JOB_POLL_INTERVAL_SECS);

            // Respect manual pause
            while worker.paused.load(Ordering::Relaxed) {
                sleep(Duration::from_millis(500)).await;
            }

            // Check system-level constraints (sync, cheap)
            if let Some((reason, secs)) = scheduler.check_system(&mut system_state) {
                info!("[Scheduler] Throttling ({}), sleeping {}s", reason, secs);
                sleep(Duration::from_secs(secs)).await;
                continue;
            }

            // Fetch a batch of pending jobs and plan them in order. A single
            // throttled high-priority job must not block runnable jobs behind
            // it (head-of-line blocking).
            let candidates = fetch_pending_jobs(&db, 20).await;
            if candidates.is_empty() {
                poll_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                continue;
            }

            let mut runnable: Vec<(PendingJob, Vec<&'static str>)> = Vec::new();
            let mut unavailable: Option<(&'static str, u64)> = None;
            let mut progressed = false;

            for candidate in candidates {
                if runnable.len() >= capacity {
                    break;
                }
                match JobScheduler::plan_analyzers(&candidate, &system_state, &registry) {
                    ScheduleDecision::RunAnalyzers { analyzers, .. } if !analyzers.is_empty() => {
                        runnable.push((candidate, analyzers));
                    }
                    ScheduleDecision::RunAnalyzers { .. } => {
                        // Empty plan. Distinguish "nothing left to do" (complete
                        // the job — e.g. idempotent ai_caption) from "work
                        // exists but resources are unavailable" (leave pending).
                        if registry
                            .wants(&candidate.photo_record(), pipeline_for(&candidate.job_type))
                        {
                            unavailable = Some(("resources_unavailable", 15));
                        } else if complete_pending_job(&db, candidate.job_id).await {
                            info!(
                                "[Scheduler] Job {} has no outstanding work; marking completed",
                                candidate.job_id
                            );
                            worker.completed.fetch_add(1, Ordering::Relaxed);
                            progressed = true;
                        }
                    }
                    ScheduleDecision::Throttle { reason, sleep_secs } => {
                        unavailable = Some((reason, sleep_secs));
                    }
                }
            }

            if runnable.is_empty() {
                // Only throttle when every candidate in the batch is
                // unrunnable; completing no-work jobs means there may be
                // more work queued beyond this batch.
                if !progressed {
                    if let Some((reason, secs)) = unavailable {
                        info!("[Scheduler] Throttling ({}), sleeping {}s", reason, secs);
                        sleep(Duration::from_secs(secs)).await;
                    }
                }
                continue;
            }

            for (job, analyzers) in runnable {
                // Claim atomically: another worker or loop iteration may have
                // taken the job between the SELECT and now.
                if !claim_pending_job(&db, job.job_id).await {
                    warn!(
                        "[Scheduler] Job {} was claimed before we could start it; skipping",
                        job.job_id
                    );
                    continue;
                }

                worker.mark_job_started();
                let worker = Arc::clone(&worker);
                let ml_client = ml_client.clone();
                let db = db.clone();
                let scheduler = Arc::clone(&scheduler);
                let registry = Arc::clone(&registry);
                in_flight.spawn(async move {
                    process_job(
                        &worker, &ml_client, &db, &scheduler, &registry, job, &analyzers,
                    )
                    .await;
                    worker.mark_job_finished();
                });
            }
        }
    });
}

/// process_job - Runs one claimed job's analyzer pipeline to completion.
#[allow(clippy::too_many_arguments)]
async fn process_job(
    worker: &Arc<WorkerState>,
    ml_client: &MlClient,
    db: &DbPool,
    scheduler: &Arc<JobScheduler>,
    registry: &Arc<AnalyzerRegistry>,
    job: PendingJob,
    analyzers: &[&'static str],
) {
    let photo_id = job.photo_id;

    // Pre-flight check: If the source media file does not exist on disk
    // (e.g. unmounted USB drive or deleted file), fail immediately instead of
    // running 5 heavy analyzers and retrying up to 5 times in an endless loop.
    if !std::path::Path::new(&job.photo_path).exists() {
        warn!(
            "[Scheduler] Media file not found on disk: {}. Marking job {} as failed (no retries).",
            job.photo_path, job.job_id
        );
        let __result = sqlx::query(
            &format!("UPDATE background_jobs SET status = 'failed', last_error = 'File not found on disk', updated_at = {} WHERE id = ?", crate::db::now())
        )
        .bind(job.job_id)
        .execute(db)
        .await;
        worker.failed.fetch_add(1, Ordering::Relaxed);
        return;
    }

    // One downscaled working copy shared by every analyzer for
    // stills; videos extract a crisp 1280px working frame (cleaned up
    // afterwards) and fall back to the 400px thumbnail if needed.
    let mut working_copy: Option<std::path::PathBuf> = None;
    let effective_path = if job.is_video {
        let src = std::path::PathBuf::from(&job.photo_path);
        let tdir = scheduler.thumbnails_dir.clone();
        let pid = job.photo_id;
        let hi_res = if src.exists() {
            tokio::task::spawn_blocking(move || {
                crate::services::video_thumb::generate_video_thumbnail(
                    &src,
                    &tdir,
                    pid,
                    1280,
                    Some("high"),
                )
            })
            .await
            .ok()
            .and_then(|r| r.ok())
        } else {
            None
        };

        if let Some(hi_path) = hi_res {
            let s = hi_path.to_string_lossy().to_string();
            working_copy = Some(hi_path);
            s
        } else {
            match scheduler
                .resolve_media_image_path(job.photo_id, &job.photo_path, true)
                .await
            {
                Some(p) => p,
                None => {
                    warn!(
                        "[Scheduler] Could not resolve or generate frame thumbnail for video job {} (photo_id={}). Marking completed.",
                        job.job_id, job.photo_id
                    );
                    let _ = sqlx::query(&format!(
                        "UPDATE photos SET ocr_attempted_at = {} WHERE id = ?",
                        crate::db::now()
                    ))
                    .bind(job.photo_id)
                    .execute(db)
                    .await;

                    let _ = sqlx::query(
                        &format!("UPDATE background_jobs SET status = 'completed', last_error = 'No video thumbnail available', next_attempt_at = NULL, updated_at = {} WHERE id = ?", crate::db::now())
                    )
                    .bind(job.job_id)
                    .execute(db)
                    .await;
                    worker.completed.fetch_add(1, Ordering::Relaxed);
                    return;
                }
            }
        }
    } else {
        match scheduler
            .create_working_copy(job.photo_id, &job.photo_path)
            .await
        {
            Some(path) => {
                let path_str = path.to_string_lossy().to_string();
                working_copy = Some(path);
                path_str
            }
            None => job.photo_path.clone(),
        }
    };

    info!(
        "[Scheduler] Running [{}] on photo_id={}",
        analyzers.join(", "),
        photo_id
    );

    let (stage_names, results) = run_analyzers(
        ml_client,
        db,
        worker,
        registry,
        &job,
        analyzers,
        &effective_path,
    )
    .await;

    if let Some(path) = working_copy.take() {
        let _ = tokio::fs::remove_file(&path).await;
    }

    if job.is_video
        && stage_names
            .iter()
            .zip(results.iter())
            .any(|(name, ok)| name == "face" && *ok)
    {
        let _ = sqlx::query("UPDATE photos SET video_faces_scanned = 1 WHERE id = ?")
            .bind(job.photo_id)
            .execute(db)
            .await;
    }

    update_job_status(db, job.job_id, &stage_names, &results).await;

    let outcome = if results.iter().all(|s| *s) {
        "completed"
    } else {
        "failed"
    };
    crate::services::event_bus::publish_job_completed(&job.job_type, Some(job.photo_id), outcome);

    if results.iter().all(|s| *s) {
        worker.completed.fetch_add(1, Ordering::Relaxed);
    } else {
        worker.failed.fetch_add(1, Ordering::Relaxed);
    }
}

// ─── Analyzer Execution ───────────────────────────────────────────────────

pub(crate) struct PendingJob {
    job_id: i64,
    photo_id: i64,
    job_type: String,
    photo_path: String,
    is_video: bool,
    has_embedding: bool,
    has_faces: bool,
    has_summary: bool,
    has_ocr: bool,
    ocr_attempted: bool,
}

impl PendingJob {
    /// Snapshot of the photo columns the analyzer gates read.
    fn photo_record(&self) -> PhotoRecord {
        PhotoRecord {
            id: self.photo_id,
            path: self.photo_path.clone(),
            is_video: self.is_video,
            has_embedding: self.has_embedding,
            has_faces: self.has_faces,
            has_summary: self.has_summary,
            has_ocr: self.has_ocr,
            ocr_attempted: self.ocr_attempted,
        }
    }
}

/// reset_interrupted_jobs - Updates reset interrupted jobs.
async fn reset_interrupted_jobs(db: &DbPool) {
    let _ = sqlx::query(
        "UPDATE background_jobs SET status = 'pending', current_stage = NULL, stage_progress = NULL, last_error = 'Interrupted by restart' WHERE status = 'processing'"
    )
    .execute(db)
    .await;
    info!("[Scheduler] Reset interrupted jobs to pending.");
}

/// Fetches up to `limit` pending jobs in scheduling order.
///
/// The worker plans several candidates per poll so that one job whose analyzers
/// are throttled cannot block runnable jobs behind it (head-of-line blocking).
async fn fetch_pending_jobs(db: &DbPool, limit: i64) -> Vec<PendingJob> {
    let rows = sqlx::query(&format!(
        r#"
        SELECT
            j.id AS job_id,
            j.photo_id,
            j.job_type,
            j.attempt_count,
            p.path AS photo_path,
            CASE
                WHEN p.file_type = 'video' OR p.mime_type {like} 'video/%'
                     OR p.path {like} '%.mp4' OR p.path {like} '%.mov' OR p.path {like} '%.mkv'
                     OR p.path {like} '%.webm' OR p.path {like} '%.m4v' OR p.path {like} '%.avi'
                     OR p.path {like} '%.3gp' THEN 1
                ELSE 0
            END AS is_video,
            CASE WHEN p.embedding_blob IS NOT NULL THEN 1 ELSE 0 END AS has_embedding,
            CASE WHEN EXISTS (SELECT 1 FROM faces WHERE photo_id = p.id) THEN 1 ELSE 0 END AS has_faces,
            CASE WHEN p.ai_summary IS NOT NULL AND p.ai_summary != '' THEN 1 ELSE 0 END AS has_summary,
            CASE WHEN p.ocr_text IS NOT NULL AND p.ocr_text != '' THEN 1 ELSE 0 END AS has_ocr,
            CASE WHEN p.ocr_attempted_at IS NOT NULL THEN 1 ELSE 0 END AS ocr_attempted
        FROM background_jobs j
        JOIN photos p ON p.id = j.photo_id
        WHERE j.status = 'pending'
          AND j.job_type IN ('sequential_analysis', 'ai_caption')
          -- Backoff gate: retries park in next_attempt_at (created_at is
          -- immutable); without this they'd re-run immediately and burn attempts.
          AND COALESCE(j.next_attempt_at, j.created_at) <= {}
        ORDER BY COALESCE(j.priority, 0) DESC, COALESCE(j.next_attempt_at, j.created_at) ASC
        LIMIT ?
        "#,
        crate::db::now(),
        like = crate::db::like()
    ))
    .bind(limit)
    .fetch_all(db)
    .await
    .unwrap_or_default();

    rows.into_iter()
        .map(|row| PendingJob {
            job_id: row.get("job_id"),
            photo_id: row.get("photo_id"),
            job_type: row.get("job_type"),
            photo_path: row.get("photo_path"),
            is_video: row.get::<i64, _>("is_video") == 1,
            has_embedding: row.get::<i64, _>("has_embedding") == 1,
            has_faces: row.get::<i64, _>("has_faces") == 1,
            has_summary: row.get::<i64, _>("has_summary") == 1,
            has_ocr: row.get::<i64, _>("has_ocr") == 1,
            ocr_attempted: row.get::<i64, _>("ocr_attempted") == 1,
        })
        .collect()
}

/// fetch_pending_job - Retrieves the next pending job (first candidate).
///
/// Kept as a thin wrapper so existing callers/tests keep working; the worker
/// loop itself uses `fetch_pending_jobs`.
#[allow(dead_code)]
async fn fetch_pending_job(db: &DbPool) -> Option<PendingJob> {
    fetch_pending_jobs(db, 1).await.into_iter().next()
}

/// Atomically completes a still-pending job that has no outstanding work.
/// Returns `false` when another worker already claimed it (or the write failed).
async fn complete_pending_job(db: &DbPool, job_id: i64) -> bool {
    match sqlx::query(
        &format!("UPDATE background_jobs SET status = 'completed', current_stage = NULL, stage_progress = NULL, next_attempt_at = NULL, updated_at = {} WHERE id = ? AND status = 'pending'", crate::db::now())
    )
    .bind(job_id)
    .execute(db)
    .await
    {
        Ok(result) => result.rows_affected() == 1,
        Err(e) => {
            warn!("[Scheduler] Failed to complete no-work job {}: {}", job_id, e);
            false
        }
    }
}

/// Atomically claims a pending job. Returns `false` when the job is no longer
/// pending (another worker claimed it, or it was cancelled/completed).
async fn claim_pending_job(db: &DbPool, job_id: i64) -> bool {
    match sqlx::query(
        &format!("UPDATE background_jobs SET status = 'processing', attempt_count = attempt_count + 1, updated_at = {} WHERE id = ? AND status = 'pending'", crate::db::now())
    )
    .bind(job_id)
    .execute(db)
    .await
    {
        Ok(result) => result.rows_affected() == 1,
        Err(e) => {
            warn!("[Scheduler] Failed to claim job {}: {}", job_id, e);
            false
        }
    }
}

/// Run only the allowed analyzers. Each runs independently via the trait.
async fn run_analyzers(
    ml_client: &MlClient,
    db: &DbPool,
    worker: &Arc<WorkerState>,
    registry: &AnalyzerRegistry,
    job: &PendingJob,
    allowed: &[&str],
    effective_media_path: &str,
) -> (Vec<String>, Vec<bool>) {
    let mut photo = job.photo_record();

    let mut stage_names = Vec::with_capacity(allowed.len());
    let mut results = Vec::with_capacity(allowed.len());

    for &stage_name in allowed {
        if worker.is_stage_paused(stage_name) {
            info!(
                "[Scheduler] Skipping stage '{}' on photo {} (stage paused)",
                stage_name, job.photo_id
            );
            continue;
        }

        // Find the analyzer by name in the registry
        let analyzer = registry.analyzers.iter().find(|a| a.name() == stage_name);
        let will_run = matches!(analyzer, Some(a) if a.should_run(&photo));

        // `current_stage` is progress telemetry for the activity UI. A stage that
        // gates itself out executes nothing, so recording it would cost a commit
        // per skipped analyzer without telling the user anything true.
        if will_run {
            update_stage(db, job.job_id, stage_name).await;
        }

        let ok = match analyzer {
            Some(a) if will_run => {
                a.execute(ml_client, db, worker, job.photo_id, effective_media_path)
                    .await
            }
            Some(_) => true, // should_run returned false, skip (success)
            None => {
                // A typo in a pipeline constant used to disable the stage
                // silently; surface it and fail the job so it can be retried
                // once the pipeline is fixed.
                warn!(
                    "[Scheduler] Unknown analyzer stage '{}' for job {} (photo_id={})",
                    stage_name, job.job_id, job.photo_id
                );
                false
            }
        };

        // `should_run` gates are evaluated against a snapshot taken before the
        // job started. Vision (priority 100) may have just written `ai_summary`,
        // in which case Florence-2 (90) would still see `has_summary == false`
        // and re-caption the photo only for its COALESCE write to be discarded.
        // Refresh the one flag that later analyzers gate on.
        if ok && stage_name == "vision" && !photo.has_summary {
            photo.has_summary = sqlx::query_scalar::<_, i64>(
                "SELECT CASE WHEN ai_summary IS NOT NULL AND ai_summary != '' THEN 1 ELSE 0 END \
                 FROM photos WHERE id = ?",
            )
            .bind(job.photo_id)
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .map(|v| v == 1)
            .unwrap_or(false);
        }

        stage_names.push(stage_name.to_string());
        results.push(ok);
    }

    (stage_names, results)
}

/// update_stage - Updates the current stage of a specific job.
async fn update_stage(db: &DbPool, job_id: i64, stage: &str) {
    let _ = sqlx::query(
        &format!("UPDATE background_jobs SET current_stage = ?, updated_at = {} WHERE id = ? AND status = 'processing'", crate::db::now())
    )
    .bind(stage)
    .bind(job_id)
    .execute(db)
    .await;
}

/// update_job_status - Updates update job status.
async fn update_job_status(
    db: &DbPool,
    job_id: i64,
    stage_names: &[String],
    stage_results: &[bool],
) {
    let all_ok = stage_results.iter().all(|s| *s);

    if all_ok {
        let _ = sqlx::query(
            &format!("UPDATE background_jobs SET status = 'completed', current_stage = NULL, stage_progress = NULL, next_attempt_at = NULL, updated_at = {} WHERE id = ?", crate::db::now())
        )
        .bind(job_id)
        .execute(db)
        .await;
    } else {
        // Check attempt count for retry logic
        let attempt: i64 =
            sqlx::query_scalar("SELECT attempt_count FROM background_jobs WHERE id = ?")
                .bind(job_id)
                .fetch_one(db)
                .await
                .unwrap_or(0);

        if attempt >= MAX_RETRIES as i64 {
            let failed_stages: Vec<&str> = stage_results
                .iter()
                .zip(stage_names.iter())
                .filter(|(ok, _)| !**ok)
                .map(|(_, name)| name.as_str())
                .collect();
            let err_msg = format!("Failed: {}", failed_stages.join(", "));
            let _ = sqlx::query(
                &format!("UPDATE background_jobs SET status = 'failed', last_error = ?, next_attempt_at = NULL, updated_at = {} WHERE id = ?", crate::db::now())
            )
            .bind(&err_msg)
            .bind(job_id)
            .execute(db)
            .await;
        } else {
            let delay = std::cmp::min(
                BASE_RETRY_DELAY_SECS * 2u64.pow(attempt as u32),
                MAX_RETRY_DELAY_SECS,
            );
            // Park the retry in `next_attempt_at`; `created_at` stays immutable.
            let _ = sqlx::query(
                &format!(
                    "UPDATE background_jobs SET status = 'pending', last_error = 'Partial failure', current_stage = NULL, stage_progress = NULL, next_attempt_at = {}, updated_at = {} WHERE id = ?",
                    crate::db::Dialect::current().now_plus_param(),
                    crate::db::now()
                )
            )
            .bind(crate::db::seconds_modifier(delay as i64))
            .bind(job_id)
            .execute(db)
            .await;
            info!(
                "[Scheduler] Job {} retry in {}s (attempt {}/{})",
                job_id, delay, attempt, MAX_RETRIES
            );
        }
    }
}

// ─── Public API ───────────────────────────────────────────────────────────

/// Enqueue a photo for background processing. Called from upload/import routes.
pub async fn enqueue_photo(db: &DbPool, photo_id: i64) {
    let exists: bool = sqlx::query_scalar(
        "SELECT COUNT(*) > 0 FROM background_jobs WHERE photo_id = ? AND job_type = 'sequential_analysis' AND status IN ('pending', 'processing')"
    )
    .bind(photo_id)
    .fetch_one(db)
    .await
    .unwrap_or(false);

    if exists {
        return;
    }

    let _ = sqlx::query(
        "INSERT INTO background_jobs (photo_id, job_type, status) VALUES (?, 'sequential_analysis', 'pending')"
    )
    .bind(photo_id)
    .execute(db)
    .await;
}

/// Enqueue a sequential_analysis job for every photo that has n't had OCR attempted yet.
/// Safe to call even before the OCR models are downloaded.
pub async fn enqueue_missing_ocr_jobs(db: &DbPool) {
    let missing: Vec<i64> = sqlx::query_scalar::<_, i64>(
        r#"
        SELECT p.id
        FROM photos p
        LEFT JOIN background_jobs j
            ON j.photo_id = p.id
            AND j.job_type = 'sequential_analysis'
            AND j.status IN ('pending', 'processing')
        WHERE p.is_trash = 0
          AND p.is_locked = 0
          AND p.ocr_attempted_at IS NULL
          AND p.ocr_text IS NULL
          AND j.id IS NULL
        ORDER BY p.date_taken ASC
        LIMIT 500
        "#,
    )
    .fetch_all(db)
    .await
    .unwrap_or_default();

    let count = missing.len();
    for id in missing {
        let _ = sqlx::query(
            "INSERT INTO background_jobs (photo_id, job_type, status) VALUES (?, 'sequential_analysis', 'pending')"
        )
        .bind(id)
        .execute(db)
        .await;
    }

    if count > 0 {
        info!(
            "[Scheduler] Enqueued {} photos for OCR after rapid_ocr download",
            count
        );
    }
}

/// Enqueue on-demand AI captioning (`ai_caption` jobs) for the given photos.
///
/// Already-captioned photos and photos with a caption job still in flight are
/// skipped, so the Utilities tool is safe to re-run.
pub async fn enqueue_ai_caption_jobs(db: &DbPool, photo_ids: &[i64]) -> u64 {
    let mut enqueued = 0u64;
    for &photo_id in photo_ids {
        let inserted = sqlx::query(
            r#"
            INSERT INTO background_jobs (photo_id, job_type, title, status, priority)
            SELECT ?, 'ai_caption', 'AI Caption & Tags', 'pending', 100
            WHERE NOT EXISTS (
                SELECT 1 FROM background_jobs
                WHERE photo_id = ? AND job_type = 'ai_caption'
                  AND status IN ('pending', 'processing')
            )
              AND EXISTS (
                SELECT 1 FROM photos
                WHERE id = ? AND (ai_summary IS NULL OR ai_summary = '')
            )
            "#,
        )
        .bind(photo_id)
        .bind(photo_id)
        .bind(photo_id)
        .execute(db)
        .await
        .map(|r| r.rows_affected())
        .unwrap_or(0);
        enqueued += inserted;
    }

    if enqueued > 0 {
        info!(
            "[Scheduler] Enqueued {} photo(s) for on-demand AI captioning",
            enqueued
        );
    }
    enqueued
}

/// Boost background job priority for all photos in an album.
pub async fn prioritize_album(db: &DbPool, album_id: i64) -> Result<u64, sqlx::Error> {
    let rows = sqlx::query(&format!(
        r#"
        UPDATE background_jobs
        SET priority = COALESCE(priority, 0) + 100, updated_at = {}
        WHERE photo_id IN (
            SELECT photo_id FROM photo_albums WHERE album_id = ?
        ) AND status IN ('pending', 'processing')
        "#,
        crate::db::now()
    ))
    .bind(album_id)
    .execute(db)
    .await?
    .rows_affected();

    info!(
        "[Scheduler] Boosted priority (+100) for {} jobs in album {}",
        rows, album_id
    );
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_prioritize_album_boosts_only_pending_jobs() {
        use crate::db::init_db;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo_id = insert_test_photo(&pool).await;
        let album_id: i64 = sqlx::query_scalar(
            "INSERT INTO albums (name, type) VALUES ('priority test', 'manual') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO photo_albums (photo_id, album_id) VALUES (?, ?)")
            .bind(photo_id)
            .bind(album_id)
            .execute(&pool)
            .await
            .unwrap();
        let pending: i64 = sqlx::query_scalar(
            "INSERT INTO background_jobs (photo_id, job_type, status, priority) \
             VALUES (?, 'sequential_analysis', 'pending', 0) RETURNING id",
        )
        .bind(photo_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let completed: i64 = sqlx::query_scalar(
            "INSERT INTO background_jobs (photo_id, job_type, status, priority) \
             VALUES (?, 'sequential_analysis', 'completed', 0) RETURNING id",
        )
        .bind(photo_id)
        .fetch_one(&pool)
        .await
        .unwrap();

        let affected = prioritize_album(&pool, album_id).await.unwrap();
        assert_eq!(affected, 1, "only the pending job is boosted");

        let pending_priority: i64 =
            sqlx::query_scalar("SELECT priority FROM background_jobs WHERE id = ?")
                .bind(pending)
                .fetch_one(&pool)
                .await
                .unwrap();
        let completed_priority: i64 =
            sqlx::query_scalar("SELECT priority FROM background_jobs WHERE id = ?")
                .bind(completed)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(pending_priority, 100);
        assert_eq!(completed_priority, 0);
    }

    #[test]
    fn test_in_flight_tracks_parallel_jobs() {
        let worker = WorkerState::new(&["siglip"]);
        assert_eq!(worker.in_flight(), 0);
        assert!(!worker.currently_processing.load(Ordering::Relaxed));

        worker.mark_job_started();
        worker.mark_job_started();
        assert_eq!(worker.in_flight(), 2);
        assert!(worker.currently_processing.load(Ordering::Relaxed));

        // The flag only clears when the last job leaves flight.
        worker.mark_job_finished();
        assert_eq!(worker.in_flight(), 1);
        assert!(worker.currently_processing.load(Ordering::Relaxed));

        worker.mark_job_finished();
        assert_eq!(worker.in_flight(), 0);
        assert!(!worker.currently_processing.load(Ordering::Relaxed));
    }

    #[test]
    fn test_worker_concurrency_is_clamped() {
        // Default (unset) is a small parallel count, never zero.
        let value = worker_concurrency();
        assert!((1..=8).contains(&value));
    }

    #[test]
    fn test_system_monitor_cpu_and_metrics() {
        let monitor = SystemMonitor::new(std::path::PathBuf::from("/tmp"));
        std::thread::sleep(std::time::Duration::from_millis(300));
        let state = monitor.poll();
        println!("[test] Detected CPU usage: {:.2}%", state.cpu_usage);
        println!("[test] Detected CPU temp: {:.1}°C", state.cpu_temp_c);
        println!("[test] Detected Disk free: {:.1} GB", state.disk_free_gb);
        println!("[test] Detected Disk total: {:.1} GB", state.disk_total_gb);
        // CPU usage should be a realistic percentage [0.0, 100.0]
        assert!(state.cpu_usage >= 0.0 && state.cpu_usage <= 100.0);
        assert!(state.disk_total_gb >= 0.0);
    }

    #[tokio::test]
    async fn test_fetch_pending_job_gates_delayed_retries() {
        use crate::db::init_db;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo_result = sqlx::query(
            "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio) \
             VALUES (?, 'test.jpg', '/tmp/prism-worker-backoff-test.jpg', 100, 100, 1.0)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .execute(&pool)
        .await
        .unwrap();
        let photo_id = crate::db::last_insert_id(&photo_result);

        // A fresh pending job must be fetched.
        let fresh_result = sqlx::query(
            "INSERT INTO background_jobs (photo_id, job_type, status) \
             VALUES (?, 'sequential_analysis', 'pending')",
        )
        .bind(photo_id)
        .execute(&pool)
        .await
        .unwrap();
        let fresh_id = crate::db::last_insert_id(&fresh_result);
        let job = fetch_pending_job(&pool)
            .await
            .expect("fresh job should be fetched");
        assert_eq!(job.job_id, fresh_id);

        // A retry parked in the future with higher priority must stay invisible
        // until its backoff elapses, even when it is the only candidate left.
        // Backoff lives in `next_attempt_at`; `created_at` is immutable.
        sqlx::query(&format!(
            "INSERT INTO background_jobs (photo_id, job_type, status, priority, next_attempt_at) \
             VALUES (?, 'sequential_analysis', 'pending', 100, {})",
            crate::db::Dialect::current().now_plus_seconds(600)
        ))
        .bind(photo_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("UPDATE background_jobs SET status = 'completed' WHERE id = ?")
            .bind(fresh_id)
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            fetch_pending_job(&pool).await.is_none(),
            "delayed retry must not be picked before its backoff elapses"
        );
        assert!(
            fetch_pending_jobs(&pool, 20).await.is_empty(),
            "delayed retry must not appear in a candidate batch either"
        );
    }

    #[tokio::test]
    async fn test_atomic_claim_succeeds_only_once() {
        use crate::db::init_db;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo_id = insert_test_photo(&pool).await;

        let job_id_result = sqlx::query(
            "INSERT INTO background_jobs (photo_id, job_type, status) \
             VALUES (?, 'sequential_analysis', 'pending')",
        )
        .bind(photo_id)
        .execute(&pool)
        .await
        .unwrap();
        let job_id = crate::db::last_insert_id(&job_id_result);

        assert!(
            claim_pending_job(&pool, job_id).await,
            "first claim must win"
        );
        assert!(
            !claim_pending_job(&pool, job_id).await,
            "second claim must lose the race"
        );

        let (status, attempts): (String, i64) =
            sqlx::query_as("SELECT status, attempt_count FROM background_jobs WHERE id = ?")
                .bind(job_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(status, "processing");
        assert_eq!(attempts, 1, "a losing claim must not bump attempt_count");
    }

    #[tokio::test]
    async fn test_update_job_status_backoff_preserves_created_at() {
        use crate::db::init_db;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo_id = insert_test_photo(&pool).await;

        let job_id_result = sqlx::query(
            "INSERT INTO background_jobs (photo_id, job_type, status) \
             VALUES (?, 'sequential_analysis', 'pending')",
        )
        .bind(photo_id)
        .execute(&pool)
        .await
        .unwrap();
        let job_id = crate::db::last_insert_id(&job_id_result);
        assert!(claim_pending_job(&pool, job_id).await);

        let created_before: String =
            sqlx::query_scalar("SELECT created_at FROM background_jobs WHERE id = ?")
                .bind(job_id)
                .fetch_one(&pool)
                .await
                .unwrap();

        update_job_status(&pool, job_id, &["siglip".to_string()], &[false]).await;

        let (status, next, created_after): (String, Option<String>, String) = sqlx::query_as(
            "SELECT status, next_attempt_at, created_at FROM background_jobs WHERE id = ?",
        )
        .bind(job_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(status, "pending");
        assert_eq!(
            created_after, created_before,
            "created_at must stay immutable"
        );
        assert!(next.is_some(), "retry must be parked in next_attempt_at");

        // While parked the job is invisible; once the timestamp passes it is
        // fetchable again.
        assert!(fetch_pending_job(&pool).await.is_none());
        sqlx::query(&format!(
            "UPDATE background_jobs SET next_attempt_at = {} WHERE id = ?",
            crate::db::Dialect::current().now_plus_seconds(-1)
        ))
        .bind(job_id)
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            fetch_pending_job(&pool).await.map(|j| j.job_id),
            Some(job_id)
        );

        // Completion clears the backoff marker.
        update_job_status(&pool, job_id, &[], &[]).await;
        let next_after: Option<String> =
            sqlx::query_scalar("SELECT next_attempt_at FROM background_jobs WHERE id = ?")
                .bind(job_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(next_after.is_none());
    }

    #[tokio::test]
    async fn test_update_stage_keys_on_job_id_not_photo_id() {
        use crate::db::init_db;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo_id = insert_test_photo(&pool).await;

        let mut job_ids = Vec::new();
        for _ in 0..2 {
            let id_result = sqlx::query(
                "INSERT INTO background_jobs (photo_id, job_type, status) \
                 VALUES (?, 'sequential_analysis', 'processing')",
            )
            .bind(photo_id)
            .execute(&pool)
            .await
            .unwrap();
            let id = crate::db::last_insert_id(&id_result);
            job_ids.push(id);
        }

        update_stage(&pool, job_ids[0], "siglip").await;

        let first: Option<String> =
            sqlx::query_scalar("SELECT current_stage FROM background_jobs WHERE id = ?")
                .bind(job_ids[0])
                .fetch_one(&pool)
                .await
                .unwrap();
        let second: Option<String> =
            sqlx::query_scalar("SELECT current_stage FROM background_jobs WHERE id = ?")
                .bind(job_ids[1])
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(first.as_deref(), Some("siglip"));
        assert_eq!(
            second, None,
            "sibling job for the same photo must be untouched"
        );
    }

    #[tokio::test]
    async fn test_manual_retry_clears_next_attempt_at() {
        use crate::db::init_db;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo_id = insert_test_photo(&pool).await;

        let job_id_result = sqlx::query(&format!(
            "INSERT INTO background_jobs (photo_id, job_type, status, attempt_count, next_attempt_at) \
             VALUES (?, 'sequential_analysis', 'failed', 5, {})",
            crate::db::Dialect::current().now_plus_seconds(600)),
        )
        .bind(photo_id)
        .execute(&pool)
        .await
        .unwrap();
        let job_id = crate::db::last_insert_id(&job_id_result);

        // Mirrors `routes/jobs.rs::retry_job` (which cannot know about the new
        // column); the DB trigger must clear the parked backoff.
        sqlx::query(
            &format!("UPDATE background_jobs SET status = 'pending', attempt_count = 0, last_error = NULL, updated_at = {} WHERE id = ?", crate::db::now()),
        )
        .bind(job_id)
        .execute(&pool)
        .await
        .unwrap();

        let next: Option<String> =
            sqlx::query_scalar("SELECT next_attempt_at FROM background_jobs WHERE id = ?")
                .bind(job_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(next.is_none(), "manual retry must un-park the job");
        assert_eq!(
            fetch_pending_job(&pool).await.map(|j| j.job_id),
            Some(job_id),
            "manually retried job must be runnable immediately"
        );
    }

    #[tokio::test]
    async fn test_unknown_stage_fails_instead_of_silently_succeeding() {
        use crate::db::init_db;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let registry = AnalyzerRegistry::new();
        let worker = WorkerState::new(&registry.names());
        let ml_client = MlClient::new(crate::services::llm_client::LlmClient::new(
            crate::services::llm_server::LlmServer::new(std::env::temp_dir(), "cpu".to_string()),
        ));

        let job = PendingJob {
            job_id: 1,
            photo_id: 1,
            job_type: "sequential_analysis".to_string(),
            photo_path: "/tmp/does-not-matter.jpg".to_string(),
            is_video: false,
            has_embedding: false,
            has_faces: false,
            has_summary: false,
            has_ocr: false,
            ocr_attempted: false,
        };

        let (stages, results) = run_analyzers(
            &ml_client,
            &pool,
            &worker,
            &registry,
            &job,
            &["not_a_real_stage"],
            &job.photo_path,
        )
        .await;

        assert_eq!(stages, vec!["not_a_real_stage".to_string()]);
        assert_eq!(results, vec![false]);
    }

    #[tokio::test]
    async fn test_plan_distinguishes_no_work_from_unavailable_resources() {
        let registry = AnalyzerRegistry::new();

        let mut job = PendingJob {
            job_id: 1,
            photo_id: 1,
            job_type: AI_CAPTION_JOB.to_string(),
            photo_path: "/tmp/does-not-matter.jpg".to_string(),
            is_video: false,
            has_embedding: false,
            has_faces: false,
            has_summary: true,
            has_ocr: false,
            ocr_attempted: false,
        };

        // Nothing left to caption: empty plan (job should be completed).
        match JobScheduler::plan_analyzers(&job, &SystemState::default(), &registry) {
            ScheduleDecision::RunAnalyzers { analyzers, .. } => assert!(analyzers.is_empty()),
            other => panic!("expected an empty RunAnalyzers, got {:?}", other),
        }
        assert!(!registry.wants(&job.photo_record(), pipeline_for(&job.job_type)));

        // Work exists (no summary) but the GPU is busy: throttle, not "no work".
        job.has_summary = false;
        let busy = SystemState {
            gpu_busy: true,
            cpu_usage: 0.0,
            ..SystemState::default()
        };
        assert!(registry.wants(&job.photo_record(), pipeline_for(&job.job_type)));
        assert!(matches!(
            JobScheduler::plan_analyzers(&job, &busy, &registry),
            ScheduleDecision::Throttle { .. }
        ));
    }

    #[tokio::test]
    async fn test_sequential_job_skips_caption_stages() {
        use crate::db::init_db;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo_id = insert_test_photo(&pool).await;

        enqueue_photo(&pool, photo_id).await;
        let job = fetch_pending_job(&pool)
            .await
            .expect("job should be fetched");
        assert_eq!(job.job_type, "sequential_analysis");

        let registry = AnalyzerRegistry::new();
        match JobScheduler::plan_analyzers(&job, &SystemState::default(), &registry) {
            ScheduleDecision::RunAnalyzers { analyzers, .. } => {
                assert!(analyzers.contains(&"siglip"));
                assert!(analyzers.contains(&"face"));
                assert!(analyzers.contains(&"ocr_bbox"));
                assert!(
                    !analyzers.contains(&"vision") && !analyzers.contains(&"florence2"),
                    "caption stages must not run as part of the default pipeline, got {:?}",
                    analyzers
                );
            }
            other => panic!("expected RunAnalyzers, got {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_ai_caption_job_runs_only_caption_stages() {
        use crate::db::init_db;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo_id = insert_test_photo(&pool).await;

        assert_eq!(enqueue_ai_caption_jobs(&pool, &[photo_id]).await, 1);
        // Re-running the tool must not stack duplicate jobs for the same photo.
        assert_eq!(enqueue_ai_caption_jobs(&pool, &[photo_id]).await, 0);

        let job = fetch_pending_job(&pool)
            .await
            .expect("caption job should be fetched");
        assert_eq!(job.job_type, "ai_caption");

        let registry = AnalyzerRegistry::new();
        match JobScheduler::plan_analyzers(&job, &SystemState::default(), &registry) {
            ScheduleDecision::RunAnalyzers { analyzers, .. } => {
                assert!(analyzers.contains(&"vision"));
                assert!(
                    !analyzers.contains(&"siglip")
                        && !analyzers.contains(&"face")
                        && !analyzers.contains(&"ocr_bbox"),
                    "caption job must not rerun the default pipeline, got {:?}",
                    analyzers
                );
            }
            other => panic!("expected RunAnalyzers, got {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_captioned_photo_is_not_requeued_for_captioning() {
        use crate::db::init_db;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo_id = insert_test_photo(&pool).await;
        sqlx::query("UPDATE photos SET ai_summary = 'A dog on a beach' WHERE id = ?")
            .bind(photo_id)
            .execute(&pool)
            .await
            .unwrap();

        assert_eq!(enqueue_ai_caption_jobs(&pool, &[photo_id]).await, 0);
    }

    async fn insert_test_photo(db: &DbPool) -> i64 {
        let insert_result = sqlx::query(
            "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio) \
             VALUES (?, 'test.jpg', '/tmp/prism-worker-caption-test.jpg', 100, 100, 1.0)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .execute(db)
        .await
        .unwrap();
        crate::db::last_insert_id(&insert_result)
    }

    #[tokio::test]
    async fn test_resolve_media_image_path_still_photo() {
        let temp_dir = tempfile::tempdir().unwrap();
        let scheduler =
            JobScheduler::new(temp_dir.path().to_path_buf(), temp_dir.path().to_path_buf());
        let res = scheduler
            .resolve_media_image_path(100, "/tmp/test.jpg", false)
            .await;
        assert_eq!(res, Some("/tmp/test.jpg".to_string()));
    }

    #[tokio::test]
    async fn test_resolve_media_image_path_video_with_existing_thumb() {
        let temp_dir = tempfile::tempdir().unwrap();
        let thumb_path = temp_dir.path().join("200_thumb.jpg");
        std::fs::write(&thumb_path, b"fake jpeg bytes").unwrap();

        let scheduler =
            JobScheduler::new(temp_dir.path().to_path_buf(), temp_dir.path().to_path_buf());
        let res = scheduler
            .resolve_media_image_path(200, "/path/to/video.mp4", true)
            .await;
        assert_eq!(res, Some(thumb_path.to_string_lossy().to_string()));
    }

    #[tokio::test]
    async fn test_resolve_media_image_path_video_missing_source() {
        let temp_dir = tempfile::tempdir().unwrap();
        let scheduler =
            JobScheduler::new(temp_dir.path().to_path_buf(), temp_dir.path().to_path_buf());
        let res = scheduler
            .resolve_media_image_path(300, "/nonexistent/video.mp4", true)
            .await;
        assert!(res.is_none());
    }
}
