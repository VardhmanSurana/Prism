//! Helper for constructing ONNX Runtime sessions with CUDA GPU acceleration,
//! automatic CPU fallback, intra-op thread throttling, and GPU-load routing.

use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use std::path::Path;
use std::sync::OnceLock;
use tracing::info;

static ORT_ENV: OnceLock<Environment> = OnceLock::new();

/// Return the process-wide ONNX Runtime environment, initializing it once on first use.
pub fn ort_env() -> Result<&'static Environment, ort::Error> {
    if let Some(env) = ORT_ENV.get() {
        return Ok(env);
    }
    let env = ort::init().with_name("prism").build()?;
    Ok(ORT_ENV.get_or_init(|| env))
}

/// Calculate the optimal number of intra-op worker threads to prevent 100% CPU starvation.
/// Caps at half the logical cores (between 1 and 4 threads).
pub fn optimal_cpu_threads() -> usize {
    let cpus = num_cpus::get();
    (cpus / 2).clamp(1, 4)
}

/// Build a dedicated CPU session with thread throttling and memory arena optimization.
pub fn build_cpu_session(path: impl AsRef<Path>, tag: &str) -> Result<Session, ort::Error> {
    let path_ref = path.as_ref();
    let threads = optimal_cpu_threads();
    info!("[{}] loaded on CPU with {} worker threads", tag, threads);
    Session::builder(ort_env()?)?
        .with_intra_threads(threads)?
        .with_inter_threads(1)?
        .with_memory_pattern(false)?
        .with_optimization_level(GraphOptimizationLevel::Level3)?
        .commit_from_file(path_ref)
}

static CUDA_USABLE: OnceLock<bool> = OnceLock::new();

/// Check if a healthy NVIDIA CUDA GPU is available on the system.
/// If nvidia-smi failed, no dedicated VRAM is detected, or GPU_MODE=cpu,
/// CUDA provider initialization is skipped to prevent driver SIGABRT crashes.
pub fn is_cuda_usable() -> bool {
    *CUDA_USABLE.get_or_init(|| {
        let requested = std::env::var("GPU_MODE").unwrap_or_else(|_| "auto".to_string());
        let profile = crate::services::hardware::detect("cuda");
        let gpu_present = profile.vram_mb > 0;
        let libs_ok = crate::services::hardware::cuda_libs_available(true);
        let mode = crate::services::hardware::resolve_mode(&requested, gpu_present && libs_ok);

        if mode == "cuda" {
            info!(
                "[Hardware] Verified CUDA GPU: {} ({} MB VRAM)",
                profile.gpu_name, profile.vram_mb
            );
            return true;
        }
        if gpu_present && !libs_ok {
            info!(
                "[Hardware] CUDA GPU present but cuDNN/cuBLAS are not loadable; using CPU \
                 (install cuDNN to enable ONNX GPU execution)"
            );
        }

        info!(
            "[Hardware] Running on CPU SIMD Level-3 optimization (Thread-capped & Memory-managed)"
        );
        false
    })
}

/// Build a CUDA-only session for GPU-exclusive workloads (e.g. Real-ESRGAN upscale).
/// Never falls back to CPU — errors if the GPU is unusable.
pub fn build_gpu_session(path: impl AsRef<Path>, tag: &str) -> Result<Session, String> {
    let path_ref = path.as_ref();
    if !is_cuda_usable() {
        return Err(format!(
            "[{}] requires a CUDA GPU (set GPU_MODE=cuda); CPU fallback is disabled for this workload",
            tag
        ));
    }
    let env = ort_env().map_err(|e| e.to_string())?;
    Session::builder(env)
        .map_err(|e| e.to_string())?
        .with_execution_providers([ort::ep::CUDA::default().build()])
        .map_err(|e| e.to_string())?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| e.to_string())?
        .commit_from_file(path_ref)
        .map_err(|e| {
            format!(
                "[{}] CUDA session load failed (no CPU fallback): {}",
                tag, e
            )
        })
}

/// Build an ONNX Runtime `Session` trying CUDA execution provider first,
/// falling back to CPU Level-3 optimized inference if CUDA is unavailable.
pub fn build_session(path: impl AsRef<Path>, tag: &str) -> Result<Session, ort::Error> {
    let path_ref = path.as_ref();

    if !is_cuda_usable() {
        return build_cpu_session(path_ref, tag);
    }

    let cuda_res = (|| -> Result<Session, ort::Error> {
        Session::builder(ort_env()?)?
            .with_execution_providers([ort::ep::CUDA::default().build()])?
            .with_optimization_level(GraphOptimizationLevel::Level3)?
            .commit_from_file(path_ref)
    })();

    match cuda_res {
        Ok(session) => {
            info!(
                "[{}] loaded with CUDA GPU acceleration from {}",
                tag,
                path_ref.display()
            );
            Ok(session)
        }
        Err(e) => {
            info!("[{}] CUDA unavailable ({}), falling back to CPU", tag, e);
            build_cpu_session(path_ref, tag)
        }
    }
}

/// Build a Tier-1 ultra-lightweight session (OCR, YOLO, U2NetP, FaceID, SAM decoder)
/// for a caller that holds the inference slot. The slot is already ours, so the
/// GPU is by definition not contended by another job: checking `is_busy_sync`
/// here would see our own guard and silently pin the model to CPU for the whole
/// process lifetime (sessions are cached and never reloaded).
pub fn build_tier1_session_reserved(
    path: impl AsRef<Path>,
    tag: &str,
) -> Result<Session, ort::Error> {
    if !is_cuda_usable() {
        return build_cpu_session(path, tag);
    }
    build_session(path, tag)
}

/// Build a Tier-1 session for a caller that does NOT hold the inference slot
/// (e.g. the background OCR analyzer). If a heavyweight job is running, route
/// to CPU instead of contending for VRAM.
///
/// This check is best effort: between it and the CUDA allocation another job
/// can acquire the slot, so it narrows the window rather than closing it.
pub fn build_tier1_session(path: impl AsRef<Path>, tag: &str) -> Result<Session, ort::Error> {
    if !is_cuda_usable() {
        return build_cpu_session(path, tag);
    }
    if crate::services::inference_slot::is_busy_sync() {
        tracing::info!(
            "[ONNX] inference slot busy; loading Tier-1 model '{}' on CPU",
            tag
        );
        return build_cpu_session(path, tag);
    }
    build_session(path, tag)
}
