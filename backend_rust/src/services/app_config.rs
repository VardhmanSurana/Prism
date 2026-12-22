//! Advanced application configuration, persisted in the SQLite `settings`
//! table (no .env file required). Secrets are stored encrypted via the
//! [`crate::services::secrets`] vault. Values set here override built-in
//! defaults at startup; PORT/HOST remain bootstrap-only (needed before the
//! database exists).

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

const CONFIG_KEY: &str = "advanced_config";

/// Non-secret advanced configuration, stored as JSON.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AdvancedConfig {
    /// Directory watcher / storage locations (paths) — take effect on restart.
    #[serde(default)]
    pub upload_dir: Option<String>,
    #[serde(default)]
    pub thumbnails_dir: Option<String>,
    #[serde(default)]
    pub models_dir: Option<String>,
    #[serde(default)]
    pub map_cache_dir: Option<String>,
    /// Hardware & compute acceleration (auto / cuda / cpu / vulkan / rocm / sycl).
    #[serde(default)]
    pub gpu_mode: Option<String>,
    /// Auto-update behaviour for the desktop/mobile shells.
    #[serde(default = "default_true")]
    pub updater_enabled: bool,
    /// How often (minutes) the shell checks for updates.
    #[serde(default = "default_check_interval")]
    pub updater_check_interval_minutes: u32,
    /// Override for the Android sideload update manifest URL (optional).
    #[serde(default)]
    pub updater_android_manifest_url: Option<String>,
    /// Allow in-app checks to hit a custom desktop updater endpoint manifest (informational/advanced).
    #[serde(default)]
    pub updater_desktop_manifest_url: Option<String>,
    /// Thumbnail quality: "fast" (60%/256px), "balanced" (85%/400px), "quality" (95%/800px).
    #[serde(default = "default_thumb_quality")]
    pub thumb_quality: String,
    /// Thumbnail storage format: "jpeg" (default) or "webp".
    #[serde(default = "default_thumb_format")]
    pub thumb_format: String,
    /// Relay server URL (ws:// or wss://) for remote access; paired with the
    /// encrypted `relay_token` secret. Takes effect after restart.
    #[serde(default)]
    pub relay_url: Option<String>,
    /// Device id the relay keys this tunnel under (default "prism").
    #[serde(default)]
    pub relay_device: Option<String>,
    /// Parallel analysis jobs the worker may run at once (1–64). Restart to apply.
    #[serde(default)]
    pub worker_concurrency: Option<u32>,
    /// Extra CORS origins (comma-separated in the UI, stored as a list).
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    /// Path to the whisper.cpp model used for subtitle generation.
    #[serde(default)]
    pub whisper_model: Option<String>,
    /// Preferred embedding engine: "embeddinggemma2" or "siglip2".
    #[serde(default)]
    pub embedding_model: Option<String>,
    /// Cosine-distance ceiling for semantic search (0.0–2.0).
    #[serde(default)]
    pub semantic_max_distance: Option<f32>,
    /// Directory for capability packs (defaults to `<models_dir>/packs`).
    #[serde(default)]
    pub packs_dir: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_check_interval() -> u32 {
    720 // 12 hours
}

fn default_thumb_quality() -> String {
    "balanced".to_string()
}

fn default_thumb_format() -> String {
    "jpeg".to_string()
}

impl Default for AdvancedConfig {
    fn default() -> Self {
        Self {
            upload_dir: None,
            thumbnails_dir: None,
            models_dir: None,
            map_cache_dir: None,
            gpu_mode: None,
            updater_enabled: true,
            updater_check_interval_minutes: 720,
            updater_android_manifest_url: None,
            updater_desktop_manifest_url: None,
            thumb_quality: "balanced".to_string(),
            thumb_format: "jpeg".to_string(),
            relay_url: None,
            relay_device: None,
            worker_concurrency: None,
            allowed_origins: Vec::new(),
            whisper_model: None,
            embedding_model: None,
            semantic_max_distance: None,
            packs_dir: None,
        }
    }
}

/// Validate the runtime knobs edited in the GUI. Paths and free-text fields
/// are not rejected here; ranges and URLs are.
pub fn validate(config: &AdvancedConfig) -> Result<(), String> {
    if let Some(workers) = config.worker_concurrency {
        if !(1..=64).contains(&workers) {
            return Err("worker_concurrency must be between 1 and 64".to_string());
        }
    }
    if let Some(distance) = config.semantic_max_distance {
        if !distance.is_finite() || !(0.0..=2.0).contains(&distance) {
            return Err("semantic_max_distance must be between 0 and 2".to_string());
        }
    }
    if let Some(url) = config
        .relay_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        let lower = url.to_ascii_lowercase();
        let valid_scheme = ["https://", "http://", "wss://", "ws://"]
            .iter()
            .any(|prefix| lower.starts_with(prefix));
        if !valid_scheme || lower.split("://").nth(1).unwrap_or("").is_empty() {
            return Err("relay_url must be an http(s):// or ws(s):// URL".to_string());
        }
    }
    if let Some(device) = config.relay_device.as_deref() {
        if device.trim().len() > 128 {
            return Err("relay_device must be 128 characters or fewer".to_string());
        }
    }
    for origin in &config.allowed_origins {
        let origin = origin.trim();
        if origin.is_empty() || origin == "*" {
            continue;
        }
        if !(origin.starts_with("http://") || origin.starts_with("https://"))
            || origin.split("://").nth(1).unwrap_or("").is_empty()
        {
            return Err(format!(
                "allowed_origins entry '{origin}' must start with http:// or https://"
            ));
        }
    }
    if let Some(model) = config
        .embedding_model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        if !["embeddinggemma2", "siglip2", "siglip"]
            .contains(&model.to_ascii_lowercase().as_str())
        {
            return Err("embedding_model must be embeddinggemma2 or siglip2".to_string());
        }
    }
    Ok(())
}

/// Load the advanced config from the DB, returning defaults when absent.
pub async fn load(db: &SqlitePool) -> AdvancedConfig {
    let stored: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(CONFIG_KEY)
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    stored
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

/// Persist the advanced config (non-secret fields).
pub async fn save(db: &SqlitePool, config: &AdvancedConfig) -> Result<(), String> {
    let json =
        serde_json::to_string(config).map_err(|e| format!("config serialize failed: {e}"))?;
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(CONFIG_KEY)
    .bind(json)
    .execute(db)
    .await
    .map_err(|e| format!("config write failed: {e}"))?;
    Ok(())
}

/// Apply stored config overrides to the boot config. Call after `init_db`
/// and before services are constructed.
pub fn apply_overrides(loaded: &AdvancedConfig, config: &mut crate::config::Config) {
    if let Some(dir) = loaded.upload_dir.as_ref() {
        config.upload_dir = std::path::PathBuf::from(dir);
    }
    if let Some(dir) = loaded.thumbnails_dir.as_ref() {
        config.thumbnails_dir = std::path::PathBuf::from(dir);
    }
    if let Some(dir) = loaded.models_dir.as_ref() {
        config.models_dir = std::path::PathBuf::from(dir);
        config.packs_dir = config.models_dir.join("packs");
    }
    if let Some(dir) = loaded.map_cache_dir.as_ref() {
        config.map_cache_dir = std::path::PathBuf::from(dir);
    }
    if let Some(gpu) = loaded.gpu_mode.as_ref() {
        if !gpu.trim().is_empty() {
            config.gpu_mode = gpu.trim().to_lowercase();
        }
    }
    if !loaded.thumb_quality.trim().is_empty() {
        let q = loaded.thumb_quality.trim().to_lowercase();
        if ["fast", "balanced", "quality"].contains(&q.as_str()) {
            config.thumb_quality = q;
        }
    }
    let fmt = loaded.thumb_format.trim().to_lowercase();
    if fmt == "webp" || fmt == "jpeg" {
        config.thumb_format = fmt;
    }
    if let Some(dir) = loaded.packs_dir.as_ref().filter(|d| !d.trim().is_empty()) {
        config.packs_dir = std::path::PathBuf::from(dir);
    }
    if let Some(workers) = loaded.worker_concurrency {
        config.worker_concurrency = workers.clamp(1, 64) as usize;
    }
    let origins: Vec<String> = loaded
        .allowed_origins
        .iter()
        .map(|o| o.trim().to_string())
        .filter(|o| !o.is_empty())
        .collect();
    if !origins.is_empty() {
        config.allowed_origins = origins;
    }
    if let Some(model) = loaded
        .whisper_model
        .as_ref()
        .filter(|m| !m.trim().is_empty())
    {
        config.whisper_model = Some(model.trim().to_string());
    }
    if let Some(model) = loaded
        .embedding_model
        .as_ref()
        .filter(|m| !m.trim().is_empty())
    {
        config.embedding_model = Some(model.trim().to_ascii_lowercase());
    }
    if let Some(distance) = loaded.semantic_max_distance {
        config.semantic_max_distance = Some(distance);
    }
    crate::services::thumbnail::set_runtime_thumb_format(&config.thumb_format);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn validate_rejects_out_of_range_values_and_bad_urls() {
        let mut config = AdvancedConfig::default();
        assert!(validate(&config).is_ok());

        config.worker_concurrency = Some(0);
        assert!(validate(&config).is_err());
        config.worker_concurrency = Some(65);
        assert!(validate(&config).is_err());
        config.worker_concurrency = Some(64);
        assert!(validate(&config).is_ok());

        config.semantic_max_distance = Some(f32::NAN);
        assert!(validate(&config).is_err());
        config.semantic_max_distance = Some(2.5);
        assert!(validate(&config).is_err());
        config.semantic_max_distance = Some(0.5);
        assert!(validate(&config).is_ok());

        config.relay_url = Some("ftp://relay.example.com".to_string());
        assert!(validate(&config).is_err());
        config.relay_url = Some("not a url".to_string());
        assert!(validate(&config).is_err());
        config.relay_url = Some("wss://relay.example.com".to_string());
        assert!(validate(&config).is_ok());

        config.allowed_origins = vec!["*.example.com".to_string()];
        assert!(validate(&config).is_err());
        config.allowed_origins = vec!["https://photos.example.com".to_string(), "*".to_string()];
        assert!(validate(&config).is_ok());

        config.embedding_model = Some("unknown".to_string());
        assert!(validate(&config).is_err());
        config.embedding_model = Some("SigLIP2".to_string());
        assert!(validate(&config).is_ok());
    }

    #[test]
    fn apply_overrides_lets_db_values_win_over_env_defaults() {
        let mut config = Config::default();
        config.worker_concurrency = 2;
        config.allowed_origins = vec!["http://env.local".to_string()];
        config.whisper_model = Some("models/env.bin".to_string());
        config.embedding_model = Some("siglip2".to_string());
        config.semantic_max_distance = Some(0.9);

        let loaded = AdvancedConfig {
            relay_url: Some("wss://relay.example.com".to_string()),
            relay_device: Some("studio".to_string()),
            worker_concurrency: Some(6),
            allowed_origins: vec!["https://photos.example.com".to_string()],
            whisper_model: Some("models/db.bin".to_string()),
            embedding_model: Some("EmbeddingGemma2".to_string()),
            semantic_max_distance: Some(0.5),
            packs_dir: Some("/srv/packs".to_string()),
            ..Default::default()
        };
        apply_overrides(&loaded, &mut config);

        assert_eq!(config.worker_concurrency, 6);
        assert_eq!(config.allowed_origins, vec!["https://photos.example.com"]);
        assert_eq!(config.whisper_model.as_deref(), Some("models/db.bin"));
        assert_eq!(config.embedding_model.as_deref(), Some("embeddinggemma2"));
        assert_eq!(config.semantic_max_distance, Some(0.5));
        assert_eq!(config.packs_dir, std::path::PathBuf::from("/srv/packs"));
    }

    #[test]
    fn empty_overrides_keep_env_defaults() {
        let mut config = Config::default();
        config.worker_concurrency = 3;
        config.allowed_origins = vec!["http://env.local".to_string()];
        config.whisper_model = Some("models/env.bin".to_string());

        apply_overrides(&AdvancedConfig::default(), &mut config);

        assert_eq!(config.worker_concurrency, 3);
        assert_eq!(config.allowed_origins, vec!["http://env.local"]);
        assert_eq!(config.whisper_model.as_deref(), Some("models/env.bin"));
    }
}
