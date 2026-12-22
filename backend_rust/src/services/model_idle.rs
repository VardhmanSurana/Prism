//! Idle-unload for resident AI models.
//!
//! ONNX sessions are cached in process-wide statics once loaded, so a single
//! semantic search or face scan would otherwise keep hundreds of MB of weights
//! in RAM for the life of the server. This module records when a model was last
//! used and runs one background sweeper that drops every resident model after
//! a quiet period. The next request reloads it lazily.
//!
//! Configuration: `PRISM_MODEL_IDLE_SECS` (default 600). `0` disables the sweeper.
//! Models mid-inference are never dropped: the sweeper only unloads when the
//! global inference slot is free.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const DEFAULT_IDLE_SECS: u64 = 600;
const SWEEP_INTERVAL: Duration = Duration::from_secs(60);

/// Epoch used to turn `Instant`s into a lock-free `u64` timestamp.
fn epoch() -> &'static Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now)
}

static LAST_USED_MS: AtomicU64 = AtomicU64::new(0);

/// Record that a model was just loaded or used. Cheap: one atomic store.
pub fn touch() {
    let ms = epoch().elapsed().as_millis() as u64;
    LAST_USED_MS.store(ms, Ordering::Relaxed);
}

/// How long since any model was last used.
pub fn idle_for() -> Duration {
    let now = epoch().elapsed().as_millis() as u64;
    let last = LAST_USED_MS.load(Ordering::Relaxed);
    Duration::from_millis(now.saturating_sub(last))
}

/// Configured idle timeout. `None` means disabled.
pub fn idle_timeout() -> Option<Duration> {
    let secs = std::env::var("PRISM_MODEL_IDLE_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_IDLE_SECS);
    if secs == 0 {
        None
    } else {
        Some(Duration::from_secs(secs))
    }
}

/// Drop every resident model. Returns the names of models that were actually
/// loaded and got released.
pub fn unload_all_resident() -> Vec<&'static str> {
    let mut released = Vec::new();
    let mut note = |name: &'static str, was_loaded: bool| {
        if was_loaded {
            released.push(name);
        }
    };
    note("semantic_search", crate::services::embeddings::unload());
    note("face_recognition", crate::services::face_engine::unload());
    note("inpaint", crate::services::inpaint::unload());
    note("depth", crate::services::depth::unload());
    note("denoise", crate::services::denoise::unload());
    note("enhance", crate::services::enhance::unload());
    note("sam", crate::services::sam::unload());
    note("ocr", crate::services::ocr_engine::unload());
    note(
        "segmentation",
        crate::services::segmentation::SegmentationEngine::unload(),
    );
    released
}

/// Start the background sweeper. Safe to call once at boot; does nothing when
/// the idle timeout is disabled.
pub fn spawn_idle_sweeper() {
    let Some(timeout) = idle_timeout() else {
        tracing::info!("[ModelIdle] disabled (PRISM_MODEL_IDLE_SECS=0)");
        return;
    };
    tracing::info!(
        "[ModelIdle] resident AI models unload after {}s idle",
        timeout.as_secs()
    );
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(SWEEP_INTERVAL).await;
            if idle_for() < timeout {
                continue;
            }
            // Never unload while an inference job is running.
            if crate::services::inference_slot::is_busy_sync() {
                continue;
            }
            let released = unload_all_resident();
            if !released.is_empty() {
                tracing::info!("[ModelIdle] released idle models: {:?}", released);
            }
            // Reset so an empty sweep is not repeated every minute.
            touch();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_resets_idle_clock() {
        touch();
        assert!(idle_for() < Duration::from_secs(5));
    }

    #[test]
    fn zero_disables_sweeper() {
        std::env::set_var("PRISM_MODEL_IDLE_SECS", "0");
        assert!(idle_timeout().is_none());
        std::env::remove_var("PRISM_MODEL_IDLE_SECS");
        assert_eq!(idle_timeout(), Some(Duration::from_secs(DEFAULT_IDLE_SECS)));
    }
}
