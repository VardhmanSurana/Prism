#[cfg(test)]
mod server_enhancement_tests {
    use crate::db::init_db;
    use crate::services::webhooks::{Webhook, WebhookPayload, WebhookService};

    #[tokio::test]
    /// test_webhook_schema_and_payload - Tests webhook schema and payload.
    async fn test_webhook_schema_and_payload() {
        let pool = init_db("sqlite::memory:").await.unwrap();

        // Verify webhooks table exists and inserts cleanly
        let res =
            sqlx::query("INSERT INTO webhooks (url, events, secret, enabled) VALUES (?, ?, ?, ?)")
                .bind("http://localhost:9999/webhook")
                .bind("photo.imported,album.created")
                .bind("secret123")
                .bind(true)
                .execute(&pool)
                .await
                .unwrap();

        let id = crate::db::last_insert_id(&res);
        assert!(id > 0);

        let list: Vec<Webhook> = sqlx::query_as::<_, Webhook>(
            "SELECT id, url, events, secret, enabled, created_at FROM webhooks",
        )
        .fetch_all(&pool)
        .await
        .unwrap();

        assert_eq!(list.len(), 1);
        assert_eq!(list[0].url, "http://localhost:9999/webhook");
        assert_eq!(list[0].events, "photo.imported,album.created");

        // Verify payload serialization
        let payload = WebhookPayload {
            event: "photo.imported".to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            data: serde_json::json!({ "id": 1, "filename": "test.jpg" }),
        };

        let json_str = serde_json::to_string(&payload).unwrap();
        assert!(json_str.contains("photo.imported"));
        assert!(json_str.contains("test.jpg"));

        // Dispatch test event
        WebhookService::dispatch_event(&pool, "photo.imported", serde_json::json!({"id": 1})).await;
    }

    #[tokio::test]
    /// test_api_key_security_settings - Tests api key security settings.
    async fn test_api_key_security_settings() {
        let pool = init_db("sqlite::memory:").await.unwrap();

        // Initially no settings key set
        let enabled: Option<String> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'api_key_enabled'")
                .fetch_optional(&pool)
                .await
                .unwrap();
        assert!(enabled.is_none());

        // Set api key and enable
        sqlx::query("INSERT INTO settings (key, value) VALUES ('api_key_enabled', 'true')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('api_key_value', 'my_secret_key_123')",
        )
        .execute(&pool)
        .await
        .unwrap();

        let key: String =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'api_key_value'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(key, "my_secret_key_123");
    }

    #[tokio::test]
    async fn test_capability_packs_lifecycle() {
        use crate::services::packs::PackManager;
        use tempfile::tempdir;

        let temp = tempdir().unwrap();
        let packs_dir = temp.path().join("packs");
        let models_dir = temp.path().join("models");

        let manager = PackManager::new(packs_dir.clone(), models_dir.clone());
        manager.refresh().await;

        let packs_info = manager.get_packs_info().await;
        assert_eq!(packs_info.len(), 1);
        assert_eq!(packs_info[0].id, "background-removal");
        assert_eq!(packs_info[0].models.len(), 3);

        // Verify model definitions conversion
        let defs = manager.to_model_definitions().await;
        assert_eq!(defs.len(), 3);
        assert!(defs.iter().any(|d| d.id == "isnet-general-use"));
        assert!(defs.iter().any(|d| d.id == "birefnet"));
        assert!(defs.iter().any(|d| d.id == "rmbg-1.4"));

        // Test license acknowledgment
        let isnet_status = packs_info[0]
            .models
            .iter()
            .find(|m| m.id == "isnet-general-use")
            .unwrap();
        assert_eq!(isnet_status.license_acknowledged, true);

        let rmbg_status = packs_info[0]
            .models
            .iter()
            .find(|m| m.id == "rmbg-1.4")
            .unwrap();
        assert_eq!(rmbg_status.gated, true);
        assert_eq!(rmbg_status.license_acknowledged, false);

        manager.acknowledge_license("rmbg-1.4");
        let updated_packs = manager.get_packs_info().await;
        let updated_rmbg = updated_packs[0]
            .models
            .iter()
            .find(|m| m.id == "rmbg-1.4")
            .unwrap();
        assert_eq!(updated_rmbg.license_acknowledged, true);
    }

    #[test]
    fn test_map_coordinate_to_tile() {
        use crate::routes::maps::lat_lon_to_tile;

        // Zoom 0: entire world is 1 tile (0, 0)
        assert_eq!(lat_lon_to_tile(0.0, 0.0, 0), (0, 0));
        assert_eq!(lat_lon_to_tile(51.5074, -0.1278, 0), (0, 0));

        // Zoom 1: 2x2 tiles
        let (x, y) = lat_lon_to_tile(0.0, 0.0, 1);
        assert_eq!((x, y), (1, 1));

        // London at zoom 10: ~ (511, 340)
        let (x, y) = lat_lon_to_tile(51.5074, -0.1278, 10);
        assert_eq!(x, 511);
        assert_eq!(y, 340);

        // San Francisco at zoom 10: ~ (163, 395)
        let (x, y) = lat_lon_to_tile(37.7749, -122.4194, 10);
        assert_eq!(x, 163);
        assert_eq!(y, 395);
    }

    #[test]
    fn test_constant_time_comparison() {
        use crate::routes::{constant_time_eq_bytes, constant_time_eq_str};

        // Matching secret strings
        assert!(constant_time_eq_str(
            "my-super-secret-api-key-12345",
            "my-super-secret-api-key-12345"
        ));
        assert!(constant_time_eq_str("", ""));

        // Mismatched secret strings (same length)
        assert!(!constant_time_eq_str(
            "my-super-secret-api-key-12345",
            "my-super-secret-api-key-12346"
        ));

        // Mismatched secret strings (different length)
        assert!(!constant_time_eq_str(
            "my-super-secret",
            "my-super-secret-extended"
        ));
        assert!(!constant_time_eq_str("short", "much-longer-secret-string"));
        assert!(!constant_time_eq_str("", "non-empty"));

        // Matching & mismatched bytes
        assert!(constant_time_eq_bytes(
            b"symmetric_key_payload",
            b"symmetric_key_payload"
        ));
        assert!(!constant_time_eq_bytes(
            b"symmetric_key_payload_a",
            b"symmetric_key_payload_b"
        ));
        assert!(!constant_time_eq_bytes(b"key", b"longer_key"));
    }

    pub(crate) fn create_test_state(pool: crate::db::DbPool) -> std::sync::Arc<crate::AppState> {
        use crate::config::Config;
        use crate::services::llm_client::LlmClient;
        use crate::services::llm_server::LlmServer;
        use crate::services::ml_client::MlClient;
        use crate::services::model_manager::ModelManager;
        use crate::services::packs::PackManager;
        use crate::services::telemetry::TelemetryService;
        use crate::services::worker::{AnalyzerRegistry, JobScheduler, WorkerState};
        use std::path::PathBuf;
        use std::sync::Arc;

        let config = Config {
            port: 8269,
            host: "127.0.0.1".to_string(),
            database_url: "sqlite::memory:".to_string(),
            upload_dir: PathBuf::from("uploads"),
            thumbnails_dir: PathBuf::from("thumbnails"),
            api_key: None,
            gpu_mode: "cpu".to_string(),
            models_dir: PathBuf::from("models"),
            packs_dir: PathBuf::from("packs"),
            map_cache_dir: PathBuf::from("map_cache"),
            ..Default::default()
        };

        let llm_server = LlmServer::new(config.models_dir.clone(), config.gpu_mode.clone());
        let ml_client = MlClient::new(LlmClient::new(llm_server));
        let telemetry = TelemetryService::new(pool.clone());
        let registry = Arc::new(AnalyzerRegistry::new());
        let worker = WorkerState::new(&registry.names());
        let scheduler = JobScheduler::new(config.upload_dir.clone(), config.thumbnails_dir.clone());
        let model_manager = Arc::new(ModelManager::new(config.models_dir.clone()));
        let pack_manager = Arc::new(PackManager::new(
            config.packs_dir.clone(),
            config.models_dir.clone(),
        ));

        let lan_beacon = Arc::new(crate::services::lan_beacon::LanBeaconService::new(
            "test_peer".to_string(),
            config.port,
        ));

        Arc::new(crate::AppState {
            state_id: crate::next_state_id(),
            config,
            db: crate::db::Db::sqlite(pool),
            background_counts_cache: parking_lot::Mutex::new(None),
            vault_key: parking_lot::RwLock::new([0u8; 32]),
            thumb_inflight: parking_lot::Mutex::new(std::collections::HashMap::new()),

            ml_client,
            telemetry,
            worker,
            scheduler,
            registry,
            model_manager,
            pack_manager,
            lan_beacon,
            mdns: None,
            sync_device: crate::services::sync::SyncDevice(std::sync::Arc::from("test_peer")),
        })
    }

    static VAULT_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn test_argon2id_vault_passcode_lifecycle() {
        let _lock = VAULT_TEST_LOCK.lock().await;
        use crate::routes::settings::{
            reset_vault_rate_limiter, setup_locked_folder, verify_locked_folder,
            LockedFolderSetupRequest, LockedFolderVerifyRequest,
        };
        use axum::extract::{Json, State};

        reset_vault_rate_limiter();
        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());

        // 1. Setup passcode
        let setup_res = setup_locked_folder(
            State(state.clone()),
            Json(LockedFolderSetupRequest {
                passcode: "vaultSecret99".to_string(),
            }),
        )
        .await;
        assert!(setup_res.is_ok());

        // 2. Verify DB stored hash is an Argon2id PHC string
        let stored_hash: String = sqlx::query_scalar(
            "SELECT value FROM settings WHERE key = 'locked_folder_passcode_hash'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(stored_hash.starts_with("$argon2id$"));

        // 3. Verify with correct passcode
        let v_ok = verify_locked_folder(
            State(state.clone()),
            Json(LockedFolderVerifyRequest {
                passcode: "vaultSecret99".to_string(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(v_ok.0.get("verified").and_then(|v| v.as_bool()), Some(true));

        // 4. Verify with incorrect passcode
        let v_bad = verify_locked_folder(
            State(state.clone()),
            Json(LockedFolderVerifyRequest {
                passcode: "wrongSecret".to_string(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(
            v_bad.0.get("verified").and_then(|v| v.as_bool()),
            Some(false)
        );
    }

    #[tokio::test]
    async fn test_argon2id_transparent_migration_from_sha256() {
        let _lock = VAULT_TEST_LOCK.lock().await;
        use crate::routes::settings::{
            reset_vault_rate_limiter, verify_locked_folder, LockedFolderVerifyRequest,
        };
        use axum::extract::{Json, State};
        use sha2::{Digest, Sha256};

        reset_vault_rate_limiter();
        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());

        // Simulate legacy unmigrated state with raw SHA-256 hash
        let legacy_pass = "legacyVaultCode123";
        let mut hasher = Sha256::new();
        hasher.update(legacy_pass.as_bytes());
        let legacy_hash = format!("{:x}", hasher.finalize());

        sqlx::query("INSERT INTO settings (key, value) VALUES ('locked_folder_passcode_hash', ?)")
            .bind(&legacy_hash)
            .execute(&pool)
            .await
            .unwrap();

        // 1. Verify with legacy passcode
        let v_mig = verify_locked_folder(
            State(state.clone()),
            Json(LockedFolderVerifyRequest {
                passcode: legacy_pass.to_string(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(
            v_mig.0.get("verified").and_then(|v| v.as_bool()),
            Some(true)
        );

        // 2. Check that the stored hash was transparently upgraded to Argon2id in SQLite
        let upgraded_hash: String = sqlx::query_scalar(
            "SELECT value FROM settings WHERE key = 'locked_folder_passcode_hash'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(upgraded_hash.starts_with("$argon2id$"));
        assert_ne!(upgraded_hash, legacy_hash);

        // 3. Subsequent verification verifies smoothly against the upgraded Argon2id hash
        let v_second = verify_locked_folder(
            State(state.clone()),
            Json(LockedFolderVerifyRequest {
                passcode: legacy_pass.to_string(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(
            v_second.0.get("verified").and_then(|v| v.as_bool()),
            Some(true)
        );
    }

    #[tokio::test]
    async fn test_vault_passcode_rate_limiting_lockout() {
        let _lock = VAULT_TEST_LOCK.lock().await;
        use crate::routes::settings::{
            reset_vault_rate_limiter, setup_locked_folder, verify_locked_folder,
            LockedFolderSetupRequest, LockedFolderVerifyRequest,
        };
        use axum::extract::{Json, State};
        use axum::http::StatusCode;

        reset_vault_rate_limiter();
        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());

        let _ = setup_locked_folder(
            State(state.clone()),
            Json(LockedFolderSetupRequest {
                passcode: "mySecureVault".to_string(),
            }),
        )
        .await
        .unwrap();

        // 5 consecutive failed attempts
        for i in 1..=5 {
            let res = verify_locked_folder(
                State(state.clone()),
                Json(LockedFolderVerifyRequest {
                    passcode: format!("invalid-{}", i),
                }),
            )
            .await
            .unwrap();
            assert_eq!(res.0.get("verified").and_then(|v| v.as_bool()), Some(false));
        }

        // 6th attempt: should trigger rate-limiting lockout (HTTP 429)
        let lockout_res = verify_locked_folder(
            State(state.clone()),
            Json(LockedFolderVerifyRequest {
                passcode: "mySecureVault".to_string(),
            }),
        )
        .await;

        assert!(lockout_res.is_err());
        let (status, err_msg) = lockout_res.unwrap_err();
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(err_msg.contains("Too many failed attempts"));

        // Reset and verify unlock
        reset_vault_rate_limiter();
        let ok_res = verify_locked_folder(
            State(state.clone()),
            Json(LockedFolderVerifyRequest {
                passcode: "mySecureVault".to_string(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(
            ok_res.0.get("verified").and_then(|v| v.as_bool()),
            Some(true)
        );
    }

    #[tokio::test]
    async fn test_path_traversal_validation() {
        use crate::routes::photos::safe_resolve_library_path;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());

        // Sensitive paths outside library
        let forbidden_paths = ["/etc/passwd", "/etc/shadow", "/var/log/syslog"];
        for path in forbidden_paths {
            if std::path::Path::new(path).exists() {
                let res = safe_resolve_library_path(path, &state).await;
                assert!(res.is_err());
                let (status, _) = res.unwrap_err();
                assert_eq!(status, axum::http::StatusCode::FORBIDDEN);
            }
        }
    }

    #[tokio::test]
    async fn test_lan_beacon_ip_and_nearby() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());

        let local_ip = state.lan_beacon.get_local_ip();
        assert!(!local_ip.is_empty());

        let nearby = state.lan_beacon.get_nearby_peers().await;
        // Initially empty
        assert!(nearby.is_empty());

        let net_info =
            crate::routes::lan_sync::get_network_info(axum::extract::State(state.clone()))
                .await
                .unwrap();
        assert_eq!(net_info.0["port"], state.config.port);
        assert_eq!(net_info.0["local_ip"], local_ip);
    }

    #[tokio::test]
    async fn test_capabilities_registry_and_unload() {
        use crate::routes::capabilities::{
            get_capabilities, toggle_capability, unload_all_capabilities, TogglePayload,
        };
        use axum::extract::{Json, Path, State};

        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());

        let res = get_capabilities(State(state.clone())).await.unwrap();
        let caps = &res.0["capabilities"];
        assert_eq!(caps["core_media"]["state"], "ready");
        assert_eq!(caps["video_editor"]["state"], "ready");
        assert_eq!(caps["easy_share"]["state"], "ready");
        assert!(caps.get("semantic_search").is_some());
        assert!(caps.get("face_recognition").is_some());
        assert!(caps.get("magic_eraser").is_some());
        assert!(caps.get("ocr").is_some());

        assert!(res.0.get("hardware").is_some());
        assert_eq!(res.0["server_mode"], "local_bundled");

        // Toggle feature off
        let toggle_res = toggle_capability(
            State(state.clone()),
            Path("semantic_search".to_string()),
            Json(TogglePayload { enabled: false }),
        )
        .await
        .unwrap();
        assert_eq!(toggle_res.0["enabled"], false);

        // Verify state is now "disabled"
        let res2 = get_capabilities(State(state.clone())).await.unwrap();
        assert_eq!(
            res2.0["capabilities"]["semantic_search"]["state"],
            "disabled"
        );

        // Unload all
        let unload_res = unload_all_capabilities().await.unwrap();
        assert_eq!(unload_res.0["success"], true);
    }

    #[tokio::test]
    async fn test_durable_jobs_lifecycle() {
        use crate::routes::jobs::{cancel_job, list_jobs, prune_jobs, retry_job, JobQueryParams};
        use axum::extract::{Path, Query, State};

        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());

        // Insert a generic system task (photo_id = NULL)
        let row_id: i64 = sqlx::query_scalar(
            r#"
            INSERT INTO background_jobs (job_type, title, status, current_stage, progress_pct, total_items, processed_items)
            VALUES ('model_download', 'Download SigLIP2 Model', 'processing', 'downloading_weights', 45.0, 100, 45)
            RETURNING id;
            "#
        )
        .fetch_one(&state.db)
        .await
        .unwrap();

        // 1. List jobs
        let list_res = list_jobs(
            State(state.clone()),
            Query(JobQueryParams {
                status: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .unwrap();
        let jobs = list_res.0["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0]["title"], "Download SigLIP2 Model");
        assert_eq!(jobs[0]["status"], "processing");
        assert_eq!(jobs[0]["progress_pct"], 45.0);
        assert_eq!(list_res.0["counts"]["processing"], 1);

        // 2. Cancel job
        let cancel_res = cancel_job(State(state.clone()), Path(row_id))
            .await
            .unwrap();
        assert_eq!(cancel_res.0["status"], "cancelled");

        let list_res2 = list_jobs(
            State(state.clone()),
            Query(JobQueryParams {
                status: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(list_res2.0["counts"]["cancelled"], 1);

        // 3. Retry job
        let retry_res = retry_job(State(state.clone()), Path(row_id)).await.unwrap();
        assert_eq!(retry_res.0["status"], "pending");

        // 4. Mark completed and test prune
        sqlx::query("UPDATE background_jobs SET status = 'completed' WHERE id = ?")
            .bind(row_id)
            .execute(&state.db)
            .await
            .unwrap();

        let prune_res = prune_jobs(State(state.clone())).await.unwrap();
        assert_eq!(prune_res.0["pruned_count"], 1);

        let list_res3 = list_jobs(
            State(state.clone()),
            Query(JobQueryParams {
                status: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(list_res3.0["jobs"].as_array().unwrap().len(), 0);
    }

    // ─── Vault encryption-at-rest & reliability schema regression tests ─────

    use std::path::PathBuf;
    use tempfile::TempDir;

    fn make_jpeg_bytes(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
        let _ = color;
        let img = image::DynamicImage::new_rgb8(width, height);
        let mut buf = Vec::new();
        img.write_to(
            &mut std::io::Cursor::new(&mut buf),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
        buf
    }

    async fn insert_test_photo(pool: &crate::db::DbPool, path: &str, locked: bool) -> i64 {
        let insert_result = sqlx::query(
            "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, is_locked) \
             VALUES (?, ?, ?, 100, 100, 1.0, ?)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind("test.jpg")
        .bind(path)
        .bind(locked)
        .execute(pool)
        .await
        .unwrap();
        crate::db::last_insert_id(&insert_result)
    }

    /// GAP 1: the reliability schema must exist — cull/health routes query
    /// these tables/columns unconditionally, so a missing one breaks boot-time
    /// parity for every fresh install.
    #[tokio::test]
    async fn test_reliability_schema_tables_and_columns_exist() {
        let pool = init_db("sqlite::memory:").await.unwrap();

        // library_backups table is writable with the exact columns used by routes
        let res = sqlx::query(
            "INSERT INTO library_backups (filename, path, size_bytes, integrity_status) VALUES (?, ?, ?, ?)",
        )
        .bind("prism_backup_test.db")
        .bind("backups/prism_backup_test.db")
        .bind(1234i64)
        .bind("ok")
        .execute(&pool)
        .await
        .unwrap();
        assert!(crate::db::last_insert_id(&res) > 0);

        let row: (i64, String, Option<chrono::DateTime<chrono::Utc>>) =
            sqlx::query_as("SELECT id, filename, created_at FROM library_backups WHERE id = ?")
                .bind(crate::db::last_insert_id(&res))
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(row.1, "prism_backup_test.db");
        let _ = row.0;
        let _ = row.2;

        // Culling columns accept the tri-state values and ratings used by /cull
        let photo_id = insert_test_photo(&pool, "/tmp/nonexistent.jpg", false).await;
        sqlx::query("UPDATE photos SET cull_status = 'picked', rating = 4, burst_group_id = 'burst_1' WHERE id = ?")
            .bind(photo_id)
            .execute(&pool)
            .await
            .unwrap();
        let (status, rating, burst): (String, i64, String) =
            sqlx::query_as("SELECT cull_status, rating, burst_group_id FROM photos WHERE id = ?")
                .bind(photo_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(status, "picked");
        assert_eq!(rating, 4);
        assert_eq!(burst, "burst_1");

        // Health scanner columns update cleanly
        sqlx::query(&format!(
            "UPDATE photos SET missing_since = {}, last_verified = {} WHERE id = ?",
            crate::db::now(),
            crate::db::now()
        ))
        .bind(photo_id)
        .execute(&pool)
        .await
        .unwrap();
        let missing: Option<chrono::DateTime<chrono::Utc>> =
            sqlx::query_scalar("SELECT missing_since FROM photos WHERE id = ?")
                .bind(photo_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(missing.is_some());

        // Culling indexes exist (used by burst clustering ORDER BY / WHERE paths)
        let indexes: Vec<String> = sqlx::query_as::<_, (String,)>(
            "SELECT name FROM sqlite_master WHERE type = 'index' AND name IN ('idx_photos_cull_status', 'idx_photos_burst_group')",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.0)
        .collect();
        assert_eq!(indexes.len(), 2, "culling indexes missing: {:?}", indexes);
    }

    /// GAP 2 + 3: lock → encrypt-at-rest → decrypt-on-serve → unlock round trip.
    #[tokio::test]
    async fn test_vault_lock_unlock_round_trip_and_decrypt_on_serve() {
        let _lock = VAULT_TEST_LOCK.lock().await;
        use crate::routes::photos_ai::unlock_photo;
        use crate::routes::photos_ai::{toggle_lock, LockRequest};
        use axum::extract::{Json, State};

        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());
        let temp = TempDir::new().unwrap();
        let photo_path = temp.path().join("secret.jpg");
        let original_bytes = make_jpeg_bytes(64, 64, [200, 30, 30]);
        std::fs::write(&photo_path, &original_bytes).unwrap();
        let path_str = photo_path.to_string_lossy().to_string();

        let photo_id = insert_test_photo(&pool, &path_str, false).await;
        let photo_uuid: String = sqlx::query_scalar("SELECT uuid FROM photos WHERE id = ?")
            .bind(photo_id)
            .fetch_one(&pool)
            .await
            .unwrap();

        // Initialize the vault (derives Argon2id key, sets master key) so
        // locking performs real encryption instead of legacy flag-only mode.
        let setup = crate::routes::vault::setup_vault(
            State(state.clone()),
            Json(crate::routes::vault::VaultSetupRequest {
                password: "roundTrip1".to_string(),
                enable_os_escrow: false,
            }),
        )
        .await
        .unwrap();
        assert_eq!(setup.0["status"], "success");

        // The vault manager must hold the unlocked master key after setup.
        assert!(crate::services::vault_crypto::get_vault().is_unlocked());

        // 1. Lock the photo via the handler.
        let lock_res = toggle_lock(
            State(state.clone()),
            axum::extract::Path(photo_uuid.clone()),
            Json(LockRequest {
                lock: true,
                passcode: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(lock_res.0["is_locked"], true);

        // 2. Plaintext must be shredded; ciphertext must exist and differ.
        assert!(!photo_path.exists(), "plaintext original was not shredded");
        let enc_path = PathBuf::from(format!("{}.prism_enc", path_str));
        assert!(
            enc_path.exists(),
            ".prism_enc ciphertext missing after lock"
        );
        let ciphertext = std::fs::read(&enc_path).unwrap();
        assert_ne!(ciphertext, original_bytes);
        assert!(ciphertext.len() > 12, "ciphertext missing nonce prefix");

        // 3. Serving path resolves the ciphertext even though plaintext is gone.
        let resolved = crate::routes::photos::resolve_photo_content_paths(&path_str);
        assert!(resolved.plaintext.is_none());
        assert!(resolved.encrypted.is_some());

        // 4. Unlock restores the exact original bytes and removes ciphertext.
        let unlock_res = unlock_photo(State(state.clone()), axum::extract::Path(photo_uuid))
            .await
            .unwrap();
        assert_eq!(unlock_res.0["is_locked"], false);
        assert!(photo_path.exists(), "plaintext not restored on unlock");
        let restored = std::fs::read(&photo_path).unwrap();
        assert_eq!(
            restored, original_bytes,
            "restored bytes differ from original"
        );
        assert!(!enc_path.exists(), "ciphertext not removed after unlock");
    }

    /// GAP 3: decrypt-on-serve — a locked photo's bytes decrypt in memory via
    /// the vault key and match the original; a wrong key fails closed.
    #[tokio::test]
    async fn test_vaulted_photo_decrypt_matches_original_and_wrong_key_fails() {
        let temp = TempDir::new().unwrap();
        let photo_path = temp.path().join("enc_served.jpg");
        let original = make_jpeg_bytes(32, 32, [10, 120, 250]);
        std::fs::write(&photo_path, &original).unwrap();
        let path_str = photo_path.to_string_lossy().to_string();

        let key = [7u8; 32];
        let wrong_key = [8u8; 32];
        let enc_path = PathBuf::from(format!("{}.prism_enc", path_str));
        crate::services::vault_crypto::VaultManager::encrypt_file(&photo_path, &enc_path, &key)
            .unwrap();
        std::fs::remove_file(&photo_path).unwrap(); // simulate shredded plaintext

        // Resolution must find the ciphertext without the plaintext present.
        let resolved = crate::routes::photos::resolve_photo_content_paths(&path_str);
        assert!(
            resolved.encrypted.is_some(),
            "ciphertext not resolved without plaintext"
        );

        // Decrypt with the right key → exact original bytes.
        let decrypted = crate::services::vault_crypto::VaultManager::decrypt_file(
            resolved.encrypted.as_ref().unwrap(),
            &key,
        )
        .unwrap();
        assert_eq!(decrypted, original);

        // Decrypt with the wrong key → hard failure, never garbage.
        assert!(crate::services::vault_crypto::VaultManager::decrypt_file(
            resolved.encrypted.as_ref().unwrap(),
            &wrong_key,
        )
        .is_err());
    }

    /// Vaulted thumbnails are stored encrypted (.thumb_enc), never as plaintext JPEGs.
    #[tokio::test]
    async fn test_vault_thumbnail_is_encrypted_at_rest() {
        let temp = TempDir::new().unwrap();
        let thumbs = temp.path().join("thumbs");
        let decrypted = make_jpeg_bytes(200, 200, [1, 2, 3]);
        let key = [42u8; 32];

        let enc_thumb = crate::services::thumbnail::generate_vault_thumbnail(
            &decrypted, &thumbs, 999, 400, &key, None,
        )
        .unwrap();

        assert!(enc_thumb.to_string_lossy().ends_with(".thumb_enc"));
        let on_disk = std::fs::read(&enc_thumb).unwrap();
        assert_ne!(on_disk, decrypted, "thumbnail plaintext leaked to disk");
        assert!(on_disk.len() > 12);

        // Second call is a cache hit (same path, no regeneration error).
        let again = crate::services::thumbnail::generate_vault_thumbnail(
            &decrypted, &thumbs, 999, 400, &key, None,
        )
        .unwrap();
        assert_eq!(enc_thumb, again);

        // Serving decrypts back to a valid JPEG at the thumbnail size.
        let plain =
            crate::services::vault_crypto::VaultManager::decrypt_file(&enc_thumb, &key).unwrap();
        let decoded = image::load_from_memory(&plain).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (400u32, 400u32));
    }

    /// Verifies that generate_thumbnail respects caller's requested size
    /// even when quality preset is provided (fixing the preset override bug).
    #[tokio::test]
    async fn test_thumbnail_respects_requested_dimension_with_preset() {
        let temp = TempDir::new().unwrap();
        let thumbs = temp.path().join("thumbs");
        let source_dir = temp.path().join("source");
        std::fs::create_dir_all(&source_dir).unwrap();
        let source_file = source_dir.join("photo.jpg");

        let raw_jpeg = make_jpeg_bytes(1000, 500, [100, 150, 200]);
        std::fs::write(&source_file, raw_jpeg).unwrap();

        // Request 800px with "balanced" preset
        let thumb_800 = crate::services::thumbnail::generate_thumbnail(
            &source_file,
            &thumbs,
            123,
            800,
            Some("balanced"),
        )
        .unwrap();

        assert!(thumb_800.to_string_lossy().ends_with("123_thumb_800.jpg"));
        let decoded = image::open(&thumb_800).unwrap();
        assert_eq!(decoded.width(), 800);
        assert_eq!(decoded.height(), 400);

        // Request 256px with "quality" preset (95% quality, 256px max dim)
        let thumb_256 = crate::services::thumbnail::generate_thumbnail(
            &source_file,
            &thumbs,
            123,
            256,
            Some("quality"),
        )
        .unwrap();

        assert!(thumb_256.to_string_lossy().ends_with("123_thumb_256.jpg"));
        let decoded_256 = image::open(&thumb_256).unwrap();
        assert_eq!(decoded_256.width(), 256);
        assert_eq!(decoded_256.height(), 128);
    }

    // ── Watch folder & purge folder ───────────────────────────────────────

    use crate::services::importer::{expand_tilde, import_file};
    use crate::services::watcher::{collect_media_files, is_path_excluded};

    /// Like `create_test_state`, but with `thumbnails_dir` pointed at a test
    /// temp dir so nothing is written to the repo-relative ./thumbnails.
    fn create_test_state_with_thumbs(
        pool: crate::db::DbPool,
        thumbnails_dir: PathBuf,
    ) -> std::sync::Arc<crate::AppState> {
        create_test_state_with_dirs(pool, PathBuf::from("uploads"), thumbnails_dir)
    }

    /// Fully parameterized test state: both media roots point at temp dirs.
    pub(crate) fn create_test_state_with_dirs(
        pool: crate::db::DbPool,
        uploads_dir: PathBuf,
        thumbnails_dir: PathBuf,
    ) -> std::sync::Arc<crate::AppState> {
        use crate::config::Config;
        use crate::services::llm_client::LlmClient;
        use crate::services::llm_server::LlmServer;
        use crate::services::ml_client::MlClient;
        use crate::services::model_manager::ModelManager;
        use crate::services::packs::PackManager;
        use crate::services::telemetry::TelemetryService;
        use crate::services::worker::{AnalyzerRegistry, JobScheduler, WorkerState};
        use std::sync::Arc;

        let config = Config {
            port: 8269,
            host: "127.0.0.1".to_string(),
            database_url: "sqlite::memory:".to_string(),
            upload_dir: uploads_dir,
            thumbnails_dir,
            api_key: None,
            gpu_mode: "cpu".to_string(),
            models_dir: PathBuf::from("models"),
            packs_dir: PathBuf::from("packs"),
            map_cache_dir: PathBuf::from("map_cache"),
            ..Default::default()
        };

        let llm_server = LlmServer::new(config.models_dir.clone(), config.gpu_mode.clone());
        let ml_client = MlClient::new(LlmClient::new(llm_server));
        let telemetry = TelemetryService::new(pool.clone());
        let registry = Arc::new(AnalyzerRegistry::new());
        let worker = WorkerState::new(&registry.names());
        let scheduler = JobScheduler::new(config.upload_dir.clone(), config.thumbnails_dir.clone());
        let model_manager = Arc::new(ModelManager::new(config.models_dir.clone()));
        let pack_manager = Arc::new(PackManager::new(
            config.packs_dir.clone(),
            config.models_dir.clone(),
        ));
        let lan_beacon = Arc::new(crate::services::lan_beacon::LanBeaconService::new(
            "test_peer".to_string(),
            config.port,
        ));

        Arc::new(crate::AppState {
            state_id: crate::next_state_id(),
            config,
            db: crate::db::Db::sqlite(pool),
            background_counts_cache: parking_lot::Mutex::new(None),
            vault_key: parking_lot::RwLock::new([0u8; 32]),
            thumb_inflight: parking_lot::Mutex::new(std::collections::HashMap::new()),

            ml_client,
            telemetry,
            worker,
            scheduler,
            registry,
            model_manager,
            pack_manager,
            lan_beacon,
            mdns: None,
            sync_device: crate::services::sync::SyncDevice(std::sync::Arc::from("test_peer")),
        })
    }

    /// Helper: writes fake media files into a temp tree and indexes one via
    /// the shared importer.
    async fn seed_watched_tree(dir: &std::path::Path) -> (Vec<PathBuf>, PathBuf) {
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let files = vec![
            dir.join("a.jpg"),
            dir.join("b.png"),
            sub.join("c.jpg"),
            dir.join("notes.txt"), // non-media: must never be imported
            dir.join(".hidden.jpg"),
            dir.join("x.prism_enc"),
        ];
        for (i, f) in files.iter().enumerate() {
            let bytes = if f.extension().and_then(|e| e.to_str()) == Some("png") {
                make_png_bytes(20 + i as u32, 20)
            } else {
                make_jpeg_bytes(30 + i as u32, 30, [i as u8, 40, 90])
            };
            std::fs::write(f, bytes).unwrap();
        }
        (files, sub)
    }

    fn make_png_bytes(width: u32, height: u32) -> Vec<u8> {
        let img = image::DynamicImage::new_rgb8(width, height);
        let mut buf = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .unwrap();
        buf
    }

    #[tokio::test]
    async fn test_importer_imports_in_place_and_dedupes() {
        let temp = TempDir::new().unwrap();
        let pool = init_db("sqlite::memory:").await.unwrap();
        // Point thumbnails at a temp dir so the test never writes to ./thumbnails.
        let thumbs = temp.path().join("thumbs");
        std::fs::create_dir_all(&thumbs).unwrap();
        let state = create_test_state_with_thumbs(pool.clone(), thumbs);

        let media = temp.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let photo_path = media.join("pic.jpg");
        std::fs::write(&photo_path, make_jpeg_bytes(80, 60, [10, 20, 30])).unwrap();

        // First import: new row, in place (original file still at its path).
        let (photo, newly) = import_file(&state, &photo_path).await.unwrap();
        assert!(newly);
        assert_eq!(photo.path, photo_path.to_string_lossy().to_string());
        assert!(photo_path.exists(), "import must not move or copy the file");
        assert_eq!(photo.file_type, "image");

        // Second import of the same path: dedupe, not a duplicate row.
        let (again, newly2) = import_file(&state, &photo_path).await.unwrap();
        assert!(!newly2);
        assert_eq!(again.id, photo.id);
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1, "path-dedupe must prevent duplicate rows");

        // Video extension is classified as a video row.
        let vid = media.join("clip.mp4");
        std::fs::write(&vid, b"fake video bytes").unwrap();
        let (vphoto, vnewly) = import_file(&state, &vid).await.unwrap();
        assert!(vnewly);
        assert_eq!(vphoto.file_type, "video");

        // expand_tilde resolves $HOME paths. HOME is process-global, so it is
        // restored immediately: leaking it breaks every concurrent test that
        // resolves a config or data directory.
        let previous_home = std::env::var_os("HOME");
        std::env::set_var("HOME", "/home/testuser");
        assert_eq!(
            expand_tilde("~/Pictures"),
            PathBuf::from("/home/testuser/Pictures")
        );
        match previous_home {
            Some(value) => std::env::set_var("HOME", value),
            None => std::env::remove_var("HOME"),
        }
        assert_eq!(expand_tilde("/abs/path"), PathBuf::from("/abs/path"));
    }

    #[tokio::test]
    async fn test_import_file_checked_and_upload_photo() {
        use crate::routes::photos::upload::{
            expand_directory, upload_photo, ExpandDirectoryRequest,
        };
        use crate::services::importer::{
            ensure_importable_media_path, import_file_checked, is_sensitive_path,
        };
        use axum::http::HeaderMap;
        use std::path::Path;

        let temp = TempDir::new().unwrap();
        let pool = init_db("sqlite::memory:").await.unwrap();
        let thumbs = temp.path().join("thumbs");
        let uploads = temp.path().join("uploads");
        std::fs::create_dir_all(&thumbs).unwrap();
        std::fs::create_dir_all(&uploads).unwrap();
        let state = create_test_state_with_dirs(pool.clone(), uploads, thumbs);

        // 1. is_sensitive_path checks
        assert!(is_sensitive_path(Path::new("/home/user/.ssh/id_rsa.jpg")));
        assert!(is_sensitive_path(Path::new(
            "/home/user/.hidden_folder/pic.jpg"
        )));
        assert!(is_sensitive_path(Path::new("/home/user/vault.prism_enc")));
        assert!(is_sensitive_path(Path::new("/home/user/prism.db")));
        assert!(!is_sensitive_path(Path::new(
            "/home/user/Pictures/photo.jpg"
        )));

        // 2. ensure_importable_media_path validates media files
        let media_dir = temp.path().join("user_photos");
        std::fs::create_dir_all(&media_dir).unwrap();
        let good_pic = media_dir.join("sample.jpg");
        std::fs::write(&good_pic, make_jpeg_bytes(40, 40, [1, 2, 3])).unwrap();

        let validated = ensure_importable_media_path(&state, &good_pic)
            .await
            .unwrap();
        assert_eq!(validated, good_pic.canonicalize().unwrap());

        // Rejects non-media files (.txt)
        let txt_file = media_dir.join("notes.txt");
        std::fs::write(&txt_file, b"some text").unwrap();
        assert!(ensure_importable_media_path(&state, &txt_file)
            .await
            .is_err());

        // Rejects non-existent files
        let missing = media_dir.join("missing.jpg");
        assert!(ensure_importable_media_path(&state, &missing)
            .await
            .is_err());

        // 3. import_file_checked indexes valid media in place
        let (photo, newly) = import_file_checked(&state, &good_pic).await.unwrap();
        assert!(newly);
        assert_eq!(
            photo.path,
            good_pic.canonicalize().unwrap().to_string_lossy()
        );

        // 4. upload_photo via JSON payload
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::CONTENT_TYPE,
            "application/json".parse().unwrap(),
        );
        let good_pic2 = media_dir.join("sample2.jpg");
        std::fs::write(&good_pic2, make_jpeg_bytes(40, 40, [4, 5, 6])).unwrap();
        let json_body = serde_json::json!({ "file_path": good_pic2.to_string_lossy().to_string() });
        let res = upload_photo(
            axum::extract::State(state.clone()),
            headers,
            bytes::Bytes::from(serde_json::to_vec(&json_body).unwrap()),
        )
        .await
        .unwrap();
        assert_eq!(res.0.filename, "sample2.jpg");

        // 5. upload_photo via multipart FormData
        let boundary = "----TestBoundary12345";
        let mut multipart_headers = HeaderMap::new();
        multipart_headers.insert(
            axum::http::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}")
                .parse()
                .unwrap(),
        );
        let jpeg_bytes = make_jpeg_bytes(30, 30, [7, 8, 9]);
        let mut multipart_body = Vec::new();
        multipart_body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        multipart_body.extend_from_slice(
            b"Content-Disposition: form-data; name=\"file\"; filename=\"mobile_upload.jpg\"\r\n",
        );
        multipart_body.extend_from_slice(b"Content-Type: image/jpeg\r\n\r\n");
        multipart_body.extend_from_slice(&jpeg_bytes);
        multipart_body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let multi_res = upload_photo(
            axum::extract::State(state.clone()),
            multipart_headers,
            bytes::Bytes::from(multipart_body),
        )
        .await
        .unwrap();
        assert!(multi_res.0.filename.ends_with(".jpg"));

        // 6. expand_directory lists media in directory
        let expand_req = ExpandDirectoryRequest {
            file_path: media_dir.to_string_lossy().to_string(),
            recursive: true,
        };
        let expand_res = expand_directory(axum::extract::Json(expand_req))
            .await
            .unwrap();
        let files = expand_res.0["files"].as_array().unwrap();
        assert!(files.len() >= 2);
    }

    /// The resumable protocol: a partial upload keeps its bytes, a retried
    /// chunk is detected by its offset, and `complete` indexes the assembled
    /// file through the same importer as the one-shot multipart route.
    #[tokio::test]
    async fn test_chunked_upload_session_resumes_and_completes() {
        use crate::routes::photos::upload_session::{
            cancel_upload, complete_upload, init_upload, upload_chunk, InitRequest,
        };
        use axum::http::{HeaderMap, StatusCode};

        let temp = TempDir::new().unwrap();
        let pool = init_db("sqlite::memory:").await.unwrap();
        let uploads = temp.path().join("uploads");
        let thumbs = temp.path().join("thumbs");
        std::fs::create_dir_all(&uploads).unwrap();
        std::fs::create_dir_all(&thumbs).unwrap();
        let state = create_test_state_with_dirs(pool.clone(), uploads, thumbs);

        let bytes = make_jpeg_bytes(64, 48, [9, 9, 9]);
        let total = bytes.len();
        let half = total / 2;

        // 1. init: a fresh session starts at zero.
        let init = init_upload(
            axum::extract::State(state.clone()),
            axum::extract::Json(InitRequest {
                filename: "phone_video.jpg".to_string(),
                mime_type: Some("image/jpeg".to_string()),
                size: Some(total as u64),
                client_id: Some("media-abc".to_string()),
            }),
        )
        .await
        .unwrap()
        .0;
        let session = init["session_id"].as_str().unwrap().to_string();
        assert_eq!(init["received_bytes"], 0);
        assert_eq!(init["resumed"], false);

        // 2. half a file, then a retry of the same chunk is rejected.
        let headers = HeaderMap::new();
        let first = upload_chunk(
            axum::extract::State(state.clone()),
            axum::extract::Path(session.clone()),
            headers.clone(),
            bytes::Bytes::from(bytes[..half].to_vec()),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(first["received_bytes"], half as u64);

        let mut offset_headers = HeaderMap::new();
        offset_headers.insert("x-upload-offset", "0".parse().unwrap());
        let mismatch = upload_chunk(
            axum::extract::State(state.clone()),
            axum::extract::Path(session.clone()),
            offset_headers,
            bytes::Bytes::from(bytes[..half].to_vec()),
        )
        .await;
        assert_eq!(mismatch.unwrap_err().0, StatusCode::CONFLICT);

        // 3. re-init with the same client id resumes at the server's count.
        let resume = init_upload(
            axum::extract::State(state.clone()),
            axum::extract::Json(InitRequest {
                filename: "phone_video.jpg".to_string(),
                mime_type: None,
                size: Some(total as u64),
                client_id: Some("media-abc".to_string()),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(resume["session_id"], session.as_str());
        assert_eq!(resume["received_bytes"], half as u64);
        assert_eq!(resume["resumed"], true);

        // 4. completing early is an error, not a truncated photo.
        let early = complete_upload(
            axum::extract::State(state.clone()),
            axum::extract::Path(session.clone()),
        )
        .await;
        assert_eq!(early.unwrap_err().0, StatusCode::BAD_REQUEST);

        // 5. the rest, then complete indexes the file.
        let _ = upload_chunk(
            axum::extract::State(state.clone()),
            axum::extract::Path(session.clone()),
            headers,
            bytes::Bytes::from(bytes[half..].to_vec()),
        )
        .await
        .unwrap();
        let photo = complete_upload(
            axum::extract::State(state.clone()),
            axum::extract::Path(session.clone()),
        )
        .await
        .unwrap()
        .0;
        assert!(photo.filename.starts_with("upload_"));
        assert_eq!(photo.file_size, Some(total as i64));

        // 6. the session is gone afterwards: completing twice is a 404.
        let again = complete_upload(
            axum::extract::State(state.clone()),
            axum::extract::Path(session.clone()),
        )
        .await;
        assert_eq!(again.unwrap_err().0, StatusCode::NOT_FOUND);

        // 7. a cancelled session is dropped too.
        let second = init_upload(
            axum::extract::State(state.clone()),
            axum::extract::Json(InitRequest {
                filename: "x.jpg".to_string(),
                mime_type: None,
                size: None,
                client_id: None,
            }),
        )
        .await
        .unwrap()
        .0;
        let second_id = second["session_id"].as_str().unwrap().to_string();
        let cancelled = cancel_upload(
            axum::extract::State(state.clone()),
            axum::extract::Path(second_id.clone()),
        )
        .await
        .unwrap();
        assert_eq!(cancelled, StatusCode::NO_CONTENT);
        let gone = cancel_upload(
            axum::extract::State(state.clone()),
            axum::extract::Path(second_id),
        )
        .await;
        assert_eq!(gone.unwrap_err().0, StatusCode::NOT_FOUND);

        // 8. a session id that is not a UUID never touches the filesystem.
        let bad = complete_upload(
            axum::extract::State(state.clone()),
            axum::extract::Path("../../etc".to_string()),
        )
        .await;
        assert_eq!(bad.unwrap_err().0, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_watcher_scan_respects_exclusions_toggle_and_artifacts() {
        let temp = TempDir::new().unwrap();
        let pool = init_db("sqlite::memory:").await.unwrap();
        let thumbs = temp.path().join("thumbs");
        std::fs::create_dir_all(&thumbs).unwrap();
        let state = create_test_state_with_thumbs(pool.clone(), thumbs);

        let watched = temp.path().join("watched");
        let excluded_sub = watched.join("private");
        std::fs::create_dir_all(&excluded_sub).unwrap();
        let (_files, _sub) = seed_watched_tree(&watched).await;
        let secret = excluded_sub.join("secret.jpg");
        std::fs::write(&secret, make_jpeg_bytes(50, 50, [9, 9, 9])).unwrap();

        // Simulate a pre-exclusion library state: index everything the
        // collector finds with no exclusion list (a.jpg, b.png, secret.jpg,
        // sub/c.jpg) — exactly 4 media files in the tree.
        let mut discovered = Vec::new();
        collect_media_files(&watched, &[], &mut discovered);
        discovered.sort();
        for f in &discovered {
            import_file(&state, f).await.unwrap();
        }
        let indexed: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(indexed, 4, "importer must index exactly the 4 media files");

        // Collect with exclusion of watched/private → only top-level media.
        let excluded = vec![excluded_sub.clone()];
        let mut found = Vec::new();
        collect_media_files(&watched, &excluded, &mut found);
        found.sort();
        let names: Vec<String> = found
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert!(names.contains(&"a.jpg".to_string()), "got {:?}", names);
        assert!(names.contains(&"b.png".to_string()), "got {:?}", names);
        assert!(names.contains(&"c.jpg".to_string()), "got {:?}", names);
        assert!(
            !names.contains(&"notes.txt".to_string()),
            "non-media must be skipped"
        );
        assert!(
            !names.contains(&"secret.jpg".to_string()),
            "excluded root leaked"
        );
        assert!(
            !names.contains(&".hidden.jpg".to_string()),
            "hidden file leaked"
        );
        assert!(
            !names.contains(&"x.prism_enc".to_string()),
            "vault artifact leaked"
        );
        assert!(is_path_excluded(&secret, &excluded));
        assert!(!is_path_excluded(&watched.join("a.jpg"), &excluded));

        // Exclusions come from the excluded_folders setting, tilde-expanded.
        sqlx::query("INSERT INTO settings (key, value) VALUES ('watched_folders', ?)")
            .bind(serde_json::json!([watched.to_string_lossy()]).to_string())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('excluded_folders', ?)")
            .bind(serde_json::json!([excluded_sub.to_string_lossy()]).to_string())
            .execute(&pool)
            .await
            .unwrap();

        // Purge-folder honors the exact-prefix scope: /watched does NOT match
        // a sibling /watched_other, and purging cleans relational data.
        let sibling = watched.parent().unwrap().join("watched_other");
        std::fs::create_dir_all(&sibling).unwrap();
        let sib_photo = sibling.join("sib.jpg");
        std::fs::write(&sib_photo, make_jpeg_bytes(40, 40, [1, 1, 1])).unwrap();
        let (sib, _) = import_file(&state, &sib_photo).await.unwrap();

        use crate::routes::settings::{purge_folder, PurgeFolderRequest};
        use axum::extract::{Json, State};
        let res = purge_folder(
            State(state.clone()),
            Json(PurgeFolderRequest {
                folder_path: watched.to_string_lossy().to_string(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(
            res.0.get("status").and_then(|v| v.as_str()),
            Some("success")
        );
        let deleted = res.0.get("deleted_count").and_then(|v| v.as_i64()).unwrap();
        assert_eq!(
            deleted, 4,
            "a.jpg, b.png, c.jpg, private/secret.jpg — got {:?}",
            res.0
        );

        // Sibling folder sharing a string prefix must survive.
        let sib_left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE id = ?")
            .bind(sib.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(sib_left, 1, "sibling prefix over-match");

        // Relational cleanup happened for the purged photos.
        let orphan_jobs: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM background_jobs WHERE photo_id NOT IN (SELECT id FROM photos)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(orphan_jobs, 0, "background_jobs orphans after purge");
    }

    /// Watcher status snapshot reflects a completed scan and the rescan
    /// request signal is accepted without error.
    #[tokio::test]
    async fn test_watcher_status_and_manual_rescan() {
        let temp = TempDir::new().unwrap();
        let pool = init_db("sqlite::memory:").await.unwrap();
        let thumbs = temp.path().join("thumbs");
        std::fs::create_dir_all(&thumbs).unwrap();
        let state = create_test_state_with_thumbs(pool.clone(), thumbs);

        // Register a watched folder with one importable file.
        let watched = temp.path().join("watched");
        std::fs::create_dir_all(&watched).unwrap();
        let photo = watched.join("img.jpg");
        std::fs::write(&photo, make_jpeg_bytes(60, 60, [5, 5, 5])).unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('watched_folders', ?)")
            .bind(serde_json::json!([watched.to_string_lossy()]).to_string())
            .execute(&pool)
            .await
            .unwrap();

        // Before any scan: not scanning, zero counters.
        let before = crate::services::watcher::snapshot_status();
        assert!(!before.is_scanning);

        // Manual scan imports the file and records a summary.
        crate::services::watcher::run_scan(&state, true).await;
        let after = crate::services::watcher::snapshot_status();
        assert!(!after.is_scanning, "scanning flag must clear after finish");
        assert_eq!(after.last_scan_imported, 1, "manual scan summary");
        assert!(after.last_scan_manual);
        assert!(after.last_scan_finished_ms > 0);
        assert!(after.total_imported >= 1);

        // Idempotent: rescanning imports nothing new (already-indexed paths
        // are filtered out pre-import, so the summary is clean 0/0).
        crate::services::watcher::run_scan(&state, true).await;
        let again = crate::services::watcher::snapshot_status();
        assert_eq!(again.last_scan_imported, 0, "dedupe on rescan");
        assert_eq!(
            again.total_imported, after.total_imported,
            "total unchanged on rescan"
        );

        // Endpoint handlers serialize the snapshot and accept a rescan request.
        use axum::response::IntoResponse;
        let res = crate::routes::settings::get_watcher_status()
            .await
            .into_response();
        assert!(res.status().is_success());
        let res = crate::routes::settings::request_watcher_rescan()
            .await
            .into_response();
        assert!(res.status().is_success());
    }

    /// A settings profile round-trips through export → import, but never
    /// carries machine-specific storage paths.
    #[tokio::test]
    async fn test_settings_profile_export_import() {
        use crate::routes::settings::{
            get_settings_profile, import_settings_profile, ImportSettingsProfileRequest,
        };
        use axum::extract::{Json, State};

        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());

        let mut config = crate::services::app_config::load(&pool).await;
        config.upload_dir = Some("/mnt/elsewhere/uploads".to_string());
        config.gpu_mode = Some("cuda".to_string());
        crate::services::app_config::save(&pool, &config)
            .await
            .unwrap();

        let exported = get_settings_profile(State(state.clone())).await.0;
        assert_eq!(exported["format"], "prismprofile");
        assert_eq!(exported["config"]["gpu_mode"], "cuda");
        assert!(
            exported["config"]["upload_dir"].is_null(),
            "storage paths must not travel in a profile"
        );

        // Mutate the live config, then import the old profile back.
        config.gpu_mode = Some("cpu".to_string());
        crate::services::app_config::save(&pool, &config)
            .await
            .unwrap();
        let _ = import_settings_profile(
            State(state.clone()),
            Json(ImportSettingsProfileRequest {
                profile: exported.clone(),
                only_missing: false,
            }),
        )
        .await
        .unwrap();
        let reloaded = crate::services::app_config::load(&pool).await;
        assert_eq!(reloaded.gpu_mode.as_deref(), Some("cuda"));
        assert_eq!(
            reloaded.upload_dir.as_deref(),
            Some("/mnt/elsewhere/uploads"),
            "import must not touch the local storage paths"
        );
    }

    // ── Media streaming: HTTP Range + path allowlist ──────────────────────

    #[test]
    /// test_parse_byte_range_cases - Tests parse byte range cases.
    fn test_parse_byte_range_cases() {
        use crate::services::media_stream::{parse_byte_range, RangeRequest};

        assert_eq!(
            parse_byte_range("bytes=0-499", 1000),
            RangeRequest::Partial { start: 0, end: 499 }
        );
        assert_eq!(
            parse_byte_range("bytes=500-", 1000),
            RangeRequest::Partial {
                start: 500,
                end: 999
            }
        );
        assert_eq!(
            parse_byte_range("bytes=-10", 1000),
            RangeRequest::Partial {
                start: 990,
                end: 999
            }
        );
        // End clamped to file length
        assert_eq!(
            parse_byte_range("bytes=900-5000", 1000),
            RangeRequest::Partial {
                start: 900,
                end: 999
            }
        );
        // Start past EOF → 416
        assert_eq!(
            parse_byte_range("bytes=2000-", 1000),
            RangeRequest::Unsatisfiable
        );
        assert_eq!(parse_byte_range("bytes=0-", 0), RangeRequest::Unsatisfiable);
        // Ignorable headers → serve full body
        assert_eq!(
            parse_byte_range("bytes=0-10,20-30", 1000),
            RangeRequest::Full
        );
        assert_eq!(parse_byte_range("bytes=abc-xyz", 1000), RangeRequest::Full);
        assert_eq!(parse_byte_range("items=0-10", 1000), RangeRequest::Full);
        assert_eq!(parse_byte_range("bytes=500-100", 1000), RangeRequest::Full);
    }

    #[tokio::test]
    /// test_serve_seekable_file_http_range - Tests serve seekable file http range.
    async fn test_serve_seekable_file_http_range() {
        use axum::body::Body;
        use axum::extract::State;
        use axum::http::{header, HeaderMap, Request, StatusCode};
        use axum::routing::get;
        use axum::Router;
        use http_body_util::BodyExt;
        use std::path::PathBuf;
        use tower::ServiceExt;

        use crate::services::media_stream::serve_seekable_file;

        let temp = TempDir::new().unwrap();
        let file = temp.path().join("clip.mp4");
        let data: Vec<u8> = (0..1024u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&file, &data).unwrap();

        /// h - Performs h.
        async fn h(
            State(p): State<PathBuf>,
            headers: HeaderMap,
        ) -> Result<axum::response::Response, (StatusCode, String)> {
            serve_seekable_file(&headers, p).await
        }
        let app = Router::new().route("/f", get(h)).with_state(file.clone());

        // 1. No Range → 200 full body, advertises Accept-Ranges.
        let res = app
            .clone()
            .oneshot(Request::builder().uri("/f").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers().get(header::ACCEPT_RANGES).unwrap(), "bytes");
        assert_eq!(res.headers().get(header::CONTENT_LENGTH).unwrap(), "1024");
        let body = res.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], &data[..]);

        // 2. Explicit range → 206 with exact slice and Content-Range.
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/f")
                    .header(header::RANGE, "bytes=100-199")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            res.headers().get(header::CONTENT_RANGE).unwrap(),
            "bytes 100-199/1024"
        );
        assert_eq!(res.headers().get(header::CONTENT_LENGTH).unwrap(), "100");
        let body = res.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], &data[100..200]);

        // 3. Open-ended range → tail of file.
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/f")
                    .header(header::RANGE, "bytes=900-")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
        let body = res.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], &data[900..]);

        // 4. Suffix range → last 10 bytes.
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/f")
                    .header(header::RANGE, "bytes=-10")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
        let body = res.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], &data[1014..]);

        // 5. Unsatisfiable range → 416 with Content-Range: bytes */len.
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/f")
                    .header(header::RANGE, "bytes=2000-3000")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(
            res.headers().get(header::CONTENT_RANGE).unwrap(),
            "bytes */1024"
        );

        // 6. Malformed range header → ignored, full body (never breaks playback).
        let res = app
            .oneshot(
                Request::builder()
                    .uri("/f")
                    .header(header::RANGE, "bytes=???")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    #[tokio::test]
    /// test_stream_route_allowlist - Tests stream route allowlist.
    async fn test_stream_route_allowlist() {
        use axum::http::{HeaderMap, StatusCode};
        use std::path::Path;

        use crate::services::media_stream::{serve_stream_route, under_allowed_roots};

        let pool = init_db("sqlite::memory:").await.unwrap();
        let temp = TempDir::new().unwrap();
        let thumbs = temp.path().join("thumbs");
        let uploads = temp.path().join("uploads");
        std::fs::create_dir_all(&thumbs).unwrap();
        std::fs::create_dir_all(&uploads).unwrap();

        let state = create_test_state_with_dirs(pool.clone(), uploads.clone(), thumbs.clone());

        // 1. Media under a configured root is served.
        let video = uploads.join("a.mov");
        std::fs::write(&video, b"movdata").unwrap();
        let res = serve_stream_route(&state, HeaderMap::new(), &video.to_string_lossy()).await;
        assert!(res.is_ok(), "file under upload_dir must be streamable");

        // 2. Sensitive files are refused even when passed directly.
        let db_file = uploads.join("prism.db");
        std::fs::write(&db_file, b"sqlite").unwrap();
        let err = serve_stream_route(&state, HeaderMap::new(), &db_file.to_string_lossy())
            .await
            .unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);

        let key_file = thumbs.join(".prism-vault.key");
        std::fs::write(&key_file, b"secret").unwrap();
        let err = serve_stream_route(&state, HeaderMap::new(), &key_file.to_string_lossy())
            .await
            .unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);

        // 3. Files outside every root (and not DB-registered) are refused.
        let outside = temp.path().join("private.mp4");
        std::fs::write(&outside, b"sneaky").unwrap();
        let err = serve_stream_route(&state, HeaderMap::new(), &outside.to_string_lossy())
            .await
            .unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);

        // 4. A path traversal through .. that lands outside roots is refused
        // (canonicalization happens before the check, so `..` cannot escape).
        let traverse = format!("{}/../../etc/passwd", uploads.to_string_lossy());
        let result = serve_stream_route(&state, HeaderMap::new(), &traverse).await;
        assert!(result.is_err());

        // 5. A directory (not a file) is refused rather than streamed.
        let dir_err = serve_stream_route(&state, HeaderMap::new(), &uploads.to_string_lossy())
            .await
            .unwrap_err();
        assert_eq!(dir_err.0, StatusCode::NOT_FOUND);

        // 6. under_allowed_roots: symlinked/`..`-laden paths resolve before
        // the check, so escapes are visible.
        assert!(under_allowed_roots(
            &uploads.join("a.mov"),
            &[uploads.clone()]
        ));
        assert!(!under_allowed_roots(
            Path::new("/etc/passwd"),
            &[uploads.clone()]
        ));
    }

    #[tokio::test]
    /// test_stream_route_serves_db_registered_photos - Tests stream route serves db registered photos.
    async fn test_stream_route_serves_db_registered_photos() {
        use axum::http::HeaderMap;

        use crate::services::media_stream::serve_stream_route;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let temp = TempDir::new().unwrap();
        let thumbs = temp.path().join("thumbs");
        std::fs::create_dir_all(&thumbs).unwrap();
        let state = create_test_state_with_thumbs(pool.clone(), thumbs);

        // A library video living outside the app dirs, registered in the DB.
        let library = temp.path().join("library");
        std::fs::create_dir_all(&library).unwrap();
        let video = library.join("holiday.mp4");
        std::fs::write(&video, vec![7u8; 512]).unwrap();
        sqlx::query(
            "INSERT INTO photos (filename, path, width, height, aspect_ratio, is_locked) VALUES (?, ?, 1920, 1080, 1.777, 0)"
        )
        .bind("holiday.mp4")
        .bind(video.to_string_lossy().as_ref())
        .execute(&pool)
        .await
        .unwrap();

        let res = serve_stream_route(&state, HeaderMap::new(), &video.to_string_lossy()).await;
        assert!(
            res.is_ok(),
            "DB-registered unlocked photo paths must be streamable"
        );
    }

    #[tokio::test]
    /// test_siglip_batch_embeddings - Verifies SigLIP embed_images_batch produces length 768 normalized embeddings.
    async fn test_siglip_batch_embeddings() {
        use crate::services::siglip::get_engine;

        let engine = match get_engine() {
            Ok(e) => e,
            Err(e) => {
                eprintln!("Skipping SigLIP batch test: {}", e);
                return;
            }
        };

        // Edge case: empty input returns empty vector
        let empty_res = engine
            .embed_images_batch(&[])
            .expect("Empty batch should succeed");
        assert!(empty_res.is_empty(), "Empty input must return empty vector");

        let pet_paths = [
            "../frontend/public/sample_images/pet.png",
            "../sample_images/pet.png",
            "frontend/public/sample_images/pet.png",
            "sample_images/pet.png",
        ];
        let nature_paths = [
            "../frontend/public/sample_images/nature.png",
            "../sample_images/nature.png",
            "frontend/public/sample_images/nature.png",
            "sample_images/nature.png",
        ];

        let pet_path = pet_paths.iter().find(|p| std::path::Path::new(p).exists());
        let nature_path = nature_paths
            .iter()
            .find(|p| std::path::Path::new(p).exists());

        if let (Some(p1), Some(p2)) = (pet_path, nature_path) {
            // Test batch with valid images and a non-existent path that should be skipped gracefully
            let batch_input = [*p1, *p2, "non_existent_image_test_path.jpg"];
            let embeddings = engine
                .embed_images_batch(&batch_input)
                .expect("Batch embedding failed");

            // Non-existent path is skipped, so 2 embeddings returned
            assert_eq!(
                embeddings.len(),
                2,
                "Expected 2 valid embeddings from 2 valid paths"
            );

            for (idx, emb) in embeddings.iter().enumerate() {
                assert_eq!(emb.len(), 768, "Embedding {} length must be 768", idx);
                let norm: f32 = emb.iter().map(|&x| x * x).sum::<f32>().sqrt();
                assert!(
                    (norm - 1.0).abs() < 1e-4,
                    "Embedding {} must be L2-normalized, got {}",
                    idx,
                    norm
                );
            }

            // Verify individual embed_image matches the batch result
            let single_emb = engine.embed_image(p1).expect("Single embed_image failed");
            assert_eq!(single_emb.len(), 768);
            let diff: f32 = single_emb
                .iter()
                .zip(embeddings[0].iter())
                .map(|(a, b)| (a - b).abs())
                .sum();
            assert!(
                diff < 1e-4,
                "Batch embedding should match single embedding, diff: {}",
                diff
            );
        } else if let Some(p1) = pet_path {
            let batch_input = [*p1, *p1];
            let embeddings = engine
                .embed_images_batch(&batch_input)
                .expect("Batch embedding failed");
            assert_eq!(embeddings.len(), 2);
            for emb in &embeddings {
                assert_eq!(emb.len(), 768);
                let norm: f32 = emb.iter().map(|&x| x * x).sum::<f32>().sqrt();
                assert!((norm - 1.0).abs() < 1e-4);
            }
        }
    }

    #[tokio::test]
    async fn test_quicklook_info_and_open_in_prism() {
        use crate::routes::quicklook::{
            open_in_prism, quicklook_info, OpenInPrismRequest, QuickLookQuery,
        };
        use axum::extract::{Json, Query, State};

        let temp = tempfile::tempdir().unwrap();
        let sample_img = temp.path().join("sample_photo.jpg");
        let tiny_jpg = [
            0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x01,
            0x00, 0x48, 0x00, 0x48, 0x00, 0x00, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x08, 0x06, 0x06,
            0x07, 0x06, 0x05, 0x08, 0x07, 0x07, 0x07, 0x09, 0x09, 0x08, 0x0a, 0x0c, 0x14, 0x0d,
            0x0c, 0x0b, 0x0b, 0x0c, 0x19, 0x12, 0x13, 0x0f, 0x14, 0x1d, 0x1a, 0x1f, 0x1e, 0x1d,
            0x1a, 0x1c, 0x1c, 0x20, 0x24, 0x2e, 0x27, 0x20, 0x22, 0x2c, 0x23, 0x1c, 0x1c, 0x28,
            0x37, 0x29, 0x2c, 0x30, 0x31, 0x34, 0x34, 0x34, 0x1f, 0x27, 0x39, 0x3d, 0x38, 0x32,
            0x3c, 0x2e, 0x33, 0x34, 0x32, 0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x01, 0x00, 0x01,
            0x01, 0x01, 0x11, 0x00, 0xff, 0xc4, 0x00, 0x1f, 0x00, 0x00, 0x01, 0x05, 0x01, 0x01,
            0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02,
            0xff, 0xd9,
        ];
        std::fs::write(&sample_img, &tiny_jpg).unwrap();

        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());

        // Quick Look only streams media from registered roots; the temp dir used
        // by this test is not the uploads dir, so register it as a location.
        sqlx::query(
            "INSERT INTO external_locations (name, provider, mount_path, enabled) \
             VALUES ('quicklook-test', 'local_path', ?, 1)",
        )
        .bind(temp.path().to_string_lossy().to_string())
        .execute(&pool)
        .await
        .unwrap();

        // Test quicklook_info
        let info_res = quicklook_info(
            State(state.clone()),
            Query(QuickLookQuery {
                path: sample_img.to_string_lossy().to_string(),
            }),
        )
        .await;

        assert!(info_res.is_ok());
        let info = info_res.unwrap().0;
        assert_eq!(info.filename, "sample_photo.jpg");
        assert!(!info.is_video);
        assert_eq!(info.siblings.len(), 1);

        // Test open_in_prism (imports file in-place and returns photo_id)
        let open_res = open_in_prism(
            State(state.clone()),
            Json(OpenInPrismRequest {
                path: sample_img.to_string_lossy().to_string(),
            }),
        )
        .await;

        assert!(open_res.is_ok());
        let open_data = open_res.unwrap().0;
        assert_eq!(open_data["status"], "success");
        assert!(open_data["photo_id"].as_i64().is_some());
    }

    #[tokio::test]
    async fn test_fts_index_tracks_searchable_columns() {
        let pool = init_db("sqlite::memory:").await.unwrap();

        sqlx::query(
            "INSERT INTO photos (filename, path, width, height, aspect_ratio, ai_summary) \
             VALUES (?, ?, 1, 1, 1.0, ?)",
        )
        .bind("beach_sunset.jpg")
        .bind("/tmp/beach_sunset.jpg")
        .bind("A red bicycle by the sea")
        .execute(&pool)
        .await
        .unwrap();

        let id: i64 = sqlx::query_scalar("SELECT id FROM photos WHERE path = ?")
            .bind("/tmp/beach_sunset.jpg")
            .fetch_one(&pool)
            .await
            .unwrap();

        let hits: Vec<i64> = sqlx::query_scalar(
            "SELECT rowid FROM photos_fts WHERE photos_fts.ai_summary LIKE '%bicycle%'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(hits, vec![id], "trigram index should match a substring");

        sqlx::query("UPDATE photos SET ai_summary = 'mountain lake' WHERE id = ?")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();

        let stale: Vec<i64> = sqlx::query_scalar(
            "SELECT rowid FROM photos_fts WHERE photos_fts.ai_summary LIKE '%bicycle%'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert!(stale.is_empty(), "update trigger must remove the old text");

        let fresh: Vec<i64> = sqlx::query_scalar(
            "SELECT rowid FROM photos_fts WHERE photos_fts.ai_summary LIKE '%mountain%'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(fresh, vec![id], "update trigger must index the new text");

        // Unrelated column updates must not drop the row from the index.
        sqlx::query("UPDATE photos SET is_favorite = 1 WHERE id = ?")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        let still_indexed: Vec<i64> = sqlx::query_scalar(
            "SELECT rowid FROM photos_fts WHERE photos_fts.ai_summary LIKE '%mountain%'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(still_indexed, vec![id]);

        sqlx::query("DELETE FROM photos WHERE id = ?")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        let after_delete: Vec<i64> = sqlx::query_scalar(
            "SELECT rowid FROM photos_fts WHERE photos_fts.ai_summary LIKE '%mountain%'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert!(
            after_delete.is_empty(),
            "delete trigger must clear the index"
        );
    }

    #[tokio::test]
    async fn test_rename_photo_moves_file_and_updates_db_and_fts() {
        use axum::extract::{Path, State};
        use axum::http::StatusCode;
        use axum::Json;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let temp = TempDir::new().unwrap();
        let uploads = temp.path().join("uploads");
        std::fs::create_dir_all(&uploads).unwrap();
        let state =
            create_test_state_with_dirs(pool.clone(), uploads.clone(), temp.path().join("thumbs"));

        let src = uploads.join("IMG_0014.jpg");
        std::fs::write(&src, b"fake-jpeg").unwrap();
        std::fs::write(uploads.join("IMG_0014.xmp"), b"<x:xmpmeta/>").unwrap();

        sqlx::query(
            "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio) \
             VALUES ('rename-1', 'IMG_0014.jpg', ?, 10, 10, 1.0)",
        )
        .bind(src.to_string_lossy().to_string())
        .execute(&pool)
        .await
        .unwrap();
        let id: i64 = sqlx::query_scalar("SELECT id FROM photos WHERE uuid = 'rename-1'")
            .fetch_one(&pool)
            .await
            .unwrap();

        let res = crate::routes::photos::rename_photo(
            State(state.clone()),
            Path(id.to_string()),
            Json(crate::routes::photos::RenamePhotoRequest {
                filename_stem: "beach-day".to_string(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(res.0["filename"], "beach-day.jpg");
        assert_eq!(res.0["file_renamed"], true);
        assert!(uploads.join("beach-day.jpg").exists());
        assert!(!src.exists());
        assert!(
            uploads.join("beach-day.xmp").exists(),
            "xmp sidecar must follow the rename"
        );

        let (filename, path): (String, String) =
            sqlx::query_as("SELECT filename, path FROM photos WHERE id = ?")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(filename, "beach-day.jpg");
        assert!(
            path.ends_with("beach-day.jpg"),
            "db path must track the new name: {path}"
        );

        let hits: Vec<i64> = sqlx::query_scalar(
            "SELECT rowid FROM photos_fts WHERE photos_fts.filename LIKE '%beach-day%'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(hits, vec![id], "fts trigger must index the new filename");

        // A second photo in the same folder cannot take the same name.
        let other = uploads.join("other.jpg");
        std::fs::write(&other, b"other").unwrap();
        sqlx::query(
            "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio) \
             VALUES ('rename-2', 'other.jpg', ?, 10, 10, 1.0)",
        )
        .bind(other.to_string_lossy().to_string())
        .execute(&pool)
        .await
        .unwrap();
        let id2: i64 = sqlx::query_scalar("SELECT id FROM photos WHERE uuid = 'rename-2'")
            .fetch_one(&pool)
            .await
            .unwrap();
        let conflict = crate::routes::photos::rename_photo(
            State(state.clone()),
            Path(id2.to_string()),
            Json(crate::routes::photos::RenamePhotoRequest {
                filename_stem: "beach-day".to_string(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(conflict.0, StatusCode::CONFLICT);
        assert!(other.exists(), "conflicting rename must not move the file");

        let invalid = crate::routes::photos::rename_photo(
            State(state),
            Path(id.to_string()),
            Json(crate::routes::photos::RenamePhotoRequest {
                filename_stem: "../evil".to_string(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(invalid.0, StatusCode::BAD_REQUEST);
    }

    // ── Phone sync: per-photo change stamps ─────────────────────────────

    /// Inserts a photo the way an import would, with a real MIME type and
    /// filename, and leaves `updated_at` NULL like a row from before the
    /// column existed.
    pub(crate) async fn insert_sync_photo(
        pool: &crate::db::DbPool,
        uuid: &str,
        filename: &str,
    ) -> i64 {
        let res = sqlx::query(
            "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, mime_type) \
             VALUES (?, ?, ?, 100, 100, 1.0, 'image/jpeg')",
        )
        .bind(uuid)
        .bind(filename)
        .bind(format!("/tmp/{filename}"))
        .execute(pool)
        .await
        .unwrap();
        crate::db::last_insert_id(&res)
    }

    async fn updated_at_of(
        pool: &crate::db::DbPool,
        photo_id: i64,
    ) -> Option<chrono::DateTime<chrono::Utc>> {
        sqlx::query_scalar("SELECT updated_at FROM photos WHERE id = ?")
            .bind(photo_id)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn test_manifest_carries_mime_filename_and_real_updated_at() {
        use axum::extract::State;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());

        let id = insert_sync_photo(&pool, "manifest-1", "beach.jpg").await;
        // A locked photo must never leak into the manifest.
        let locked = insert_sync_photo(&pool, "manifest-locked", "secret.jpg").await;
        sqlx::query("UPDATE photos SET is_locked = 1 WHERE id = ?")
            .bind(locked)
            .execute(&pool)
            .await
            .unwrap();

        let stamp = chrono::Utc::now();
        sqlx::query("UPDATE photos SET updated_at = ? WHERE id = ?")
            .bind(stamp)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();

        let res = crate::routes::lan_sync::get_manifest(State(state.clone()))
            .await
            .unwrap();
        let items = res.0["photos"].as_array().unwrap();
        assert_eq!(items.len(), 1, "locked photos must be excluded: {items:?}");
        let item = &items[0];
        assert_eq!(item["id"], id);
        assert_eq!(item["mime_type"], "image/jpeg");
        assert_eq!(item["filename"], "beach.jpg");
        assert!(item["updated_at"].is_string(), "{item:?}");
        assert_eq!(
            item["updated_at"].as_str().unwrap(),
            stamp.to_rfc3339(),
            "the real column must win over capture dates"
        );

        // With no updated_at, the manifest still yields a timestamp (fallback).
        let legacy = insert_sync_photo(&pool, "manifest-2", "old.jpg").await;
        sqlx::query("UPDATE photos SET date_taken = ? WHERE id = ?")
            .bind(stamp)
            .bind(legacy)
            .execute(&pool)
            .await
            .unwrap();
        let res = crate::routes::lan_sync::get_manifest(State(state))
            .await
            .unwrap();
        let legacy_item = res.0["photos"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == legacy)
            .unwrap();
        assert!(legacy_item["updated_at"].is_string());
    }

    #[tokio::test]
    async fn test_sync_mutations_bump_updated_at() {
        use axum::extract::{Path, State};
        use axum::Json;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());

        // Favorite toggle.
        let fav_id = insert_sync_photo(&pool, "sync-fav", "fav.jpg").await;
        assert!(updated_at_of(&pool, fav_id).await.is_none());
        let _ =
            crate::routes::photos::toggle_favorite(State(state.clone()), Path(fav_id.to_string()))
                .await
                .unwrap();
        let fav_stamp = updated_at_of(&pool, fav_id).await;
        assert!(fav_stamp.is_some(), "favorite toggle must stamp updated_at");

        // Caption update through the metadata handler.
        let cap_id = insert_sync_photo(&pool, "sync-cap", "cap.jpg").await;
        let _ = crate::routes::photos_ai::update_photo_metadata(
            State(state.clone()),
            Path(cap_id.to_string()),
            Json(crate::routes::photos_ai::UpdateMetadataRequest {
                date_taken: None,
                caption: Some("a caption".to_string()),
                city: None,
                state: None,
                country: None,
                exif_make: None,
                exif_model: None,
                exif_focal_length: None,
                exif_iso: None,
            }),
        )
        .await
        .unwrap();
        assert!(updated_at_of(&pool, cap_id).await.is_some());
        let caption: Option<String> = sqlx::query_scalar("SELECT caption FROM photos WHERE id = ?")
            .bind(cap_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(caption.as_deref(), Some("a caption"));

        // Tags round-trip into auto_tags as a JSON array.
        let tag_id = insert_sync_photo(&pool, "sync-tag", "tag.jpg").await;
        let _ = crate::routes::photos::update_photo_tags(
            State(state.clone()),
            Path(tag_id.to_string()),
            Json(crate::routes::photos::TagsUpdateRequest {
                tags: vec!["sunset".to_string(), "beach".to_string()],
            }),
        )
        .await
        .unwrap();
        assert!(updated_at_of(&pool, tag_id).await.is_some());
        let auto_tags: Option<String> =
            sqlx::query_scalar("SELECT auto_tags FROM photos WHERE id = ?")
                .bind(tag_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        let tags: Vec<String> = serde_json::from_str(auto_tags.as_deref().unwrap()).unwrap();
        assert_eq!(tags, vec!["sunset".to_string(), "beach".to_string()]);

        // 404 for an unknown id, like the neighbouring handlers.
        let missing = crate::routes::photos::update_photo_tags(
            State(state.clone()),
            Path("987654".to_string()),
            Json(crate::routes::photos::TagsUpdateRequest { tags: vec![] }),
        )
        .await
        .unwrap_err();
        assert_eq!(missing.0, axum::http::StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn test_people_endpoint_replaces_links_and_rename_bumps_photos() {
        use axum::extract::{Path, State};
        use axum::Json;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state(pool.clone());

        let alice = sqlx::query("INSERT INTO people (uuid, name) VALUES ('p-alice', 'Alice')")
            .execute(&pool)
            .await
            .map(|r| crate::db::last_insert_id(&r))
            .unwrap();
        let bob = sqlx::query("INSERT INTO people (uuid, name) VALUES ('p-bob', 'Bob')")
            .execute(&pool)
            .await
            .map(|r| crate::db::last_insert_id(&r))
            .unwrap();

        let id = insert_sync_photo(&pool, "sync-people", "people.jpg").await;
        // Pre-existing link with a face box that must survive the replace.
        sqlx::query(
            "INSERT INTO photo_people (photo_id, person_id, confidence, face_box_json) \
             VALUES (?, ?, 0.9, '{\"x\":1,\"y\":2,\"w\":3,\"h\":4}')",
        )
        .bind(id)
        .bind(alice)
        .execute(&pool)
        .await
        .unwrap();

        let _ = crate::routes::photos::update_photo_people(
            State(state.clone()),
            Path(id.to_string()),
            Json(crate::routes::photos::PhotoPeopleUpdateRequest {
                person_ids: vec![alice, bob],
                people: vec![],
            }),
        )
        .await
        .unwrap();

        let mut linked: Vec<i64> = sqlx::query_scalar(
            "SELECT person_id FROM photo_people WHERE photo_id = ? ORDER BY person_id",
        )
        .bind(id)
        .fetch_all(&pool)
        .await
        .unwrap();
        linked.sort_unstable();
        let mut expected = vec![alice, bob];
        expected.sort_unstable();
        assert_eq!(linked, expected);
        let kept_box: Option<String> = sqlx::query_scalar(
            "SELECT face_box_json FROM photo_people WHERE photo_id = ? AND person_id = ?",
        )
        .bind(id)
        .bind(alice)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(kept_box.is_some(), "existing face box must be kept");
        assert!(updated_at_of(&pool, id).await.is_some());

        // Removing every label leaves no rows and still stamps the photo.
        let before = updated_at_of(&pool, id).await;
        let _ = crate::routes::photos::update_photo_people(
            State(state.clone()),
            Path(id.to_string()),
            Json(crate::routes::photos::PhotoPeopleUpdateRequest {
                person_ids: vec![],
                people: vec![],
            }),
        )
        .await
        .unwrap();
        let remaining: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM photo_people WHERE photo_id = ?")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(remaining, 0);

        // A name from the phone (what it stores) links to the person, and an
        // unknown name becomes a new person instead of being dropped.
        let _ = crate::routes::photos::update_photo_people(
            State(state.clone()),
            Path(id.to_string()),
            Json(crate::routes::photos::PhotoPeopleUpdateRequest {
                person_ids: vec![],
                people: vec!["Alice".to_string(), "Zoe".to_string()],
            }),
        )
        .await
        .unwrap();
        let by_name: Vec<String> = sqlx::query_scalar(
            "SELECT p.name FROM photo_people pp JOIN people p ON p.id = pp.person_id \
             WHERE pp.photo_id = ? ORDER BY p.name",
        )
        .bind(id)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(by_name, vec!["Alice".to_string(), "Zoe".to_string()]);
        let zoe_links: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM photo_people WHERE photo_id = ? AND person_id = ?",
        )
        .bind(id)
        .bind(
            sqlx::query_scalar::<_, i64>("SELECT id FROM people WHERE name = 'Zoe'")
                .fetch_one(&pool)
                .await
                .unwrap(),
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(zoe_links, 1);
        let after = updated_at_of(&pool, id).await;
        assert!(after.is_some() && after >= before);

        // Rename stamps every photo linked to the person.
        let linked_id = insert_sync_photo(&pool, "sync-rename", "rename.jpg").await;
        sqlx::query(
            "INSERT INTO photo_people (photo_id, person_id, confidence) VALUES (?, ?, 1.0)",
        )
        .bind(linked_id)
        .bind(alice)
        .execute(&pool)
        .await
        .unwrap();
        assert!(updated_at_of(&pool, linked_id).await.is_none());
        let _ = crate::routes::people::rename_person(
            State(state),
            Path(alice.to_string()),
            Json(crate::routes::people::RenamePersonRequest {
                name: "Alice Smith".to_string(),
            }),
        )
        .await
        .unwrap();
        assert!(
            updated_at_of(&pool, linked_id).await.is_some(),
            "renaming a person must stamp the linked photos"
        );
    }

    /// A trigram index that drifted out of sync with `photos` rejects every
    /// `DELETE FROM photos` with SQLITE_CORRUPT ("database disk image is
    /// malformed") — the failure that aborted the library reset with a 500.
    /// Boot repairs the index before requests are served.
    #[tokio::test]
    async fn test_drifted_fts_index_is_repaired_on_boot() {
        let dir = tempfile::tempdir().unwrap();
        let db_url = format!("sqlite://{}/prism.db", dir.path().display());
        let pool = init_db(&db_url).await.unwrap();

        sqlx::query(
            "INSERT INTO photos (filename, path, width, height, aspect_ratio, ai_summary) \
             VALUES (?, ?, 1, 1, 1.0, ?)",
        )
        .bind("beach.jpg")
        .bind("/tmp/beach.jpg")
        .bind("A red bicycle by the sea")
        .execute(&pool)
        .await
        .unwrap();

        // Simulate a writer that bypassed the FTS triggers (an older build, a
        // restore path, manual SQLite surgery): the index keeps terms for text
        // the content row no longer holds.
        sqlx::query("DROP TRIGGER photos_fts_au")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE photos SET ai_summary = 'a completely different subject'")
            .execute(&pool)
            .await
            .unwrap();

        assert!(
            sqlx::query("DELETE FROM photos")
                .execute(&pool)
                .await
                .is_err(),
            "a drifted index should reject DELETE; without that this test proves nothing"
        );

        // Restart the way the server does: `init_db` recreates the triggers and
        // heals the index.
        pool.close().await;
        let pool = init_db(&db_url).await.unwrap();

        sqlx::query("DELETE FROM photos")
            .execute(&pool)
            .await
            .expect("boot must repair a drifted index so deletes work again");
        let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(remaining, 0);
    }

    /// The fused search endpoint merges its lexical leg (FTS trigram) with the
    /// semantic leg (no-op without loaded SigLIP models in tests) and never
    /// leaks trashed or vaulted rows; an empty query lists recent photos.
    #[tokio::test]
    async fn test_fused_search_matches_lexical_leg_and_skips_hidden_rows() {
        use axum::extract::{Query, State};

        async fn run_fused(
            state: std::sync::Arc<crate::AppState>,
            q: Option<&str>,
            limit: i64,
            offset: i64,
        ) -> serde_json::Value {
            crate::routes::utilities::fused_search(
                State(state),
                crate::routes::auth::OptPrincipal(None),
                Query(crate::routes::utilities::FusedSearchQuery {
                    q: q.map(str::to_string),
                    limit: Some(limit),
                    offset: Some(offset),
                }),
            )
            .await
            .unwrap()
            .0
        }

        let temp = TempDir::new().unwrap();
        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state_with_thumbs(pool.clone(), temp.path().join("thumbs"));

        let mut bicycle = 0i64;
        let mut mountain = 0i64;
        for (filename, caption, trash, locked) in [
            ("beach.jpg", "A red bicycle by the sea", false, false),
            ("mountain.jpg", "Fog over the ridge", false, false),
            ("old.jpg", "A bicycle in the attic", true, false),
            ("secret.jpg", "A bicycle in the vault", false, true),
        ] {
            let id_result = sqlx::query(
                "INSERT INTO photos (filename, path, width, height, aspect_ratio, caption, is_trash, is_locked) \
                 VALUES (?, ?, 100, 100, 1.0, ?, ?, ?)",
            )
            .bind(filename)
            .bind(format!("/tmp/{filename}"))
            .bind(caption)
            .bind(trash)
            .bind(locked)
            .execute(&pool)
            .await
            .unwrap();
            let id: i64 = crate::db::last_insert_id(&id_result);
            if filename == "beach.jpg" {
                bicycle = id;
            } else if filename == "mountain.jpg" {
                mountain = id;
            }
        }

        let results = run_fused(state.clone(), Some("bicycle"), 10, 0).await;
        assert_eq!(results["total"], 1, "trash and vault rows must not match");
        assert_eq!(results["results"][0]["id"], bicycle);
        assert_eq!(results["results"][0]["caption"], "A red bicycle by the sea");

        let recent = run_fused(state.clone(), None, 10, 0).await;
        assert_eq!(recent["total"], 2);
        let listed: Vec<i64> = recent["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_i64().unwrap())
            .collect();
        assert_eq!(
            listed,
            vec![mountain, bicycle],
            "recent listing excludes hidden rows"
        );

        // Offset pages through the ranked list: with limit 1, page 2 skips the
        // newest row and returns only the next one.
        let paged = run_fused(state.clone(), None, 1, 1).await;
        assert_eq!(paged["total"], 1);
        assert_eq!(paged["results"][0]["id"], bicycle);

        let blank = run_fused(state.clone(), Some("   "), 10, 0).await;
        assert_eq!(
            blank["total"], 2,
            "blank query falls back to recent listing"
        );

        let past_end = run_fused(state, Some("   "), 10, 5).await["total"]
            .as_i64()
            .unwrap();
        assert_eq!(
            past_end, 0,
            "offset beyond the result set yields an empty page"
        );
    }

    /// A library reset must stay reset: the watch folders are forgotten, so
    /// nothing walks the files that are still on disk and re-imports them.
    #[tokio::test]
    async fn test_reset_library_forgets_watch_folders() {
        use axum::extract::State;

        let temp = TempDir::new().unwrap();
        let pool = init_db("sqlite::memory:").await.unwrap();
        let thumbs = temp.path().join("thumbs");
        std::fs::create_dir_all(&thumbs).unwrap();
        let state = create_test_state_with_thumbs(pool.clone(), thumbs);

        // A watched folder holding one indexed media file.
        let watched = temp.path().join("watched");
        std::fs::create_dir_all(&watched).unwrap();
        let photo = watched.join("img.jpg");
        std::fs::write(&photo, make_jpeg_bytes(60, 60, [9, 9, 9])).unwrap();
        for (key, value) in [
            (
                "watched_folders",
                serde_json::json!([watched.to_string_lossy()]).to_string(),
            ),
            ("excluded_folders", "[]".to_string()),
            ("sync_enabled", "true".to_string()),
        ] {
            sqlx::query("INSERT INTO settings (key, value) VALUES (?, ?)")
                .bind(key)
                .bind(value)
                .execute(&pool)
                .await
                .unwrap();
        }
        let (_, newly_imported) = import_file(&state, &photo).await.unwrap();
        assert!(newly_imported);

        let res = crate::routes::settings::reset_library(State(state.clone()))
            .await
            .unwrap();
        assert_eq!(
            res.0.get("status").and_then(|v| v.as_str()),
            Some("success")
        );

        // The catalog is gone and the originals are untouched...
        let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(remaining, 0);
        assert!(photo.exists(), "reset must never delete the original media");

        // ...so the only thing keeping the library from coming back is the
        // forgotten folder configuration.
        let mut discoverable = Vec::new();
        collect_media_files(&watched, &[], &mut discoverable);
        assert_eq!(discoverable.len(), 1, "media is still on disk to re-import");

        let config_left: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM settings \
             WHERE key IN ('watched_folders', 'excluded_folders', 'sync_enabled')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(config_left, 0, "reset must forget the watch folders");
    }

    #[tokio::test]
    async fn test_vector_index_persists_and_reloads() {
        use crate::services::vector_index::VectorIndex;

        let dir = tempfile::tempdir().unwrap();
        let db_url = format!("sqlite://{}/prism.db", dir.path().display());
        let pool = init_db(&db_url).await.unwrap();

        let mut query = Vec::new();
        for i in 1..=3i64 {
            let embedding: Vec<f32> = (0..768)
                .map(|j| ((i as f32) * (j as f32 + 1.0)).sin())
                .collect();
            if i == 1 {
                query = embedding.clone();
            }
            let blob: Vec<u8> = embedding.iter().flat_map(|v| v.to_le_bytes()).collect();
            sqlx::query(
                "INSERT INTO photos (filename, path, width, height, aspect_ratio, embedding_blob) \
                 VALUES (?, ?, 1, 1, 1.0, ?)",
            )
            .bind(format!("photo_{i}.jpg"))
            .bind(format!("/tmp/photo_{i}.jpg"))
            .bind(blob)
            .execute(&pool)
            .await
            .unwrap();
        }

        let index = VectorIndex::new(pool.clone(), dir.path().to_path_buf());
        index.rebuild_from_db().await;
        assert_eq!(index.len(), 3, "rebuild should index every embedding");
        assert!(
            dir.path().join("prism_hnsw.json").exists(),
            "rebuild should persist a manifest"
        );
        drop(index);

        // Simulate a restart: a fresh instance must load the dump instead of
        // re-inserting every vector.
        let reloaded = VectorIndex::new(pool.clone(), dir.path().to_path_buf());
        reloaded.init().await;
        assert_eq!(
            reloaded.len(),
            3,
            "reloaded index should contain the persisted vectors"
        );
        let hits = reloaded.search(&query, 2);
        assert!(!hits.is_empty(), "reloaded index should answer searches");
        assert!(hits.iter().any(|(id, _)| *id >= 1 && *id <= 3));
    }

    /// A deleted photo must not come back from the persisted dump, and its
    /// vector must stop answering searches immediately (tombstone).
    #[tokio::test]
    async fn test_vector_index_reconciles_deleted_and_backfilled_ids() {
        use crate::services::vector_index::VectorIndex;

        let dir = tempfile::tempdir().unwrap();
        let db_url = format!("sqlite://{}/prism.db", dir.path().display());
        let pool = init_db(&db_url).await.unwrap();

        let embedding: Vec<f32> = (0..768).map(|j| ((j as f32) + 1.0).sin()).collect();
        let blob: Vec<u8> = embedding.iter().flat_map(|v| v.to_le_bytes()).collect();
        for i in 1..=3i64 {
            sqlx::query(
                "INSERT INTO photos (filename, path, width, height, aspect_ratio, embedding_blob) \
                 VALUES (?, ?, 1, 1, 1.0, ?)",
            )
            .bind(format!("photo_{i}.jpg"))
            .bind(format!("/tmp/photo_{i}.jpg"))
            .bind(&blob)
            .execute(&pool)
            .await
            .unwrap();
        }

        let index = VectorIndex::new(pool.clone(), dir.path().to_path_buf());
        index.rebuild_from_db().await;
        assert_eq!(index.len(), 3);

        // Tombstone: search must not return the removed id.
        index.remove(2);
        assert_eq!(index.len(), 2);
        assert!(index.search(&embedding, 10).iter().all(|(id, _)| *id != 2));

        // Restart with photo 1 deleted from the DB: the dump still holds it.
        sqlx::query("DELETE FROM photos WHERE id = 1")
            .execute(&pool)
            .await
            .unwrap();
        drop(index);
        let reloaded = VectorIndex::new(pool.clone(), dir.path().to_path_buf());
        reloaded.init().await;
        assert_eq!(reloaded.len(), 2, "deleted id must be tombstoned on load");
        assert!(reloaded
            .search(&embedding, 10)
            .iter()
            .all(|(id, _)| *id != 1));

        // A lower id embedded after the dump forces a rebuild: photo 2 was
        // trashed when the dump was written, then restored and re-indexed.
        sqlx::query("UPDATE photos SET is_trash = 1 WHERE id = 2")
            .execute(&pool)
            .await
            .unwrap();
        let rebuilt = VectorIndex::new(pool.clone(), dir.path().to_path_buf());
        rebuilt.rebuild_from_db().await;
        assert_eq!(rebuilt.len(), 1, "only the live photo is dumped");
        drop(rebuilt);

        sqlx::query("UPDATE photos SET is_trash = 0 WHERE id = 2")
            .execute(&pool)
            .await
            .unwrap();
        let reconciled = VectorIndex::new(pool.clone(), dir.path().to_path_buf());
        reconciled.init().await;
        assert!(
            reconciled
                .search(&embedding, 10)
                .iter()
                .any(|(id, _)| *id == 2),
            "a restored photo missing from the dump must be re-indexed"
        );
    }

    // ── Media Graph M1: fused extraction parity + agent retrieval router ──
    // docs/spec/media-graph.md §3.1–3.2, §7.

    // ── Media graph M2: filtered_knn, cluster derivation, expansion, ──
    // ── graph_context persistence + gate coverage (docs/spec/media-graph.md  ──
    // ── §3.3–3.6, §7).                                                     ──

    // ── Media graph M4: focus-context injection + referent follow-ups ───────
    // docs/spec/media-graph.md §3.7 (device attribute turns, semantic turns,
    // router interplay, persistence pointer chain, byte-identity regression).

    // ── Media graph M5: chat-path semantic negation subtract pass ───────────
    // docs/spec/media-graph.md §3.8 (grammar, attribute hard exclusions,
    // keyword per-term attribution, vector subtraction, graceful no-op).

    // ── Credentials: sessions, media tokens, the gate, sign-in throttling ──

    mod auth_tests {
        use std::net::{IpAddr, Ipv4Addr, SocketAddr};
        use std::sync::Arc;

        use axum::body::Body;
        use axum::extract::ConnectInfo;
        use axum::http::{header, Method, Request, StatusCode};
        use axum::response::Response;
        use axum::Router;
        use http_body_util::BodyExt;
        use serde_json::{json, Value};
        use tower::ServiceExt;

        use super::{create_test_state_with_dirs, init_db, TempDir};
        use crate::db::DbPool;
        use crate::models::Photo;
        use crate::routes::create_router;
        use crate::services::auth;
        use crate::services::auth::{Rejection, SessionStatus};
        use crate::AppState;

        /// TEST-NET addresses: peers the gate has to demand a credential from.
        const REMOTE: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9));
        const OTHER: IpAddr = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7));
        const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
        /// Short on purpose: Argon2's default costs make every hash ~60 ms, and
        /// these tests hash a great deal.
        const PASSWORD: &str = "correct horse";

        /// A real router with the real gate, backed by an in-memory database and
        /// temp media dirs, driven through `tower::ServiceExt::oneshot`.
        struct Server {
            app: Router,
            state: Arc<AppState>,
            _temp: TempDir,
        }

        impl Server {
            async fn new(pool: DbPool) -> Self {
                let temp = TempDir::new().unwrap();
                let state = create_test_state_with_dirs(
                    pool,
                    temp.path().join("uploads"),
                    temp.path().join("thumbnails"),
                );
                let app = create_router(state.clone());
                Self {
                    app,
                    state,
                    _temp: temp,
                }
            }

            async fn send(&self, req: Request<Body>) -> Response {
                self.app.clone().oneshot(req).await.unwrap()
            }

            async fn anonymous(&self, method: Method, uri: &str, peer: IpAddr) -> Response {
                self.send(build(method, uri, Some(peer), &[], Body::empty()))
                    .await
            }

            async fn signed(
                &self,
                method: Method,
                uri: &str,
                token: &str,
                peer: IpAddr,
            ) -> Response {
                let bearer = format!("Bearer {token}");
                self.send(build(
                    method,
                    uri,
                    Some(peer),
                    &[("authorization", bearer.as_str())],
                    Body::empty(),
                ))
                .await
            }

            async fn post_json(&self, uri: &str, peer: IpAddr, payload: Value) -> Response {
                self.send(build(
                    Method::POST,
                    uri,
                    Some(peer),
                    &[("content-type", "application/json")],
                    json_body(payload),
                ))
                .await
            }

            async fn signed_post(&self, uri: &str, token: &str, payload: Value) -> Response {
                self.signed_post_from(uri, token, REMOTE, payload).await
            }

            async fn signed_post_from(
                &self,
                uri: &str,
                token: &str,
                peer: IpAddr,
                payload: Value,
            ) -> Response {
                let bearer = format!("Bearer {token}");
                self.send(build(
                    Method::POST,
                    uri,
                    Some(peer),
                    &[
                        ("authorization", bearer.as_str()),
                        ("content-type", "application/json"),
                    ],
                    json_body(payload),
                ))
                .await
            }

            /// Claim the library through `/auth/setup`, returning the pair of
            /// credentials the response hands out. Carries the generated
            /// first-run code, which a remote claimer needs.
            async fn claim_admin(&self, username: &str, peer: IpAddr) -> (String, String) {
                let mut payload = json!({ "username": username, "password": PASSWORD });
                if let Some(code) = auth::setup_token(&self.state.db).await {
                    payload["setup_token"] = json!(code);
                }
                let res = self
                    .post_json("/api/v1/auth/setup", peer, payload)
                    .await;
                assert_eq!(
                    res.status(),
                    StatusCode::CREATED,
                    "setup must claim the library"
                );
                credentials(res).await
            }

            async fn sign_in(&self, username: &str, password: &str, peer: IpAddr) -> Response {
                self.post_json(
                    "/api/v1/auth/login",
                    peer,
                    json!({ "username": username, "password": password }),
                )
                .await
            }

            async fn sign_in_creds(&self, username: &str, peer: IpAddr) -> (String, String) {
                let res = self.sign_in(username, PASSWORD, peer).await;
                assert_eq!(
                    res.status(),
                    StatusCode::OK,
                    "expected a successful sign-in"
                );
                credentials(res).await
            }
        }

        fn build(
            method: Method,
            uri: &str,
            peer: Option<IpAddr>,
            headers: &[(&str, &str)],
            body: Body,
        ) -> Request<Body> {
            let mut builder = Request::builder().method(method).uri(uri);
            if let Some(addr) = peer {
                // Production always supplies the peer address; a test that wants
                // the missing case passes `None`.
                builder = builder.extension(ConnectInfo(SocketAddr::new(addr, 51_234)));
            }
            for (name, value) in headers {
                builder = builder.header(*name, *value);
            }
            builder.body(body).unwrap()
        }

        fn json_body(payload: Value) -> Body {
            Body::from(payload.to_string())
        }

        async fn body_json(res: Response) -> Value {
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}))
        }

        /// `(token, media_token)` from a setup or sign-in response.
        async fn credentials(res: Response) -> (String, String) {
            let body = body_json(res).await;
            (
                body["token"].as_str().unwrap_or_default().to_string(),
                body["media_token"].as_str().unwrap_or_default().to_string(),
            )
        }

        /// One seeded photo, enough for a listing to be non-empty.
        async fn seed_photo(state: &Arc<AppState>) -> i64 {
            let insert_result = sqlx::query(
                r#"INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio)
                   VALUES ('auth-1', 'auth.jpg', '/tmp/auth.jpg', 8, 8, 1.0)"#,
            )
            .execute(&state.db)
            .await
            .unwrap();
            crate::db::last_insert_id(&insert_result)
        }

        async fn make_admin(state: &Arc<AppState>, username: &str) -> i64 {
            auth::create_user(
                &state.db,
                username,
                &format!("{username}@prism.local"),
                PASSWORD,
                "admin",
            )
            .await
            .unwrap()
        }

        /// The media-liveness cache is process-wide and keyed by session id, so
        /// the tests that read it move their own ids out of each other's way
        /// instead of every fresh database starting at 1.
        async fn shift_session_ids(state: &Arc<AppState>, past: i64) {
            let user_id = make_admin(state, "sequence-seed").await;
            auth::create_session(&state.db, user_id, None, None, None)
                .await
                .unwrap();
            // `sqlite_sequence` has no unique constraint on `name`, so an insert
            // appends a second row rather than replacing the counter.
            sqlx::query("UPDATE sqlite_sequence SET seq = ? WHERE name = 'auth_sessions'")
                .bind(past)
                .execute(&state.db)
                .await
                .unwrap();
        }

        // ── embedding engine switch ───────────────────────────────────────

        #[tokio::test]
        async fn test_reembed_requires_confirmation_and_requeues() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let state = &server.state;
            let user_id = make_admin(state, "reembed").await;
            let (token, _) = auth::create_session(&state.db, user_id, None, None, None)
                .await
                .unwrap();
            let photo_id = seed_photo(state).await;
            sqlx::query("UPDATE photos SET embedding_blob = ? WHERE id = ?")
                .bind(vec![0u8; 16])
                .bind(photo_id)
                .execute(&state.db)
                .await
                .unwrap();

            // Without the explicit opt-in nothing is cleared or queued.
            let res = server
                .signed_post("/api/v1/settings/embedding/reindex", &token, json!({}))
                .await;
            assert_eq!(res.status(), axum::http::StatusCode::BAD_REQUEST);
            let stored: Option<Vec<u8>> =
                sqlx::query_scalar("SELECT embedding_blob FROM photos WHERE id = ?")
                    .bind(photo_id)
                    .fetch_one(&state.db)
                    .await
                    .unwrap();
            assert!(
                stored.is_some(),
                "an unconfirmed call must not clear vectors"
            );

            let res = server
                .signed_post(
                    "/api/v1/settings/embedding/reindex",
                    &token,
                    json!({ "confirm": true }),
                )
                .await;
            assert_eq!(res.status(), axum::http::StatusCode::OK);
            let body = body_json(res).await;
            assert_eq!(body["cleared"], 1);
            assert_eq!(body["queued"], 1);

            let stored: Option<Vec<u8>> =
                sqlx::query_scalar("SELECT embedding_blob FROM photos WHERE id = ?")
                    .bind(photo_id)
                    .fetch_one(&state.db)
                    .await
                    .unwrap();
            assert!(stored.is_none(), "confirmed call clears the stale vector");
            let jobs: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM background_jobs \
                 WHERE photo_id = ? AND job_type = 'sequential_analysis' AND status = 'pending'",
            )
            .bind(photo_id)
            .fetch_one(&state.db)
            .await
            .unwrap();
            assert_eq!(jobs, 1, "the photo is re-queued exactly once");

            // Running it again must not duplicate the pending job.
            let res = server
                .signed_post(
                    "/api/v1/settings/embedding/reindex",
                    &token,
                    json!({ "confirm": true }),
                )
                .await;
            assert_eq!(res.status(), axum::http::StatusCode::OK);
            let jobs: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM background_jobs \
                 WHERE photo_id = ? AND job_type = 'sequential_analysis' AND status = 'pending'",
            )
            .bind(photo_id)
            .fetch_one(&state.db)
            .await
            .unwrap();
            assert_eq!(jobs, 1, "re-running must not stack duplicate jobs");
        }

        // ── session store ──────────────────────────────────────────────────

        #[tokio::test]
        async fn test_auth_sessions_schema_and_user_cascade() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let state = &server.state;

            let user_id = make_admin(state, "cascade").await;
            let (token, record) = auth::create_session(&state.db, user_id, None, None, None)
                .await
                .unwrap();

            // The row is written so handlers can list sessions without a second
            // query, and the raw token must never be recoverable from the DB.
            let stored: String =
                sqlx::query_scalar("SELECT token_hash FROM auth_sessions WHERE id = ?")
                    .bind(record.id)
                    .fetch_one(&state.db)
                    .await
                    .unwrap();
            assert_eq!(stored, auth::hash_token(&token));
            assert_ne!(stored, token);
            assert!(
                !stored.contains(&token),
                "the cleartext token is not stored"
            );

            let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM auth_sessions")
                .fetch_one(&state.db)
                .await
                .unwrap();
            assert_eq!(rows, 1);

            // The FK is ON DELETE CASCADE and sqlx enables FK enforcement, so
            // removing the account signs out every one of its devices.
            sqlx::query("DELETE FROM users WHERE id = ?")
                .bind(user_id)
                .execute(&state.db)
                .await
                .unwrap();
            let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM auth_sessions")
                .fetch_one(&state.db)
                .await
                .unwrap();
            assert_eq!(rows, 0, "deleting an account must delete its sessions");
        }

        #[tokio::test]
        async fn test_session_verify_slides_only_past_threshold() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let state = &server.state;
            let user_id = make_admin(state, "slider").await;
            let (token, record) = auth::create_session(&state.db, user_id, None, None, None)
                .await
                .unwrap();

            // A moment after sign-in nothing is rewritten.
            let SessionStatus::Active(first) = auth::verify_session(&state.db, &token).await else {
                panic!("a fresh session must verify");
            };
            assert_eq!(first.last_seen_at, record.last_seen_at);
            assert_eq!(first.expires_at, record.expires_at);
            assert_eq!(first.username, "slider");
            assert_eq!(
                first.role, "admin",
                "role is read from the users row per request"
            );

            // Idle past the threshold: the expiry moves out. Pulled an hour ahead
            // of "now" first, so the 30-day jump this call makes is visible.
            let short_fuse = auth::now_secs() + 3_600;
            sqlx::query("UPDATE auth_sessions SET last_seen_at = ?, expires_at = ? WHERE id = ?")
                .bind(auth::now_secs() - auth::SESSION_SLIDE_THRESHOLD_SECS - 60)
                .bind(short_fuse)
                .bind(record.id)
                .execute(&state.db)
                .await
                .unwrap();
            let SessionStatus::Active(slid) = auth::verify_session(&state.db, &token).await else {
                panic!("an idle-but-live session must slide");
            };
            assert!(slid.expires_at > short_fuse, "expiry slid forward");
            let stored_last_seen: i64 =
                sqlx::query_scalar("SELECT last_seen_at FROM auth_sessions WHERE id = ?")
                    .bind(record.id)
                    .fetch_one(&state.db)
                    .await
                    .unwrap();
            assert!(stored_last_seen >= first.last_seen_at);

            // Cap it just ahead: a slide may not push past `absolute_max`.
            let cap = auth::now_secs() + 120;
            sqlx::query("UPDATE auth_sessions SET last_seen_at = ?, absolute_max = ? WHERE id = ?")
                .bind(auth::now_secs() - auth::SESSION_SLIDE_THRESHOLD_SECS - 60)
                .bind(cap)
                .bind(record.id)
                .execute(&state.db)
                .await
                .unwrap();
            let SessionStatus::Active(capped) = auth::verify_session(&state.db, &token).await
            else {
                panic!("a session inside its cap must still verify");
            };
            assert_eq!(
                capped.expires_at, cap,
                "30 days of sliding stops at 90 days"
            );
        }

        #[tokio::test]
        async fn test_session_rejections_are_distinguished() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let state = &server.state;
            let user_id = make_admin(state, "reasons").await;

            assert!(matches!(
                auth::verify_session(&state.db, "never-issued").await,
                SessionStatus::Refused(Rejection::Missing)
            ));

            let (revoked_token, revoked) =
                auth::create_session(&state.db, user_id, None, None, None)
                    .await
                    .unwrap();
            auth::revoke_session(&state.db, revoked.id).await.unwrap();
            assert!(matches!(
                auth::verify_session(&state.db, &revoked_token).await,
                SessionStatus::Refused(Rejection::Revoked)
            ));
            // Idempotent: signing out twice is not an error.
            auth::revoke_session(&state.db, revoked.id).await.unwrap();

            let (expired_token, expired) =
                auth::create_session(&state.db, user_id, None, None, None)
                    .await
                    .unwrap();
            sqlx::query("UPDATE auth_sessions SET expires_at = ? WHERE id = ?")
                .bind(auth::now_secs() - 1)
                .bind(expired.id)
                .execute(&state.db)
                .await
                .unwrap();
            assert!(matches!(
                auth::verify_session(&state.db, &expired_token).await,
                SessionStatus::Refused(Rejection::Expired)
            ));
        }

        #[tokio::test]
        async fn test_sweep_removes_only_sessions_that_cannot_be_used() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let state = &server.state;
            let user_id = make_admin(state, "sweeper").await;
            let live = auth::create_session(&state.db, user_id, None, None, None)
                .await
                .unwrap();
            let expired = auth::create_session(&state.db, user_id, None, None, None)
                .await
                .unwrap();
            let cold = auth::create_session(&state.db, user_id, None, None, None)
                .await
                .unwrap();
            let cooling = auth::create_session(&state.db, user_id, None, None, None)
                .await
                .unwrap();

            // The sweep keeps anything younger than a day, so "day old" here means
            // comfortably past the boundary rather than sitting on it.
            let day_ago = auth::now_secs() - 86_400 - 3_600;
            sqlx::query("UPDATE auth_sessions SET expires_at = ? WHERE id = ?")
                .bind(day_ago)
                .bind(expired.1.id)
                .execute(&state.db)
                .await
                .unwrap();
            sqlx::query("UPDATE auth_sessions SET revoked_at = ? WHERE id = ?")
                .bind(day_ago)
                .bind(cold.1.id)
                .execute(&state.db)
                .await
                .unwrap();
            // Revoked a minute ago: still refused, and still worth keeping so the
            // answer is `session_revoked` rather than `session_missing`.
            sqlx::query("UPDATE auth_sessions SET revoked_at = ? WHERE id = ?")
                .bind(auth::now_secs() - 60)
                .bind(cooling.1.id)
                .execute(&state.db)
                .await
                .unwrap();

            let purged = auth::purge_dead_sessions(&state.db).await.unwrap();
            assert_eq!(
                purged, 2,
                "only day-old expired and day-old revoked rows go"
            );

            let remaining: Vec<i64> =
                sqlx::query_scalar("SELECT id FROM auth_sessions ORDER BY id")
                    .fetch_all(&state.db)
                    .await
                    .unwrap();
            assert_eq!(remaining, vec![live.1.id, cooling.1.id]);
            assert!(matches!(
                auth::verify_session(&state.db, &cooling.0).await,
                SessionStatus::Refused(Rejection::Revoked)
            ));
            let SessionStatus::Active(still_live) = auth::verify_session(&state.db, &live.0).await
            else {
                panic!("a live session must survive the sweep");
            };
            assert_eq!(still_live.id, live.1.id);
        }

        // ── account bootstrap ──────────────────────────────────────────────

        #[tokio::test]
        async fn test_no_admin_is_created_behind_the_users_back() {
            // Earlier builds minted an `admin` with a CSPRNG password nobody was
            // ever shown, leaving the account unusable.
            let pool = init_db("sqlite::memory:").await.unwrap();
            assert!(
                !auth::has_users(&pool).await,
                "a fresh database must be unclaimed so /auth/setup can open"
            );
            assert!(auth::all_users(&pool).await.is_empty());
        }

        #[tokio::test]
        async fn test_bootstrap_admin_variants() {
            // Values are passed in rather than read from the process environment
            // so a test can never leak credentials into another test's `init_db`.
            let unclaimed = init_db("sqlite::memory:").await.unwrap();
            auth::bootstrap_admin(&unclaimed, None, None, None, None).await;
            assert!(!auth::has_users(&unclaimed).await, "no env, no account");

            let headless = init_db("sqlite::memory:").await.unwrap();
            auth::bootstrap_admin(
                &headless,
                None,
                Some("headless-admin".to_string()),
                Some(PASSWORD.to_string()),
                None,
            )
            .await;
            let found = auth::find_user_by_username(&headless, "headless-admin")
                .await
                .unwrap();
            assert!(
                found.is_some(),
                "PRISM_ADMIN_PASSWORD bootstraps the account"
            );
            assert_eq!(found.unwrap().3, "admin");

            let owned = init_db("sqlite::memory:").await.unwrap();
            auth::create_user(&owned, "owner", "owner@prism.local", PASSWORD, "admin")
                .await
                .unwrap();
            auth::bootstrap_admin(
                &owned,
                None,
                Some("second-guest".to_string()),
                Some(PASSWORD.to_string()),
                None,
            )
            .await;
            assert!(
                auth::find_user_by_username(&owned, "second-guest")
                    .await
                    .unwrap()
                    .is_none(),
                "an owned library is never re-bootstrapped"
            );

            // The unattended escape hatch, with and without an account present.
            let create_via_reset = init_db("sqlite::memory:").await.unwrap();
            auth::bootstrap_admin(
                &create_via_reset,
                Some("first-password".to_string()),
                None,
                None,
                None,
            )
            .await;
            let created = auth::find_user_by_username(&create_via_reset, "admin")
                .await
                .unwrap();
            assert!(
                created.is_some(),
                "PRISM_RESET_ADMIN_PASSWORD works on a fresh DB"
            );

            let reset = init_db("sqlite::memory:").await.unwrap();
            let user_id =
                auth::create_user(&reset, "locked", "locked@prism.local", PASSWORD, "admin")
                    .await
                    .unwrap();
            let (token, _) = auth::create_session(&reset, user_id, None, None, None)
                .await
                .unwrap();
            auth::bootstrap_admin(&reset, Some("brand-new-password".to_string()), None, None, None).await;
            assert!(matches!(
                auth::verify_session(&reset, &token).await,
                SessionStatus::Refused(Rejection::Revoked)
            ));
            let rotated = auth::find_user_by_username(&reset, "locked")
                .await
                .unwrap()
                .unwrap();
            assert!(auth::verify_password("brand-new-password", &rotated.2));
        }

        #[tokio::test]
        async fn test_password_hash_round_trip() {
            let hash = auth::hash_password(PASSWORD).unwrap();
            assert!(hash.starts_with("$argon2"));
            assert!(auth::verify_password(PASSWORD, &hash));
            assert!(!auth::verify_password("wrong horse", &hash));
            assert!(!auth::verify_password("", &hash));
            // A corrupt hash must reject rather than panic.
            assert!(!auth::verify_password(PASSWORD, "not-an-argon2-hash"));
            assert!(auth::verify_password_blocking(PASSWORD.to_string(), hash).await);
        }

        // ── media credentials ──────────────────────────────────────────────

        #[test]
        fn test_media_token_sign_verify_and_tamper_detection() {
            let key = [7u8; 32];
            let other = [8u8; 32];
            let token = auth::sign_media_token(&key, 41, 77, 600);

            let principal = auth::verify_media_token(&key, &token).expect("a fresh token verifies");
            assert_eq!(principal.user_id, 41);
            assert_eq!(principal.session_id, 77);
            assert!(principal.expires_at > auth::now_secs());

            assert!(
                auth::verify_media_token(&other, &token).is_none(),
                "a different master key must not verify"
            );
            assert!(auth::verify_media_token(&key, "").is_none());
            assert!(auth::verify_media_token(&key, "no-dot-here").is_none());
            assert!(auth::verify_media_token(&key, "a.b").is_none());

            // One character of the payload changed: the MAC has to reject it.
            let (payload, mac) = token.split_once('.').unwrap();
            let mut flipped = payload.chars();
            let first = flipped.next().unwrap();
            let edited: String = if first == 'A' {
                std::iter::once('B').chain(flipped).collect()
            } else {
                std::iter::once('A').chain(flipped).collect()
            };
            assert!(auth::verify_media_token(&key, &format!("{edited}.{mac}")).is_none());

            // A token whose session it points at is forged by editing the payload.
            let tampered = auth::sign_media_token(&key, 41, 78, 600);
            let principal = auth::verify_media_token(&key, &tampered).unwrap();
            assert_eq!(principal.session_id, 78, "the MAC covers the session id");

            // Expired on purpose.
            let stale = auth::sign_media_token(&key, 41, 77, -1);
            assert!(auth::verify_media_token(&key, &stale).is_none());
        }

        #[tokio::test]
        async fn test_media_session_liveness_follows_revocation() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let state = &server.state;
            shift_session_ids(state, 900_000).await;

            let user_id = make_admin(state, "liveness").await;
            let (token, record) = auth::create_session(&state.db, user_id, None, None, None)
                .await
                .unwrap();
            let master_key = *state.vault_key.read();
            let media = auth::sign_media_token(&master_key, user_id, record.id, 600);
            let principal = auth::verify_media_token(&master_key, &media).unwrap();
            assert_eq!(principal.session_id, record.id);

            assert!(auth::media_session_alive(&state.db, principal.session_id).await);
            // Second read comes from the cache, which is what makes the
            // invalidation below the interesting part.
            assert!(auth::media_session_alive(&state.db, principal.session_id).await);

            auth::revoke_session(&state.db, record.id).await.unwrap();
            assert!(
                !auth::media_session_alive(&state.db, principal.session_id).await,
                "a revoked session must stop serving media immediately"
            );

            // A token whose session row is gone is dead too.
            let (token_two, record_two) =
                auth::create_session(&state.db, user_id, None, None, None)
                    .await
                    .unwrap();
            assert!(auth::media_session_alive(&state.db, record_two.id).await);
            sqlx::query("DELETE FROM auth_sessions WHERE id = ?")
                .bind(record_two.id)
                .execute(&state.db)
                .await
                .unwrap();
            auth::invalidate_media_session_cache(record_two.id);
            assert!(!auth::media_session_alive(&state.db, record_two.id).await);
            // The bearer path sees the same death, through the JOIN with users.
            assert!(matches!(
                auth::verify_session(&state.db, &token).await,
                SessionStatus::Refused(Rejection::Revoked)
            ));
            assert!(!token_two.is_empty());
        }

        #[test]
        fn test_session_label_from_user_agent() {
            assert_eq!(
                auth::session_label_from_user_agent(Some(
                    "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Mobile Safari/537.36"
                ))
                .as_deref(),
                Some("Chrome on Android")
            );
            assert_eq!(
                auth::session_label_from_user_agent(Some(
                    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36"
                ))
                .as_deref(),
                Some("Chrome on macOS")
            );
            assert_eq!(
                auth::session_label_from_user_agent(Some("curl/8.5.0")).as_deref(),
                Some("curl"),
                "no platform in the UA means no `on Unknown device` suffix"
            );
            assert_eq!(
                auth::session_label_from_user_agent(Some("prism-cli/0.1")).as_deref(),
                Some("prism-cli"),
                "the CLI is recognisable in the sessions list"
            );
            assert_eq!(auth::session_label_from_user_agent(None), None);
            assert_eq!(auth::session_label_from_user_agent(Some("   ")), None);
        }

        // ── sign-in surface ────────────────────────────────────────────────

        #[tokio::test]
        async fn test_status_answers_without_a_credential() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;

            let res = server
                .anonymous(Method::GET, "/api/v1/auth/status", LOOPBACK)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let body = body_json(res).await;
            assert_eq!(body["has_users"], json!(false));
            assert_eq!(body["needs_setup"], json!(true));
            assert_eq!(body["is_loopback"], json!(true));
            assert_eq!(body["trust_loopback"], json!(true));
            assert_eq!(body["trusted"], json!(true), "loopback needs no credential");
            assert_eq!(body["auth_required"], json!(false));
            // The gate hands a trusted local caller a principal even on a public
            // path, so `/auth/status` can answer "who am I" without a token.
            assert_eq!(body["session"]["kind"], json!("loopback"));
            assert_eq!(body["session"]["role"], json!("admin"));

            let res = server
                .anonymous(Method::GET, "/api/v1/auth/status", REMOTE)
                .await;
            assert_eq!(
                res.status(),
                StatusCode::OK,
                "the sign-in page must be reachable"
            );
            let body = body_json(res).await;
            assert_eq!(body["is_loopback"], json!(false));
            assert_eq!(body["auth_required"], json!(true));
            assert_eq!(body["trusted"], json!(false));
            assert!(
                body["session"].is_null(),
                "an anonymous remote caller has no session"
            );
        }

        #[tokio::test]
        async fn test_setup_token_gate_rejects_a_claimer_without_the_secret() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            auth::set_setting(&pool, "auth_setup_token", "open-sesame-42")
                .await
                .unwrap();

            // Wrong or missing token: nothing is created.
            let res = server
                .post_json(
                    "/api/v1/auth/setup",
                    REMOTE,
                    json!({ "username": "intruder", "password": PASSWORD }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            assert_eq!(
                body_json(res).await["reason"],
                json!("setup_token_required")
            );
            let res = server
                .post_json(
                    "/api/v1/auth/setup",
                    REMOTE,
                    json!({
                        "username": "intruder",
                        "password": PASSWORD,
                        "setup_token": "wrong-token",
                    }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            assert!(auth::find_user_by_username(&pool, "intruder")
                .await
                .unwrap()
                .is_none());

            // The right token claims the account as usual.
            let res = server
                .post_json(
                    "/api/v1/auth/setup",
                    REMOTE,
                    json!({
                        "username": "warden",
                        "password": PASSWORD,
                        "setup_token": "open-sesame-42",
                    }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::CREATED);
        }

        #[tokio::test]
        async fn test_generated_setup_code_gates_remote_claims_and_clears_on_claim() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;

            let code = auth::setup_token(&pool)
                .await
                .expect("a fresh database generates a first-run code");
            assert_eq!(code.len(), 9, "XXXX-XXXX format: {code}");
            assert_eq!(code.as_bytes()[4], b'-');

            // Remote callers need the code; loopback callers do not.
            let res = server
                .anonymous(Method::GET, "/api/v1/auth/status", REMOTE)
                .await;
            assert_eq!(body_json(res).await["setup_token_required"], json!(true));
            let res = server
                .anonymous(Method::GET, "/api/v1/auth/status", LOOPBACK)
                .await;
            assert_eq!(body_json(res).await["setup_token_required"], json!(false));

            let res = server
                .post_json(
                    "/api/v1/auth/setup",
                    REMOTE,
                    json!({ "username": "intruder", "password": PASSWORD }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            assert_eq!(
                body_json(res).await["reason"],
                json!("setup_token_required")
            );

            let res = server
                .post_json(
                    "/api/v1/auth/setup",
                    REMOTE,
                    json!({
                        "username": "intruder",
                        "password": PASSWORD,
                        "setup_token": "WRONG-CODE",
                    }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);

            // Case-insensitive and dash-insensitive: `abcd efgh` works too.
            let typed = code.replace('-', " ").to_lowercase();
            let res = server
                .post_json(
                    "/api/v1/auth/setup",
                    REMOTE,
                    json!({
                        "username": "warden",
                        "password": PASSWORD,
                        "setup_token": typed,
                    }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::CREATED);
            assert!(
                auth::setup_token(&pool).await.is_none(),
                "the code is cleared once the library is claimed"
            );
        }

        #[tokio::test]
        async fn test_loopback_claims_without_the_code_unless_trust_is_off() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let code = auth::setup_token(&pool).await.unwrap();

            // Loopback trust off: the local client needs the code too.
            auth::set_bool_setting(&pool, "auth_trust_loopback", false)
                .await
                .unwrap();
            let res = server
                .anonymous(Method::GET, "/api/v1/auth/status", LOOPBACK)
                .await;
            assert_eq!(body_json(res).await["setup_token_required"], json!(true));

            let res = server
                .post_json(
                    "/api/v1/auth/setup",
                    LOOPBACK,
                    json!({ "username": "local", "password": PASSWORD }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);

            let res = server
                .post_json(
                    "/api/v1/auth/setup",
                    LOOPBACK,
                    json!({
                        "username": "local",
                        "password": PASSWORD,
                        "setup_token": code,
                    }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::CREATED);
        }

        #[tokio::test]
        async fn test_setup_code_file_is_owner_only_and_survives_restart() {
            let dir = TempDir::new().unwrap();
            let db_path = dir.path().join("prism.db");
            let url = format!("sqlite://{}", db_path.to_string_lossy());

            let pool = init_db(&url).await.unwrap();
            let code = auth::setup_token(&pool).await.unwrap();
            let code_path = dir.path().join("setup-code.txt");
            assert_eq!(
                std::fs::read_to_string(&code_path).unwrap().trim(),
                code,
                "the code is written next to the database"
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(&code_path)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777;
                assert_eq!(mode, 0o600, "setup-code.txt must be owner-readable only");
            }
            drop(pool);

            // A restart keeps the same code until someone claims the library.
            let reopened = init_db(&url).await.unwrap();
            assert_eq!(auth::setup_token(&reopened).await.unwrap(), code);
        }

        #[tokio::test]
        async fn test_setup_token_override_respects_minimum_length() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            auth::apply_setup_token_override(&pool, Some("custom-code-42".to_string())).await;
            assert_eq!(
                auth::setup_token(&pool).await.unwrap(),
                "custom-code-42"
            );

            auth::apply_setup_token_override(&pool, Some("short".to_string())).await;
            assert_eq!(
                auth::setup_token(&pool).await.unwrap(),
                "custom-code-42",
                "a too-short override is ignored"
            );
        }

        #[tokio::test]
        async fn test_setup_claims_admin_once() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;

            let (token, media) = server.claim_admin("warden", LOOPBACK).await;
            assert!(!token.is_empty() && !media.is_empty());

            let (user_id, _, hash, role) = auth::find_user_by_username(&pool, "warden")
                .await
                .unwrap()
                .expect("the claimer is recorded");
            assert_eq!(role, "admin");
            assert!(auth::verify_password(PASSWORD, &hash));
            assert_eq!(
                auth::username_of(&pool, user_id).await,
                "warden",
                "the gate reads the display name from the users row"
            );

            // The window closes on the first success: a later claim is told to
            // sign in rather than queued behind the winner.
            let res = server
                .post_json(
                    "/api/v1/auth/setup",
                    REMOTE,
                    json!({ "username": "second", "password": PASSWORD }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::CONFLICT);
            assert_eq!(body_json(res).await["reason"], json!("setup_taken"));
            assert!(auth::find_user_by_username(&pool, "second")
                .await
                .unwrap()
                .is_none());

            // The token from the claim is a normal session.
            let res = server
                .signed(Method::GET, "/api/v1/auth/session", &token, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(body_json(res).await["username"], json!("warden"));
        }

        #[tokio::test]
        async fn test_setup_race_has_a_single_winner() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;

            let token = auth::setup_token(&pool).await.expect("a first-run code is generated");
            let left = server.post_json(
                "/api/v1/auth/setup",
                REMOTE,
                json!({ "username": "first", "password": PASSWORD, "setup_token": token }),
            );
            let right = server.post_json(
                "/api/v1/auth/setup",
                LOOPBACK,
                json!({ "username": "second", "password": PASSWORD, "setup_token": token }),
            );
            let (left, right) = tokio::join!(left, right);
            let statuses = [left.status(), right.status()];
            let created = statuses
                .iter()
                .filter(|status| **status == StatusCode::CREATED)
                .count();
            assert_eq!(
                created, 1,
                "the transaction must admit exactly one claimer: {statuses:?}"
            );
            let owners: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(owners, 1);
        }

        #[tokio::test]
        async fn test_setup_and_login_reject_weak_input() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;

            let res = server
                .post_json(
                    "/api/v1/auth/setup",
                    LOOPBACK,
                    json!({ "username": "shorty", "password": "short" }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
            assert_eq!(body_json(res).await["reason"], json!("password_too_short"));

            let res = server
                .post_json(
                    "/api/v1/auth/setup",
                    LOOPBACK,
                    json!({ "username": "ada@prism.local", "password": PASSWORD }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
            assert_eq!(body_json(res).await["reason"], json!("username_invalid"));

            // An unknown account and a wrong password answer identically.
            let unknown = server.sign_in("nobody", "whatever-ever", REMOTE).await;
            assert_eq!(unknown.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(
                body_json(unknown).await["reason"],
                json!("invalid_credentials")
            );

            let res = server
                .post_json(
                    "/api/v1/auth/setup",
                    LOOPBACK,
                    json!({ "username": "real", "password": PASSWORD }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::CREATED);
            let wrong = server.sign_in("real", "not the password", REMOTE).await;
            assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(
                body_json(wrong).await["reason"],
                json!("invalid_credentials"),
                "no oracle for which half was wrong"
            );
        }

        #[tokio::test]
        async fn test_login_is_throttled_per_ip_and_username() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            make_admin(&server.state, "throttle").await;

            for _ in 0..5 {
                let res = server.sign_in("throttle", "nope", REMOTE).await;
                assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            }

            // The right password arrives at a closed door for the cooldown.
            let res = server.sign_in("throttle", PASSWORD, REMOTE).await;
            assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
            let body = body_json(res).await;
            assert_eq!(body["reason"], json!("too_many_attempts"));
            assert!(body["retry_after_secs"].as_u64().unwrap() > 0);

            // Another address is unaffected: the bucket is a pair, not an IP.
            let res = server.sign_in("throttle", "nope", OTHER).await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        }

        #[tokio::test]
        async fn test_login_per_ip_ceiling_blunts_username_spraying() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            make_admin(&server.state, "spray-target").await;

            // 20 guesses, each against a name that does not exist, so no single
            // username bucket fills up.
            for attempt in 0..20 {
                let res = server
                    .sign_in(&format!("probe-{attempt}"), "nope", REMOTE)
                    .await;
                assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "attempt {attempt}");
            }
            let res = server.sign_in("spray-target", PASSWORD, REMOTE).await;
            assert_eq!(
                res.status(),
                StatusCode::TOO_MANY_REQUESTS,
                "the per-address ceiling must trip even with fresh usernames"
            );
        }

        #[tokio::test]
        async fn test_successful_login_clears_the_failure_bucket() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            make_admin(&server.state, "recovering").await;

            for _ in 0..4 {
                server.sign_in("recovering", "nope", REMOTE).await;
            }
            let (token, _) = server.sign_in_creds("recovering", REMOTE).await;
            assert!(!token.is_empty());

            // The slate is wiped, so a lone typo afterwards is not attempt five.
            let res = server.sign_in("recovering", "nope", REMOTE).await;
            assert_eq!(
                res.status(),
                StatusCode::UNAUTHORIZED,
                "a success must reset the pair's counter"
            );
        }

        #[tokio::test]
        async fn test_loopback_sign_in_is_never_throttled() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            make_admin(&server.state, "typos").await;

            for _ in 0..8 {
                let res = server.sign_in("typos", "nope", LOOPBACK).await;
                assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            }
            let (token, _) = server.sign_in_creds("typos", LOOPBACK).await;
            assert!(!token.is_empty(), "the machine owner is never locked out");
        }

        // ── session management ─────────────────────────────────────────────

        #[tokio::test]
        async fn test_logout_ends_the_session_and_is_idempotent() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            make_admin(&server.state, "signout").await;
            let (token, _) = server.sign_in_creds("signout", REMOTE).await;

            assert_eq!(
                server
                    .signed(Method::GET, "/api/v1/auth/session", &token, REMOTE)
                    .await
                    .status(),
                StatusCode::OK
            );

            let res = server
                .signed(Method::POST, "/api/v1/auth/logout", &token, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);

            let res = server
                .signed(Method::GET, "/api/v1/auth/session", &token, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(res.headers()["x-prism-auth-reason"], "session_revoked");

            // Signing out with a token that is already dead is not an error.
            let res = server
                .signed(Method::POST, "/api/v1/auth/logout", &token, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
        }

        #[tokio::test]
        async fn test_sessions_are_listed_and_revoked_one_by_one() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            make_admin(&server.state, "many-devices").await;
            let (phone, _) = server.sign_in_creds("many-devices", REMOTE).await;
            let (laptop, _) = server.sign_in_creds("many-devices", OTHER).await;

            let res = server
                .signed(Method::GET, "/api/v1/auth/sessions", &laptop, OTHER)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let rows = body_json(res).await;
            let rows = rows.as_array().expect("a session list");
            assert_eq!(rows.len(), 2);
            let currents: Vec<&Value> = rows
                .iter()
                .filter(|row| row["current"].as_bool() == Some(true))
                .collect();
            assert_eq!(currents.len(), 1, "exactly one row is this device");
            assert_eq!(currents[0]["client_ip"], json!(OTHER.to_string()));

            let other_id = rows
                .iter()
                .find(|row| row["current"].as_bool() != Some(true))
                .unwrap()["id"]
                .as_i64()
                .unwrap();
            let res = server
                .signed(
                    Method::DELETE,
                    &format!("/api/v1/auth/sessions/{other_id}"),
                    &laptop,
                    OTHER,
                )
                .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);

            let res = server
                .signed(Method::GET, "/api/v1/auth/session", &phone, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "the phone is out");

            let res = server
                .signed(
                    Method::DELETE,
                    "/api/v1/auth/sessions/999999",
                    &laptop,
                    OTHER,
                )
                .await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);
        }

        #[tokio::test]
        async fn test_revoke_everywhere_keeps_the_caller_signed_in() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            make_admin(&server.state, "elsewhere").await;
            let (phone, _) = server.sign_in_creds("elsewhere", REMOTE).await;
            let (laptop, _) = server.sign_in_creds("elsewhere", OTHER).await;

            let res = server
                .signed(
                    Method::POST,
                    "/api/v1/auth/sessions/revoke-all",
                    &laptop,
                    OTHER,
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(body_json(res).await["sessions_revoked"], json!(1));

            assert_eq!(
                server
                    .signed(Method::GET, "/api/v1/auth/session", &laptop, OTHER)
                    .await
                    .status(),
                StatusCode::OK,
                "clicking 'sign out everywhere' must not sign you out here"
            );
            assert_eq!(
                server
                    .signed(Method::GET, "/api/v1/auth/session", &phone, REMOTE)
                    .await
                    .status(),
                StatusCode::UNAUTHORIZED
            );
        }

        #[tokio::test]
        async fn test_change_password_revokes_other_devices_only() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            make_admin(&server.state, "rotator").await;
            let (phone, _) = server.sign_in_creds("rotator", REMOTE).await;
            let (laptop, _) = server.sign_in_creds("rotator", OTHER).await;

            let res = server
                .signed_post(
                    "/api/v1/auth/password",
                    &laptop,
                    json!({ "current_password": PASSWORD, "new_password": "a better passphrase" }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(body_json(res).await["sessions_revoked"], json!(1));

            assert_eq!(
                server
                    .signed(Method::GET, "/api/v1/auth/session", &laptop, OTHER)
                    .await
                    .status(),
                StatusCode::OK,
                "the device that changed the password keeps its session"
            );
            assert_eq!(
                server
                    .signed(Method::GET, "/api/v1/auth/session", &phone, REMOTE)
                    .await
                    .status(),
                StatusCode::UNAUTHORIZED,
                "every other device is signed out"
            );

            let res = server.sign_in("rotator", PASSWORD, OTHER).await;
            assert_eq!(
                res.status(),
                StatusCode::UNAUTHORIZED,
                "the old password is spent"
            );

            // A wrong current password changes nothing.
            let res = server
                .sign_in("rotator", "a better passphrase", OTHER)
                .await;
            assert_eq!(
                res.status(),
                StatusCode::OK,
                "the new password is the password"
            );
            let (fresh, _) = credentials(res).await;
            let res = server
                .signed_post(
                    "/api/v1/auth/password",
                    &fresh,
                    json!({ "current_password": "not it", "new_password": "ignored password" }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(
                server
                    .signed(Method::GET, "/api/v1/auth/session", &fresh, OTHER)
                    .await
                    .status(),
                StatusCode::OK
            );

            // Too-short new passwords are refused before anything is written.
            let res = server
                .signed_post(
                    "/api/v1/auth/password",
                    &fresh,
                    json!({ "current_password": "a better passphrase", "new_password": "tiny" }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        }

        #[tokio::test]
        async fn test_recover_admin_is_loopback_only_and_revokes_sessions() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            // The account from an older build: present, with a password nobody
            // was ever shown.
            let legacy_user_id = auth::create_user(
                &server.state.db,
                "admin",
                "admin@prism.local",
                "lost forever",
                "admin",
            )
            .await
            .unwrap();
            let (stolen_token, _) =
                auth::create_session(&server.state.db, legacy_user_id, None, None, None)
                    .await
                    .unwrap();

            let res = server
                .post_json(
                    "/api/v1/auth/recover-admin",
                    REMOTE,
                    json!({ "new_password": "set from the console" }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            assert_eq!(body_json(res).await["reason"], json!("loopback_only"));

            // From the server host no credential is needed: the socket address
            // is the authorisation.
            let res = server
                .post_json(
                    "/api/v1/auth/recover-admin",
                    LOOPBACK,
                    json!({ "username": "admin", "new_password": "set from the console" }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(body_json(res).await["sessions_revoked"], json!(1));

            assert!(matches!(
                auth::verify_session(&server.state.db, &stolen_token).await,
                SessionStatus::Refused(Rejection::Revoked)
            ));
            let res = server
                .sign_in("admin", "set from the console", REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::OK, "the account is usable again");
            let (token, _) = credentials(res).await;
            assert!(!token.is_empty());

            // With no accounts at all there is nothing to recover, and the
            // caller is pointed at `/auth/setup`.
            let unclaimed = Server::new(init_db("sqlite::memory:").await.unwrap()).await;
            let res = unclaimed
                .post_json(
                    "/api/v1/auth/recover-admin",
                    LOOPBACK,
                    json!({ "new_password": "no accounts here" }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::CONFLICT);
            assert_eq!(body_json(res).await["reason"], json!("no_users_use_setup"));
        }

        #[tokio::test]
        async fn test_user_administration_is_admin_only() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let admin_id = make_admin(&server.state, "chief").await;
            auth::create_user(
                &server.state.db,
                "viewer",
                "viewer@prism.local",
                PASSWORD,
                "user",
            )
            .await
            .unwrap();

            let (viewer, _) = server.sign_in_creds("viewer", REMOTE).await;
            let res = server
                .signed(Method::GET, "/api/v1/auth/users", &viewer, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            assert_eq!(body_json(res).await["reason"], json!("admin_required"));

            let res = server
                .signed_post(
                    "/api/v1/auth/users",
                    &viewer,
                    json!({ "username": "sneaky", "password": PASSWORD, "role": "admin" }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            assert!(auth::find_user_by_username(&pool, "sneaky")
                .await
                .unwrap()
                .is_none());

            let (chief, _) = server.sign_in_creds("chief", REMOTE).await;
            let res = server
                .signed(Method::GET, "/api/v1/auth/users", &chief, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let names: Vec<String> = body_json(res)
                .await
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["username"].as_str().unwrap_or_default().to_string())
                .collect();
            assert!(names.contains(&"chief".to_string()) && names.contains(&"viewer".to_string()));

            let res = server
                .signed_post(
                    "/api/v1/auth/users",
                    &chief,
                    json!({ "username": "assistant", "password": PASSWORD }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let created = body_json(res).await;
            assert_eq!(created["role"], json!("user"), "a role must be asked for");
            let new_id = created["id"].as_i64().unwrap();

            let res = server
                .signed_post(
                    "/api/v1/auth/users",
                    &chief,
                    json!({ "username": "assistant", "password": PASSWORD }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::CONFLICT);

            // Signing in as the new account proves the password took.
            let (assistant, _) = server.sign_in_creds("assistant", REMOTE).await;
            let res = server
                .signed(Method::GET, "/api/v1/auth/users", &assistant, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "still not an admin");

            let res = server
                .signed(
                    Method::DELETE,
                    &format!("/api/v1/auth/users/{admin_id}"),
                    &chief,
                    REMOTE,
                )
                .await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "no self-deletion");

            let res = server
                .signed(Method::DELETE, "/api/v1/auth/users/999999", &chief, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);

            let res = server
                .signed(
                    Method::DELETE,
                    &format!("/api/v1/auth/users/{new_id}"),
                    &chief,
                    REMOTE,
                )
                .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            assert!(auth::find_user_by_username(&pool, "assistant")
                .await
                .unwrap()
                .is_none());
        }

        #[tokio::test]
        async fn test_deleting_a_user_signs_their_devices_out() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let user_id = auth::create_user(
                &server.state.db,
                "departing",
                "departing@prism.local",
                PASSWORD,
                "user",
            )
            .await
            .unwrap();
            make_admin(&server.state, "boss").await;
            let (theirs, _) = server.sign_in_creds("departing", REMOTE).await;
            let (boss, _) = server.sign_in_creds("boss", REMOTE).await;

            let res = server
                .signed(
                    Method::DELETE,
                    &format!("/api/v1/auth/users/{user_id}"),
                    &boss,
                    REMOTE,
                )
                .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);

            let res = server
                .signed(Method::GET, "/api/v1/auth/session", &theirs, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM auth_sessions")
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(rows, 1, "only the boss's session is left");
        }

        #[tokio::test]
        async fn test_media_token_endpoint_is_for_session_callers() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            make_admin(&server.state, "minter").await;
            let (token, media) = server.sign_in_creds("minter", REMOTE).await;

            let res = server
                .signed(Method::POST, "/api/v1/auth/media-token", &token, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let body = body_json(res).await;
            let refreshed = body["media_token"].as_str().unwrap_or_default();
            assert!(!refreshed.is_empty());
            assert!(
                body["media_expires_at"].as_i64().unwrap_or_default() > auth::now_secs(),
                "the client is handed an absolute expiry, not a TTL to guess with"
            );
            let master_key = *server.state.vault_key.read();
            let principal = auth::verify_media_token(&master_key, refreshed).unwrap();
            let SessionStatus::Active(record) =
                auth::verify_session(&server.state.db, &token).await
            else {
                panic!("the caller's session is live");
            };
            assert_eq!(principal.session_id, record.id, "bound to this session");
            assert!(!media.is_empty());

            // A loopback caller is already fully trusted and has no session row
            // to bind a media credential to.
            let res = server
                .anonymous(Method::POST, "/api/v1/auth/media-token", LOOPBACK)
                .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            assert_eq!(body_json(res).await["reason"], json!("session_required"));
        }

        // ── the gate ───────────────────────────────────────────────────────

        #[tokio::test]
        async fn test_remote_caller_is_challenged_on_library_data() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            seed_photo(&server.state).await;

            let res = server
                .anonymous(Method::GET, "/api/v1/photos", REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            assert!(res.headers()[header::WWW_AUTHENTICATE]
                .to_str()
                .unwrap()
                .starts_with("Bearer error=\"invalid_token\""));
            assert_eq!(body_json(res).await["reason"], json!("session_missing"));

            // A garbage bearer is refused, and says which one it was.
            let res = server
                .signed(Method::GET, "/api/v1/photos", "not-a-real-token", REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(res.headers()["x-prism-auth-reason"], "session_missing");

            // `/local` reads the filesystem directly, so it is challenged too.
            let res = server
                .anonymous(Method::GET, "/local?path=/etc/passwd", REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

            let res = server
                .anonymous(Method::GET, "/thumbnails/anything.jpg", REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

            // Once signed in, the same caller gets the data.
            let (token, _) = server.claim_admin("resident", REMOTE).await;
            let ids = {
                let res = server
                    .signed(Method::GET, "/api/v1/photos", &token, REMOTE)
                    .await;
                assert_eq!(res.status(), StatusCode::OK);
                let photos: Vec<Photo> = serde_json::from_value(body_json(res).await).unwrap();
                photos.iter().map(|p| p.id).collect::<Vec<_>>()
            };
            assert_eq!(ids.len(), 1, "the listing is complete once signed in");
        }

        #[tokio::test]
        async fn test_a_signed_in_client_can_write() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let photo_id = seed_photo(&server.state).await;
            let (token, _) = server.claim_admin("writer", REMOTE).await;

            let res = server
                .signed_post(
                    &format!("/api/v1/photos/{photo_id}/favorite"),
                    &token,
                    json!({}),
                )
                .await;
            assert!(
                res.status().is_success(),
                "favorite toggle: {:?}",
                res.status()
            );
            assert_eq!(body_json(res).await["is_favorite"], json!(true));

            let favorite: i64 = sqlx::query_scalar("SELECT is_favorite FROM photos WHERE id = ?")
                .bind(photo_id)
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(favorite, 1, "the write reached the database");
        }

        #[tokio::test]
        async fn test_public_endpoints_stay_open_to_remote_callers() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;

            // Liveness and device discovery have to answer before anyone exists.
            for uri in [
                "/health",
                "/api/v1/lan/nearby",
                "/api/v1/lan/network-info",
                "/api-docs/openapi.json",
                "/swagger-ui/",
            ] {
                let res = server.anonymous(Method::GET, uri, REMOTE).await;
                assert_ne!(
                    res.status(),
                    StatusCode::UNAUTHORIZED,
                    "{uri} must stay reachable"
                );
            }

            // Pairing is how a phone starts, before it has anything to show.
            let res = server
                .anonymous(Method::POST, "/api/v1/lan/pair/request", REMOTE)
                .await;
            assert_ne!(res.status(), StatusCode::UNAUTHORIZED);

            // The share portal is anonymous by design; revoking a share is not.
            let res = server
                .anonymous(Method::GET, "/api/v1/shares/deadbeef", REMOTE)
                .await;
            assert_ne!(
                res.status(),
                StatusCode::UNAUTHORIZED,
                "a share link must open"
            );
            let res = server
                .anonymous(Method::GET, "/api/v1/shares/deadbeef/download", REMOTE)
                .await;
            assert_ne!(res.status(), StatusCode::UNAUTHORIZED);
            let res = server
                .anonymous(Method::DELETE, "/api/v1/shares/deadbeef", REMOTE)
                .await;
            assert_eq!(
                res.status(),
                StatusCode::UNAUTHORIZED,
                "revoking needs a credential"
            );

            // Sample images feed the onboarding tour, which runs pre-sign-in.
            let res = server
                .anonymous(Method::GET, "/api/v1/sample-images/x.jpg", REMOTE)
                .await;
            assert_ne!(res.status(), StatusCode::UNAUTHORIZED);

            // `/auth/status` is exempt but `/auth/sessions` is not: the list is
            // exact, not a prefix match.
            let res = server
                .anonymous(Method::GET, "/api/v1/auth/status", REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let res = server
                .anonymous(Method::GET, "/api/v1/auth/sessions", REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            let res = server
                .anonymous(Method::POST, "/api/v1/auth/media-token", REMOTE)
                .await;
            assert_eq!(
                res.status(),
                StatusCode::UNAUTHORIZED,
                "minting is not exempt"
            );
        }

        #[tokio::test]
        async fn test_api_key_protection_never_blocks_the_sign_in_page() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            seed_photo(&server.state).await;
            // The setting that used to break the SPA: with a key required, every
            // raw `fetch` got a 401 — the sign-in page included.
            auth::set_bool_setting(&server.state.db, "api_key_enabled", true)
                .await
                .unwrap();
            let master_key = *server.state.vault_key.read();
            crate::services::secrets::set_secret(
                &server.state.db,
                &master_key,
                "api_key",
                "library-key",
            )
            .await
            .unwrap();

            let res = server
                .anonymous(Method::GET, "/api/v1/photos", REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

            // The credential entry points answer regardless.
            let res = server
                .anonymous(Method::GET, "/api/v1/auth/status", REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let res = server.sign_in("nobody", PASSWORD, REMOTE).await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(
                body_json(res).await["reason"],
                json!("invalid_credentials"),
                "the handler answered, not the gate"
            );

            // A key is a complete credential for a headless client.
            let key = [("x-api-key", "library-key")];
            let res = server
                .send(build(
                    Method::GET,
                    "/api/v1/photos",
                    Some(REMOTE),
                    &key,
                    Body::empty(),
                ))
                .await;
            assert_eq!(res.status(), StatusCode::OK, "X-API-Key opens the library");

            let wrong = [("x-api-key", "wrong-key")];
            let res = server
                .send(build(
                    Method::GET,
                    "/api/v1/photos",
                    Some(REMOTE),
                    &wrong,
                    Body::empty(),
                ))
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(res.headers()["x-prism-auth-reason"], "invalid_api_key");
        }

        #[tokio::test]
        async fn test_a_session_still_works_with_the_key_dead() {
            // A dead session must not stop a configured key from being
            // considered, so a phone whose token expired can still be rescued
            // from the server terminal.
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            seed_photo(&server.state).await;
            make_admin(&server.state, "keepalive").await;
            let (token, _) = server.sign_in_creds("keepalive", REMOTE).await;

            let master_key = *server.state.vault_key.read();
            crate::services::secrets::set_secret(
                &server.state.db,
                &master_key,
                "api_key",
                "rescue-key",
            )
            .await
            .unwrap();
            auth::set_bool_setting(&server.state.db, "api_key_enabled", true)
                .await
                .unwrap();
            sqlx::query("UPDATE auth_sessions SET expires_at = ? WHERE token_hash = ?")
                .bind(auth::now_secs() - 1)
                .bind(auth::hash_token(&token))
                .execute(&server.state.db)
                .await
                .unwrap();

            let res = server
                .signed(Method::GET, "/api/v1/photos", &token, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(res.headers()["x-prism-auth-reason"], "session_expired");

            let key = [("x-api-key", "rescue-key")];
            let res = server
                .send(build(
                    Method::GET,
                    "/api/v1/photos",
                    Some(REMOTE),
                    &key,
                    Body::empty(),
                ))
                .await;
            assert_eq!(res.status(), StatusCode::OK, "the key still answers");
        }

        #[tokio::test]
        async fn test_loopback_trust_can_be_switched_off() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            seed_photo(&server.state).await;
            make_admin(&server.state, "owner").await;

            assert_eq!(
                server
                    .anonymous(Method::GET, "/api/v1/photos", LOOPBACK)
                    .await
                    .status(),
                StatusCode::OK,
                "trusted by default"
            );

            let res = server
                .post_json(
                    "/api/v1/auth/settings",
                    LOOPBACK,
                    json!({ "trust_loopback": false }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK);

            // Off means off: the machine the server runs on signs in too.
            let res = server
                .anonymous(Method::GET, "/api/v1/photos", LOOPBACK)
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

            // Sign-in is still reachable, and a token now opens the library.
            let (token, _) = server.sign_in_creds("owner", LOOPBACK).await;
            assert_eq!(
                server
                    .signed(Method::GET, "/api/v1/photos", &token, LOOPBACK)
                    .await
                    .status(),
                StatusCode::OK
            );

            // Turning trust back on needs both a session and the machine's own
            // socket: with trust off, loopback is just another address.
            let res = server
                .signed_post_from(
                    "/api/v1/auth/settings",
                    &token,
                    LOOPBACK,
                    json!({ "trust_loopback": true }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(
                server
                    .anonymous(Method::GET, "/api/v1/photos", LOOPBACK)
                    .await
                    .status(),
                StatusCode::OK,
                "the desktop app is seamless again"
            );
        }

        #[tokio::test]
        async fn test_loopback_trust_toggle_is_not_reachable_remotely() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            make_admin(&server.state, "remote-toggle").await;
            let (token, _) = server.sign_in_creds("remote-toggle", REMOTE).await;

            let res = server
                .signed_post(
                    "/api/v1/auth/settings",
                    &token,
                    json!({ "trust_loopback": false }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            assert_eq!(body_json(res).await["reason"], json!("loopback_only"));

            // ...and the current configuration is visible either way.
            let res = server
                .signed(Method::GET, "/api/v1/auth/settings", &token, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let body = body_json(res).await;
            assert_eq!(body["trust_loopback"], json!(true));
            assert_eq!(body["caller_is_loopback"], json!(false));
            assert_eq!(body["caller_kind"], json!("session"));
        }

        #[tokio::test]
        async fn test_a_forwarded_header_can_only_lose_trust() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            seed_photo(&server.state).await;

            // A reverse proxy in front of Prism must not hand every LAN client
            // machine-owner rights: a loopback peer that names another client is
            // demoted to the address it names.
            let xff = [("x-forwarded-for", "203.0.113.9")];
            let res = server
                .send(build(
                    Method::GET,
                    "/api/v1/photos",
                    Some(LOOPBACK),
                    &xff,
                    Body::empty(),
                ))
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "XFF removed trust");

            // From an untrusted address the header is noise, never a credential:
            // a client cannot launder itself into the loopback class.
            let xff = [("x-forwarded-for", "127.0.0.1")];
            let res = server
                .send(build(
                    Method::GET,
                    "/api/v1/photos",
                    Some(REMOTE),
                    &xff,
                    Body::empty(),
                ))
                .await;
            assert_eq!(
                res.status(),
                StatusCode::UNAUTHORIZED,
                "XFF granted no trust"
            );

            // `Forward: for=` is the same question asked differently, and an
            // IPv6 literal in brackets still parses.
            let fwd = [("forward", "for=\"[2001:db8::1]\";by=127.0.0.1")];
            let res = server
                .send(build(
                    Method::GET,
                    "/api/v1/photos",
                    Some(LOOPBACK),
                    &fwd,
                    Body::empty(),
                ))
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

            // An unparseable claim is ignored rather than trusted: the peer
            // address stands.
            let junk = [("x-forwarded-for", "not-an-address")];
            let res = server
                .send(build(
                    Method::GET,
                    "/api/v1/photos",
                    Some(LOOPBACK),
                    &junk,
                    Body::empty(),
                ))
                .await;
            assert_eq!(res.status(), StatusCode::OK, "still loopback");

            // The list is `client, proxy, proxy`: only the first hop is used.
            let chain = [("x-forwarded-for", "127.0.0.1, 203.0.113.9")];
            let res = server
                .send(build(
                    Method::GET,
                    "/api/v1/photos",
                    Some(LOOPBACK),
                    &chain,
                    Body::empty(),
                ))
                .await;
            assert_eq!(res.status(), StatusCode::OK, "first entry wins");
        }

        #[tokio::test]
        async fn test_media_credential_is_read_only_and_bound_to_its_session() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let photo_id = seed_photo(&server.state).await;
            shift_session_ids(&server.state, 800_000).await;
            make_admin(&server.state, "cameraphone").await;
            let (token, media) = server.sign_in_creds("cameraphone", REMOTE).await;

            // `<img>`-style: no headers available, so the credential rides in the
            // query string and the response must stay out of shared caches.
            let res = server
                .anonymous(
                    Method::GET,
                    &format!("/api/v1/photos/{photo_id}?auth_token={media}"),
                    REMOTE,
                )
                .await;
            assert_eq!(
                res.status(),
                StatusCode::OK,
                "the media credential should open the photo: {:?}",
                res.headers().get("x-prism-auth-reason")
            );
            assert!(
                res.headers()["cache-control"]
                    .to_str()
                    .unwrap_or_default()
                    .contains("private"),
                "a token-bearing URL must not be storable by a shared cache"
            );

            // The same token cannot be replayed against a method that changes
            // state, even though it is right there in the URL.
            let res = server
                .anonymous(
                    Method::POST,
                    &format!("/api/v1/albums?auth_token={media}"),
                    REMOTE,
                )
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "GET/HEAD only");
            assert_eq!(res.headers()["x-prism-auth-reason"], "session_missing");

            // Nor a DELETE on a gated prefix.
            let res = server
                .anonymous(
                    Method::DELETE,
                    &format!("/api/v1/photos/{photo_id}?auth_token={media}"),
                    REMOTE,
                )
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

            // A token from a session that has since been revoked stops working.
            let user_id = auth::find_user_by_username(&pool, "cameraphone")
                .await
                .unwrap()
                .unwrap()
                .0;
            auth::revoke_all_for_user(&server.state.db, user_id, None)
                .await
                .unwrap();
            let res = server
                .anonymous(
                    Method::GET,
                    &format!("/api/v1/photos/{photo_id}?auth_token={media}"),
                    REMOTE,
                )
                .await;
            assert_eq!(
                res.status(),
                StatusCode::UNAUTHORIZED,
                "revocation propagates"
            );
            assert!(!token.is_empty());
        }

        #[tokio::test]
        async fn test_a_forged_media_token_is_refused() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let photo_id = seed_photo(&server.state).await;

            // Signed with some other key: the shape is right, the MAC is not.
            let forged = auth::sign_media_token(&[3u8; 32], 1, 1, 600);
            let res = server
                .anonymous(
                    Method::GET,
                    &format!("/api/v1/photos/{photo_id}?auth_token={forged}"),
                    REMOTE,
                )
                .await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(res.headers()["x-prism-auth-reason"], "unauthorized");

            // Genuinely malformed values must not panic the gate.
            for junk in ["", "abc", "abc.", ".abc", "%20abc%20", "a.b.c"] {
                let res = server
                    .anonymous(
                        Method::GET,
                        &format!("/api/v1/photos/{photo_id}?auth_token={junk}"),
                        REMOTE,
                    )
                    .await;
                assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{junk:?}");
            }
        }

        #[tokio::test]
        async fn test_missing_connect_info_is_treated_as_loopback() {
            // `oneshot` supplies no peer address. The gate reads that as a local
            // caller — which is what the rest of this suite relies on, and what
            // production avoids via `into_make_service_with_connect_info`.
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            seed_photo(&server.state).await;

            let res = server
                .send(build(
                    Method::GET,
                    "/api/v1/photos",
                    None,
                    &[],
                    Body::empty(),
                ))
                .await;
            assert_eq!(res.status(), StatusCode::OK);
        }

        #[tokio::test]
        async fn test_gate_reasons_drive_the_sign_in_screen() {
            // The SPA keys its "show login" transition on these four strings.
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            seed_photo(&server.state).await;
            make_admin(&server.state, "contract").await;
            let (token, _) = server.sign_in_creds("contract", REMOTE).await;
            let SessionStatus::Active(record) =
                auth::verify_session(&server.state.db, &token).await
            else {
                panic!("the session just created must be live");
            };
            let session_id = record.id;

            let photos = || server.signed(Method::GET, "/api/v1/photos", &token, REMOTE);
            assert_eq!(photos().await.status(), StatusCode::OK);

            sqlx::query("UPDATE auth_sessions SET expires_at = ? WHERE id = ?")
                .bind(auth::now_secs() - 10)
                .bind(session_id)
                .execute(&server.state.db)
                .await
                .unwrap();
            let res = photos().await;
            assert_eq!(res.headers()["x-prism-auth-reason"], "session_expired");

            sqlx::query("UPDATE auth_sessions SET revoked_at = ?, expires_at = ? WHERE id = ?")
                .bind(auth::now_secs())
                .bind(auth::now_secs() + 3600)
                .bind(session_id)
                .execute(&server.state.db)
                .await
                .unwrap();
            let res = photos().await;
            assert_eq!(res.headers()["x-prism-auth-reason"], "session_revoked");

            // A row that is gone entirely is `session_missing`, the same answer
            // as never having signed in.
            sqlx::query("DELETE FROM auth_sessions WHERE id = ?")
                .bind(session_id)
                .execute(&server.state.db)
                .await
                .unwrap();
            let res = photos().await;
            assert_eq!(res.headers()["x-prism-auth-reason"], "session_missing");

            // Nothing presented at all: also `session_missing`.
            let res = server
                .anonymous(Method::GET, "/api/v1/photos", REMOTE)
                .await;
            assert_eq!(body_json(res).await["reason"], json!("session_missing"));
        }

        #[tokio::test]
        async fn test_every_data_route_is_covered_by_the_gate() {
            // Deny-by-prefix means a new root is open until it is listed in
            // `GATED_PREFIXES`, so this pins the list against routes that
            // actually exist. Each path must answer a remote, credential-less
            // caller with 401 — anything else (200, 404, 500) is a leak.
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;

            const GATED: &[(&str, &str)] = &[
                ("GET", "/api/v1/photos"),
                ("GET", "/api/v1/photos/1"),
                ("GET", "/api/v1/photos/1/file"),
                ("GET", "/api/v1/photos/stats"),
                ("POST", "/api/v1/photos/upload"),
                ("GET", "/api/v1/albums"),
                ("GET", "/api/v1/albums/memories/highlights"),
                ("GET", "/api/v1/memories/today"),
                ("GET", "/api/v1/people"),
                ("GET", "/api/v1/explore/timeline"),
                ("GET", "/api/v1/jobs"),
                ("GET", "/api/v1/settings"),
                ("GET", "/api/v1/settings/security"),
                ("GET", "/api/v1/settings/security/reveal"),
                ("GET", "/api/v1/agent/sessions"),
                ("POST", "/api/v1/agent/chat"),
                ("GET", "/api/v1/nle/projects"),
                ("GET", "/api/v1/utilities/search/fused"),
                ("GET", "/api/v1/utilities/logs"),
                ("GET", "/api/v1/maps/cache/stats"),
                ("GET", "/api/v1/library/health/status"),
                ("GET", "/api/v1/vault/status"),
                ("GET", "/api/v1/telemetry/summary"),
                ("GET", "/api/v1/lan/manifest"),
                ("POST", "/api/v1/lan/push-to-peer"),
                ("GET", "/api/v1/models"),
                ("GET", "/api/v1/packs"),
                ("GET", "/api/v1/capabilities"),
                ("GET", "/local?path=/etc/passwd"),
                ("GET", "/transcode?video_id=1"),
                ("GET", "/hls/playlist?video_id=1"),
                ("GET", "/thumbnails/x.jpg"),
                ("GET", "/admin/"),
                ("POST", "/api/v1/shares"),
            ];

            for (method, uri) in GATED {
                let res = server
                    .anonymous(method.parse::<Method>().unwrap(), uri, REMOTE)
                    .await;
                assert_eq!(
                    res.status(),
                    StatusCode::UNAUTHORIZED,
                    "{method} {uri} answered a remote caller without a credential"
                );
            }
        }

        #[tokio::test]
        async fn test_the_gate_does_not_swallow_the_response_body() {
            // The pass-through path must keep the handler's status and body
            // intact, not re-encode them.
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            seed_photo(&server.state).await;

            let res = server
                .anonymous(Method::GET, "/api/v1/photos", LOOPBACK)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let photos: Vec<Photo> = serde_json::from_value(body_json(res).await).unwrap();
            assert_eq!(photos.len(), 1);
            assert_eq!(photos[0].filename, "auth.jpg");

            // A 404 from the handler stays a 404, not a 401 in disguise.
            let res = server
                .anonymous(Method::GET, "/api/v1/photos/987654", LOOPBACK)
                .await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);
        }

        #[tokio::test]
        async fn test_legacy_video_export_stubs_are_gone() {
            // Video rendering lives at /api/v1/nle/export. The old
            // /api/v1/video/export stubs used to answer 200 with a fake job id
            // and must not come back.
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let (token, _) = server.claim_admin("warden", LOOPBACK).await;

            let res = server
                .signed(Method::POST, "/api/v1/video/export", &token, LOOPBACK)
                .await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);
            let res = server
                .signed(
                    Method::GET,
                    "/api/v1/video/export/todo-stub",
                    &token,
                    LOOPBACK,
                )
                .await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);
        }

        #[tokio::test]
        async fn test_advanced_settings_validation_and_relay_secret() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let (token, _) = server.claim_admin("warden", LOOPBACK).await;

            // Out-of-range concurrency → 400.
            let res = server
                .signed_post_from(
                    "/api/v1/settings/advanced",
                    &token,
                    LOOPBACK,
                    json!({ "config": { "worker_concurrency": 99 } }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);

            // Invalid relay URL → 400.
            let res = server
                .signed_post_from(
                    "/api/v1/settings/advanced",
                    &token,
                    LOOPBACK,
                    json!({ "config": { "relay_url": "ftp://relay.example.com" } }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);

            // Relay test before any URL is configured → 400.
            let res = server
                .signed_post_from("/api/v1/settings/relay/test", &token, LOOPBACK, json!({}))
                .await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);

            // Valid config + relay token → 200; token is sealed and masked.
            let res = server
                .signed_post_from(
                    "/api/v1/settings/advanced",
                    &token,
                    LOOPBACK,
                    json!({
                        "config": {
                            "relay_url": "wss://relay.example.com",
                            "relay_device": "studio",
                            "worker_concurrency": 4,
                            "allowed_origins": ["https://photos.example.com"],
                            "whisper_model": "models/custom.bin",
                            "embedding_model": "siglip2",
                            "semantic_max_distance": 0.5,
                            "packs_dir": "/tmp/packs"
                        },
                        "relay_token": "relay-secret-1234"
                    }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK);

            let res = server
                .signed(Method::GET, "/api/v1/settings/advanced", &token, LOOPBACK)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let body = body_json(res).await;
            assert_eq!(body["config"]["worker_concurrency"], 4);
            assert_eq!(body["config"]["relay_url"], "wss://relay.example.com");
            assert_eq!(body["config"]["relay_device"], "studio");
            assert_eq!(body["config"]["embedding_model"], "siglip2");
            assert_eq!(body["secrets"]["relay_token_set"], true);
            assert!(body["secrets"]["relay_token_masked"]
                .as_str()
                .unwrap()
                .ends_with("1234"));

            let stored: String =
                sqlx::query_scalar("SELECT value FROM settings WHERE key = 'secret_relay_token'")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert!(stored.starts_with("sealed:"), "relay token must be encrypted at rest");
        }

        #[tokio::test]
        async fn test_onboarding_status_round_trip() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let (token, _) = server.claim_admin("warden", LOOPBACK).await;

            let res = server
                .signed(
                    Method::GET,
                    "/api/v1/settings/onboarding",
                    &token,
                    LOOPBACK,
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let body = body_json(res).await;
            assert_eq!(body["completed"], false);

            let res = server
                .signed_post_from(
                    "/api/v1/settings/onboarding",
                    &token,
                    LOOPBACK,
                    json!({
                        "storage_mode": "index_in_place",
                        "ai_profile": "balanced",
                        "preset": "balanced",
                        "thumb_quality": "quality",
                        "completed": true
                    }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK);

            let res = server
                .signed(
                    Method::GET,
                    "/api/v1/settings/onboarding",
                    &token,
                    LOOPBACK,
                )
                .await;
            let body = body_json(res).await;
            assert_eq!(body["completed"], true);
            assert_eq!(body["storage_mode"], "index_in_place");
            assert_eq!(body["ai_profile"], "balanced");
            assert_eq!(body["thumb_quality"], "quality");
        }

        #[tokio::test]
        async fn test_stories_routes_validate_and_round_trip() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let (token, _) = server.claim_admin("warden", LOOPBACK).await;

            // Neither event_id nor photo_ids → 400.
            let res = server
                .signed_post_from("/api/v1/stories/generate", &token, LOOPBACK, json!({}))
                .await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);

            // An event with no photos is a 400, not an LLM call.
            let res = server
                .signed_post_from(
                    "/api/v1/stories/generate",
                    &token,
                    LOOPBACK,
                    json!({ "event_id": 424242 }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);

            // No stored summary → 404.
            let res = server
                .signed(Method::GET, "/api/v1/stories/event/424242", &token, LOOPBACK)
                .await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);

            // A stored summary is served back.
            sqlx::query("INSERT INTO events (id, title, event_type, start_date, end_date, summary) VALUES (7, 'Lisbon', 'trip', '2026-05-01', '2026-05-04', 'Four days of trams and pastries.')")
                .execute(&pool)
                .await
                .unwrap();
            let res = server
                .signed(Method::GET, "/api/v1/stories/event/7", &token, LOOPBACK)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let body = body_json(res).await;
            assert_eq!(body["story"], "Four days of trams and pastries.");
            assert_eq!(body["event_id"], 7);
        }

        // ── Per-user library scoping ──────────────────────────────────────

        /// Every route that reads photos must apply the caller's scope: a
        /// regular user sees shared photos plus their own, an admin and the
        /// loopback machine see everything, and shared mode filters nothing.
        #[tokio::test]
        async fn test_per_user_library_scopes_every_route() {
            use crate::services::library_scope::{self, PhotoScope, MODE_PER_USER, MODE_SHARED};

            async fn seed_event(db: &DbPool, title: &str, start: &str) -> i64 {
                let res = sqlx::query(
                    "INSERT INTO events (title, event_type, start_date) VALUES (?, 'trip', ?)",
                )
                .bind(title)
                .bind(start)
                .execute(db)
                .await
                .unwrap();
                crate::db::last_insert_id(&res)
            }

            async fn seed_photo(
                db: &DbPool,
                uuid: &str,
                filename: &str,
                owner: Option<i64>,
                date_taken: &str,
                hash: &str,
                phash: Option<&str>,
                lat: Option<f64>,
                event_id: Option<i64>,
            ) -> i64 {
                let res = sqlx::query(
                    "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, owner_id, \
                     date_taken, upload_date, hash, phash, latitude, longitude, auto_tags, city, event_id) \
                     VALUES (?, ?, ?, 4, 3, 1.333, ?, ?, ?, ?, ?, ?, ?, '[\"beach\"]', 'Lisbon', ?)",
                )
                .bind(uuid)
                .bind(filename)
                .bind(format!("/tmp/{uuid}.jpg"))
                .bind(owner)
                .bind(date_taken)
                .bind(date_taken)
                .bind(hash)
                .bind(phash)
                .bind(lat)
                .bind(lat)
                .bind(event_id)
                .execute(db)
                .await
                .unwrap();
                crate::db::last_insert_id(&res)
            }

            fn names(value: &Value) -> Vec<String> {
                value
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|p| p["filename"].as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default()
            }

            fn assert_only_owner(names: &[String], allowed_prefixes: &[&str], ctx: &str) {
                assert!(!names.is_empty(), "{ctx}: expected photos, got none");
                for name in names {
                    assert!(
                        allowed_prefixes.iter().any(|p| name.starts_with(p)),
                        "{ctx}: unexpected photo {name} in {names:?}"
                    );
                }
            }

            let pool = init_db("sqlite::memory:").await.unwrap();
            let server = Server::new(pool.clone()).await;
            let db = &server.state.db;
            make_admin(&server.state, "chief").await;
            let alice_id = auth::create_user(db, "alice", "alice@prism.local", PASSWORD, "user")
                .await
                .unwrap();
            let bob_id = auth::create_user(db, "bob", "bob@prism.local", PASSWORD, "user")
                .await
                .unwrap();
            library_scope::set_mode(db, MODE_PER_USER).await.unwrap();

            let trip = seed_event(db, "Winter trip", "2024-12-26 08:00:00").await;
            let bob_only_event = seed_event(db, "Bob only", "2026-05-01 08:00:00").await;

            let a1 = seed_photo(
                db,
                "a1",
                "alice-1.jpg",
                Some(alice_id),
                "2025-06-01 10:00:00",
                "alice-dup",
                Some("00000000000000ff"),
                Some(10.0),
                Some(trip),
            )
            .await;
            let _a2 = seed_photo(
                db,
                "a2",
                "alice-2.jpg",
                Some(alice_id),
                "2025-06-01 11:00:00",
                "alice-dup",
                Some("00000000000000ff"),
                None,
                None,
            )
            .await;
            let b1 = seed_photo(
                db,
                "b1",
                "bob-1.jpg",
                Some(bob_id),
                "2025-06-01 12:00:00",
                "alice-dup",
                Some("00000000000000ff"),
                Some(20.0),
                Some(trip),
            )
            .await;
            let b2 = seed_photo(
                db,
                "b2",
                "bob-2.jpg",
                Some(bob_id),
                "2024-06-01 12:00:00",
                "bob-unique",
                None,
                None,
                Some(bob_only_event),
            )
            .await;
            let s1 = seed_photo(
                db,
                "s1",
                "shared-1.jpg",
                None,
                "2025-06-01 13:00:00",
                "shared-unique",
                None,
                Some(30.0),
                Some(trip),
            )
            .await;

            // One photo per owner on "today's" month-day, in an earlier year.
            let now = chrono::Utc::now();
            let month_day = now.format("%m-%d").to_string();
            let prev_year = now.format("%Y").to_string().parse::<i32>().unwrap() - 1;
            let otd = format!("{prev_year}-{month_day} 10:00:00");
            let a_otd = seed_photo(
                db, "a-otd", "alice-otd.jpg", Some(alice_id), &otd, "otd-a", None, None, None,
            )
            .await;
            let b_otd = seed_photo(
                db, "b-otd", "bob-otd.jpg", Some(bob_id), &otd, "otd-b", None, None, None,
            )
            .await;
            let s_otd = seed_photo(
                db, "s-otd", "shared-otd.jpg", None, &otd, "otd-s", None, None, None,
            )
            .await;
            let _ = (a_otd, b_otd, s_otd);

            sqlx::query("UPDATE events SET cover_photo_id = ? WHERE id = ?")
                .bind(a1)
                .bind(trip)
                .execute(db)
                .await
                .unwrap();

            let person_res =
                sqlx::query("INSERT INTO people (uuid, name) VALUES ('person-1', 'Alex')")
                    .execute(db)
                    .await
                    .unwrap();
            let person_id = crate::db::last_insert_id(&person_res);
            for photo in [a1, b1, s1] {
                sqlx::query("INSERT INTO photo_people (photo_id, person_id) VALUES (?, ?)")
                    .bind(photo)
                    .bind(person_id)
                    .execute(db)
                    .await
                    .unwrap();
            }

            let album_res = sqlx::query(
                "INSERT INTO albums (uuid, name, type, is_smart, photo_count) \
                 VALUES ('album-mixed', 'Mixed', 'custom', 0, 3)",
            )
            .execute(db)
            .await
            .unwrap();
            let mixed_album = crate::db::last_insert_id(&album_res);
            let bob_album_res = sqlx::query(
                "INSERT INTO albums (uuid, name, type, is_smart, photo_count) \
                 VALUES ('album-bob', 'Bob only album', 'custom', 0, 1)",
            )
            .execute(db)
            .await
            .unwrap();
            let bob_album = crate::db::last_insert_id(&bob_album_res);
            for (photo, album) in [
                (a1, mixed_album),
                (b1, mixed_album),
                (s1, mixed_album),
                (b2, bob_album),
            ] {
                sqlx::query("INSERT INTO photo_albums (photo_id, album_id) VALUES (?, ?)")
                    .bind(photo)
                    .bind(album)
                    .execute(db)
                    .await
                    .unwrap();
            }

            let (alice, _) = server.sign_in_creds("alice", REMOTE).await;
            let (bob, _) = server.sign_in_creds("bob", REMOTE).await;
            let (chief, _) = server.sign_in_creds("chief", REMOTE).await;

            // ── system stats ──────────────────────────────────────────
            for (token, expected, who) in [(&alice, 5, "alice"), (&bob, 5, "bob"), (&chief, 8, "admin")]
            {
                let res = server
                    .signed(Method::GET, "/api/v1/photos/stats", token, REMOTE)
                    .await;
                assert_eq!(res.status(), StatusCode::OK);
                assert_eq!(
                    body_json(res).await["total_photos"],
                    json!(expected),
                    "{who} stats"
                );
            }

            // ── explore ───────────────────────────────────────────────
            let res = server
                .signed(Method::GET, "/api/v1/explore?limit=100", &alice, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let alice_explore = names(&body_json(res).await);
            assert_eq!(alice_explore.len(), 5);
            assert_only_owner(&alice_explore, &["alice", "shared"], "explore alice");

            let res = server
                .signed(Method::GET, "/api/v1/explore?limit=100", &bob, REMOTE)
                .await;
            let bob_explore = names(&body_json(res).await);
            assert_eq!(bob_explore.len(), 5);
            assert_only_owner(&bob_explore, &["bob", "shared"], "explore bob");

            let res = server
                .signed(Method::GET, "/api/v1/explore?limit=100", &chief, REMOTE)
                .await;
            assert_eq!(names(&body_json(res).await).len(), 8, "admin explore sees all");

            // Loopback without a credential sees the whole library too.
            let res = server
                .anonymous(Method::GET, "/api/v1/explore?limit=100", LOOPBACK)
                .await;
            assert_eq!(names(&body_json(res).await).len(), 8, "loopback explore sees all");

            for (token, expected, who) in [(&alice, 5, "alice"), (&bob, 5, "bob"), (&chief, 8, "admin")]
            {
                let res = server
                    .signed(Method::GET, "/api/v1/explore/insights", token, REMOTE)
                    .await;
                assert_eq!(res.status(), StatusCode::OK);
                assert_eq!(
                    body_json(res).await["photo_count"],
                    json!(expected),
                    "{who} insights"
                );
            }

            let res = server
                .signed(Method::GET, "/api/v1/explore/themes", &alice, REMOTE)
                .await;
            let themes = body_json(res).await;
            let beach = &themes["themes"][0]["photos"];
            assert_only_owner(&names(beach), &["alice", "shared"], "themes alice");

            let res = server
                .signed(Method::GET, "/api/v1/explore/on-this-day", &alice, REMOTE)
                .await;
            let otd_body = body_json(res).await;
            let mut otd_names = Vec::new();
            for item in otd_body["items"].as_array().unwrap() {
                otd_names.extend(names(&item["photos"]));
            }
            assert_eq!(otd_names.len(), 2, "alice on-this-day");
            assert_only_owner(&otd_names, &["alice", "shared"], "on-this-day alice");

            let res = server
                .signed(
                    Method::GET,
                    "/api/v1/explore/rediscover-prompts",
                    &alice,
                    REMOTE,
                )
                .await;
            let rediscover = body_json(res).await;
            assert_only_owner(
                &names(&rediscover["sample_photos"]),
                &["alice", "shared"],
                "rediscover alice",
            );

            let res = server
                .signed(Method::GET, "/api/v1/explore/timeline", &alice, REMOTE)
                .await;
            let alice_events = body_json(res).await;
            let alice_titles: Vec<&str> = alice_events["events"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|e| e["title"].as_str())
                .collect();
            assert_eq!(alice_titles, vec!["Winter trip"], "alice timeline");
            assert_eq!(
                alice_events["events"][0]["cover_url"],
                json!("/tmp/a1.jpg"),
                "alice sees her own cover"
            );

            let res = server
                .signed(Method::GET, "/api/v1/explore/timeline", &bob, REMOTE)
                .await;
            let bob_events = body_json(res).await;
            let bob_trip = bob_events["events"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["title"] == "Winter trip")
                .unwrap();
            assert!(
                bob_trip["cover_url"].is_null(),
                "bob must not see alice's cover photo"
            );
            assert_eq!(
                bob_events["events"].as_array().unwrap().len(),
                2,
                "bob sees both events"
            );

            let res = server
                .signed(Method::GET, "/api/v1/explore/seasons", &alice, REMOTE)
                .await;
            let seasons = body_json(res).await;
            let mut season_names = Vec::new();
            for bucket in seasons["seasons"].as_array().unwrap() {
                season_names.extend(names(&bucket["photos"]));
            }
            assert_only_owner(&season_names, &["alice", "shared"], "seasons alice");

            let res = server
                .signed(Method::GET, "/api/v1/explore/activity", &alice, REMOTE)
                .await;
            assert_eq!(
                body_json(res).await["activities"][0]["photo_count"],
                json!(5),
                "activity alice"
            );

            let res = server
                .signed(
                    Method::GET,
                    "/api/v1/explore/capture-activity",
                    &alice,
                    REMOTE,
                )
                .await;
            assert_eq!(body_json(res).await["total"], json!(5), "capture alice");

            // ── memories ──────────────────────────────────────────────
            let res = server
                .signed(
                    Method::GET,
                    "/api/v1/memories/today?date=2026-07-15",
                    &alice,
                    REMOTE,
                )
                .await;
            let alice_memory = body_json(res).await;
            assert_eq!(alice_memory["memory"]["photo_count"], json!(2));
            assert_only_owner(
                &names(&alice_memory["memory"]["photos"]),
                &["alice", "shared"],
                "memory alice",
            );

            let res = server
                .signed(
                    Method::GET,
                    "/api/v1/memories/today?date=2026-07-15",
                    &bob,
                    REMOTE,
                )
                .await;
            let bob_memory = body_json(res).await;
            assert_eq!(bob_memory["memory"]["photo_count"], json!(2));
            assert_only_owner(
                &names(&bob_memory["memory"]["photos"]),
                &["bob", "shared"],
                "memory bob",
            );

            let res = server
                .signed(
                    Method::GET,
                    "/api/v1/memories/today?date=2026-07-15",
                    &chief,
                    REMOTE,
                )
                .await;
            let chief_memory = body_json(res).await;
            assert_eq!(
                chief_memory["memory"]["photo_count"],
                json!(3),
                "admin sees every photo on this day"
            );

            // ── albums ────────────────────────────────────────────────
            let res = server
                .signed(Method::GET, "/api/v1/albums", &alice, REMOTE)
                .await;
            let alice_albums = body_json(res).await;
            let alice_album_list = alice_albums.as_array().unwrap();
            assert_eq!(
                alice_album_list.len(),
                1,
                "alice must not see bob-only album"
            );
            assert_eq!(alice_album_list[0]["name"], json!("Mixed"));
            assert_eq!(
                alice_album_list[0]["photo_count"],
                json!(2),
                "album count is scoped"
            );

            let res = server
                .signed(
                    Method::GET,
                    &format!("/api/v1/albums/{mixed_album}/photos"),
                    &alice,
                    REMOTE,
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let album_photos = names(&body_json(res).await);
            assert_eq!(album_photos.len(), 2);
            assert_only_owner(&album_photos, &["alice", "shared"], "album photos alice");

            let res = server
                .signed(Method::GET, "/api/v1/albums", &chief, REMOTE)
                .await;
            let chief_albums = body_json(res).await;
            let chief_mixed = chief_albums
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["name"] == "Mixed")
                .unwrap();
            assert_eq!(chief_mixed["photo_count"], json!(3));

            // ── people ────────────────────────────────────────────────
            for (token, expected, who) in [(&alice, 2, "alice"), (&bob, 2, "bob"), (&chief, 3, "admin")]
            {
                let res = server
                    .signed(Method::GET, "/api/v1/people", token, REMOTE)
                    .await;
                assert_eq!(res.status(), StatusCode::OK);
                let people = body_json(res).await;
                let alex = people
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|p| p["name"] == "Alex")
                    .unwrap_or_else(|| panic!("{who}: Alex missing"));
                assert_eq!(alex["photo_count"], json!(expected), "{who} people count");
            }

            let res = server
                .signed(
                    Method::GET,
                    &format!("/api/v1/people/{person_id}/photos"),
                    &alice,
                    REMOTE,
                )
                .await;
            let person_photos = names(&body_json(res).await["photos"]);
            assert_eq!(person_photos.len(), 2);
            assert_only_owner(&person_photos, &["alice", "shared"], "person photos alice");

            // ── duplicates ────────────────────────────────────────────
            let res = server
                .signed(Method::GET, "/api/v1/utilities/duplicates", &alice, REMOTE)
                .await;
            let alice_dups = body_json(res).await;
            assert_eq!(alice_dups.as_array().unwrap().len(), 1);
            assert_eq!(alice_dups[0]["photo_count"], json!(2));

            let res = server
                .signed(Method::GET, "/api/v1/utilities/duplicates", &bob, REMOTE)
                .await;
            assert!(
                body_json(res).await.as_array().unwrap().is_empty(),
                "bob has no duplicate pair among his own photos"
            );

            let res = server
                .signed(Method::GET, "/api/v1/utilities/duplicates", &chief, REMOTE)
                .await;
            assert_eq!(body_json(res).await[0]["photo_count"], json!(3));

            let res = server
                .signed(
                    Method::GET,
                    "/api/v1/utilities/visual-duplicates",
                    &alice,
                    REMOTE,
                )
                .await;
            let visual = body_json(res).await;
            assert_eq!(visual["clusters"].as_array().unwrap().len(), 1);
            assert_eq!(visual["clusters"][0]["photos"].as_array().unwrap().len(), 2);

            let res = server
                .signed(
                    Method::GET,
                    "/api/v1/utilities/visual-duplicates",
                    &bob,
                    REMOTE,
                )
                .await;
            assert!(
                body_json(res).await["clusters"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );

            let res = server
                .signed(
                    Method::GET,
                    "/api/v1/utilities/visual-duplicates",
                    &chief,
                    REMOTE,
                )
                .await;
            assert_eq!(
                body_json(res).await["clusters"][0]["photos"]
                    .as_array()
                    .unwrap()
                    .len(),
                3
            );

            // ── maps (geo points helper used by /maps/cache/photos) ────
            let alice_scope = PhotoScope {
                per_user: true,
                owner_filter: Some(alice_id),
            };
            let mut alice_points =
                crate::routes::maps::visible_geo_points(db, &alice_scope).await;
            alice_points.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(alice_points, vec![(10.0, 10.0), (30.0, 30.0)]);

            let all_scope = PhotoScope {
                per_user: true,
                owner_filter: None,
            };
            let all_points = crate::routes::maps::visible_geo_points(db, &all_scope).await;
            assert_eq!(all_points.len(), 3, "admin sees every geotagged point");

            // ── shares ────────────────────────────────────────────────
            let res = server
                .signed_post(
                    "/api/v1/shares",
                    &alice,
                    json!({ "resource_type": "photo", "resource_id": b1.to_string() }),
                )
                .await;
            assert_eq!(
                res.status(),
                StatusCode::NOT_FOUND,
                "alice must not share bob's photo"
            );

            let res = server
                .signed_post(
                    "/api/v1/shares",
                    &alice,
                    json!({ "resource_type": "album", "resource_id": mixed_album.to_string() }),
                )
                .await;
            assert_eq!(
                res.status(),
                StatusCode::NOT_FOUND,
                "alice must not share an album holding bob's photo"
            );

            let res = server
                .signed_post(
                    "/api/v1/shares",
                    &alice,
                    json!({ "resource_type": "photo", "resource_id": a1.to_string() }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK, "alice shares her own photo");
            let alice_share = body_json(res).await;
            let alice_token = alice_share["share_token"].as_str().unwrap().to_string();

            let res = server
                .signed_post(
                    "/api/v1/shares",
                    &chief,
                    json!({ "resource_type": "photo", "resource_id": b2.to_string() }),
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK, "admin can share any photo");
            let chief_share = body_json(res).await;
            let chief_token = chief_share["share_token"].as_str().unwrap().to_string();

            // ── share list + revoke are scoped too ────────────────────
            let res = server
                .signed(Method::GET, "/api/v1/shares", &alice, REMOTE)
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            let alice_shares = body_json(res).await;
            let alice_list = alice_shares.as_array().unwrap();
            assert_eq!(alice_list.len(), 1, "alice lists only her own link");
            assert_eq!(alice_list[0]["share_token"], json!(alice_token));
            assert_eq!(alice_list[0]["resource_name"], json!("alice-1.jpg"));
            assert_eq!(
                alice_list[0]["share_url"],
                json!(format!("/api/v1/shares/{alice_token}"))
            );
            assert!(
                alice_list[0].get("password_hash").is_none(),
                "password hash must not be listed"
            );

            let res = server
                .signed(Method::GET, "/api/v1/shares", &bob, REMOTE)
                .await;
            assert!(
                body_json(res).await.as_array().unwrap().is_empty(),
                "bob has no links of his own"
            );

            let res = server
                .signed(Method::GET, "/api/v1/shares", &chief, REMOTE)
                .await;
            assert_eq!(
                body_json(res).await.as_array().unwrap().len(),
                2,
                "admin lists every link"
            );

            let res = server
                .signed(
                    Method::DELETE,
                    &format!("/api/v1/shares/{alice_token}"),
                    &bob,
                    REMOTE,
                )
                .await;
            assert_eq!(
                res.status(),
                StatusCode::NOT_FOUND,
                "bob must not revoke alice's link"
            );

            let res = server
                .signed(
                    Method::DELETE,
                    &format!("/api/v1/shares/{chief_token}"),
                    &chief,
                    REMOTE,
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK, "admin revokes any link");

            let res = server
                .signed(
                    Method::DELETE,
                    &format!("/api/v1/shares/{alice_token}"),
                    &alice,
                    REMOTE,
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK, "alice revokes her own link");

            let res = server
                .signed(Method::GET, "/api/v1/shares", &alice, REMOTE)
                .await;
            assert!(body_json(res).await.as_array().unwrap().is_empty());

            // ── Google Takeout import stamps the importer ──────────────
            let boundary = "prismtestboundary";
            let mut multipart_body = Vec::new();
            multipart_body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
            multipart_body.extend_from_slice(
                b"Content-Disposition: form-data; name=\"file\"; filename=\"takeout.jpg\"\r\n\
                  Content-Type: image/jpeg\r\n\r\n",
            );
            multipart_body.extend_from_slice(b"\xff\xd8\xff\xd9");
            multipart_body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
            let auth_header = format!("Bearer {alice}");
            let content_type = format!("multipart/form-data; boundary={boundary}");
            let req = build(
                Method::POST,
                "/api/v1/utilities/google-import",
                Some(REMOTE),
                &[
                    ("authorization", auth_header.as_str()),
                    ("content-type", content_type.as_str()),
                ],
                Body::from(multipart_body),
            );
            let res = server.send(req).await;
            assert_eq!(res.status(), StatusCode::OK, "google import failed");
            let imported = body_json(res).await;
            assert_eq!(imported["imported"], json!(1), "import body: {imported}");
            let imported_id = imported["photos"][0]["id"].as_i64().unwrap();
            let imported_owner: Option<i64> =
                sqlx::query_scalar("SELECT owner_id FROM photos WHERE id = ?")
                    .bind(imported_id)
                    .fetch_one(db)
                    .await
                    .unwrap();
            assert_eq!(
                imported_owner,
                Some(alice_id),
                "google import must stamp the importer in per-user mode"
            );

            // ── shared mode restores the single library ───────────────
            library_scope::set_mode(db, MODE_SHARED).await.unwrap();
            let res = server
                .signed(Method::GET, "/api/v1/explore?limit=100", &alice, REMOTE)
                .await;
            assert_eq!(
                names(&body_json(res).await).len(),
                9,
                "shared mode shows every photo to everyone"
            );
        }
    }

    // ── End-to-end smoke: import → index → search → edit → export → share → ──
    // ── vault lock/unlock, driven through the real router.                 ──

    mod smoke_tests {
        use std::sync::Arc;

        use axum::body::Body;
        use axum::http::{header, Request, StatusCode};
        use http_body_util::BodyExt;
        use serde_json::{json, Value};
        use tempfile::TempDir;
        use tower::ServiceExt;

        use super::{create_test_state_with_dirs, init_db, make_jpeg_bytes, VAULT_TEST_LOCK};
        use crate::routes::create_router;
        use crate::AppState;

        /// One in-memory library behind the real router, with temp media dirs.
        struct Smoke {
            app: axum::Router,
            state: Arc<AppState>,
            media_dir: std::path::PathBuf,
            _temp: TempDir,
        }

        impl Smoke {
            async fn new() -> Self {
                let pool = init_db("sqlite::memory:").await.unwrap();
                let temp = TempDir::new().unwrap();
                let media_dir = temp.path().join("media");
                std::fs::create_dir_all(&media_dir).unwrap();
                let state = create_test_state_with_dirs(
                    pool,
                    temp.path().join("uploads"),
                    temp.path().join("thumbnails"),
                );
                let app = create_router(state.clone());
                Self {
                    app,
                    state,
                    media_dir,
                    _temp: temp,
                }
            }

            async fn send(&self, req: Request<Body>) -> (StatusCode, Vec<u8>) {
                let res = self.app.clone().oneshot(req).await.unwrap();
                let status = res.status();
                let bytes = res.into_body().collect().await.unwrap().to_bytes();
                (status, bytes.to_vec())
            }

            async fn get(&self, uri: &str) -> (StatusCode, Value) {
                let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
                let (status, bytes) = self.send(req).await;
                (
                    status,
                    serde_json::from_slice(&bytes).unwrap_or(Value::Null),
                )
            }

            async fn post(&self, uri: &str, payload: Value) -> (StatusCode, Value) {
                let req = Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(payload.to_string()))
                    .unwrap();
                let (status, bytes) = self.send(req).await;
                (
                    status,
                    serde_json::from_slice(&bytes).unwrap_or(Value::Null),
                )
            }

            /// Writes a small JPEG into the temp media dir and imports it.
            async fn import_photo(&self, name: &str) -> crate::models::Photo {
                let path = self.media_dir.join(name);
                std::fs::write(&path, make_jpeg_bytes(40, 30, [9, 9, 9])).unwrap();
                let (photo, _) = crate::services::importer::import_file(&self.state, &path)
                    .await
                    .unwrap();
                photo
            }
        }

        /// Walks the whole user journey on one library: every step must succeed on
        /// the previous step's output, not on a freshly seeded fixture.
        #[tokio::test]
        async fn smoke_import_index_search_edit_export_share_vault() {
            let _lock = VAULT_TEST_LOCK.lock().await;
            let smoke = Smoke::new().await;

            // 1. Import (indexing): a file on disk becomes a photo row.
            let photo = smoke.import_photo("sunset.jpg").await;
            let key = photo.uuid.clone().unwrap();

            // 2. Search: keyword search finds it by filename through the router.
            let (status, results) = smoke.get("/api/v1/utilities/search/fused?q=sunset").await;
            assert_eq!(status, StatusCode::OK);
            let names: Vec<String> = results["results"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["filename"].as_str().unwrap_or_default().to_string())
                .collect();
            assert!(names.contains(&"sunset.jpg".to_string()), "got {names:?}");

            // 3. Edit: toggling a favorite is reflected in the listing.
            let (status, body) = smoke
                .post(&format!("/api/v1/photos/{key}/favorite"), json!({}))
                .await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body["is_favorite"], true);
            let (_, favorites) = smoke.get("/api/v1/photos?is_favorite=true").await;
            assert_eq!(favorites.as_array().unwrap().len(), 1);

            // 4. Export: the photo's on-disk path comes back for copying out.
            let (status, exported) = smoke
                .post("/api/v1/photos/export", json!({ "photo_ids": [photo.id] }))
                .await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(exported["photo_count"], 1);
            assert_eq!(exported["paths"][0], photo.path);

            // 5. Share: a share link anonymously resolves to the same photo.
            let (status, share) = smoke
                .post(
                    "/api/v1/shares",
                    json!({ "resource_type": "photo", "resource_id": key }),
                )
                .await;
            assert_eq!(status, StatusCode::OK, "share creation failed: {share}");
            let token = share["share_token"].as_str().unwrap();
            let (status, shared) = smoke.get(&format!("/api/v1/shares/{token}")).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(shared["photo"]["filename"], "sunset.jpg");

            // 6. Vault: lock the photo, then unlock it and get the bytes back.
            use crate::routes::photos_ai::{toggle_lock, unlock_photo, LockRequest};
            use axum::extract::{Json, Path, State};
            let setup = crate::routes::vault::setup_vault(
                State(smoke.state.clone()),
                Json(crate::routes::vault::VaultSetupRequest {
                    password: "smokeVault1".to_string(),
                    enable_os_escrow: false,
                }),
            )
            .await;
            assert!(setup.is_ok(), "vault setup failed");
            let original = std::fs::read(&photo.path).unwrap();
            let locked = toggle_lock(
                State(smoke.state.clone()),
                Path(key.clone()),
                Json(LockRequest {
                    lock: true,
                    passcode: None,
                }),
            )
            .await
            .unwrap();
            assert_eq!(locked.0["is_locked"], true);
            assert!(!std::path::Path::new(&photo.path).exists());
            let _ = unlock_photo(State(smoke.state.clone()), Path(key))
                .await
                .unwrap();
            assert_eq!(std::fs::read(&photo.path).unwrap(), original);
        }
    }
}

#[cfg(test)]
mod face_clustering_tests {
    use crate::db::init_db;
    use crate::services::face_clustering::cluster_unassigned_faces;

    /// A 512-d L2-normalized embedding pointing mostly along `axis` with a
    /// `spread` component on `axis + 1`; cosine to the pure-axis vector is
    /// `spread.cos()`.
    fn embedding(axis: usize, spread: f32) -> String {
        let mut v = vec![0.0f32; 512];
        v[axis] = spread.cos();
        v[axis + 1] = spread.sin();
        serde_json::to_string(&v).unwrap()
    }

    async fn insert_photo(pool: &sqlx::SqlitePool, filename: &str) -> i64 {
        let insert_result = sqlx::query(
            "INSERT INTO photos (filename, path, width, height, aspect_ratio) VALUES (?, ?, 100, 100, 1.0)",
        )
        .bind(filename)
        .bind(format!("/tmp/{filename}"))
        .execute(pool)
        .await
        .unwrap();
        crate::db::last_insert_id(&insert_result)
    }

    async fn insert_face(
        pool: &sqlx::SqlitePool,
        photo_id: i64,
        confidence: f64,
        embedding_json: &str,
    ) -> i64 {
        let insert_result = sqlx::query(
            "INSERT INTO faces (photo_id, confidence, box_json, embedding_json) VALUES (?, ?, ?, ?)",
        )
        .bind(photo_id)
        .bind(confidence)
        .bind("[0,0,10,10]")
        .bind(embedding_json)
        .execute(pool)
        .await
        .unwrap();
        crate::db::last_insert_id(&insert_result)
    }

    async fn people_count(pool: &sqlx::SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM people")
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn junk_singleton_below_seed_bar_mints_nothing() {
        // The banana incident: a fruit bunch reads as a face at ~0.8. It must
        // stay an unassigned face row — never a People-tab entry.
        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo = insert_photo(&pool, "bananas.jpg").await;
        insert_face(&pool, photo, 0.8, &embedding(5, 0.0)).await;

        let result = cluster_unassigned_faces(&pool).await.unwrap();

        assert_eq!(result.people_created, 0, "0.8 junk must not seed a person");
        assert_eq!(people_count(&pool).await, 0);
        let unassigned: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM faces WHERE person_id IS NULL AND rejected = 0",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(unassigned, 1, "face stays unassigned for re-evaluation");
    }

    #[tokio::test]
    async fn strong_singleton_still_seeds_immediately() {
        // A confident one-off detection of a real face seeds without waiting
        // for corroboration.
        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo = insert_photo(&pool, "portrait.jpg").await;
        insert_face(&pool, photo, 0.9, &embedding(0, 0.0)).await;

        let result = cluster_unassigned_faces(&pool).await.unwrap();

        assert_eq!(result.people_created, 1);
        let assigned: Option<i64> = sqlx::query_scalar("SELECT person_id FROM faces WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(assigned.is_some(), "face linked to the new person");
    }

    #[tokio::test]
    async fn weak_subject_corroborated_across_photos_mints_one_person() {
        // The same mediocre-quality subject in two distinct photos is a
        // person even though neither detection clears the singleton bar.
        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo_a = insert_photo(&pool, "a.jpg").await;
        let photo_b = insert_photo(&pool, "b.jpg").await;
        let face_a = insert_face(&pool, photo_a, 0.65, &embedding(0, 0.0)).await;
        let face_b = insert_face(&pool, photo_b, 0.65, &embedding(0, 0.5)).await; // cos 0.878

        let result = cluster_unassigned_faces(&pool).await.unwrap();

        assert_eq!(result.people_created, 1);
        let person_id: i64 = sqlx::query_scalar("SELECT id FROM people")
            .fetch_one(&pool)
            .await
            .unwrap();
        for face_id in [face_a, face_b] {
            let assigned: Option<i64> =
                sqlx::query_scalar("SELECT person_id FROM faces WHERE id = ?")
                    .bind(face_id)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(assigned, Some(person_id), "face {face_id} assigned");
        }
        let links: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM photo_people WHERE person_id = ?")
                .bind(person_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(links, 2, "both photos linked to the person");
    }

    #[tokio::test]
    async fn duplicate_detections_in_one_photo_cannot_corroborate() {
        // Two crops of the same banana bunch share a photo_id — mutual
        // similarity must not fake cross-photo evidence.
        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo = insert_photo(&pool, "bananas.jpg").await;
        insert_face(&pool, photo, 0.65, &embedding(5, 0.0)).await;
        insert_face(&pool, photo, 0.65, &embedding(5, 0.5)).await;

        let result = cluster_unassigned_faces(&pool).await.unwrap();

        assert_eq!(result.people_created, 0, "same-photo pairs don't mint");
        assert_eq!(people_count(&pool).await, 0);
    }

    #[tokio::test]
    async fn unrelated_weak_faces_stay_separate_and_unminted() {
        // Two weak detections that don't match each other are two one-offs,
        // not one corroborated person.
        let pool = init_db("sqlite::memory:").await.unwrap();
        let photo_a = insert_photo(&pool, "a.jpg").await;
        let photo_b = insert_photo(&pool, "b.jpg").await;
        insert_face(&pool, photo_a, 0.65, &embedding(0, 0.0)).await;
        insert_face(&pool, photo_b, 0.65, &embedding(200, 0.0)).await;

        let result = cluster_unassigned_faces(&pool).await.unwrap();

        assert_eq!(result.people_created, 0);
        assert_eq!(people_count(&pool).await, 0);
    }

    #[tokio::test]
    async fn people_config_round_trips_and_clamps() {
        use crate::services::face_clustering::{
            load_people_config, save_people_config, PeopleConfig,
        };

        let pool = init_db("sqlite::memory:").await.unwrap();

        // Absent config resolves to the built-in default.
        let default_config = load_people_config(&pool).await;
        assert!((default_config.match_threshold - 0.45).abs() < 1e-6);

        // A user value round-trips.
        save_people_config(
            &pool,
            &PeopleConfig {
                match_threshold: 0.62,
                min_face_confidence: 0.5,
                min_face_size_px: 40,
                auto_cover_mode: "most_recent".to_string(),
            },
        )
        .await
        .unwrap();
        let loaded = load_people_config(&pool).await;
        assert!((loaded.match_threshold - 0.62).abs() < 1e-6);

        // Out-of-band values are clamped into the safe operating range.
        save_people_config(
            &pool,
            &PeopleConfig {
                match_threshold: 0.99,
                min_face_confidence: 0.5,
                min_face_size_px: 40,
                auto_cover_mode: "most_recent".to_string(),
            },
        )
        .await
        .unwrap();
        assert!((load_people_config(&pool).await.match_threshold - 0.8).abs() < 1e-6);
        save_people_config(
            &pool,
            &PeopleConfig {
                match_threshold: 0.01,
                min_face_confidence: 0.5,
                min_face_size_px: 40,
                auto_cover_mode: "most_recent".to_string(),
            },
        )
        .await
        .unwrap();
        assert!((load_people_config(&pool).await.match_threshold - 0.2).abs() < 1e-6);
    }

    #[tokio::test]
    async fn stored_match_threshold_governs_linking() {
        use crate::services::face_clustering::{save_people_config, PeopleConfig};

        // A face at cosine ~0.70 to a person's centroid: auto-linked under the
        // default bar, triaged instead when the user raises the threshold.
        let build = || async {
            let pool = init_db("sqlite::memory:").await.unwrap();
            sqlx::query("INSERT INTO people (name, face_embedding) VALUES (?, ?)")
                .bind("Person 1")
                .bind(embedding(5, 0.0))
                .execute(&pool)
                .await
                .unwrap();
            let photo = insert_photo(&pool, "shot.jpg").await;
            insert_face(&pool, photo, 0.9, &embedding(5, 0.8)).await;
            pool
        };

        // Default threshold 0.45: the face links to the existing person.
        let pool = build().await;
        let result = cluster_unassigned_faces(&pool).await.unwrap();
        assert_eq!(result.faces_matched, 1, "default threshold links the face");

        // Stored threshold 0.75: the same face falls below the bar and lands
        // in the human triage queue instead of auto-linking.
        let pool = build().await;
        save_people_config(
            &pool,
            &PeopleConfig {
                match_threshold: 0.75,
                min_face_confidence: 0.5,
                min_face_size_px: 40,
                auto_cover_mode: "most_recent".to_string(),
            },
        )
        .await
        .unwrap();
        let result = cluster_unassigned_faces(&pool).await.unwrap();
        assert_eq!(result.faces_matched, 0, "raised threshold must not link");
        assert_eq!(result.pending_created, 1, "ambiguous face goes to triage");
    }
}

#[cfg(test)]
mod sync_http_tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::Arc;

    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use axum::http::{Method, Request, StatusCode};
    use http_body_util::BodyExt;
    use serde_json::{json, Value};
    use tower::ServiceExt;

    use crate::db::init_db;
    use crate::routes::create_router;
    use crate::AppState;

    const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    /// Real router, in-memory database, temp media dirs, driven with oneshot.
    async fn app() -> (axum::Router, Arc<AppState>, tempfile::TempDir) {
        let temp = tempfile::TempDir::new().unwrap();
        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = crate::tests::server_enhancement_tests::create_test_state_with_dirs(
            pool,
            temp.path().join("uploads"),
            temp.path().join("thumbnails"),
        );
        (create_router(state.clone()), state, temp)
    }

    async fn send(
        app: &axum::Router,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .extension(ConnectInfo(SocketAddr::new(LOOPBACK, 51_234)));
        let body = match body {
            Some(payload) => {
                builder = builder.header("content-type", "application/json");
                Body::from(payload.to_string())
            }
            None => Body::empty(),
        };
        let res = app
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({})),
        )
    }

    #[tokio::test]
    async fn change_feed_round_trips_between_instances() {
        let (_app_a, state_a, _temp_a) = app().await;
        let (_app_b, state_b, _temp_b) = app().await;
        // Edits on instance A land in its feed.
        crate::services::sync::record_local(
            state_a.db.as_sqlite(),
            state_a.sync_device.id(),
            "photo",
            "entity-1",
            "caption",
            "\"hi\"",
            false,
        )
        .await
        .unwrap();
        let records = crate::services::sync::changes_since(state_a.db.as_sqlite(), 0, 10)
            .await
            .unwrap();
        assert_eq!(records.len(), 1);

        // Instance B applies them through the HTTP handler; a replay is a no-op.
        let app_b = create_router(state_b.clone());
        let wire = serde_json::to_value(crate::routes::sync::WireRecord::from(records[0].clone()))
            .unwrap();
        let (status, body) = send(
            &app_b,
            Method::POST,
            "/api/v1/sync/changes",
            Some(json!({ "records": [wire.clone()] })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["applied"], 1);
        let (_, body) = send(
            &app_b,
            Method::POST,
            "/api/v1/sync/changes",
            Some(json!({ "records": [wire] })),
        )
        .await;
        assert_eq!(body["ignored"], 1);

        // And B's feed now has it for anyone else.
        let (status, body) = send(&app_b, Method::GET, "/api/v1/sync/changes?since=0", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["records"].as_array().unwrap().len(), 1);
        assert!(body["next_cursor"].as_i64().unwrap() > 0);
    }

    #[tokio::test]
    async fn concurrent_edits_surface_as_conflicts_over_http() {
        let (app_a, state_a, _temp_a) = app().await;
        let (app_b, state_b, _temp_b) = app().await;
        crate::services::sync::record_local(
            state_a.db.as_sqlite(),
            "laptop",
            "photo",
            "entity-9",
            "caption",
            "\"mine\"",
            false,
        )
        .await
        .unwrap();
        crate::services::sync::record_local(
            state_b.db.as_sqlite(),
            "phone",
            "photo",
            "entity-9",
            "caption",
            "\"theirs\"",
            false,
        )
        .await
        .unwrap();

        // Each side pushes its first edit to the other. The first direction sees
        // a concurrent version (a conflict); the second already has the merged
        // vector, so it is dominated. Either way nothing is lost.
        for (from_db, to) in [
            (state_a.db.as_sqlite(), &app_b),
            (state_b.db.as_sqlite(), &app_a),
        ] {
            let first = crate::services::sync::changes_since(from_db, 0, 10)
                .await
                .unwrap()
                .into_iter()
                .min_by_key(|r| r.seq)
                .unwrap();
            let wire = serde_json::to_value(crate::routes::sync::WireRecord::from(first)).unwrap();
            let (status, body) = send(
                to,
                Method::POST,
                "/api/v1/sync/changes",
                Some(json!({ "records": [wire] })),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(
                body["applied"].as_u64().unwrap() + body["conflicts"].as_u64().unwrap(),
                1
            );
        }

        // Both sides converged on the same winner.
        let value_a = crate::services::sync::read_field(
            state_a.db.as_sqlite(),
            "photo",
            "entity-9",
            "caption",
        )
        .await
        .unwrap()
        .unwrap()
        .value;
        let value_b = crate::services::sync::read_field(
            state_b.db.as_sqlite(),
            "photo",
            "entity-9",
            "caption",
        )
        .await
        .unwrap()
        .unwrap()
        .value;
        assert_eq!(value_a, value_b);

        // The conflict is logged where the concurrent version landed: app_b
        // received A's edit first, and the merged vector it pushed back then
        // merely dominates A's copy, so A has nothing to flag.
        let (status, body) = send(&app_b, Method::GET, "/api/v1/sync/conflicts", None).await;
        assert_eq!(status, StatusCode::OK);
        let conflicts = body["conflicts"].as_array().unwrap();
        assert_eq!(conflicts.len(), 1);
        let conflict = &conflicts[0];
        assert_eq!(conflict["field"], "caption");
        let (status, body) = send(&app_b, Method::POST, "/api/v1/sync/conflicts/resolve", Some(json!({
            "entity_kind": "photo", "entity_id": "entity-9", "field": "caption", "keep_losing": true,
        }))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["resolved"], true);
        let (_, body) = send(&app_b, Method::GET, "/api/v1/sync/conflicts", None).await;
        assert!(body["conflicts"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn favorite_toggle_is_versioned() {
        let (app, state, _temp) = app().await;
        sqlx::query(
            "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, is_favorite) \
             VALUES ('u-fav', 'f.jpg', '/tmp/f.jpg', 5, 5, 1.0, 0)",
        )
        .execute(state.db.as_sqlite())
        .await
        .unwrap();
        let id: i64 = sqlx::query_scalar("SELECT id FROM photos WHERE uuid = 'u-fav'")
            .fetch_one(state.db.as_sqlite())
            .await
            .unwrap();
        let (status, body) = send(
            &app,
            Method::POST,
            &format!("/api/v1/photos/{id}/favorite"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["is_favorite"], true);
        let stored = crate::services::sync::read_field(
            state.db.as_sqlite(),
            "photo",
            &crate::services::sync::entity_id_for("u-fav"),
            "is_favorite",
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(stored.value, "1");
        assert_eq!(stored.origin, "test_peer");
    }

    #[tokio::test]
    async fn malformed_record_is_rejected() {
        let (app, _state, _temp) = app().await;
        let (status, _) = send(&app, Method::POST, "/api/v1/sync/changes", Some(json!({
            "records": [{ "entity_kind": "", "entity_id": "x", "field": "caption", "value": "\"v\"" }]
        }))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}

#[cfg(test)]
mod multi_master_sync_tests {
    use crate::db::init_db;
    use crate::services::sync::{self, version_vector::VersionVector, ApplyOutcome};

    fn record(device: &str, field: &str, value: &str, counter: u64) -> sync::FieldRecord {
        let mut clock = VersionVector::default();
        clock.0.insert(device.to_string(), counter);
        sync::FieldRecord {
            entity_kind: sync::ENTITY_PHOTO.to_string(),
            entity_id: "entity-1".to_string(),
            field: field.to_string(),
            value: value.to_string(),
            clock,
            deleted: false,
            origin: device.to_string(),
            seq: 0,
        }
    }

    #[tokio::test]
    async fn local_versions_dominate_older_remote_ones() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        sync::record_local(
            &pool,
            "laptop",
            "photo",
            "entity-1",
            "caption",
            "\"hello\"",
            false,
        )
        .await
        .unwrap();
        let outcome = sync::apply_remote(&pool, &record("phone", "caption", "\"older\"", 1)).await;
        // phone:1 is concurrent with laptop:1 -> deterministic tie-break.
        assert_eq!(outcome.unwrap(), ApplyOutcome::Conflict);

        let local = sync::read_field(&pool, "photo", "entity-1", "caption")
            .await
            .unwrap()
            .unwrap();
        let outcome = sync::apply_remote(
            &pool,
            &sync::FieldRecord {
                clock: local.clock.clone(),
                ..record("phone", "caption", "\"same\"", 1)
            },
        )
        .await;
        assert_eq!(outcome.unwrap(), ApplyOutcome::Ignored);
    }

    #[tokio::test]
    async fn dominating_remote_value_wins_and_merges_vector() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        sync::record_local(
            &pool,
            "laptop",
            "photo",
            "entity-1",
            "caption",
            "\"first\"",
            false,
        )
        .await
        .unwrap();
        let mut clock = VersionVector::default();
        clock.0.insert("laptop".to_string(), 1);
        clock.0.insert("phone".to_string(), 1);
        let remote = sync::FieldRecord {
            clock,
            ..record("phone", "caption", "\"second\"", 1)
        };
        assert_eq!(
            sync::apply_remote(&pool, &remote).await.unwrap(),
            ApplyOutcome::Applied
        );
        let stored = sync::read_field(&pool, "photo", "entity-1", "caption")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.value, "\"second\"");
        assert_eq!(stored.clock.get("laptop"), 1);
        assert_eq!(stored.clock.get("phone"), 1);
    }

    #[tokio::test]
    async fn concurrent_values_keep_the_loser_as_a_conflict() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        sync::record_local(
            &pool, "laptop", "photo", "entity-1", "caption", "\"mine\"", false,
        )
        .await
        .unwrap();
        let outcome = sync::apply_remote(&pool, &record("phone", "caption", "\"theirs\"", 1)).await;
        assert_eq!(outcome.unwrap(), ApplyOutcome::Conflict);

        let conflicts = sync::list_conflicts(&pool, 10).await.unwrap();
        assert_eq!(conflicts.len(), 1);
        let (entity_kind, entity_id, field, losing_value, _, _, _) = &conflicts[0];
        assert_eq!(
            (entity_kind.as_str(), entity_id.as_str(), field.as_str()),
            ("photo", "entity-1", "caption")
        );
        // Deterministic winner: compare (clock json, value, origin); the stored
        // value is one of the two, and the loser is the other.
        let stored = sync::read_field(&pool, "photo", "entity-1", "caption")
            .await
            .unwrap()
            .unwrap();
        assert_ne!(&stored.value, losing_value);
        assert!(stored.value == "\"mine\"" || stored.value == "\"theirs\"");
    }

    #[tokio::test]
    async fn conflict_resolution_keeps_the_chosen_side() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        sync::record_local(
            &pool, "laptop", "photo", "entity-1", "caption", "\"mine\"", false,
        )
        .await
        .unwrap();
        sync::apply_remote(&pool, &record("phone", "caption", "\"theirs\"", 1))
            .await
            .unwrap();
        let losing = sync::list_conflicts(&pool, 1).await.unwrap().remove(0).3;

        assert!(
            sync::resolve_conflict(&pool, "laptop", "photo", "entity-1", "caption", true)
                .await
                .unwrap()
        );
        let stored = sync::read_field(&pool, "photo", "entity-1", "caption")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.value, losing);
        // The resolution is itself a new local version.
        assert!(stored.clock.get("laptop") >= 2);
        assert!(sync::list_conflicts(&pool, 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn change_feed_is_cursor_based_and_idempotent() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        sync::record_local(
            &pool, "laptop", "photo", "entity-1", "caption", "\"a\"", false,
        )
        .await
        .unwrap();
        sync::record_local(
            &pool, "laptop", "photo", "entity-2", "caption", "\"b\"", false,
        )
        .await
        .unwrap();
        let first = sync::changes_since(&pool, 0, 1).await.unwrap();
        assert_eq!(first.len(), 1);
        let cursor = first[0].seq;
        let rest = sync::changes_since(&pool, cursor, 10).await.unwrap();
        assert_eq!(rest.len(), 1);
        assert_ne!(rest[0].entity_id, first[0].entity_id);

        // Replaying a record the peer already has changes nothing.
        let repeat = sync::apply_remote(&pool, &rest[0]).await.unwrap();
        assert_eq!(repeat, ApplyOutcome::Ignored);
    }

    #[tokio::test]
    async fn capture_library_seeds_photo_fields_once() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        sqlx::query(
            "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, is_favorite, caption) \
             VALUES ('u-1', 'a.jpg', '/tmp/a.jpg', 10, 10, 1.0, 1, 'sunset')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sync::capture_library(&pool, "laptop").await;
        let favorite = sync::read_field(&pool, "photo", &sync::entity_id_for("u-1"), "is_favorite")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(favorite.value, "1");

        // A second capture must not overwrite a merged value with a column read.
        sqlx::query("UPDATE photos SET caption = 'changed elsewhere' WHERE uuid = 'u-1'")
            .execute(&pool)
            .await
            .unwrap();
        sync::capture_library(&pool, "phone").await;
        let caption = sync::read_field(&pool, "photo", &sync::entity_id_for("u-1"), "caption")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(caption.value, "\"sunset\"");
        assert_eq!(caption.origin, "laptop");
    }

    #[tokio::test]
    async fn tag_and_people_writes_are_versioned_and_apply_back() {
        use axum::extract::{Path, State};
        use axum::Json;

        let pool = init_db("sqlite::memory:").await.unwrap();
        let state = crate::tests::server_enhancement_tests::create_test_state(pool.clone());
        let id = crate::tests::server_enhancement_tests::insert_sync_photo(
            &pool,
            "sync-tags-people",
            "tp.jpg",
        )
        .await;
        let entity = sync::entity_id_for("sync-tags-people");

        // Tags: the endpoint records a versioned field...
        let _ = crate::routes::photos::update_photo_tags(
            State(state.clone()),
            Path(id.to_string()),
            Json(crate::routes::photos::TagsUpdateRequest {
                tags: vec!["sunset".to_string(), "beach".to_string()],
            }),
        )
        .await
        .unwrap();
        let tags = sync::read_field(&pool, sync::ENTITY_PHOTO, &entity, "tags")
            .await
            .unwrap()
            .expect("tags must be recorded");
        assert_eq!(tags.value, r#"["sunset","beach"]"#);

        // ...and a remote tags record that has seen it merges into auto_tags.
        let mut clock = tags.clock.clone();
        clock.0.insert("phone".to_string(), 1);
        let remote = sync::FieldRecord {
            entity_kind: sync::ENTITY_PHOTO.to_string(),
            entity_id: entity.clone(),
            field: "tags".to_string(),
            value: "[\"city\"]".to_string(),
            clock,
            deleted: false,
            origin: "phone".to_string(),
            seq: 0,
        };
        assert_eq!(
            sync::apply_remote(&pool, &remote).await.unwrap(),
            ApplyOutcome::Applied
        );
        let map = sync::entity_map(&pool).await.unwrap();
        sync::apply_to_library(&pool, &map, &remote).await.unwrap();
        let auto_tags: Option<String> =
            sqlx::query_scalar("SELECT auto_tags FROM photos WHERE id = ?")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(auto_tags.as_deref(), Some("[\"city\"]"));

        // People: the endpoint records the label set by name...
        let _ = crate::routes::photos::update_photo_people(
            State(state.clone()),
            Path(id.to_string()),
            Json(crate::routes::photos::PhotoPeopleUpdateRequest {
                person_ids: vec![],
                people: vec!["Alice".to_string()],
            }),
        )
        .await
        .unwrap();
        let people = sync::read_field(&pool, sync::ENTITY_PHOTO, &entity, "people")
            .await
            .unwrap()
            .expect("people must be recorded");
        assert_eq!(people.value, "[\"Alice\"]");

        // ...and a remote people record that has seen it replaces the links.
        let mut clock = people.clock.clone();
        clock.0.insert("phone".to_string(), 1);
        let remote = sync::FieldRecord {
            entity_kind: sync::ENTITY_PHOTO.to_string(),
            entity_id: entity,
            field: "people".to_string(),
            value: "[\"Bob\"]".to_string(),
            clock,
            deleted: false,
            origin: "phone".to_string(),
            seq: 0,
        };
        assert_eq!(
            sync::apply_remote(&pool, &remote).await.unwrap(),
            ApplyOutcome::Applied
        );
        let map = sync::entity_map(&pool).await.unwrap();
        sync::apply_to_library(&pool, &map, &remote).await.unwrap();
        let labels: Vec<String> = sqlx::query_scalar(
            "SELECT p.name FROM photo_people pp JOIN people p ON p.id = pp.person_id \
             WHERE pp.photo_id = ?",
        )
        .bind(id)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(labels, vec!["Bob".to_string()]);
    }

    #[tokio::test]
    async fn a_vaulted_photo_is_invisible_to_sync() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        let id = crate::tests::server_enhancement_tests::insert_sync_photo(
            &pool,
            "vaulted-photo",
            "secret.jpg",
        )
        .await;
        let entity = sync::entity_id_for("vaulted-photo");

        // A field recorded before the photo was locked is a normal record.
        sync::record_local(
            &pool, "laptop", "photo", &entity, "caption", "\"mine\"", false,
        )
        .await
        .unwrap();
        assert_eq!(sync::changes_since(&pool, 0, 10).await.unwrap().len(), 1);

        // Locking it puts it out of sync's reach: the feed no longer carries it
        // and a local edit is refused rather than versioned.
        sqlx::query("UPDATE photos SET is_locked = 1 WHERE id = ?")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            sync::changes_since(&pool, 0, 10).await.unwrap().is_empty(),
            "a vaulted photo must not appear in the change feed"
        );
        assert!(
            sync::record_local(&pool, "laptop", "photo", &entity, "caption", "\"x\"", false)
                .await
                .is_err(),
            "a vaulted photo must not record local fields"
        );

        // A peer's value is ignored, and the library column is untouched.
        let mut clock = VersionVector::default();
        clock.0.insert("phone".to_string(), 5);
        let remote = sync::FieldRecord {
            entity_kind: sync::ENTITY_PHOTO.to_string(),
            entity_id: entity.clone(),
            field: "caption".to_string(),
            value: "\"from peer\"".to_string(),
            clock,
            deleted: false,
            origin: "phone".to_string(),
            seq: 0,
        };
        assert_eq!(
            sync::apply_remote(&pool, &remote).await.unwrap(),
            ApplyOutcome::Ignored
        );
        let map = sync::entity_map(&pool).await.unwrap();
        sync::apply_to_library(&pool, &map, &remote).await.unwrap();
        let caption: Option<String> = sqlx::query_scalar("SELECT caption FROM photos WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(
            caption, None,
            "a vaulted photo must not take a peer's value"
        );
    }

    #[tokio::test]
    async fn locking_a_photo_purges_its_versioned_records() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        let id = crate::tests::server_enhancement_tests::insert_sync_photo(
            &pool,
            "purge-me",
            "purge.jpg",
        )
        .await;
        let entity = sync::entity_id_for("purge-me");
        sync::record_local(
            &pool, "laptop", "photo", &entity, "caption", "\"gone\"", false,
        )
        .await
        .unwrap();
        assert_eq!(sync::changes_since(&pool, 0, 10).await.unwrap().len(), 1);

        sync::purge_entity(&pool, sync::ENTITY_PHOTO, &entity)
            .await
            .unwrap();
        assert!(
            sync::changes_since(&pool, 0, 10).await.unwrap().is_empty(),
            "purge_entity must drop the record from the feed"
        );
        assert!(
            sync::read_field(&pool, sync::ENTITY_PHOTO, &entity, "caption")
                .await
                .unwrap()
                .is_none()
        );
        let _ = id;
    }
}

mod backup_restore_tests {
    use axum::{extract::State as AxumState, http::StatusCode, routing::get, Router};
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use crate::services::backup::{self, restore, S3Client, WebdavClient};
    use crate::tests::server_enhancement_tests::create_test_state_with_dirs;

    const PART_0: &[u8] = b"hello ";
    const PART_1: &[u8] = b"world";

    fn sha_hex(bytes: &[u8]) -> String {
        let digest = Sha256::digest(bytes);
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }

    async fn mock_store(fail_part_1: Arc<AtomicBool>) -> (String, tokio::task::JoinHandle<()>) {
        let router = Router::new()
            .route("/*key", get(handler))
            .with_state(fail_part_1);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        (format!("http://{addr}"), handle)
    }

    async fn handler(
        AxumState(fail): AxumState<Arc<AtomicBool>>,
        uri: axum::http::Uri,
    ) -> Result<Vec<u8>, StatusCode> {
        let path = uri.path();
        if path.contains("_p1") {
            if fail.load(Ordering::SeqCst) {
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
            Ok(PART_1.to_vec())
        } else if path.contains("_p0") {
            Ok(PART_0.to_vec())
        } else {
            Err(StatusCode::NOT_FOUND)
        }
    }

    async fn seed_parts(
        db: &crate::db::DbPool,
        destination: &str,
        sha: &str,
        name: &str,
        keys: &[String],
    ) {
        for (index, key) in keys.iter().enumerate() {
            sqlx::query(
                "INSERT INTO backup_items
                 (destination, content_sha256, file_name, mime_type, file_size,
                  part_index, part_total, remote_file_id, status)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'uploaded')",
            )
            .bind(destination)
            .bind(sha)
            .bind(name)
            .bind("text/plain")
            .bind((PART_0.len() + PART_1.len()) as i64)
            .bind(index as i64)
            .bind(keys.len() as i64)
            .bind(key)
            .execute(db)
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn restore_reassembles_parts_verifies_hash_and_dedupes() {
        let temp = tempfile::TempDir::new().unwrap();
        let pool = crate::db::init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state_with_dirs(
            pool.clone(),
            temp.path().join("uploads"),
            temp.path().join("thumbs"),
        );
        let (base, server) = mock_store(Arc::new(AtomicBool::new(false))).await;
        let sha = sha_hex(&[PART_0, PART_1].concat());
        let keys = vec![
            format!("prism-parts/aa/{sha}_p0"),
            format!("prism-parts/aa/{sha}_p1"),
        ];
        seed_parts(&pool, backup::S3, &sha, "greeting.txt", &keys).await;

        let client = restore::Client::S3(S3Client::new(
            &base,
            "us-east-1",
            "bucket",
            "access",
            "secret",
            true,
        ));
        let outcome = restore::restore_one(
            &pool,
            &client,
            backup::S3,
            &state.config.upload_dir,
            &state.config.thumbnails_dir,
            "balanced",
            &sha,
        )
        .await
        .unwrap();
        assert!(outcome.error.is_none(), "{}", outcome.error.unwrap_or_default());
        assert_eq!(outcome.bytes, 11);
        assert!(outcome.photo_id.is_some());
        let restored = state.config.upload_dir.join("greeting.txt");
        assert_eq!(std::fs::read(&restored).unwrap(), [PART_0, PART_1].concat());
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE content_sha256 = ?")
            .bind(&sha)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);

        // A second run sees the hash and skips rather than duplicating.
        let again = restore::restore_one(
            &pool,
            &client,
            backup::S3,
            &state.config.upload_dir,
            &state.config.thumbnails_dir,
            "balanced",
            &sha,
        )
        .await
        .unwrap();
        assert!(again.skipped);
        server.abort();
    }

    #[tokio::test]
    async fn restore_rejects_a_hash_mismatch_without_importing() {
        let temp = tempfile::TempDir::new().unwrap();
        let pool = crate::db::init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state_with_dirs(
            pool.clone(),
            temp.path().join("uploads"),
            temp.path().join("thumbs"),
        );
        let (base, server) = mock_store(Arc::new(AtomicBool::new(false))).await;
        let bad_sha = "0".repeat(64);
        let keys = vec![
            format!("prism-parts/00/{bad_sha}_p0"),
            format!("prism-parts/00/{bad_sha}_p1"),
        ];
        seed_parts(&pool, backup::WEBDAV, &bad_sha, "bad.txt", &keys).await;
        let client = restore::Client::Webdav(WebdavClient::new(&base, "", ""));

        let outcome = restore::restore_one(
            &pool,
            &client,
            backup::WEBDAV,
            &state.config.upload_dir,
            &state.config.thumbnails_dir,
            "balanced",
            &bad_sha,
        )
        .await
        .unwrap();
        assert!(outcome.error.unwrap().contains("Hash mismatch"));
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM photos")
                .fetch_one(&pool)
                .await
                .unwrap(),
            0
        );
        assert!(!state.config.upload_dir.join("bad.txt").exists());
        server.abort();
    }

    #[tokio::test]
    async fn restore_resumes_after_a_part_failure() {
        let temp = tempfile::TempDir::new().unwrap();
        let pool = crate::db::init_db("sqlite::memory:").await.unwrap();
        let state = create_test_state_with_dirs(
            pool.clone(),
            temp.path().join("uploads"),
            temp.path().join("thumbs"),
        );
        let fail = Arc::new(AtomicBool::new(true));
        let (base, server) = mock_store(fail.clone()).await;
        let sha = sha_hex(&[PART_0, PART_1].concat());
        let keys = vec![
            format!("prism-parts/aa/{sha}_p0"),
            format!("prism-parts/aa/{sha}_p1"),
        ];
        seed_parts(&pool, backup::WEBDAV, &sha, "retry.txt", &keys).await;
        let client = restore::Client::Webdav(WebdavClient::new(&base, "", ""));

        let first = restore::restore_one(
            &pool,
            &client,
            backup::WEBDAV,
            &state.config.upload_dir,
            &state.config.thumbnails_dir,
            "balanced",
            &sha,
        )
        .await;
        assert!(first.is_err(), "first run must fail while part 1 is down");
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM photos")
                .fetch_one(&pool)
                .await
                .unwrap(),
            0
        );

        fail.store(false, Ordering::SeqCst);
        let second = restore::restore_one(
            &pool,
            &client,
            backup::WEBDAV,
            &state.config.upload_dir,
            &state.config.thumbnails_dir,
            "balanced",
            &sha,
        )
        .await
        .unwrap();
        assert!(second.error.is_none(), "{}", second.error.unwrap_or_default());
        assert_eq!(std::fs::read(state.config.upload_dir.join("retry.txt")).unwrap(), [PART_0, PART_1].concat());
        server.abort();
    }

    #[tokio::test]
    async fn restore_plan_counts_parts_and_existing_photos() {
        let pool = crate::db::init_db("sqlite::memory:").await.unwrap();
        let sha = sha_hex(&[PART_0, PART_1].concat());
        let keys = vec![
            format!("prism-parts/aa/{sha}_p0"),
            format!("prism-parts/aa/{sha}_p1"),
        ];
        seed_parts(&pool, backup::S3, &sha, "greeting.txt", &keys).await;
        let plan = restore::plan(&pool, backup::S3).await.unwrap();
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].parts_uploaded, 2);
        assert_eq!(plan[0].part_total, 2);
        assert!(!plan[0].already_present);

        sqlx::query(
            "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, content_sha256) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
            .bind("test-uuid")
            .bind("greeting.txt")
            .bind("/tmp/greeting.txt")
            .bind(1i32)
            .bind(1i32)
            .bind(1.0f64)
            .bind(&sha)
            .execute(&pool)
            .await
            .unwrap();
        let plan = restore::plan(&pool, backup::S3).await.unwrap();
        assert!(plan[0].already_present);
    }
}
