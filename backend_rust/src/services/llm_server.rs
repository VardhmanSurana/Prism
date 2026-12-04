//! llm_server.rs — spawns and lifecycle-manages the local llama-server
//! (llama.cpp binary), replacing Python's `ai_orchestrator.py` /
//! `agent/llm.py` (LlamaManager).
//!
//! There is a single server process on :9090. `LlmMode` is kept to describe the
//! request's intent (agent chat vs. image captioning) in logs only: both modes
//! load the same GGUF and mmproj, so restarting the process on a mode change
//! would only throw away a multi-gigabyte model load for no benefit.
//! (OCR is handled in-process via PP-OCRv4 ONNX, so it never touches this.)

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tracing::info;

const SHARED_PORT: u16 = 9090;
const LOG_FILE: &str = "llm_server.log";

/// Offload flags for llama-server. `-ngl auto` + `--fit on` lets llama.cpp
/// place as many layers as fit in VRAM with its built-in margin, instead of
/// pinning a fixed layer count and relying on allocation fallbacks.
fn offload_args(gpu_mode: &str) -> &'static [&'static str] {
    if gpu_mode == "cpu" {
        &["-ngl", "0"]
    } else {
        &[
            "-ngl",
            "auto",
            "--fit",
            "on",
            "--flash-attn",
            "on",
            "-ctk",
            "q8_0",
            "-ctv",
            "q8_0",
        ]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LlmMode {
    Agent,
    Vision,
}

impl LlmMode {
    /// All requests share one server process.
    pub fn port(self) -> u16 {
        SHARED_PORT
    }

    /// model - Performs model.
    fn model(self, models_dir: &PathBuf) -> PathBuf {
        match self {
            LlmMode::Agent => models_dir.join("llm/gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf"),
            LlmMode::Vision => models_dir.join("llm/gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf"),
        }
    }

    /// mmproj - Performs mmproj.
    fn mmproj(self, models_dir: &PathBuf) -> PathBuf {
        match self {
            LlmMode::Agent => models_dir.join("llm/mmproj-BF16-E4B.gguf"),
            LlmMode::Vision => models_dir.join("llm/mmproj-BF16-E4B.gguf"),
        }
    }

    /// log_file - Performs log file.
    fn log_file(self) -> String {
        LOG_FILE.to_string()
    }
}

struct Inner {
    mode: Option<LlmMode>,
    child: Option<Child>,
}

/// Shared handle to the single (mutually exclusive) llama-server process.
#[derive(Clone)]
pub struct LlmServer {
    inner: Arc<Mutex<Inner>>,
    transition_lock: Arc<Mutex<()>>,
    models_dir: PathBuf,
    gpu_mode: String,
    http: reqwest::Client,
}

impl LlmServer {
    /// new - Performs new.
    pub fn new(models_dir: PathBuf, gpu_mode: String) -> Arc<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Arc::new(LlmServer {
            inner: Arc::new(Mutex::new(Inner {
                mode: None,
                child: None,
            })),
            transition_lock: Arc::new(Mutex::new(())),
            models_dir,
            gpu_mode,
            http,
        })
    }

    /// Ensures the given mode is running and returns its base URL.
    pub async fn base_url(&self, mode: LlmMode) -> Result<String, String> {
        let port = self.ensure_running(mode).await?;
        Ok(format!("http://127.0.0.1:{port}"))
    }

    /// Kills the running llama-server, if any (SIGKILL — it is a stateless server).
    pub async fn stop(&self) {
        let mut inner = self.inner.lock().await;
        if let Some(mut child) = inner.child.take() {
            info!("[LlmServer] Stopping llama-server ({:?})", inner.mode);
            child.start_kill().ok();
            let _ = child.wait().await;
        }
        inner.mode = None;
    }

    /// ensure_running - Returns once a server is live; never restarts for a
    /// different mode because both modes are the same weights.
    async fn ensure_running(&self, mode: LlmMode) -> Result<u16, String> {
        // Fast path 1: a live child serves every mode.
        {
            let mut inner = self.inner.lock().await;
            if let Some(child) = &mut inner.child {
                if child.try_wait().map_err(|e| e.to_string())?.is_none() {
                    inner.mode = Some(mode);
                    return Ok(SHARED_PORT);
                }
            }
        }

        // Serialize startups to prevent duplicate binds.
        let _guard = self.transition_lock.lock().await;

        // Fast path 2: re-check after acquiring the transition lock.
        {
            let mut inner = self.inner.lock().await;
            if let Some(child) = &mut inner.child {
                if child.try_wait().map_err(|e| e.to_string())?.is_none() {
                    inner.mode = Some(mode);
                    return Ok(SHARED_PORT);
                }
            }
        }

        let health_url = format!("http://127.0.0.1:{SHARED_PORT}/health");
        let is_healthy = self
            .http
            .get(&health_url)
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false);
        if is_healthy {
            return Ok(SHARED_PORT);
        }

        // A stale/dead child is cleaned up by stop(); a healthy external
        // server on the port is reused above.
        self.stop().await;
        tokio::time::sleep(Duration::from_millis(150)).await;

        self.spawn(mode).await
    }

    /// spawn - Performs spawn.
    async fn spawn(&self, mode: LlmMode) -> Result<u16, String> {
        let model_path = mode.model(&self.models_dir);
        if !model_path.exists() {
            return Err(format!(
                "llama-server model not found: {} (download model in Settings/Utilities)",
                model_path.to_string_lossy()
            ));
        }

        let port = mode.port();
        let gpu = self.gpu_mode != "cpu";

        let mut cmd = Command::new("llama-server");
        // Loopback only: the backend is the sole client and llama-server has
        // no authentication. Binding 0.0.0.0 would expose the generation API
        // to the LAN.
        cmd.arg("-m")
            .arg(&model_path)
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .args(offload_args(&self.gpu_mode))
            .arg("-c")
            .arg("8192")
            .arg("-np")
            .arg("1");

        let mmproj_path = mode.mmproj(&self.models_dir);
        if mmproj_path.exists() {
            cmd.arg("--mmproj")
                .arg(&mmproj_path)
                .arg("--no-mmproj-offload");
        }

        if gpu {
            cmd.args(["--flash-attn", "on", "-ctk", "q8_0", "-ctv", "q8_0"]);
        }

        // Python inherited LD_LIBRARY_PATH with CUDA prepended; replicate.
        if gpu {
            let cur = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
            if !cur.contains("/usr/local/cuda/lib64") {
                cmd.env("LD_LIBRARY_PATH", format!("/usr/local/cuda/lib64:{}", cur));
            }
        }

        // Capture stderr to a log file + stream lines into tracing.
        let log_file = std::fs::File::create(mode.log_file()).unwrap_or_else(|_| {
            std::fs::File::open("/dev/null").expect("failed to open /dev/null")
        });
        cmd.stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::from(log_file))
            .kill_on_drop(true);

        info!(
            "[LlmServer] Starting llama-server ({mode:?}) on :{port}: {}",
            model_path.to_string_lossy()
        );

        let mut child = cmd.spawn().map_err(|e| {
            format!("failed to spawn llama-server for {mode:?}: {e} (is llama-server on PATH?)")
        })?;

        // Health wait (model load can take a while).
        let health_url = format!("http://127.0.0.1:{port}/health");
        for _ in 0..60 {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                let log_preview = std::fs::read_to_string(mode.log_file()).unwrap_or_default();
                let last_err = log_preview
                    .lines()
                    .rev()
                    .take(5)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join(" ");
                return Err(format!(
                    "llama-server ({mode:?}) exited during startup with code {status}: {last_err}",
                ));
            }
            match self.http.get(&health_url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    info!("[LlmServer] llama-server ({mode:?}) ready on :{port}");
                    *self.inner.lock().await = Inner {
                        mode: Some(mode),
                        child: Some(child),
                    };
                    return Ok(port);
                }
                _ => tokio::time::sleep(Duration::from_millis(500)).await,
            }
        }

        child.start_kill().ok();
        Err(format!(
            "llama-server ({mode:?}) timed out becoming healthy on :{port}; check {}",
            mode.log_file()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_mode_lets_llama_fit_the_offload() {
        let gpu = offload_args("cuda");
        assert!(
            gpu.contains(&"auto"),
            "GPU offload must not demand an exact layer count"
        );
        assert!(!gpu.contains(&"999"));
        assert!(gpu.contains(&"--fit"));
        assert!(gpu.windows(2).any(|w| w[0] == "--fit" && w[1] == "on"));
    }

    #[test]
    fn cpu_mode_forces_zero_gpu_layers() {
        assert_eq!(offload_args("cpu"), &["-ngl", "0"][..]);
    }
}
