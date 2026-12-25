// Crate-wide: a panic from `.unwrap()`/`.expect()` on unexpected input (a
// malformed file, a missing model, a network hiccup) should become a
// handled error, not a crash. Test code is exempt via clippy.toml's
// `allow-unwrap-in-tests`, so this only flags real production risk.
#![warn(clippy::unwrap_used)]
mod config;
mod db;
mod models;
mod routes;
mod services;
#[cfg(test)]
mod tests;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use std::net::SocketAddr;
use std::sync::Arc;
use tracing::info;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use crate::config::Config;
use crate::db::init_db;
use crate::services::lan_beacon::LanBeaconService;
use crate::services::llm_client::LlmClient;
use crate::services::llm_server::LlmServer;
use crate::services::ml_client::MlClient;
use crate::services::model_manager::ModelManager;
use crate::services::packs::PackManager;
use crate::services::telemetry::TelemetryService;
use crate::services::vector_index;
use crate::services::worker::{spawn_worker_loop, AnalyzerRegistry, JobScheduler, WorkerState};

static NEXT_STATE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Identifies one `AppState` to the per-database caches (API-key settings,
/// loopback trust, login buckets). `Arc::as_ptr` looks equivalent and is not: a
/// freed state's address is handed to the next one, so an instance can inherit
/// another's answers — which is exactly what a parallel test run does.
pub fn next_state_id() -> u64 {
    NEXT_STATE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// One in-flight thumbnail generation slot per (photo_id, max_dim).
pub type ThumbGenerationLock = Arc<tokio::sync::Mutex<()>>;

pub struct AppState {
    pub state_id: u64,
    pub config: Config,
    pub db: db::Db,
    /// Short-lived cache of derived per-stage counts for the jobs status
    /// endpoint, scoped to this database so tests and multi-pool setups stay
    /// isolated.
    pub background_counts_cache: parking_lot::Mutex<
        Option<(
            std::time::Instant,
            routes::utilities::BackgroundDerivedCounts,
        )>,
    >,
    /// Auto-generated master key for the encrypted settings vault (AES-256-GCM).
    pub vault_key: parking_lot::RwLock<[u8; 32]>,
    /// Coalesces concurrent on-demand thumbnail generations. Keyed by
    /// (photo_id, max_dim); each miss costs a full decode of the original, so
    /// duplicate requests (lightbox + prefetch + grid races) must wait on the
    /// winner instead of repeating the work.
    pub thumb_inflight:
        parking_lot::Mutex<std::collections::HashMap<(i64, u32), ThumbGenerationLock>>,
    pub ml_client: MlClient,
    pub telemetry: TelemetryService,
    pub worker: Arc<WorkerState>,
    pub scheduler: Arc<JobScheduler>,
    pub registry: Arc<AnalyzerRegistry>,
    pub model_manager: Arc<ModelManager>,
    pub pack_manager: Arc<PackManager>,
    pub lan_beacon: Arc<LanBeaconService>,
    /// Optional mDNS / DNS-SD advertiser and browser; `None` when the host
    /// cannot open a multicast socket (the UDP beacon still works).
    pub mdns: Option<Arc<crate::services::mdns::MdnsService>>,
    /// This install's device id, the key of its own version-vector entry.
    pub sync_device: crate::services::sync::SyncDevice,
}

#[tokio::main]
/// main - Entry point for the Prism backend server.
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "prism_backend_rust=info,tower_http=info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let mut config = Config::from_env();
    info!(
        "Starting Prism Rust Backend on {}:{}",
        config.host, config.port
    );

    // Ensure required working directories exist (uploads, thumbnails, map_cache) so the
    // server can start cleanly on a fresh checkout.
    std::fs::create_dir_all(&config.upload_dir).ok();
    std::fs::create_dir_all(&config.thumbnails_dir).ok();
    std::fs::create_dir_all(&config.map_cache_dir).ok();

    let db_pool = init_db(&config.database_url).await?;

    // ── Vault + DB-backed advanced config (no .env required) ────────────────
    // The secrets master key is auto-generated on first startup next to the
    // database. Advanced config stored by the UI (AdvancedSettings) overrides
    // built-in defaults; PORT/HOST remain bootstrap-only.
    let db_dir = std::path::Path::new(&config.database_url.trim_start_matches("sqlite://"))
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_default();
    let vault_key = match services::secrets::load_or_create_master_key(&db_dir) {
        Ok(key) => key,
        Err(e) => {
            info!("Vault key init warning: {e} — falling back to in-memory key");
            let mut key = [0u8; 32];
            use aes_gcm::aead::rand_core::RngCore;
            aes_gcm::aead::OsRng.fill_bytes(&mut key);
            key
        }
    };
    let advanced = services::app_config::load(&db_pool).await;
    services::app_config::apply_overrides(&advanced, &mut config);
    services::embeddings::configure_preferred_model(config.embedding_model.clone());
    crate::routes::utilities::configure_semantic_max_distance(config.semantic_max_distance);
    services::subtitle_gen::configure_whisper_model(config.whisper_model.clone());
    services::video_proxy::load_transcode_settings_from_db(&db_pool).await;

    // Migrate any legacy plaintext api_key_value into the encrypted vault
    if let Ok(Some(legacy_key)) =
        sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = 'api_key_value'")
            .fetch_optional(&db_pool)
            .await
    {
        if !legacy_key.trim().is_empty() {
            let _ =
                services::secrets::set_secret(&db_pool, &vault_key, "api_key", legacy_key.trim())
                    .await;
            info!("Migrated legacy plaintext API key to AES-256-GCM encrypted vault");
        }
        let _ = sqlx::query("DELETE FROM settings WHERE key = 'api_key_value'")
            .execute(&db_pool)
            .await;
    }

    // Ensure an API key always exists — auto-generate cryptographically if none exists
    let existing_vault_key = services::secrets::get_secret(&db_pool, &vault_key, "api_key").await;
    match (config.api_key.as_ref(), existing_vault_key) {
        (Some(env_key), None) => {
            let _ = services::secrets::set_secret(&db_pool, &vault_key, "api_key", env_key).await;
        }
        (None, Some(vault_k)) => {
            config.api_key = Some(vault_k);
        }
        (None, None) => {
            let auto_key = services::secrets::generate_secure_api_key();
            let _ = services::secrets::set_secret(&db_pool, &vault_key, "api_key", &auto_key).await;
            config.api_key = Some(auto_key);
            info!("Auto-generated new secure API key and encrypted in AES-256-GCM vault");
        }
        (Some(_), Some(_)) => {}
    }

    // Re-create directories if the DB config moved them.
    std::fs::create_dir_all(&config.upload_dir).ok();
    std::fs::create_dir_all(&config.thumbnails_dir).ok();
    std::fs::create_dir_all(&config.models_dir).ok();
    std::fs::create_dir_all(&config.map_cache_dir).ok();
    services::video_proxy::init_proxy_dir(config.thumbnails_dir.join("proxies"));

    // Recover interrupted backup files off the critical startup path.
    let recovery_config = config.clone();
    tokio::task::spawn_blocking(move || recover_interrupted_operations(&recovery_config));

    // Initialize HNSW vector index in the background so it never delays server bind.
    let vector_index_instance =
        vector_index::init_global(db_pool.clone(), config.models_dir.clone());
    tokio::spawn(async move {
        vector_index_instance.init().await;
    });

    let llm_server = LlmServer::new(config.models_dir.clone(), config.gpu_mode.clone());
    let ml_client = MlClient::new(LlmClient::new(llm_server.clone()));
    let telemetry = TelemetryService::new(db_pool.clone());
    let registry = Arc::new(AnalyzerRegistry::new());
    let analyzer_names = registry.names();
    let worker = WorkerState::new(&analyzer_names);
    let scheduler = JobScheduler::new(config.upload_dir.clone(), config.thumbnails_dir.clone());

    let telemetry_bg = TelemetryService::new(db_pool.clone());
    tokio::spawn(async move {
        let _ = telemetry_bg
            .log_event(
                "system",
                None,
                "startup",
                Some("main"),
                Some("server_start"),
                None,
                Some("ok"),
                None,
            )
            .await;
    });

    // Spawn the scheduler-driven AI worker loop
    spawn_worker_loop(
        Arc::clone(&worker),
        ml_client.clone(),
        db_pool.clone(),
        Arc::clone(&scheduler),
        Arc::clone(&registry),
        config.worker_concurrency,
    );

    let mut model_manager_instance = ModelManager::new(config.models_dir.clone());
    let pack_manager = Arc::new(PackManager::new(
        config.packs_dir.clone(),
        config.models_dir.clone(),
    ));

    // Run independent startup I/O (pack scan, settings batch, peer ID) concurrently.
    let settings_fut = sqlx::query_as::<_, (String, String)>(
        "SELECT key, value FROM settings \
         WHERE key IN ('telemetry_enabled', 'telemetry_sample_rate', 'telemetry_response_logging') \
            OR (key LIKE 'pack_ack_%' AND value = 'true')",
    )
    .fetch_all(&db_pool);

    let (_, settings_rows, local_peer_id) = tokio::join!(
        pack_manager.refresh(),
        settings_fut,
        routes::lan_sync::get_or_create_local_peer_id(&db_pool),
    );

    let pack_models = pack_manager.to_model_definitions().await;
    model_manager_instance.register_dynamic(pack_models);

    {
        use crate::routes::{
            set_telemetry_enabled, set_telemetry_response_logging, set_telemetry_sample_rate,
        };
        if let Ok(rows) = settings_rows {
            for (key, val) in rows {
                match key.as_str() {
                    "telemetry_enabled" => set_telemetry_enabled(val == "true"),
                    "telemetry_sample_rate" => {
                        if let Ok(rate) = val.parse::<u64>() {
                            set_telemetry_sample_rate(rate.min(1000));
                        }
                    }
                    "telemetry_response_logging" => {
                        set_telemetry_response_logging(val == "true");
                    }
                    _ => {
                        if let Some(model_id) = key.strip_prefix("pack_ack_") {
                            pack_manager.acknowledge_license(model_id);
                            model_manager_instance.acknowledge_license(model_id).await;
                        }
                    }
                }
            }
        }
    }

    let model_manager = Arc::new(model_manager_instance);

    let sync_device = crate::services::sync::SyncDevice(Arc::from(local_peer_id.as_str()));
    let lan_beacon = Arc::new(LanBeaconService::new(local_peer_id.clone(), config.port));
    lan_beacon.start();

    let local_ip = lan_beacon.get_local_ip();
    let mdns = match crate::services::mdns::MdnsService::start(
        &local_peer_id,
        env!("CARGO_PKG_VERSION"),
        config.port,
        false,
        &local_ip,
    ) {
        Ok(service) => Some(service),
        Err(e) => {
            tracing::warn!("mDNS discovery unavailable ({e}); UDP beacon remains active");
            None
        }
    };

    let state = Arc::new(AppState {
        state_id: next_state_id(),
        config: config.clone(),
        db: db::Db::sqlite(db_pool.clone()),
        background_counts_cache: parking_lot::Mutex::new(None),
        vault_key: parking_lot::RwLock::new(vault_key),
        thumb_inflight: parking_lot::Mutex::new(std::collections::HashMap::new()),
        ml_client,
        telemetry,
        worker,
        scheduler,
        registry,
        model_manager,
        pack_manager,
        lan_beacon,
        mdns,
        sync_device,
    });

    // Capture this install's current metadata into versioned records so the
    // first sync with a peer has something to send (idempotent; only fields
    // with no version record yet are captured).
    crate::services::sync::capture_library(&db_pool, state.sync_device.id()).await;

    // Spawn the watch-folder indexer: startup + periodic scan of watched
    // folders and live FS-event imports (notify crate).
    crate::services::watcher::spawn_watcher(Arc::clone(&state));
    // Automatic trips & events and content albums (pets, food, documents, ...).
    crate::services::auto_albums::spawn_auto_album_loop(state.db.as_sqlite().clone());
    // Sessions are revoked through the database, so nothing on the request path
    // ever deletes a dead one; this does.
    crate::services::auth::spawn_session_sweeper(state.db.as_sqlite().clone());
    // Opt-in Telegram backup queue: idle until enabled in Settings.
    crate::services::backup::spawn_backup_runner(Arc::clone(&state));
    // Opt-in WebDAV backup queue: same idle-until-enabled contract.
    crate::services::backup::spawn_webdav_runner(Arc::clone(&state));
    // Opt-in S3-compatible backup queue: same idle-until-enabled contract.
    crate::services::backup::spawn_s3_runner(Arc::clone(&state));
    // Opt-in relay tunnel: DB-backed settings (or PRISM_RELAY_URL/TOKEN in the
    // environment) dial out so the library is reachable from anywhere.
    let relay_config =
        crate::services::relay_client::RelayConfig::from_db(&db_pool, &vault_key, config.port)
            .await
            .or_else(crate::services::relay_client::RelayConfig::from_env);
    if let Some(relay_config) = relay_config {
        tokio::spawn(crate::services::relay_client::run(relay_config));
    }
    tokio::spawn(crate::services::thumbnail::repair_exif_orientations_once(
        state.db.as_sqlite().clone(),
        state.config.thumbnails_dir.clone(),
    ));
    crate::services::video_proxy::spawn_proxy_prewarm_loop(
        state.db.as_sqlite().clone(),
        Arc::clone(&state.worker),
    );
    // Drop resident AI models after a quiet period so an idle server stays lean.
    crate::services::model_idle::spawn_idle_sweeper();

    let app = routes::create_router(Arc::clone(&state));

    let addr: SocketAddr = format!("{}:{}", config.host, config.port).parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!("Prism Rust Backend listening on http://{}", addr);

    // Explicit opt-in only: render a terminal pairing QR when requested via
    // `--print-pairing-qr` or `PRISM_PRINT_PAIRING_QR=1` so secrets never hit
    // normal server logs.
    let print_qr = std::env::args().any(|a| a == "--print-pairing-qr")
        || matches!(
            std::env::var("PRISM_PRINT_PAIRING_QR").as_deref(),
            Ok("1") | Ok("true") | Ok("yes")
        );
    if print_qr {
        let lan_ip = state.lan_beacon.get_local_ip();
        let pair_url = format!("http://{}:{}", lan_ip, state.config.port);
        let key = crate::services::secrets::get_secret(&state.db, &vault_key, "api_key")
            .await
            .or_else(|| state.config.api_key.clone())
            .unwrap_or_default();
        let payload = if key.is_empty() {
            format!("prism://pair?url={}", pair_url)
        } else {
            format!("prism://pair?url={}&api_key={}", pair_url, key)
        };
        if let Ok(code) = qrcode::QrCode::new(payload.as_bytes()) {
            let rendered = code
                .render::<qrcode::render::unicode::Dense1x2>()
                .dark_color(qrcode::render::unicode::Dense1x2::Light)
                .light_color(qrcode::render::unicode::Dense1x2::Dark)
                .build();
            println!("\nScan in Prism mobile (Server → Scan QR):\n{}\n{}\n", rendered, pair_url);
        }
    }

    // ConnectInfo gives the credential gate the real peer address, which is how
    // loopback trust is decided. Without it every client looks local.
    let shutdown_state = Arc::clone(&state);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        let _ = tokio::signal::ctrl_c().await;
        info!("Shutting down; stopping llama-server if running");
        llm_server.stop().await;
        if let Some(mdns) = &shutdown_state.mdns {
            mdns.stop();
        }
    })
    .await?;

    Ok(())
}

/// scan_and_recover - Scans and recover.
fn scan_and_recover(dir: &std::path::Path) {
    if !dir.exists() || !dir.is_dir() {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                scan_and_recover(&path);
            } else if path.is_file() {
                let file_name_str = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if file_name_str.ends_with(".prism_backup") {
                    let path_str = path.to_string_lossy();
                    if let Some(restored_str) = path_str.strip_suffix(".prism_backup") {
                        let restored_path = std::path::PathBuf::from(restored_str);
                        if let Err(e) = std::fs::rename(&path, &restored_path) {
                            tracing::warn!(
                                "Failed to restore backup file {:?} to {:?}: {}",
                                path,
                                restored_path,
                                e
                            );
                        } else {
                            info!(
                                "Restored interrupted operation backup: {:?} -> {:?}",
                                path, restored_path
                            );
                        }

                        // Remove associated backup lock files if present
                        let lock_candidates = [
                            path.with_extension("lock"),
                            std::path::PathBuf::from(format!("{}.lock", path.display())),
                            std::path::PathBuf::from(format!("{}.lock", restored_str)),
                        ];
                        for lock_path in &lock_candidates {
                            if lock_path.exists() {
                                if let Err(e) = std::fs::remove_file(lock_path) {
                                    tracing::warn!(
                                        "Failed to remove backup lock file {:?}: {}",
                                        lock_path,
                                        e
                                    );
                                } else {
                                    info!("Removed backup lock file: {:?}", lock_path);
                                }
                            }
                        }
                    }
                } else if file_name_str.ends_with(".prism_backup.lock") {
                    if let Err(e) = std::fs::remove_file(&path) {
                        tracing::warn!("Failed to remove leftover lock file {:?}: {}", path, e);
                    } else {
                        info!("Removed leftover backup lock file: {:?}", path);
                    }
                }
            }
        }
    }
}

/// recover_interrupted_operations - Recovers interrupted operations.
pub fn recover_interrupted_operations(config: &Config) {
    info!("Scanning for interrupted operations and backup files...");
    scan_and_recover(std::path::Path::new(&config.upload_dir));
    scan_and_recover(std::path::Path::new(&config.thumbnails_dir));
}
