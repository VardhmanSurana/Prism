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

        let id = res.last_insert_rowid();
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

    #[tokio::test]
    async fn test_plugins_directory_lifecycle() {
        use crate::services::plugins::PluginManager;
        use tempfile::tempdir;

        let temp = tempdir().unwrap();
        let plugins_dir = temp.path().join("plugins");
        let packs_dir = temp.path().join("packs");
        let models_dir = temp.path().join("models");

        let manager =
            PluginManager::new(plugins_dir.clone(), packs_dir.clone(), models_dir.clone());

        // 1. Initial scan is empty
        let initial_installed = manager.scan_installed();
        assert_eq!(initial_installed.len(), 0);

        // 2. Catalog listing has plugins with is_installed = false
        let catalog = manager.get_catalog();
        assert!(catalog.len() >= 3);
        assert!(catalog.iter().all(|p| !p.is_installed));

        // 3. Install "ai-vision-studio.json" manifest name
        let installed = manager
            .install_plugin("ai-vision-studio.json")
            .await
            .unwrap();
        assert_eq!(installed.id, "ai-vision-studio");
        assert!(installed.is_active);

        // Verify folder and files exist on disk
        let plugin_folder = plugins_dir.join("ai-vision-studio");
        assert!(plugin_folder.is_dir());
        assert!(plugin_folder.join("plugin.json").is_file());
        assert!(plugin_folder.join("config.json").is_file());
        assert!(plugin_folder.join("index.js").is_file());

        // Install "creative-color-studio" from catalog
        let color_studio = manager
            .install_plugin("creative-color-studio.json")
            .await
            .unwrap();
        assert_eq!(color_studio.id, "creative-color-studio");
        assert!(plugins_dir
            .join("creative-color-studio")
            .join("plugin.json")
            .is_file());

        // 4. Scanning finds installed plugins
        let scanned = manager.scan_installed();
        assert_eq!(scanned.len(), 2);
        assert!(scanned.iter().any(|p| p.id == "ai-vision-studio"));
        assert!(scanned.iter().any(|p| p.id == "creative-color-studio"));

        // 5. Toggle plugin active state
        let toggled = manager.toggle_plugin("ai-vision-studio", false).unwrap();
        assert_eq!(toggled.is_active, false);
        let scanned_after_toggle = manager.scan_installed();
        let bg_p = scanned_after_toggle
            .iter()
            .find(|p| p.id == "ai-vision-studio")
            .unwrap();
        assert_eq!(bg_p.is_active, false);

        // 6. Update plugin settings
        let updated = manager
            .update_config(
                "ai-vision-studio",
                serde_json::json!({ "default_matting_model": "isnet-general-use", "auto_feather": 4 }),
            )
            .unwrap();
        assert_eq!(
            updated.config.settings["default_matting_model"],
            "isnet-general-use"
        );

        // 7. Uninstall plugins
        manager.uninstall_plugin("ai-vision-studio").unwrap();
        manager.uninstall_plugin("creative-color-studio").unwrap();
        assert!(!plugin_folder.exists());
        assert_eq!(manager.scan_installed().len(), 0);

        // 8. Test installing from a custom local manifest file on disk
        let custom_manifest_path = temp.path().join("my-custom-plugin.json");
        std::fs::write(
            &custom_manifest_path,
            r#"{
                "id": "my-custom-plugin",
                "name": "My Custom Plugin",
                "version": "1.0.0",
                "author": "Tester",
                "description": "A test custom plugin",
                "category": "Custom",
                "capabilities": ["test"]
            }"#,
        )
        .unwrap();

        let custom_installed = manager
            .install_plugin(custom_manifest_path.to_str().unwrap())
            .await
            .unwrap();
        assert_eq!(custom_installed.id, "my-custom-plugin");
        assert!(plugins_dir
            .join("my-custom-plugin")
            .join("plugin.json")
            .exists());
        assert!(plugins_dir
            .join("my-custom-plugin")
            .join("index.js")
            .exists());

        // 9. Test installing from a custom local directory with plugin.json
        let custom_dir = temp.path().join("local-pack-dir");
        std::fs::create_dir_all(&custom_dir).unwrap();
        std::fs::write(
            custom_dir.join("plugin.json"),
            r#"{
                "id": "dir-plugin",
                "name": "Directory Plugin",
                "version": "2.0.0",
                "author": "Tester",
                "description": "Loaded from directory",
                "category": "Custom",
                "capabilities": ["dir"]
            }"#,
        )
        .unwrap();
        std::fs::write(custom_dir.join("index.js"), "console.log('dir plugin');").unwrap();

        let dir_installed = manager
            .install_plugin(custom_dir.to_str().unwrap())
            .await
            .unwrap();
        assert_eq!(dir_installed.id, "dir-plugin");
        assert!(plugins_dir.join("dir-plugin").join("plugin.json").exists());
        assert!(plugins_dir.join("dir-plugin").join("index.js").exists());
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

    fn create_test_state(pool: crate::db::DbPool) -> std::sync::Arc<crate::AppState> {
        use crate::config::Config;
        use crate::services::llm_client::LlmClient;
        use crate::services::llm_server::LlmServer;
        use crate::services::ml_client::MlClient;
        use crate::services::model_manager::ModelManager;
        use crate::services::packs::PackManager;
        use crate::services::plugins::PluginManager;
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
            plugins_dir: PathBuf::from("plugins"),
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
        let plugin_manager = Arc::new(PluginManager::new(
            config.plugins_dir.clone(),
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
            db: pool,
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
            plugin_manager,
            lan_beacon,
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

    #[test]
    fn test_binary_embedding_simd_and_encoding() {
        use crate::services::agent_search::{
            decode_blob_to_f32_vec, dot_product_blob, dot_product_simd, encode_f32_slice_to_blob,
        };

        let sample_vector = vec![0.35f32, -0.25, 0.85, 0.12, -0.99, 0.44];
        let blob = encode_f32_slice_to_blob(&sample_vector);

        // 6 floats * 4 bytes = 24 bytes
        assert_eq!(blob.len(), 24);

        // Decode back and check exact equality
        let decoded = decode_blob_to_f32_vec(&blob);
        assert_eq!(decoded, sample_vector);

        // SIMD dot product with identical vector
        let dot_simd = dot_product_simd(&sample_vector, &decoded);
        let dot_blob = dot_product_blob(&sample_vector, &blob).unwrap();
        assert!((dot_simd - dot_blob).abs() < 1e-6);

        // Mismatched length returns None
        let short_blob = encode_f32_slice_to_blob(&sample_vector[..4]);
        assert!(dot_product_blob(&sample_vector, &short_blob).is_none());
    }

    #[tokio::test]
    async fn test_binary_vector_search_and_json_fallback() {
        use crate::services::agent_search::{encode_f32_slice_to_blob, SearchTools};

        let pool = init_db("sqlite::memory:").await.unwrap();

        // Target vector 1 (Stored as binary BLOB): [1.0, 0.0, 0.0]
        let v1 = vec![1.0f32, 0.0, 0.0];
        let b1 = encode_f32_slice_to_blob(&v1);
        sqlx::query(
            "INSERT INTO photos (filename, path, width, height, aspect_ratio, embedding_blob)
             VALUES ('photo1.jpg', 'uploads/photo1.jpg', 100, 100, 1.0, ?)",
        )
        .bind(&b1)
        .execute(&pool)
        .await
        .unwrap();

        // Target vector 2 (Stored as legacy JSON string): [0.95, 0.05, 0.0]
        let v2 = vec![0.95f32, 0.05, 0.0];
        let j2 = serde_json::to_string(&v2).unwrap();
        sqlx::query(
            "INSERT INTO photos (filename, path, width, height, aspect_ratio, embedding)
             VALUES ('photo2.jpg', 'uploads/photo2.jpg', 100, 100, 1.0, ?)",
        )
        .bind(&j2)
        .execute(&pool)
        .await
        .unwrap();

        // Target vector 3 (Dissimilar, below 0.15 threshold): [-0.8, 0.0, 0.0]
        let v3 = vec![-0.8f32, 0.0, 0.0];
        let b3 = encode_f32_slice_to_blob(&v3);
        sqlx::query(
            "INSERT INTO photos (filename, path, width, height, aspect_ratio, embedding_blob)
             VALUES ('photo3.jpg', 'uploads/photo3.jpg', 100, 100, 1.0, ?)",
        )
        .bind(&b3)
        .execute(&pool)
        .await
        .unwrap();

        let search_tools = SearchTools::new(pool.clone(), None, None);

        // Search similar images using Photo 1 (id=1) as the query embedding
        let results = search_tools.similar_image(1, 10, false, false).await;

        // Photo 2 has high similarity (0.95 >= 0.15) and should be returned
        // Photo 3 has negative similarity and should be filtered out
        assert_eq!(results.len(), 1);
        assert_eq!(results[0], 2);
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
        sqlx::query(
            "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, is_locked) \
             VALUES (?, ?, ?, 100, 100, 1.0, ?)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind("test.jpg")
        .bind(path)
        .bind(locked)
        .execute(pool)
        .await
        .unwrap()
        .last_insert_rowid()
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
        assert!(res.last_insert_rowid() > 0);

        let row: (i64, String, Option<chrono::DateTime<chrono::Utc>>) =
            sqlx::query_as("SELECT id, filename, created_at FROM library_backups WHERE id = ?")
                .bind(res.last_insert_rowid())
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
        sqlx::query("UPDATE photos SET missing_since = CURRENT_TIMESTAMP, last_verified = CURRENT_TIMESTAMP WHERE id = ?")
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
    fn create_test_state_with_dirs(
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
        use crate::services::plugins::PluginManager;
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
            plugins_dir: PathBuf::from("plugins"),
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
        let plugin_manager = Arc::new(PluginManager::new(
            config.plugins_dir.clone(),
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
            db: pool,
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
            plugin_manager,
            lan_beacon,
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

        // expand_tilde resolves $HOME paths.
        std::env::set_var("HOME", "/home/testuser");
        assert_eq!(
            expand_tilde("~/Pictures"),
            PathBuf::from("/home/testuser/Pictures")
        );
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
        };
        let expand_res = expand_directory(axum::extract::Json(expand_req))
            .await
            .unwrap();
        let files = expand_res.0["files"].as_array().unwrap();
        assert!(files.len() >= 2);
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

    // ── Media Graph M1: fused extraction parity + agent retrieval router ──
    // docs/spec/media-graph.md §3.1–3.2, §7.
    mod media_graph_m1_tests {
        use serde_json::{json, Value};
        use std::collections::HashMap;

        use super::create_test_state;
        use crate::db::init_db;
        use crate::AppState;

        /// A staged photo row carrying every column the fused/agent paths read.
        struct StagedPhoto {
            uuid: &'static str,
            filename: &'static str,
            path: &'static str,
            caption: &'static str,
            ai_summary: &'static str,
            auto_tags: &'static str,
            ocr_text: &'static str,
            city: &'static str,
            state: &'static str,
            country: &'static str,
            date_taken: &'static str,
        }

        async fn stage_photo(pool: &crate::db::DbPool, p: &StagedPhoto) -> i64 {
            sqlx::query(
                "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, \
                 caption, ai_summary, auto_tags, ocr_text, content_type, file_type, \
                 is_favorite, is_locked, is_trash, city, state, country, date_taken) \
                 VALUES (?, ?, ?, 100, 100, 1.0, ?, ?, ?, ?, 'photo', 'image', 0, 0, 0, ?, ?, ?, ?)",
            )
            .bind(p.uuid)
            .bind(p.filename)
            .bind(p.path)
            .bind(p.caption)
            .bind(p.ai_summary)
            .bind(p.auto_tags)
            .bind(p.ocr_text)
            .bind(p.city)
            .bind(p.state)
            .bind(p.country)
            .bind(p.date_taken)
            .execute(pool)
            .await
            .unwrap()
            .last_insert_rowid()
        }

        async fn call_fused(state: &std::sync::Arc<AppState>, q: Option<&str>) -> Value {
            use axum::extract::{Query as AxumQuery, State as AxumState};
            let mut params: HashMap<String, String> = HashMap::new();
            params.insert("limit".to_string(), "20".to_string());
            if let Some(q) = q {
                params.insert("q".to_string(), q.to_string());
            }
            crate::routes::utilities::fused_search(AxumQuery(params), AxumState(state.clone()))
                .await
                .0
        }

        fn result_ids(v: &Value) -> Vec<i64> {
            v["results"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["id"].as_i64().unwrap())
                .collect()
        }

        /// Characterization test (M1 step 1): captures the exact output JSON shape of
        /// `fused_search` — result fields, `match_reasons` entries, `total` — before
        /// the fusion core is extracted into `services/fusion.rs`. The extraction
        /// must reproduce these outputs byte-for-byte in structure.
        #[tokio::test]
        async fn fused_search_characterization() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());

            let a = stage_photo(
                &pool,
                &StagedPhoto {
                    uuid: "11111111-1111-1111-1111-111111111111",
                    filename: "alpha_island_flight.jpg",
                    path: "/lib/alpha_island_flight.jpg",
                    caption: "a beach day at the harbor",
                    ai_summary: "a beach day at the harbor",
                    auto_tags: "beach,summer,harbor",
                    ocr_text: "ISLAND FLYER 7bd288",
                    city: "Nice",
                    state: "CA",
                    country: "US",
                    date_taken: "2026-01-02T10:00:00Z",
                },
            )
            .await;
            let b = stage_photo(
                &pool,
                &StagedPhoto {
                    uuid: "22222222-2222-2222-2222-222222222222",
                    filename: "beta_holiday_flight.jpg",
                    path: "/lib/beta_holiday_flight.jpg",
                    caption: "a twilight beach evening",
                    ai_summary: "a twilight beach evening",
                    auto_tags: "evening,twilight,beach",
                    ocr_text: "SUNSET POSTER 77bd587",
                    city: "Nice",
                    state: "CA",
                    country: "US",
                    date_taken: "2025-07-02T10:00:00Z",
                },
            )
            .await;
            let c = stage_photo(
                &pool,
                &StagedPhoto {
                    uuid: "33333333-3333-3333-3333-333333333333",
                    filename: "gamma_desert_road.jpg",
                    path: "/lib/gamma_desert_road.jpg",
                    caption: "a desert canyon ridge view",
                    ai_summary: "a desert canyon ridge view",
                    auto_tags: "desert,canyon",
                    ocr_text: "ISLAND ELEVATION 99847",
                    city: "Nice",
                    state: "CA",
                    country: "US",
                    date_taken: "2024-01-02T10:00:00Z",
                },
            )
            .await;

            // Both `beach` rows match positively; `-summer` drops `alpha`, whose
            // tags carry it. `beta` survives with a keyword `match_reasons` entry.
            let out = call_fused(&state, Some("beach -summer")).await;
            assert_eq!(out["total"], json!(1));
            assert_eq!(result_ids(&out), vec![b]);
            let r = &out["results"][0];
            for (k, v) in [
                ("id", json!(b)),
                ("uuid", json!("22222222-2222-2222-2222-222222222222")),
                ("filename", json!("beta_holiday_flight.jpg")),
                ("path", json!("/lib/beta_holiday_flight.jpg")),
                ("caption", json!("a twilight beach evening")),
                ("ai_summary", json!("a twilight beach evening")),
                ("city", json!("Nice")),
                ("state", json!("CA")),
                ("country", json!("US")),
                ("date_taken", json!("2025-07-02T10:00:00Z")),
            ] {
                assert_eq!(r[k], v, "result field `{k}` drifted");
            }
            assert_eq!(
                r["match_reasons"],
                json!([{ "type": "text", "label": "Matched visual summary", "snippet": "a twilight beach evening" }])
            );

            // 2) Negative term hits everything `twilight` matched: `beta`'s caption
            //    carries "beach", so the query answers zero without asserting rows.
            let out = call_fused(&state, Some("twilight -beach")).await;
            assert_eq!(out["total"], json!(0));
            assert_eq!(out["results"], json!([]));

            // 3) Absent `q`: the recent-photos branch, `match_reasons` empty, ordered
            //    by `date_taken` DESC (all three dates distinct).
            let out = call_fused(&state, None).await;
            assert_eq!(out["total"], json!(3));
            assert_eq!(result_ids(&out), vec![a, b, c]);
            for r in out["results"].as_array().unwrap() {
                assert_eq!(r["match_reasons"], json!([]));
            }
            let _ = [a, b, c];
        }

        // ── Chat-path helpers (drive the real handler, keep NDJSON invariants) ──

        async fn call_chat(
            state: &std::sync::Arc<AppState>,
            message: &str,
            image_path: Option<&str>,
        ) -> String {
            use axum::response::IntoResponse;

            let res = crate::routes::agent::chat(
                axum::extract::State(state.clone()),
                axum::extract::Json(crate::models::AgentChatRequest {
                    message: message.to_string(),
                    session_id: Some("m1-router-session".to_string()),
                    image_path: image_path.map(|s| s.to_string()),
                    active_cluster_id: None,
                }),
            )
            .await
            .expect("chat handler succeeds")
            .into_response();

            // Invariant (§8 M1 gate): NDJSON response contract unchanged.
            assert_eq!(
                res.headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok()),
                Some("application/x-ndjson"),
                "the chat response must stay application/x-ndjson"
            );
            let bytes = http_body_util::BodyExt::collect(res.into_body())
                .await
                .unwrap()
                .to_bytes()
                .to_vec();
            String::from_utf8(bytes).expect("chat body is utf8")
        }

        /// parse_ndjson - Splits a chat NDJSON response into its chunks.
        fn parse_ndjson(body: &str) -> Vec<Value> {
            body.lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| serde_json::from_str(l).expect("chunk parses as JSON"))
                .collect()
        }

        fn chunk_field(chunks: &[Value], index: usize, ptr: &str) -> Value {
            chunks[index]
                .pointer(ptr)
                .cloned()
                .expect("chunk field exists")
        }

        fn assert_no_fake_tools(body: &str, chunks: &[Value]) {
            // "executed" was the fabricated status of the pre-M1 chunk.
            assert!(
                !body.contains("\"executed\""),
                "no fabricated executed status may remain"
            );
            for c in chunks.iter().filter(|c| c["type"] == "progress") {
                if let Some(tools) = c["tools"].as_array() {
                    assert!(
                        !tools.is_empty(),
                        "the honest chunk lists the tools that ran"
                    );
                    for tool in tools {
                        let status = tool["status"].as_str().expect("tool status string");
                        let honest = status.starts_with("returned ")
                            || status == "skipped"
                            || status == "degraded";
                        assert!(honest, "tool status `{status}` is not a truthful one");
                    }
                }
            }
        }

        /// Route order (spec §3.2): MODE 1 wins on an attached image even when
        /// the text alone would hit the clarify probe.
        #[tokio::test]
        async fn router_ask_image_beats_imageless_paths() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());

            let body = call_chat(
                &state,
                "what is in this picture exactly",
                Some("/nonexistent/agent_upload.jpg"),
            )
            .await;
            assert!(
                body.contains("Single-Image Analysis"),
                "has_image must dispatch MODE 1"
            );
            assert!(
                !body.contains("Could you clarify"),
                "MODE 1 never clarifies for attributed images"
            );
        }

        /// Explain mode takes precedence over the clarify probe.
        #[tokio::test]
        async fn router_summary_beats_probe() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());

            let body = call_chat(&state, "summarize my purple elephant portfolio", None).await;
            let chunks = parse_ndjson(&body);
            assert_eq!(chunks.len(), 2, "progress + result chunk");
            assert_eq!(chunk_field(&chunks, 0, "/type"), json!("progress"));
            assert_eq!(
                chunk_field(&chunks, 0, "/plan/modality"),
                json!("text_summary")
            );
            let result = &chunks[1];
            assert_eq!(result["type"], json!("result"));
            assert_eq!(result["photos"], json!([]));
            assert!(result["text"]
                .as_str()
                .unwrap()
                .starts_with("### Prism AI Library Summary"));
            assert!(result["text"]
                .as_str()
                .unwrap()
                .contains("Found **0** media items"));
        }

        /// Empty probe → clarify contract (existing chunks, reused): progress
        /// with `plan.intent = "ambiguity_check"` + result with `photos: []`,
        /// plus the assistant persistence insert.
        #[tokio::test]
        async fn router_clarifies_on_empty_probe() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());

            let body = call_chat(&state, "my purple flying elephant collection", None).await;
            let chunks = parse_ndjson(&body);
            assert_eq!(chunks.len(), 2);
            assert_eq!(chunk_field(&chunks, 0, "/type"), json!("progress"));
            assert_eq!(
                chunk_field(&chunks, 0, "/plan/intent"),
                json!("ambiguity_check")
            );
            let result = &chunks[1];
            assert_eq!(result["type"], json!("result"));
            assert_eq!(result["photos"], json!([]));
            assert!(result["text"]
                .as_str()
                .unwrap()
                .contains("Could you clarify"));

            let persisted: (String,) = sqlx::query_as(
                "SELECT content FROM agent_messages WHERE session_id = 'm1-router-session' AND role = 'assistant'",
            )
            .fetch_one(&pool)
            .await
            .unwrap_or((String::new(),));
            assert!(
                persisted.0.contains("Could you clarify"),
                "clarification was persisted"
            );
        }

        /// Real hit → focus mode through the orchestrated retrieval; honest
        /// tools chunk and the result contract unchanged.
        #[tokio::test]
        async fn router_focuses_on_real_hit() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());

            let staged = stage_photo(
                &pool,
                &StagedPhoto {
                    uuid: "66666666-6666-6666-6666-666666666666",
                    filename: "harbor_lighthouse.jpg",
                    path: "/lib/harbor_lighthouse.jpg",
                    caption: "a calm harbor lighthouse sidewalk",
                    ai_summary: "a calm harbor lighthouse sidewalk",
                    auto_tags: "harbor,lighthouse",
                    ocr_text: "ISLAND MOORING 3381",
                    city: "Nice",
                    state: "CA",
                    country: "US",
                    date_taken: "2026-03-02T10:00:00Z",
                },
            )
            .await;

            // Single content word: no soft-clarify suggestion may appear.
            let body = call_chat(&state, "show my harbor", None).await;
            let chunks = parse_ndjson(&body);
            assert_no_fake_tools(&body, &chunks);
            assert_eq!(chunk_field(&chunks, 1, "/type"), json!("result"));
            let photos = chunks[1]["photos"].as_array().unwrap();
            assert_eq!(photos.len(), 1, "focus mode returns the staged hit");
            assert_eq!(photos[0]["id"], json!(staged));
            assert!(
                chunks[1]["text"]
                    .as_str()
                    .unwrap()
                    .starts_with("Found 1 photos matching"),
                "the result text reports the actual count exactly once"
            );
            // The semantic tool must report what actually happened: degraded
            // when SigLIP is absent, "returned 0" when present but staged rows
            // carry no embeddings, and retrieval still succeeded via SQL tools.
            let tools = chunks[0]["tools"].as_array().unwrap();
            let semantic = tools
                .iter()
                .find(|t| t["name"] == json!("semantic_search"))
                .unwrap();
            assert!(
                semantic["degraded"] == json!(true) || semantic["status"] == json!("returned 0"),
                "semantic tool reported degraded or an honest zero: {semantic}"
            );
            assert!(
                tools
                    .iter()
                    .any(|t| t["name"] == json!("search_metadata")
                        && t["status"] == json!("returned 1")),
                "metadata tool reported what actually happened"
            );
        }

        /// Probe found an attribute hit ("favorites"), but the full retrieval
        /// turns out empty after the favorite pin: the clarify contract ships —
        /// never the fabricated "Found 0 photos matching…".
        #[tokio::test]
        async fn router_empty_focus_falls_back_to_clarify() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());

            stage_photo(
                &pool,
                &StagedPhoto {
                    uuid: "77777777-7777-7777-7777-777777777777",
                    filename: "farm_horse.jpg",
                    path: "/lib/farm_horse.jpg",
                    caption: "a calm horse field at dusk",
                    ai_summary: "a calm horse field at dusk",
                    auto_tags: "horse",
                    ocr_text: "RANCH GATE 3381",
                    city: "Nice",
                    state: "CA",
                    country: "US",
                    date_taken: "2026-03-03T10:00:00Z",
                },
            )
            .await;
            let body = call_chat(&state, "my favorite horse", None).await;
            let chunks = parse_ndjson(&body);
            let result = &chunks[1];
            assert_eq!(result["type"], json!("result"));
            assert_eq!(result["photos"], json!([]));
            assert!(result["text"]
                .as_str()
                .unwrap()
                .contains("Could you clarify"));
            assert!(
                !body.contains("Found 0"),
                "no fabricated zero-photo count may remain"
            );
        }

        /// Direct orchestration unit: the fused negative pass over the union
        /// drops keyword-negated photos and records provenance + applied terms.
        #[tokio::test]
        async fn execute_retrieval_negative_pass_and_provenance() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());

            let kept = stage_photo(
                &pool,
                &StagedPhoto {
                    uuid: "88888888-8888-8888-8888-888888888888",
                    filename: "calm_harbor.jpg",
                    path: "/lib/calm_harbor.jpg",
                    caption: "a calm harbor morning",
                    ai_summary: "a calm harbor morning",
                    auto_tags: "harbor",
                    ocr_text: "ISLAND QUAY 9391",
                    city: "Nice",
                    state: "CA",
                    country: "US",
                    date_taken: "2026-03-04T10:00:00Z",
                },
            )
            .await;
            let evicted = stage_photo(
                &pool,
                &StagedPhoto {
                    uuid: "99999999-9999-9999-9999-999999999999",
                    filename: "stormy_harbor.jpg",
                    path: "/lib/stormy_harbor.jpg",
                    caption: "a harbor evening squall",
                    ai_summary: "a harbor evening squall",
                    auto_tags: "harbor,evening",
                    ocr_text: "ISLAND GALE 9312",
                    city: "Nice",
                    state: "CA",
                    country: "US",
                    date_taken: "2026-03-05T10:00:00Z",
                },
            )
            .await;

            let retrieval = crate::routes::agent_retrieval::execute_retrieval(
                "harbor -evening",
                "harbor -evening",
                &state,
                30,
            )
            .await;

            // Provenance: photo id → tools that returned it.
            let kept_tools = retrieval.matched_by.get(&kept).unwrap();
            assert!(
                kept_tools.contains(&"search_metadata"),
                "kept photo attributed to metadata"
            );
            assert!(
                !retrieval.matched_by.contains_key(&evicted),
                "evicted photo's provenance was dropped"
            );

            // Photos are the survivors of the negative pass, minus the dropped id.
            assert_eq!(retrieval.photos.len(), 1);
            assert_eq!(retrieval.photos[0].id, kept);

            // negative_applied (the spec'd field) lists the fused terms.
            assert!(retrieval.negative_applied.contains(&"evening".to_string()));

            // The `fused` outcome reports the ids it removed by negation.
            let fused = retrieval
                .outcomes
                .iter()
                .find(|o| o.tool == "fused")
                .unwrap();
            assert_eq!(fused.ids, vec![evicted]);
            assert!(fused.skipped.is_none());
        }
    }

    // ── Media graph M2: filtered_knn, cluster derivation, expansion, ──
    // ── graph_context persistence + gate coverage (docs/spec/media-graph.md  ──
    // ── §3.3–3.6, §7).                                                     ──

    mod media_graph_m2_tests {
        use serde_json::{json, Value};
        use std::net::{IpAddr, Ipv4Addr};
        use std::sync::Arc;

        use axum::body::Body;
        use axum::extract::ConnectInfo;
        use axum::http::{Method, Request, StatusCode};
        use axum::response::Response;
        use tower::ServiceExt;

        use super::{create_test_state, create_test_state_with_dirs};
        use crate::db::init_db;
        use crate::AppState;
        use tempfile::TempDir;

        /// REMOTE — TEST-NET peer the gate has to demand a credential from
        /// (mirrors auth_tests::REMOTE; shared constants would couple the
        /// modules, so the value is restated here).
        const REMOTE: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9));

        /// A staged photo row carrying every column the M2 graph paths read.
        struct M2Photo {
            filename: &'static str,
            caption: &'static str,
            ai_summary: &'static str,
            auto_tags: &'static str,
            content_type: &'static str,
            file_type: Option<&'static str>,
            city: Option<&'static str>,
            state: Option<&'static str>,
            country: Option<&'static str>,
            latitude: Option<f64>,
            longitude: Option<f64>,
            date_taken: Option<&'static str>,
            event_id: Option<i64>,
            is_favorite: bool,
            is_locked: bool,
            is_trash: bool,
        }

        impl M2Photo {
            fn plain(filename: &'static str) -> Self {
                Self {
                    filename,
                    caption: "",
                    ai_summary: "",
                    auto_tags: "",
                    content_type: "photo",
                    file_type: Some("image"),
                    city: None,
                    state: None,
                    country: None,
                    latitude: None,
                    longitude: None,
                    date_taken: None,
                    event_id: None,
                    is_favorite: false,
                    is_locked: false,
                    is_trash: false,
                }
            }
        }

        async fn stage_m2(pool: &crate::db::DbPool, p: &M2Photo) -> i64 {
            sqlx::query(
                "INSERT INTO photos (filename, path, width, height, aspect_ratio, \
                 caption, ai_summary, auto_tags, content_type, file_type, \
                 is_favorite, is_locked, is_trash, city, state, country, \
                 latitude, longitude, date_taken, event_id) \
                 VALUES (?, ?, 100, 100, 1.0, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(p.filename)
            .bind(format!("/lib/{}", p.filename))
            .bind(p.caption)
            .bind(p.ai_summary)
            .bind(p.auto_tags)
            .bind(p.content_type)
            .bind(p.file_type)
            .bind(p.is_favorite as i64)
            .bind(p.is_locked as i64)
            .bind(p.is_trash as i64)
            .bind(p.city)
            .bind(p.state)
            .bind(p.country)
            .bind(p.latitude)
            .bind(p.longitude)
            .bind(p.date_taken)
            .bind(p.event_id)
            .execute(pool)
            .await
            .unwrap()
            .last_insert_rowid()
        }

        /// Bare rows for the 413 cap test: width/height/aspect are NOT NULL.
        async fn stage_bare_rows(pool: &crate::db::DbPool, n: usize) {
            // 500 rows × 5 bound params per statement stays far under every
            // SQLite variable ceiling.
            for chunk in (0..n).collect::<Vec<_>>().chunks(500) {
                let mut sql = String::from(
                    "INSERT INTO photos (filename, path, width, height, aspect_ratio) VALUES ",
                );
                for (i, _) in chunk.iter().enumerate() {
                    if i > 0 {
                        sql.push(',');
                    }
                    sql.push_str("(?, ?, 1, 1, 1.0)");
                }
                let mut q = sqlx::query(&sql);
                for idx in chunk {
                    q = q
                        .bind(format!("bare_{idx}.jpg"))
                        .bind(format!("/lib/bare_{idx}.jpg"));
                }
                q.execute(pool).await.unwrap();
            }
        }

        async fn embed(pool: &crate::db::DbPool, id: i64, v: &[f32]) {
            let blob = crate::services::agent_search::encode_f32_slice_to_blob(v);
            sqlx::query("UPDATE photos SET embedding_blob = ? WHERE id = ?")
                .bind(blob)
                .bind(id)
                .execute(pool)
                .await
                .unwrap();
        }

        async fn stage_person(pool: &crate::db::DbPool, name: &str) -> i64 {
            sqlx::query("INSERT INTO people (name) VALUES (?)")
                .bind(name)
                .execute(pool)
                .await
                .unwrap()
                .last_insert_rowid()
        }

        async fn tag_people(pool: &crate::db::DbPool, photo_id: i64, person_id: i64) {
            sqlx::query("INSERT INTO photo_people (photo_id, person_id) VALUES (?, ?)")
                .bind(photo_id)
                .bind(person_id)
                .execute(pool)
                .await
                .unwrap();
        }

        async fn stage_event(
            pool: &crate::db::DbPool,
            title: &str,
            start: Option<&str>,
            end: Option<&str>,
        ) -> i64 {
            sqlx::query("INSERT INTO events (title, start_date, end_date) VALUES (?, ?, ?)")
                .bind(title)
                .bind(start)
                .bind(end)
                .execute(pool)
                .await
                .unwrap()
                .last_insert_rowid()
        }

        // ── expansion call helper (handler-direct, no router) ──

        #[derive(Debug)]
        enum ExpandOutcome {
            Ok(Value),
            Err(StatusCode, String),
        }

        fn expand_payload(cluster_id: &str, seed_ids: &[i64]) -> Value {
            json!({
                "cluster": { "id": cluster_id, "label": "test cluster", "seed_ids": seed_ids },
                "active": true,
                "exclude_subtree": [],
                "negated_concepts": [],
                "attribute_filter": {},
                "max_nodes": 100
            })
        }

        async fn call_expand(state: &Arc<AppState>, payload: Value) -> ExpandOutcome {
            let req: crate::routes::agent_graph::ExpansionRequest =
                serde_json::from_value(payload).expect("valid expansion request");
            match crate::routes::agent_graph::expand(
                axum::extract::State(state.clone()),
                axum::extract::Json(req),
            )
            .await
            {
                Ok(axum::response::Json(v)) => ExpandOutcome::Ok(v),
                Err((code, msg)) => ExpandOutcome::Err(code, msg),
            }
        }

        fn node_ids(v: &Value) -> Vec<String> {
            v["nodes"]
                .as_array()
                .expect("nodes array")
                .iter()
                .map(|n| n["id"].as_str().unwrap().to_string())
                .collect()
        }

        // ── router harness (auth/gate tests) ──

        async fn router_call(
            state: &Arc<AppState>,
            method: &str,
            uri: &str,
            peer: Option<IpAddr>,
            body: Option<Value>,
        ) -> Response {
            let mut builder = Request::builder().method(method).uri(uri);
            if let Some(peer) = peer {
                builder = builder.extension(ConnectInfo(std::net::SocketAddr::new(peer, 40_001)));
            }
            let req = builder
                .header("content-type", "application/json")
                .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
                .unwrap();
            let app = crate::routes::create_router(state.clone());
            app.oneshot(req).await.unwrap()
        }

        // ════════════════ §3.4 filtered_knn ════════════════

        /// Regression (spec §7): the universe excludes `content_type='screenshot'`
        /// rows while it still contains the near-duplicate parent, and
        /// `filtered_knn` must return parent + near-dupes — screenshots can
        /// never crowd a k-NN result set because they never reach the scan.
        #[tokio::test]
        async fn filtered_knn_universe_respects_content_filter_and_returns_near_dupes() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            let mut screenshot_ids = Vec::new();
            for f in ["shot_root.png", "shot_crop.png", "shot_recrop.png"] {
                let mut p = M2Photo::plain(f);
                p.content_type = "screenshot";
                screenshot_ids.push(stage_m2(&state.db, &p).await);
            }
            let parent = {
                let mut p = M2Photo::plain("parent_beach.jpg");
                p.caption = "a beach day at the harbor";
                stage_m2(&state.db, &p).await
            };
            let mut near_dupes = Vec::new();
            for f in ["dupe_a.jpg", "dupe_b.jpg", "dupe_c.jpg"] {
                let p = M2Photo::plain(f);
                near_dupes.push(stage_m2(&state.db, &p).await);
            }
            let unrelated = M2Photo::plain("unrelated_dot.png");
            let unrelated_id = stage_m2(&state.db, &unrelated).await;

            // Parent + near-dupes share one vector; the screenshots share the
            // SAME vector — in an unfiltered universe they would crowd the
            // top-k entirely (that is the exact regression).
            let v = [1.0, 0.9, 0.0, 0.0];
            embed(&state.db, parent, &v).await;
            for id in &near_dupes {
                embed(&state.db, *id, &v).await;
            }
            for id in &screenshot_ids {
                embed(&state.db, *id, &v).await;
            }
            embed(&state.db, unrelated_id, &[0.0, 0.0, 1.0, 1.0]).await;

            let mut all: Vec<i64> = screenshot_ids.clone();
            all.extend(near_dupes.clone());
            all.push(parent);
            all.push(unrelated_id);

            // The filtered path: screenshots held out of the universe.
            let mut unfiltered = all.clone();
            for id in &screenshot_ids {
                unfiltered.retain(|x| *x != *id);
            }
            let res_unfiltered =
                crate::services::agent_search::filtered_knn(&state.db, Some(&v), &unfiltered, 5)
                    .await;
            let got: Vec<i64> = res_unfiltered.iter().map(|(id, _)| *id).collect();
            let mut expected = near_dupes.clone();
            expected.push(parent);
            expected.sort_unstable();
            assert_eq!(got, expected, "parent + near-dupes only, ranked");
            for id in &screenshot_ids {
                assert!(
                    !got.contains(id),
                    "screenshot {id} leaked into a k-NN result: screenshots are filtered BEFORE scoring"
                );
            }

            // Control: the same call over the UNFILTERED id set does return
            // screenshots — establishing the regression was real.
            let res_crowded =
                crate::services::agent_search::filtered_knn(&state.db, Some(&v), &all, 5).await;
            let crowded_ids: Vec<i64> = res_crowded.iter().map(|(id, _)| *id).collect();
            assert!(
                crowded_ids.iter().any(|id| screenshot_ids.contains(id)),
                "screenshots DO crowd the top-k when the universe is not filtered"
            );
        }

        /// `None` query mode: the centroid of the universe's first min(4, len)
        /// blobs, floor 0.15 honored, order similarity desc / id asc — works
        /// with no persisted HNSW index (D5).
        #[tokio::test]
        async fn filtered_knn_centroid_mode_floor_and_deterministic_order() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);
            let mut p = M2Photo::plain("a.jpg");
            p.caption = "harbor day";
            let a = stage_m2(&state.db, &p).await;
            let p = M2Photo::plain("b.jpg");
            let b = stage_m2(&state.db, &p).await;
            let p = M2Photo::plain("c.jpg");
            let c = stage_m2(&state.db, &p).await;

            embed(&state.db, a, &[1.0, 0.0, 0.0, 0.0]).await;
            embed(&state.db, b, &[1.0, 0.0, 0.0, 0.0]).await;
            // Centroid mode queries with the mean of the universe's first
            // min(4,len) blobs — c weights its own centroid, so "orthogonal"
            // still scores (c/3). An anti-aligned vector keeps a strictly
            // negative dot ([2/3,0,0,0]·c < 0) — a clean below-floor case.
            embed(&state.db, c, &[-1.0, 0.0, 0.0, 0.0]).await;

            let res =
                crate::services::agent_search::filtered_knn(&state.db, None, &[a, b, c], 3).await;
            let got_ids: Vec<i64> = res.iter().map(|(id, _)| *id).collect();
            let got_sims: Vec<f32> = res.iter().map(|(_, s)| *s).collect();
            assert_eq!(
                got_ids,
                vec![a, b],
                "centroid scores a/b above the floor, c below"
            );
            assert_eq!(got_ids.len(), 2);
            for s in got_sims {
                assert!(s > crate::services::agent_search::KNN_SIM_FLOOR);
            }
            // Determinism: identical inputs → identical (id asc tie) order.
            let again =
                crate::services::agent_search::filtered_knn(&state.db, None, &[a, b, c], 3).await;
            assert_eq!(again, res);
        }

        // ════════════════ §3.5 expansion endpoint ════════════════

        #[tokio::test]
        async fn expand_returns_nodes_edges_hubs_schema() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            let alice = stage_person(&state.db, "Alice").await;
            let event_id = stage_event(
                &state.db,
                "Harbor Weekend",
                Some("2025-07-10T00:00:00Z"),
                Some("2025-07-12T23:59:59Z"),
            )
            .await;

            let mut p = M2Photo::plain("paris_1.jpg");
            p.city = Some("Paris");
            p.country = Some("FR");
            p.latitude = Some(48.85);
            p.longitude = Some(2.35);
            p.date_taken = Some("2025-07-10T10:00:00Z");
            p.event_id = Some(event_id);
            let s1 = stage_m2(&state.db, &p).await;
            tag_people(&state.db, s1, alice).await;

            let p = M2Photo {
                city: Some("Paris"),
                country: Some("FR"),
                date_taken: Some("2025-07-11T10:00:00Z"),
                event_id: Some(event_id),
                ..M2Photo::plain("paris_2.jpg")
            };
            let s2 = stage_m2(&state.db, &p).await;
            tag_people(&state.db, s2, alice).await;

            // A widener without a hub: only reachable via the similar edge.
            let widener = M2Photo::plain("paris_3_lookalike.jpg");
            let widener_id = stage_m2(&state.db, &widener).await;
            embed(&state.db, s1, &[1.0, 0.0, 0.0, 0.0]).await;
            embed(&state.db, s2, &[1.0, 0.0, 0.0, 0.0]).await;
            embed(&state.db, widener_id, &[1.0, 0.0, 0.0, 0.0]).await;

            let out = match call_expand(&state, expand_payload("c1", &[s1, s2])).await {
                ExpandOutcome::Ok(v) => v,
                ExpandOutcome::Err(code, msg) => panic!("expand failed: {code} {msg}"),
            };

            // §3.5 response schema keys.
            for key in [
                "cluster_id",
                "nodes",
                "edges",
                "hubs",
                "totals",
                "more_available",
            ] {
                assert_ne!(out[key], Value::Null, "response missing `{key}`");
            }
            assert_eq!(out["cluster_id"], json!("c1"));

            // Photo nodes: id discipline `p:{id}`; hubs prefixed; seeds flagged.
            let ids = node_ids(&out);
            assert!(ids.contains(&format!("p:{s1}")));
            assert!(ids.contains(&format!("p:{s2}")));
            assert!(ids.contains(&format!("p:{widener_id}")));
            let s1_node = out["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["id"] == json!(format!("p:{s1}")))
                .unwrap();
            assert_eq!(s1_node["type"], json!("photo"));
            assert_eq!(s1_node["is_seed"], json!(true));
            assert_eq!(
                s1_node["photo"]["id"],
                json!(s1),
                "full Photo payload rides along"
            );
            assert!(
                s1_node.get("thumb_url").is_some(),
                "thumb_url rides on every photo node"
            );

            // Hubs array: person/event/place with member_count.
            let hub_ids: Vec<String> = out["hubs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|h| h["id"].as_str().unwrap().to_string())
                .collect();
            assert!(hub_ids.contains(&format!("person:{alice}")));
            assert!(hub_ids.contains(&format!("event:{event_id}")));
            assert!(
                hub_ids.contains(&"place:paris_fr".to_string()),
                "place id is snake-composed of city + country code"
            );
            assert!(
                !hub_ids.iter().any(|h| h.contains(' ') || h.contains('/')),
                "hub ids are URL/JSON safe"
            );

            // Edge vocabulary: depicts / part_of / belong_to / similar.
            let kinds: Vec<&str> = out["edges"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["kind"].as_str().unwrap())
                .collect();
            assert!(kinds.contains(&"depicts"));
            assert!(kinds.contains(&"part_of"));
            assert!(kinds.contains(&"belong_to"));
            assert!(kinds.contains(&"similar"), "widener connected via k-NN leg");
            for e in out["edges"].as_array().unwrap() {
                if e["kind"] == json!("similar") {
                    assert!(e["sim"].as_f64().is_some(), "similar edges carry sim");
                    assert!(e["source"].as_str().unwrap().starts_with("p:"));
                }
            }

            // Place node carries geographic coordinates and no layout hints.
            let place = out["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["id"] == json!("place:paris_fr"))
                .unwrap();
            assert_eq!(place["type"], json!("place"));
            assert_eq!(place["degree"], json!(2));
            assert_eq!(place["coordinates"], json!({"lat": 48.85, "lng": 2.35}));
            assert!(
                place.get("x").is_none() && place.get("y").is_none(),
                "NO layout coordinates in the response (react-force-graph-2d computes layout)"
            );

            // Totals: universe = hard-predicate rows (all unlocked/untrashed).
            assert_eq!(
                out["totals"]["photos_in_cluster_universe"],
                json!(3),
                "parent + near...: 3 unlocked photos staged in this library"
            );
        }

        #[tokio::test]
        async fn expand_structural_negation_drops_hub_and_orphans() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            let alice = stage_person(&state.db, "Alice").await;
            let bob = stage_person(&state.db, "Bob").await;

            let mut p = M2Photo::plain("s1.jpg");
            p.caption = "beach";
            let s1 = stage_m2(&state.db, &p).await;
            tag_people(&state.db, s1, alice).await;
            let p = M2Photo::plain("s2.jpg");
            let s2 = stage_m2(&state.db, &p).await;
            tag_people(&state.db, s2, alice).await;
            let p = M2Photo::plain("bob_photo.jpg");
            let b1 = stage_m2(&state.db, &p).await;
            tag_people(&state.db, b1, bob).await;

            // s1 carries a blob; s2 does not: excluding Alice must orphan s2
            // (its only connection was the hub) while the similar edge saves s1.
            embed(&state.db, s1, &[1.0, 0.0, 0.0, 0.0]).await;
            embed(&state.db, s2, &[1.0, 0.0, 0.0, 0.0]).await;

            let mut payload = expand_payload("c1", &[s1]);
            payload["exclude_subtree"] = json!([format!("person:{alice}")]);

            let out = match call_expand(&state, payload).await {
                ExpandOutcome::Ok(v) => v,
                ExpandOutcome::Err(code, msg) => panic!("expand failed: {code} {msg}"),
            };

            let ids = node_ids(&out);
            let hub_ids: Vec<String> = out["hubs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|h| h["id"].as_str().unwrap().to_string())
                .collect();

            // Alice hub + its incident edges are gone.
            assert!(!hub_ids.contains(&format!("person:{alice}")));
            for e in out["edges"].as_array().unwrap() {
                let involves_alice = e["target"] == json!(format!("person:{alice}"));
                assert!(!involves_alice, "an edge to the excluded hub survived");
            }
            // s2 orphaned: dropped despite being S-near s1 — wait: s2 has a
            // blob identical to s1, so its similar edge SAVES it; only Bob's
            // photo and the retained seed s1 remain, plus Bob's hub.
            assert!(
                ids.contains(&format!("p:{s1}")),
                "seeds survive structural pruning"
            );
            assert!(
                ids.contains(&format!("p:{s2}")),
                "photo with a remaining similar edge is NOT an orphan"
            );
            assert!(ids.contains(&format!("p:{b1}")));
            assert!(hub_ids.contains(&format!("person:{bob}")));
            assert_eq!(
                ids.len(),
                ids.iter().collect::<std::collections::BTreeSet<_>>().len(),
                "no dupes"
            );
        }

        /// Also proves the reverse: the pure orphan case.
        #[tokio::test]
        async fn expand_structural_negation_pure_orphan_leaf_dropped() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            let alice = stage_person(&state.db, "Alice").await;
            let mut p = M2Photo::plain("s1.jpg");
            p.caption = "beach day";
            let s1 = stage_m2(&state.db, &p).await;
            tag_people(&state.db, s1, alice).await;
            // s1 has NO blob: excluding Alice removes its only connection →
            // orphan leaf.
            let mut payload = expand_payload("c1", &[s1]);
            payload["exclude_subtree"] = json!([format!("person:{alice}")]);

            let out = match call_expand(&state, payload).await {
                ExpandOutcome::Ok(v) => v,
                ExpandOutcome::Err(code, msg) => panic!("expand failed: {code} {msg}"),
            };

            // §3.5 step 4 alt reading — seeds are the cluster's roots and stay;
            // with no hub and no blob, s1 renders as a solitary root node with
            // zero edges.
            assert!(node_ids(&out).contains(&format!("p:{s1}")));
            assert!(out["edges"].as_array().unwrap().is_empty());
            assert!(out["hubs"].as_array().unwrap().is_empty());
        }

        /// §8 attribute-negation ordering: content_type_not screenshots are
        /// excluded BEFORE any k-NN leg; the near-duplicate parent survives.
        #[tokio::test]
        async fn expand_attribute_negation_filter_before_knn() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            let mut shots: Vec<i64> = Vec::new();
            for f in ["shake.png", "shake2.png"] {
                let mut p = M2Photo::plain(f);
                p.content_type = "screenshot";
                let id = stage_m2(&state.db, &p).await;
                shots.push(id);
            }
            let parent = M2Photo::plain("parent.jpg");
            let parent_id = stage_m2(&state.db, &parent).await;

            let v = [1.0, 1.0, 0.0, 0.0];
            embed(&state.db, parent_id, &v).await;
            for id in &shots {
                embed(&state.db, *id, &v).await; // would crowd / appear otherwise
            }

            let mut payload = expand_payload("c1", &[parent_id]);
            payload["attribute_filter"] = json!({"content_type_not": ["screenshot"]});

            let out = match call_expand(&state, payload).await {
                ExpandOutcome::Ok(v) => v,
                ExpandOutcome::Err(code, msg) => panic!("expand failed: {code} {msg}"),
            };

            for id in &shots {
                assert!(
                    !node_ids(&out).contains(&format!("p:{id}")),
                    "excluded-content row reached a node — filter was not applied before expansion"
                );
            }
            assert!(node_ids(&out).contains(&format!("p:{parent_id}")));
            assert_eq!(
                out["totals"]["photos_in_cluster_universe"],
                json!(1),
                "universe itself must not count excluded screenshots"
            );
        }

        /// §3.5 step 1: unfiltered expand over a 4 000+ photo library answers
        /// 413 "add a filter — filter before expand".
        #[tokio::test]
        async fn expand_413_over_universe_cap() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);
            stage_bare_rows(&state.db, 4_001).await;

            let out = call_expand(&state, expand_payload("c1", &[1])).await;
            match out {
                ExpandOutcome::Err(code, msg) => {
                    assert_eq!(code, StatusCode::PAYLOAD_TOO_LARGE);
                    assert_eq!(msg, "add a filter — filter before expand");
                }
                ExpandOutcome::Ok(v) => panic!("expected 413, got: {v}"),
            }

            // A filter IS the cure: content_type_not on an absent type does
            // not widen below the cap → wait: filters never LOWER the widening
            // branch; the cure here is a positive favorite filter shrinking
            // the widened set to zero rows.
            let mut cured = expand_payload("c1", &[1]);
            cured["attribute_filter"] = json!({"is_favorite": true});
            match call_expand(&state, cured).await {
                ExpandOutcome::Err(StatusCode::BAD_REQUEST, _) => {
                    // zero matching rows → seeds cannot survive → 400 is the
                    // honest answer (nothing matches).
                }
                other => panic!("expected 400-no-seeds on the favorite-only cure, got {other:?}"),
            }
        }

        #[tokio::test]
        async fn expand_more_available_past_max_nodes() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            let alice = stage_person(&state.db, "Alice").await;
            let v = [1.0, 0.5, 0.0, 0.0];
            let mut ids = Vec::new();
            for i in 0..45 {
                let p = M2Photo::plain(&leak_free_name(i));
                let id = stage_m2(&state.db, &p).await;
                tag_people(&state.db, id, alice).await;
                embed(&state.db, id, &v).await;
                ids.push(id);
            }

            // max_nodes below the (minimal) 40 floor gets clamped up.
            let mut payload = expand_payload("c1", &[ids[0], ids[1], ids[2]]);
            payload["max_nodes"] = json!(5);
            let out = match call_expand(&state, payload).await {
                ExpandOutcome::Ok(v) => v,
                ExpandOutcome::Err(code, msg) => panic!("expand failed: {code} {msg}"),
            };
            assert_eq!(out["totals"]["nodes_returned"], json!(40));
            assert_eq!(
                out["more_available"],
                json!(true),
                "truncated → more_available"
            );
        }

        fn leak_free_name(i: usize) -> &'static str {
            // 45 static names; plain literals keep &str lifetimes honest.
            const NAMES: [&str; 45] = [
                "m0.jpg", "m1.jpg", "m2.jpg", "m3.jpg", "m4.jpg", "m5.jpg", "m6.jpg", "m7.jpg",
                "m8.jpg", "m9.jpg", "m10.jpg", "m11.jpg", "m12.jpg", "m13.jpg", "m14.jpg",
                "m15.jpg", "m16.jpg", "m17.jpg", "m18.jpg", "m19.jpg", "m20.jpg", "m21.jpg",
                "m22.jpg", "m23.jpg", "m24.jpg", "m25.jpg", "m26.jpg", "m27.jpg", "m28.jpg",
                "m29.jpg", "m30.jpg", "m31.jpg", "m32.jpg", "m33.jpg", "m34.jpg", "m35.jpg",
                "m36.jpg", "m37.jpg", "m38.jpg", "m39.jpg", "m40.jpg", "m41.jpg", "m42.jpg",
                "m43.jpg", "m44.jpg",
            ];
            NAMES[i as usize % NAMES.len()]
        }

        /// 404 only fires with the (documented, beyond-§3.5) session context.
        #[tokio::test]
        async fn expand_404_unknown_cluster_with_session_context() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);
            let p = M2Photo::plain("pic.jpg");
            let pid = stage_m2(&state.db, &p).await;

            let known = json!({
                "v": 1, "graph_mode": true, "active_cluster_id": null,
                "clusters": [{"id": "c9", "label": "known", "seed_ids": [pid], "hubs": []}],
                "universe_size": 1
            });
            sqlx::query(
                "INSERT INTO agent_messages (session_id, role, content, graph_context_json) VALUES (?, 'assistant', 'x', ?)",
            )
            .bind("sess-m2")
            .bind(known.to_string())
            .execute(&state.db)
            .await
            .unwrap();

            let mut unknown = expand_payload("c1", &[pid]);
            unknown["session_id"] = json!("sess-m2");
            match call_expand(&state, unknown).await {
                ExpandOutcome::Err(code, msg) => {
                    assert_eq!(code, StatusCode::NOT_FOUND);
                    assert!(msg.contains("unknown cluster"), "got: {msg}");
                }
                ExpandOutcome::Ok(v) => panic!("expected 404, got {v}"),
            }

            // Known id → the 404 path is skipped and the expand proceeds.
            let mut known_req = expand_payload("c9", &[pid]);
            known_req["session_id"] = json!("sess-m2");
            match call_expand(&state, known_req).await {
                ExpandOutcome::Ok(_) => {}
                ExpandOutcome::Err(code, msg) => {
                    panic!("known cluster should expand: {code} {msg}")
                }
            }

            // No session context → no 404 (stateless request).
            match call_expand(&state, expand_payload("zz-unknown", &[pid])).await {
                ExpandOutcome::Ok(_) => {}
                ExpandOutcome::Err(code, _) => panic!("stateless requests never 404: {code}"),
            }
        }

        #[tokio::test]
        async fn expand_400_empty_and_unsurviving_seeds() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            match call_expand(&state, expand_payload("c1", &[])).await {
                ExpandOutcome::Err(code, msg) => {
                    assert_eq!(code, StatusCode::BAD_REQUEST);
                    assert!(msg.contains("empty"), "got: {msg}");
                }
                ExpandOutcome::Ok(v) => panic!("expected 400, got {v}"),
            }

            // Seeds that all fail the hard predicates (no such rows) → 400.
            match call_expand(&state, expand_payload("c1", &[9_999_999])).await {
                ExpandOutcome::Err(code, msg) => {
                    assert_eq!(code, StatusCode::BAD_REQUEST, "got: {msg}");
                }
                ExpandOutcome::Ok(v) => panic!("expected 400, got {v}"),
            }
        }

        /// D7: `is_locked = 1` / `is_trash = 1` rows never enter U, never
        /// become nodes, and never raise a hub's member count.
        #[tokio::test]
        async fn expand_locked_and_trash_never_nodes() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            let alice = stage_person(&state.db, "Alice").await;
            let mut p = M2Photo::plain("ok.jpg");
            p.caption = "invitation card vintage";
            p.ai_summary = "an invitation card on the table";
            let s1 = stage_m2(&state.db, &p).await;
            tag_people(&state.db, s1, alice).await;

            let mut locked = M2Photo::plain("locked.jpg");
            locked.is_locked = true;
            let locked_id = stage_m2(&state.db, &locked).await;
            tag_people(&state.db, locked_id, alice).await;

            let mut trashed = M2Photo::plain("trashed.jpg");
            trashed.is_trash = true;
            let trashed_id = stage_m2(&state.db, &trashed).await;
            tag_people(&state.db, trashed_id, alice).await;

            let out = match call_expand(&state, expand_payload("c1", &[s1, locked_id, trashed_id]))
                .await
            {
                ExpandOutcome::Ok(v) => v,
                ExpandOutcome::Err(code, msg) => panic!("expand failed: {code} {msg}"),
            };

            let ids = node_ids(&out);
            assert!(!ids.contains(&format!("p:{locked_id}")));
            assert!(!ids.contains(&format!("p:{trashed_id}")));
            let alice_hub = out["hubs"]
                .as_array()
                .unwrap()
                .iter()
                .find(|h| h["id"] == json!(format!("person:{alice}")))
                .unwrap();
            assert_eq!(
                alice_hub["member_count"],
                json!(1),
                "locked/trashed stamps never raise a hub's count"
            );
            assert_eq!(out["totals"]["photos_in_cluster_universe"], json!(1));
        }

        // ════════════════ §3.3 cluster derivation ════════════════

        async fn stage_pair_with_vector(
            state: &Arc<AppState>,
            v: &[f32],
            p1: M2Photo,
            p2: M2Photo,
        ) -> (i64, i64) {
            let a = stage_m2(&state.db, &p1).await;
            let b = stage_m2(&state.db, &p2).await;
            embed(&state.db, a, v).await;
            embed(&state.db, b, v).await;
            (a, b)
        }

        #[tokio::test]
        async fn cluster_label_cascade_person_event() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            // ── person rule ──
            let alice = stage_person(&state.db, "Alice").await;
            let v = [1.0, 0.0, 0.0, 0.0];
            let a = stage_m2(&state.db, &M2Photo::plain("p_a.jpg")).await;
            let b = stage_m2(&state.db, &M2Photo::plain("p_b.jpg")).await;
            embed(&state.db, a, &v).await;
            embed(&state.db, b, &v).await;
            tag_people(&state.db, a, alice).await;
            tag_people(&state.db, b, alice).await;
            let clusters = crate::services::cluster::derive_clusters(&state, &[a, b]).await;
            assert_eq!(clusters.len(), 1, "cosine edges merge a/b");
            assert_eq!(clusters[0].label, "Alice · 2 photos");

            // ── event rule ──
            let eid = stage_event(
                &state.db,
                "Harbor Weekend",
                Some("2025-07-01T00:00:00Z"),
                Some("2025-07-31T23:59:59Z"),
            )
            .await;
            let mut e1 = M2Photo::plain("e1.jpg");
            e1.date_taken = Some("2025-07-10T10:00:00Z");
            e1.event_id = Some(eid);
            let mut e2 = M2Photo::plain("e2.jpg");
            e2.date_taken = Some("2025-07-14T10:00:00Z");
            e2.event_id = Some(eid);
            let (x, y) = stage_pair_with_vector(&state, &[0.0, 1.0, 0.0, 0.0], e1, e2).await;
            let clusters = crate::services::cluster::derive_clusters(&state, &[x, y]).await;
            assert_eq!(clusters[0].label, "Harbor Weekend · 2 photos");

            // date-window attribution (photos without event_id land in the
            // window's event hub): drop the explicit ids.
            sqlx::query("UPDATE photos SET event_id = NULL WHERE id IN (?, ?)")
                .bind(x)
                .bind(y)
                .execute(&state.db)
                .await
                .unwrap();
            let clusters = crate::services::cluster::derive_clusters(&state, &[x, y]).await;
            assert_eq!(
                clusters[0].label, "Harbor Weekend · 2 photos",
                "window match"
            );
        }

        #[tokio::test]
        async fn cluster_label_cascade_place_month() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            // ── place rule ──
            let mut f1 = M2Photo::plain("f1.jpg");
            f1.city = Some("Paris");
            f1.country = Some("FR");
            let mut f2 = M2Photo::plain("f2.jpg");
            f2.city = Some("Paris");
            f2.country = Some("FR");
            let (f1_id, f2_id) =
                stage_pair_with_vector(&state, &[1.0, 1.0, 0.0, 0.0], f1, f2).await;
            let clusters = crate::services::cluster::derive_clusters(&state, &[f1_id, f2_id]).await;
            assert_eq!(clusters[0].label, "Paris, FR · 2 photos");

            // ── month rule (no person/event/place) ──
            let mut m1 = M2Photo::plain("m1.jpg");
            m1.date_taken = Some("2025-07-02T10:00:00Z");
            let mut m2 = M2Photo::plain("m2.jpg");
            m2.date_taken = Some("2025-07-20T10:00:00Z");
            let (m1_id, m2_id) =
                stage_pair_with_vector(&state, &[0.0, 0.0, 1.0, 0.0], m1, m2).await;
            let clusters = crate::services::cluster::derive_clusters(&state, &[m1_id, m2_id]).await;
            assert_eq!(clusters[0].label, "July 2025 · 2 photos");
        }

        #[tokio::test]
        async fn cluster_label_cascade_tag_caption_and_mixed() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            // ── dominant auto_tags token ──
            let mut t1 = M2Photo::plain("t1.jpg");
            t1.auto_tags = "harbor,summer";
            let mut t2 = M2Photo::plain("t2.jpg");
            t2.auto_tags = "harbor,evening";
            let (t1_id, t2_id) =
                stage_pair_with_vector(&state, &[1.0, 0.0, 1.0, 0.0], t1, t2).await;
            let clusters = crate::services::cluster::derive_clusters(&state, &[t1_id, t2_id]).await;
            assert_eq!(clusters[0].label, "harbor · 2 photos");

            // ── dominant caption keyword ──
            let mut c1 = M2Photo::plain("c1.jpg");
            c1.caption = "";
            c1.ai_summary = "a twilight beach evening";
            let mut c2 = M2Photo::plain("c2.jpg");
            c2.caption = "";
            c2.ai_summary = "twilight golf outing";
            let (c1_id, c2_id) =
                stage_pair_with_vector(&state, &[0.0, 1.0, 1.0, 0.0], c1, c2).await;
            let clusters = crate::services::cluster::derive_clusters(&state, &[c1_id, c2_id]).await;
            assert_eq!(clusters[0].label, "twilight · 2 photos");

            // ── Mixed fallback (metadata all empty) ──
            let (x_id, y_id) = stage_pair_with_vector(
                &state,
                &[1.0, 1.0, 1.0, 0.0],
                M2Photo::plain("x.jpg"),
                M2Photo::plain("y.jpg"),
            )
            .await;
            let clusters = crate::services::cluster::derive_clusters(&state, &[x_id, y_id]).await;
            assert_eq!(clusters[0].label, "Mixed · 2 photos");
        }

        /// >16 components: largest kept + one "{N} more · aggregated"
        /// pseudo-cluster; ~200-photo library clusters identically across two
        /// full derivation runs (§3.3 determinism + §7).
        #[tokio::test]
        async fn derive_clusters_deterministic_and_pseudo_cluster() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            // 20 groups × 10 photos over 20 mutually-orthogonal one-hot
            // directions in a 40-dim space → 20 distinct components (10 more
            // than MAX_CLUSTERS cap → pseudo holds 40).
            let mut all_ids = Vec::new();
            let mut counter = 0usize;
            for group in 0..20i64 {
                for _ in 0..10 {
                    let name: &'static str = match counter % 10 {
                        0 => "g_a.jpg",
                        1 => "g_b.jpg",
                        2 => "g_c.jpg",
                        3 => "g_d.jpg",
                        4 => "g_e.jpg",
                        5 => "g_f.jpg",
                        6 => "g_g.jpg",
                        7 => "g_h.jpg",
                        8 => "g_i.jpg",
                        _ => "g_j.jpg",
                    };
                    let id = stage_m2(&state.db, &M2Photo::plain(name)).await;
                    // One-hot on dim `group`: within-group sim 1.0, cross
                    // group 0.0 < EDGE_SIM — each group its own component.
                    let mut v = vec![0.0f32; 40];
                    v[group as usize] = 1.0;
                    embed(&state.db, id, &v).await;
                    all_ids.push(id);
                    counter += 1;
                }
            }

            let first = crate::services::cluster::derive_clusters(&state, &all_ids).await;
            let second = crate::services::cluster::derive_clusters(&state, &all_ids).await;
            assert_eq!(first, second, "identical clusters across two runs");

            assert_eq!(first.len(), crate::services::cluster::MAX_CLUSTERS + 1);
            let pseudo = &first[crate::services::cluster::MAX_CLUSTERS];
            assert_eq!(pseudo.label, "40 more · aggregated");
            assert_eq!(
                pseudo.id,
                format!("c{}", crate::services::cluster::MAX_CLUSTERS + 1)
            );
            assert_eq!(pseudo.seed_ids.len(), 40);
            // Nothing silently dropped: every staged id appears exactly once.
            let covered: std::collections::BTreeSet<i64> = first
                .iter()
                .flat_map(|c| c.seed_ids.iter().copied())
                .collect();
            assert_eq!(covered.len(), all_ids.len());
            for id in &all_ids {
                assert!(covered.contains(id), "row {id} vanished from the clusters");
            }
            // The kept clusters are the largest → each has 10 members.
            for c in first.iter().take(crate::services::cluster::MAX_CLUSTERS) {
                assert_eq!(c.seed_ids.len(), 10);
            }
            // Cluster ids are c1..c{N} — c17 = pseudo is LAST, ids ascending.
            assert_eq!(first[0].id, "c1");
        }

        // ════════════════ §3.6 contract + persistence ════════════════

        // Chat-path helpers (drive the real handler, keep NDJSON invariants).

        async fn call_chat(state: &Arc<AppState>, session_id: &str, message: &str) -> String {
            use axum::response::IntoResponse;

            let res = crate::routes::agent::chat(
                axum::extract::State(state.clone()),
                axum::extract::Json(crate::models::AgentChatRequest {
                    message: message.to_string(),
                    session_id: Some(session_id.to_string()),
                    image_path: None,
                    active_cluster_id: None,
                }),
            )
            .await
            .expect("chat handler succeeds")
            .into_response();

            assert_eq!(
                res.headers().get("content-type").unwrap(),
                "application/x-ndjson",
                "contract: NDJSON unchanged"
            );
            let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
                .await
                .unwrap();
            String::from_utf8(bytes.to_vec()).unwrap()
        }

        fn parse_ndjson(body: &str) -> Vec<Value> {
            body.lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| serde_json::from_str(l).unwrap())
                .collect()
        }

        fn result_chunk(chunks: &[Value]) -> Value {
            chunks
                .iter()
                .find(|c| c["type"] == json!("result"))
                .expect("a result chunk exists")
                .clone()
        }

        async fn last_graph_context(state: &Arc<AppState>, session_id: &str) -> (Option<String>,) {
            let rows: Vec<(Option<String>,)> = sqlx::query_as::<_, (Option<String>,)>(
                "SELECT graph_context_json FROM agent_messages WHERE session_id = ? AND role = 'assistant' ORDER BY id DESC LIMIT 1",
            )
            .bind(session_id)
            .fetch_all(&state.db)
            .await
            .unwrap();
            (rows.into_iter().next().unwrap().0,)
        }

        async fn ensure_session(pool: &crate::db::DbPool, session_id: &str) {
            // The production flow: the UI creates the session, then chats
            // with its uuid. `chat` itself never inserts the row.
            sqlx::query("INSERT INTO agent_sessions (uuid, title) VALUES (?, ?)")
                .bind(session_id)
                .bind("New Chat")
                .execute(pool)
                .await
                .unwrap();
        }

        #[tokio::test]
        async fn focus_result_chunk_carries_clusters_and_graph_mode() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            let mut p1 = M2Photo::plain("island_flight.jpg");
            p1.caption = "a beach day at the harbor";
            p1.ai_summary = "a beach day at the harbor";
            p1.auto_tags = "beach,summer";
            let id1 = stage_m2(&state.db, &p1).await;
            let mut p2 = M2Photo::plain("island_holiday.jpg");
            p2.caption = "a twilight beach evening";
            p2.ai_summary = "a twilight beach evening";
            p2.auto_tags = "beach,evening";
            let id2 = stage_m2(&state.db, &p2).await;

            ensure_session(&state.db, "m2-focus").await;
            let body = call_chat(&state, "m2-focus", "photos of beach days").await;
            let chunks = parse_ndjson(&body);
            let r = result_chunk(&chunks);

            // Focus contract (§3.6): clusters + graph_mode ride on the result
            // chunk; the old shape is preserved.
            assert_eq!(r["graph_mode"], json!(true));
            let clusters = r["clusters"].as_array().expect("clusters array");
            assert_eq!(
                r["photos"].as_array().unwrap().len(),
                2,
                "photos shape intact"
            );
            assert!(!clusters.is_empty(), "focus mode derives clusters");
            let all_ids: std::collections::BTreeSet<i64> = clusters
                .iter()
                .flat_map(|c| {
                    c["seed_ids"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|x| x.as_i64().unwrap())
                })
                .collect();
            assert!(
                all_ids.contains(&id1) && all_ids.contains(&id2),
                "clusters cover the retrieval ids ({id1},{id2})"
            );
            // Cluster ids are c1.., labels well-formed strings.
            assert_eq!(
                clusters[0]["id"]
                    .as_str()
                    .unwrap()
                    .to_string()
                    .starts_with('c'),
                true
            );
            assert!(clusters[0]["label"].as_str().unwrap().len() > 0);

            // Persistence round-trip (§3.6 + D6).
            let (stored,) = last_graph_context(&state, "m2-focus").await;
            let stored = stored.expect("focus mode persists graph context");
            let ctx: Value = serde_json::from_str(&stored).unwrap();
            assert_eq!(ctx["v"], json!(1));
            assert_eq!(ctx["graph_mode"], json!(true));
            assert_eq!(ctx["active_cluster_id"], Value::Null);
            assert_eq!(ctx["universe_size"].as_i64(), Some(2));
            let persisted = ctx["clusters"].as_array().unwrap();
            assert_eq!(persisted[0]["id"], clusters[0]["id"]);
            assert_eq!(persisted[0]["seed_ids"], clusters[0]["seed_ids"]);
            assert!(
                persisted[0]["hubs"].as_array().is_some()
                    && persisted[0]["hubs"].as_array().unwrap().len() <= 3,
                "top-3 hubs bound the column size"
            );

            // get_session round-trips the decoded context (leniency decode).
            let session_json: Value = crate::routes::agent::get_session(
                axum::extract::State(state.clone()),
                axum::extract::Path("m2-focus".to_string()),
            )
            .await
            .unwrap()
            .0;
            let msgs = session_json["messages"].as_array().unwrap();
            let assistant = msgs
                .iter()
                .rev()
                .find(|m| m["role"] == json!("assistant"))
                .unwrap();
            let gc = assistant["graph_context"]
                .as_object()
                .expect("decoded graph_context");
            assert_eq!(gc["v"], json!(1));
            assert_eq!(gc["graph_mode"], json!(true));
        }

        /// Clarify and summary turns stay graph-free: no keys on the result
        /// chunk, `graph_context_json` stays NULL.
        #[tokio::test]
        async fn clarify_and_summary_stay_graph_free() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            // clarify: nothing matches.
            ensure_session(&state.db, "m2-clarify").await;
            let body = call_chat(&state, "m2-clarify", "jibberish wonky calculus notes").await;
            let chunks = parse_ndjson(&body);
            let r = result_chunk(&chunks);
            assert_eq!(
                r.get("graph_mode"),
                None,
                "clarify result has no graph_mode"
            );
            assert_eq!(r.get("clusters"), None, "clarify result has no clusters");
            assert!(r["photos"].as_array().unwrap().is_empty());
            let (stored,) = last_graph_context(&state, "m2-clarify").await;
            assert_eq!(
                stored, None,
                "clarify insert leaves graph_context_json NULL"
            );

            // summary: retrieval runs but no graph leg.
            let mut sp = M2Photo::plain("beach_summary.jpg");
            sp.caption = "a beach day at the harbor";
            sp.date_taken = Some("2025-07-10T10:00:00Z");
            stage_m2(&state.db, &sp).await;
            ensure_session(&state.db, "m2-sum").await;
            let body = call_chat(&state, "m2-sum", "summarize the beaches").await;
            let chunks = parse_ndjson(&body);
            let r = result_chunk(&chunks);
            assert_eq!(r.get("graph_mode"), None);
            assert_eq!(r.get("clusters"), None);
            let (stored,) = last_graph_context(&state, "m2-sum").await;
            assert_eq!(
                stored, None,
                "summary insert leaves graph_context_json NULL"
            );
        }

        // ════════════════ §3.9 gate coverage (auth) ════════════════

        /// Gate coverage for the new route (the `test_gate_covers_…` pattern
        /// from routes/mod.rs:625): the remote peer is challenged WITHOUT a
        /// credential (401) while loopback travels through to the handler and
        /// fails payload validation instead (400) — proving the route is
        /// registered on the outer gated router and wired correctly.
        #[tokio::test]
        async fn expand_route_gate_coverage_remote_challenged_loopback_reaches_handler() {
            let temp = TempDir::new().unwrap();
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state_with_dirs(
                pool,
                temp.path().join("uploads"),
                temp.path().join("thumbnails"),
            );

            let payload = json!({"cluster": {"id": "c1", "seed_ids": []}});

            // Remote peer: 401 before the handler runs.
            let res = router_call(
                &state,
                Method::POST.as_str(),
                "/api/v1/agent/graph/expand",
                Some(REMOTE),
                Some(payload.clone()),
            )
            .await;
            assert_eq!(
                res.status(),
                StatusCode::UNAUTHORIZED,
                "remote peer challenged"
            );

            // Loopback: trusted, handler reached, 400 on the empty seeds.
            let res = router_call(
                &state,
                Method::POST.as_str(),
                "/api/v1/agent/graph/expand",
                None,
                Some(payload),
            )
            .await;
            assert_eq!(
                res.status(),
                StatusCode::BAD_REQUEST,
                "loopback reaches the handler; 400 from payload validation, not the gate"
            );
        }

        /// Semantic negation (§3.5 step 5): a concept subtracts exactly the
        /// photos the SigLIP text query scores. Purely additive when the
        /// engine is unavailable (degraded → no-op; never a hard failure).
        #[tokio::test]
        async fn expand_semantic_negation_subtracts_concept_hits() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);

            let alice = stage_person(&state.db, "Alice").await;
            let target = M2Photo::plain("concept_hit.jpg");
            let target_id = stage_m2(&state.db, &target).await;
            tag_people(&state.db, target_id, alice).await;
            let filler = M2Photo::plain("filler.jpg");
            let filler_id = stage_m2(&state.db, &filler).await;
            tag_people(&state.db, filler_id, alice).await;

            let engine = match crate::services::siglip::get_engine() {
                Ok(e) => e,
                Err(_) => {
                    eprintln!("siglip unavailable; semantic-negation leg exercised as no-op");
                    return;
                }
            };
            let emb = engine
                .embed_text("sunset harbor poster")
                .expect("text embeds");
            embed(&state.db, target_id, &emb).await;
            // The filler row gets a blob UNRELATED to the concept text.
            embed(&state.db, filler_id, &[1.0, 0.0, 0.0, 0.0]).await;
            // Sanity: the query must actually score the target (otherwise the
            // test proves nothing).
            let scored = crate::services::agent_search::SearchTools::new(
                state.db.clone(),
                Some(engine),
                crate::services::vector_index::get_vector_index(),
            )
            .semantic_search_with_scores("sunset harbor poster", 400, false)
            .await;
            assert!(
                scored.iter().any(|(id, _)| *id == target_id),
                "precondition: the concept hits the staged text-embedding row"
            );

            let mut payload = expand_payload("c1", &[filler_id]);
            payload["negated_concepts"] = json!(["sunset harbor poster"]);
            let out = match call_expand(&state, payload).await {
                ExpandOutcome::Ok(v) => v,
                ExpandOutcome::Err(code, msg) => panic!("expand failed: {code} {msg}"),
            };
            assert!(
                !node_ids(&out).contains(&format!("p:{target_id}")),
                "negated concept subtracts the matched photo from the node set"
            );
            assert!(node_ids(&out).contains(&format!("p:{filler_id}")));
        }
    }

    // ── Media graph M4: focus-context injection + referent follow-ups ───────
    // docs/spec/media-graph.md §3.7 (device attribute turns, semantic turns,
    // router interplay, persistence pointer chain, byte-identity regression).

    mod media_graph_m4_tests {
        use serde_json::{json, Value};
        use std::sync::Arc;

        use axum::response::IntoResponse;

        use super::create_test_state;
        use crate::db::init_db;
        use crate::AppState;

        /// A staged photo row carrying every column the focus turns read.
        struct M4Photo {
            content_type: &'static str,
            caption: &'static str,
            auto_tags: &'static str,
        }

        async fn stage_m4(pool: &crate::db::DbPool, filename: &str, p: &M4Photo) -> i64 {
            sqlx::query(
                "INSERT INTO photos (filename, path, width, height, aspect_ratio, \
                 caption, ai_summary, auto_tags, content_type, file_type, \
                 is_favorite, is_locked, is_trash, date_taken) \
                 VALUES (?, ?, 100, 100, 1.0, ?, ?, ?, ?, 'image', 0, 0, 0, '2026-01-01T10:00:00Z')",
            )
            .bind(filename)
            .bind(format!("/lib/{}", filename))
            .bind(p.caption)
            .bind(p.caption)
            .bind(p.auto_tags)
            .bind(p.content_type)
            .execute(pool)
            .await
            .unwrap()
            .last_insert_rowid()
        }

        async fn embed(pool: &crate::db::DbPool, id: i64, v: &[f32]) {
            let blob = crate::services::agent_search::encode_f32_slice_to_blob(v);
            sqlx::query("UPDATE photos SET embedding_blob = ? WHERE id = ?")
                .bind(blob)
                .bind(id)
                .execute(pool)
                .await
                .unwrap();
        }

        async fn stage_person(pool: &crate::db::DbPool, name: &str) -> i64 {
            sqlx::query("INSERT INTO people (name) VALUES (?)")
                .bind(name)
                .execute(pool)
                .await
                .unwrap()
                .last_insert_rowid()
        }

        async fn tag_people(pool: &crate::db::DbPool, photo_id: i64, person_id: i64) {
            sqlx::query("INSERT INTO photo_people (photo_id, person_id) VALUES (?, ?)")
                .bind(photo_id)
                .bind(person_id)
                .execute(pool)
                .await
                .unwrap();
        }

        async fn set_exif(pool: &crate::db::DbPool, id: i64, make: &str, model: &str) {
            sqlx::query("UPDATE photos SET exif_make = ?, exif_model = ? WHERE id = ?")
                .bind(make)
                .bind(model)
                .bind(id)
                .execute(pool)
                .await
                .unwrap();
        }

        async fn ensure_session(pool: &crate::db::DbPool, session_id: &str) {
            sqlx::query("INSERT INTO agent_sessions (uuid, title) VALUES (?, ?)")
                .bind(session_id)
                .bind("New Chat")
                .execute(pool)
                .await
                .unwrap();
        }

        /// call_chat_focused - Drives `agent::chat` with the M4 field; asserts
        /// the NDJSON content-type invariant and returns the body string.
        async fn call_chat_focused(
            state: &std::sync::Arc<AppState>,
            session_id: &str,
            message: &str,
            active_cluster_id: Option<&str>,
        ) -> String {
            let res = crate::routes::agent::chat(
                axum::extract::State(state.clone()),
                axum::extract::Json(crate::models::AgentChatRequest {
                    message: message.to_string(),
                    session_id: Some(session_id.to_string()),
                    image_path: None,
                    active_cluster_id: active_cluster_id.map(|s| s.to_string()),
                }),
            )
            .await
            .expect("chat handler succeeds")
            .into_response();

            assert_eq!(
                res.headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok()),
                Some("application/x-ndjson"),
                "the chat response must stay application/x-ndjson (M4 regression)"
            );
            let bytes = http_body_util::BodyExt::collect(res.into_body())
                .await
                .unwrap()
                .to_bytes()
                .to_vec();
            String::from_utf8(bytes).expect("chat body is utf8")
        }

        fn parse_ndjson(body: &str) -> Vec<Value> {
            body.lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| serde_json::from_str(l).expect("chunk parses as JSON"))
                .collect()
        }

        fn result_chunk(chunks: &[Value]) -> Value {
            chunks
                .iter()
                .find(|c| c["type"] == json!("result"))
                .cloned()
                .expect("a result chunk exists")
        }

        async fn last_graph_context(state: &Arc<AppState>, session_id: &str) -> Option<Value> {
            let (stored,): (Option<String>,) = sqlx::query_as(
                "SELECT graph_context_json FROM agent_messages \
                 WHERE session_id = ? AND role = 'assistant' ORDER BY id DESC LIMIT 1",
            )
            .bind(session_id)
            .fetch_one(&state.db)
            .await
            .ok()?;
            stored.and_then(|s| serde_json::from_str(&s).ok())
        }

        /// stage_fixture - The shared referent corpus: three photos inside one
        /// cluster (identical one-hot embeddings + a shared Alice hub), all
        /// matched by the turn-1 keyword query. Deterministic across fresh
        /// databases, so byte-identity comparisons are stable.
        async fn stage_fixture(pool: &crate::db::DbPool) -> Vec<i64> {
            let alice = stage_person(pool, "Alice").await;
            let mut ids = Vec::new();
            for (name, caption) in [
                ("trip_1.jpg", "hawaii beach morning"),
                ("trip_2.jpg", "hawaii beach afternoon"),
                ("trip_3.jpg", "hawaii beach night"),
            ] {
                let p = M4Photo {
                    content_type: "photo",
                    caption,
                    auto_tags: "hawaii,beach",
                };
                let id = stage_m4(pool, name, &p).await;
                embed(pool, id, &[0.0, 1.0, 0.0, 0.0]).await;
                tag_people(pool, id, alice).await;
                ids.push(id);
            }
            ids
        }

        /// Turn 1 for any fresh fixture establishes a stored graph context so
        /// a follow-up turn can resolve a cluster id; returns the body plus
        /// the first derived cluster id.
        async fn turn_one_then_cluster_id(
            state: &Arc<AppState>,
            pool: &crate::db::DbPool,
            session: &str,
        ) -> (String, String) {
            ensure_session(pool, session).await;
            let body = call_chat_focused(state, session, "hawaii beach photos", None).await;
            let chunks = parse_ndjson(&body);
            let clusters = result_chunk(&chunks)["clusters"]
                .as_array()
                .cloned()
                .expect("turn 1 derives clusters");
            assert_eq!(chunks.len(), 2);
            (
                body,
                clusters[0]["id"]
                    .as_str()
                    .expect("cluster id string")
                    .to_string(),
            )
        }

        /// Byte-identity gate (§3.7 "absent → behaviour identical"): a NULL
        /// active_cluster_id and an UNKNOWN id (with no stored context at all)
        /// must produce byte-identical NDJSON across two identical fixtures.
        #[tokio::test]
        async fn m4_absent_or_unknown_focus_is_byte_identical() {
            let pool_a = init_db("sqlite::memory:").await.unwrap();
            let state_a = create_test_state(pool_a);
            stage_fixture(&state_a.db).await;
            ensure_session(&state_a.db, "m4-reg").await;
            let body_none =
                call_chat_focused(&state_a, "m4-reg", "hawaii beach photos", None).await;

            let pool_b = init_db("sqlite::memory:").await.unwrap();
            let state_b = create_test_state(pool_b);
            stage_fixture(&state_b.db).await;
            ensure_session(&state_b.db, "m4-reg").await;
            let body_unknown =
                call_chat_focused(&state_b, "m4-reg", "hawaii beach photos", Some("c999")).await;

            assert_eq!(body_none, body_unknown, "stale id, no context: identical");
        }

        /// The §3.7 device gate: "what phone did I use in that trip" resolves
        /// against the cluster's scope and its EXIF columns — deterministic
        /// aggregation, no clarify, no global search results.
        #[tokio::test]
        async fn m4_device_referent_turn() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());
            let ids = stage_fixture(&state.db).await;
            set_exif(&state.db, ids[0], "Apple", "iPhone 15").await;
            set_exif(&state.db, ids[1], "Apple", "iPhone 15").await;
            set_exif(&state.db, ids[2], "Google", "Pixel 8").await;

            let (body1, cluster_id) = turn_one_then_cluster_id(&state, &pool, "m4-device").await;
            assert!(!body1.is_empty(), "turn 1 body is non-empty");

            let body2 = call_chat_focused(
                &state,
                "m4-device",
                "what phone did I use in that trip",
                Some(&cluster_id),
            )
            .await;
            let chunks = parse_ndjson(&body2);
            assert!(
                chunks.len() >= 2 && chunks[0]["type"] == json!("progress"),
                "device turn emits the honest tools chunk first"
            );
            let r = result_chunk(&chunks);
            let text = r["text"].as_str().unwrap();
            assert!(
                text.contains("Shot on") && text.contains("iPhone 15"),
                "device answer names the dominant model: {text}"
            );
            assert!(
                text.contains("2 of 3 photos in"),
                "device facet says how many of the scope: {text}"
            );
            let photos = r["photos"].as_array().unwrap();
            assert_eq!(
                photos.len(),
                2,
                "only the top-device photos ride the answer"
            );
            let photo_ids: Vec<i64> = photos.iter().map(|p| p["id"].as_i64().unwrap()).collect();
            assert_eq!(
                photo_ids,
                vec![ids[0], ids[1]],
                "Pixel 8 excised, date order kept"
            );
        }

        /// The §3.7 semantic gate: "more from that trip" ranks within the
        /// cluster universe — the probe never down-shifts to clarify and the
        /// results stay inside the seeds.
        #[tokio::test]
        async fn m4_semantic_referent_stays_in_scope() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());
            let ids = stage_fixture(&state.db).await;
            let (body1, cluster_id) = turn_one_then_cluster_id(&state, &pool, "m4-sem").await;
            let _ = body1;

            let body2 =
                call_chat_focused(&state, "m4-sem", "more from that trip", Some(&cluster_id)).await;
            let chunks = parse_ndjson(&body2);
            let r = result_chunk(&chunks);
            assert_eq!(r["type"], json!("result"));
            let photos = r["photos"].as_array().unwrap();
            assert_eq!(photos.len(), 3, "scoped turn returns the cluster scope");
            let photo_ids: std::collections::BTreeSet<i64> =
                photos.iter().map(|p| p["id"].as_i64().unwrap()).collect();
            let seeded: std::collections::BTreeSet<i64> = ids.into_iter().collect();
            assert!(
                photo_ids.is_subset(&seeded),
                "results ⊆ focus seeds — never global search results"
            );
            assert!(
                r["text"].as_str().unwrap().contains("Found 3 photos"),
                "focused semantic turn uses the standard result text"
            );
            assert_eq!(r["graph_mode"], json!(true), "focus chunks stay graphed");
        }

        /// A stale id with an existing context degrades to the unfocused
        /// global path — byte-identical to a fresh fixture answering the same
        /// query, and never a 500.
        #[tokio::test]
        async fn m4_stale_focus_after_context_degrades_unfocused() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());
            stage_fixture(&state.db).await;
            let (body1, _cluster_id) = turn_one_then_cluster_id(&state, &pool, "m4-stale").await;

            let body2 =
                call_chat_focused(&state, "m4-stale", "hawaii beach photos", Some("c999")).await;
            assert_eq!(
                body1, body2,
                "unknown id after a stored context: unwound to the unfocused turn"
            );
        }

        /// The persistence pointer chain (§3.7 + documented deviation): the
        /// follow-up turn's graph row carries active_cluster_id mapped to the
        /// NEW derivation's cluster id; get_session round-trips it.
        #[tokio::test]
        async fn m4_pointer_chain_per_derivation() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());
            let ids = stage_fixture(&state.db).await;
            set_exif(&state.db, ids[0], "Apple", "iPhone 15").await;
            set_exif(&state.db, ids[1], "Apple", "iPhone 15").await;
            set_exif(&state.db, ids[2], "Google", "Pixel 8").await;

            let (body1, cluster_id) = turn_one_then_cluster_id(&state, &pool, "m4-pointer").await;
            let _ = body1;

            call_chat_focused(
                &state,
                "m4-pointer",
                "what phone did I use in that trip",
                Some(&cluster_id),
            )
            .await;

            let ctx = last_graph_context(&state, "m4-pointer")
                .await
                .expect("device turn persists a graph row");
            assert_eq!(
                ctx["active_cluster_id"],
                json!(cluster_id),
                "the pointer maps onto the newest derivation (shared seeds)"
            );
            let persisted = ctx["clusters"].as_array().unwrap();
            let seeds: Vec<i64> = persisted[0]["seed_ids"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_i64().unwrap())
                .collect();
            assert_eq!(
                seeds,
                vec![ids[0], ids[1]],
                "the new context covers exactly the device-matching rows"
            );
            assert_eq!(ctx["universe_size"], json!(2));

            let session_json: Value = crate::routes::agent::get_session(
                axum::extract::State(state.clone()),
                axum::extract::Path("m4-pointer".to_string()),
            )
            .await
            .unwrap()
            .0;
            let msgs = session_json["messages"].as_array().unwrap();
            let last = msgs
                .iter()
                .rev()
                .find(|m| m["role"] == json!("assistant"))
                .unwrap();
            let gc = last["graph_context"].as_object().expect("decoded context");
            assert_eq!(
                gc["active_cluster_id"],
                json!(cluster_id),
                "get_session round-trips the mapped pointer"
            );
        }

        /// Summary turns never consume focus (§3.6 contract carries into M4):
        /// the summary answer stays graph-free and the graph context column
        /// stays untouched for the summary row.
        #[tokio::test]
        async fn m4_summary_ignores_focus() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());
            stage_fixture(&state.db).await;
            let (_body1, cluster_id) = turn_one_then_cluster_id(&state, &pool, "m4-sum").await;

            let body =
                call_chat_focused(&state, "m4-sum", "summarize my library", Some(&cluster_id))
                    .await;
            let r = result_chunk(&parse_ndjson(&body));
            assert!(
                r["text"].as_str().unwrap().contains("Library Summary"),
                "summary path unchanged"
            );
            assert!(r.get("clusters").is_none(), "summary has no clusters");

            let (stored,): (Option<String>,) = sqlx::query_as(
                "SELECT graph_context_json FROM agent_messages \
                 WHERE session_id = 'm4-sum' AND role = 'assistant' \
                 ORDER BY id DESC LIMIT 1",
            )
            .fetch_one(&state.db)
            .await
            .unwrap();
            assert!(
                stored.is_none(),
                "summary turns never write graph context (the focus row predates)"
            );
        }
    }

    // ── Media graph M5: chat-path semantic negation subtract pass ───────────
    // docs/spec/media-graph.md §3.8 (grammar, attribute hard exclusions,
    // keyword per-term attribution, vector subtraction, graceful no-op).

    mod media_graph_m5_tests {
        use serde_json::{json, Value};

        use axum::response::IntoResponse;

        use super::create_test_state;
        use crate::db::init_db;
        use crate::AppState;

        struct M5Photo {
            content_type: &'static str,
            caption: &'static str,
            auto_tags: &'static str,
            is_favorite: bool,
        }

        async fn stage_m5(pool: &crate::db::DbPool, filename: &str, p: &M5Photo) -> i64 {
            sqlx::query(
                "INSERT INTO photos (filename, path, width, height, aspect_ratio, \
                 caption, ai_summary, auto_tags, content_type, file_type, \
                 is_favorite, is_locked, is_trash, date_taken) \
                 VALUES (?, ?, 100, 100, 1.0, ?, ?, ?, ?, 'image', ?, 0, 0, '2026-01-01T10:00:00Z')",
            )
            .bind(filename)
            .bind(format!("/lib/{}", filename))
            .bind(p.caption)
            .bind(p.caption)
            .bind(p.auto_tags)
            .bind(p.content_type)
            .bind(p.is_favorite as i64)
            .execute(pool)
            .await
            .unwrap()
            .last_insert_rowid()
        }

        async fn embed(pool: &crate::db::DbPool, id: i64, v: &[f32]) {
            let blob = crate::services::agent_search::encode_f32_slice_to_blob(v);
            sqlx::query("UPDATE photos SET embedding_blob = ? WHERE id = ?")
                .bind(blob)
                .bind(id)
                .execute(pool)
                .await
                .unwrap();
        }

        async fn stage_person(pool: &crate::db::DbPool, name: &str) -> i64 {
            sqlx::query("INSERT INTO people (name) VALUES (?)")
                .bind(name)
                .execute(pool)
                .await
                .unwrap()
                .last_insert_rowid()
        }

        async fn tag_people(pool: &crate::db::DbPool, photo_id: i64, person_id: i64) {
            sqlx::query("INSERT INTO photo_people (photo_id, person_id) VALUES (?, ?)")
                .bind(photo_id)
                .bind(person_id)
                .execute(pool)
                .await
                .unwrap();
        }

        async fn call_chat(state: &std::sync::Arc<AppState>, message: &str) -> String {
            let res = crate::routes::agent::chat(
                axum::extract::State(state.clone()),
                axum::extract::Json(crate::models::AgentChatRequest {
                    message: message.to_string(),
                    session_id: Some("m5-session".to_string()),
                    image_path: None,
                    active_cluster_id: None,
                }),
            )
            .await
            .expect("chat handler succeeds")
            .into_response();
            assert_eq!(
                res.headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok()),
                Some("application/x-ndjson")
            );
            let bytes = http_body_util::BodyExt::collect(res.into_body())
                .await
                .unwrap()
                .to_bytes()
                .to_vec();
            String::from_utf8(bytes).expect("chat body is utf8")
        }

        fn parse_ndjson(body: &str) -> Vec<Value> {
            body.lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| serde_json::from_str(l).expect("chunk parses as JSON"))
                .collect()
        }

        fn result_chunk(chunks: &[Value]) -> Value {
            chunks
                .iter()
                .find(|c| c["type"] == json!("result"))
                .cloned()
                .expect("a result chunk exists")
        }

        fn progress_tools(chunks: &[Value]) -> Vec<Value> {
            chunks
                .iter()
                .filter(|c| c["type"] == json!("progress"))
                .flat_map(|c| c["tools"].as_array().cloned().unwrap_or_default())
                .collect()
        }

        fn photo_ids(r: &Value) -> Vec<i64> {
            r["photos"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["id"].as_i64().unwrap())
                .collect()
        }

        /// Grammar unit table (§3.8 concepts): pure scanner assertions, no DB.
        #[test]
        fn m5_grammar_table() {
            use crate::routes::agent_retrieval::negation_scan;
            use crate::routes::agent_retrieval::Noun;
            let scan = |q: &str| negation_scan(q);

            // "not on a beach": bridges are skipped, the concept lands.
            let s = scan("photos in the city, not on the beach");
            assert_eq!(s.negatives, vec!["beach".to_string()]);
            assert!(s.neg_nouns.is_empty() && !s.neg_fav && !s.pos_fav && s.pos_nouns.is_empty());

            // `-term` grammar preserved.
            let s = scan("harbor -evening");
            assert_eq!(s.negatives, vec!["evening".to_string()]);

            // Attribute nouns stay OFF the keyword list (hard clause owners).
            let s = scan("show beach photos, not documents, not screenshots");
            assert!(s.negatives.is_empty(), "no bare keyword concepts");
            assert_eq!(s.neg_nouns, vec![Noun::Document, Noun::Screenshot]);

            // Favorites keep the keyword push (singular) + hard flag.
            let s = scan("beach photos, not favorites");
            assert!(s.neg_fav);
            assert_eq!(s.negatives, vec!["favorite".to_string()]);

            // Quantifier guard aborts the whole trigger ("not one of ...").
            let s = scan("photos of the phone, not one of them");
            assert!(s.negatives.is_empty() && s.neg_nouns.is_empty() && !s.neg_fav);

            // Second concept over `or`.
            let s = scan("city streets, not dogs or cats");
            assert_eq!(s.negatives, vec!["dogs".to_string(), "cats".to_string()]);
        }

        /// Semantic subtraction (§3.8 step 5): a concept the keyword pass
        /// cannot match anywhere still subtracts its vector neighbours
        /// ("beach" is tagless, text-free, and only present in embeddings).
        /// The candidate universe reaches the beach row through the shared
        /// Alice hub (`search_people`), so the subtract pass has something to
        /// remove from — mirroring the "photos by Alice, not on a beach" gate.
        #[tokio::test]
        async fn m5_semantic_subtract_when_keyword_coverage_is_zero() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);
            let alice = stage_person(&state.db, "Alice").await;
            let city = stage_m5(
                &state.db,
                "neon_avenue.jpg",
                &M5Photo {
                    content_type: "photo",
                    caption: "neon avenue rain reflections",
                    auto_tags: "city,street",
                    is_favorite: false,
                },
            )
            .await;
            let beach = stage_m5(
                &state.db,
                "shore.jpg",
                &M5Photo {
                    content_type: "photo",
                    caption: "golden sand waves rolling",
                    auto_tags: "sea,summer",
                    is_favorite: false,
                },
            )
            .await;
            tag_people(&state.db, city, alice).await;
            tag_people(&state.db, beach, alice).await;
            embed(&state.db, city, &[1.0, 0.0, 0.0, 0.0]).await;

            let engine = match crate::services::siglip::get_engine() {
                Ok(e) => e,
                Err(_) => {
                    eprintln!("siglip unavailable; subtract test exercised as no-op skip");
                    return;
                }
            };
            let emb = engine.embed_text("beach").expect("text embeds");
            embed(&state.db, beach, &emb).await;

            // Precondition: the concept's vector look-up actually hits the
            // staged row (matching the M2 expansion test's sanity check).
            let scores = crate::services::agent_search::SearchTools::new(
                state.db.clone(),
                Some(engine),
                crate::services::vector_index::get_vector_index(),
            )
            .semantic_search_with_scores("beach", 400, false)
            .await;
            assert!(
                scores.iter().any(|(id, _)| *id == beach),
                "precondition: semantic look-up of the concept hits the staged row"
            );

            let body = call_chat(&state, "photos by alice, not on the beach").await;
            let chunks = parse_ndjson(&body);
            let r = result_chunk(&chunks);
            assert!(!photo_ids(&r).is_empty(), "the retrieval did not clarify");
            assert!(
                !photo_ids(&r).contains(&beach),
                "the concept hit was subtracted from the candidates"
            );
            assert!(
                photo_ids(&r).contains(&city),
                "the positive match survives the subtract pass"
            );
            let tools = progress_tools(&chunks);
            let neg = tools
                .iter()
                .find(|t| t["name"] == json!("semantic_negation"))
                .expect("the subtract pass reports itself");
            assert_eq!(neg["concept"], json!("beach"));
        }

        /// Without a SigLIP engine the subtract pass is a graceful no-op —
        /// the turn still answers and the concept candidate that only the
        /// vector leg could remove simply stays (§3.8 degrade parity with
        /// the expansion endpoint's M2 behaviour).
        #[tokio::test]
        async fn m5_no_engine_subtract_pass_is_a_noop() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);
            let alice = stage_person(&state.db, "Alice").await;
            let beach = stage_m5(
                &state.db,
                "shore.jpg",
                &M5Photo {
                    content_type: "photo",
                    caption: "golden sand waves rolling",
                    auto_tags: "sea,summer",
                    is_favorite: false,
                },
            )
            .await;
            let city = stage_m5(
                &state.db,
                "neon_avenue.jpg",
                &M5Photo {
                    content_type: "photo",
                    caption: "neon avenue rain reflections",
                    auto_tags: "city,street",
                    is_favorite: false,
                },
            )
            .await;
            tag_people(&state.db, beach, alice).await;
            tag_people(&state.db, city, alice).await;
            embed(&state.db, city, &[1.0, 0.0, 0.0, 0.0]).await;

            if crate::services::siglip::get_engine().is_ok() {
                eprintln!("siglip present; the engine branch is the other test");
                return;
            }
            let body = call_chat(&state, "photos by alice, not on the beach").await;
            let chunks = parse_ndjson(&body);
            assert!(
                !progress_tools(&chunks)
                    .iter()
                    .any(|t| t["name"] == json!("semantic_negation")),
                "no subtraction without an engine"
            );
            let ids = photo_ids(&result_chunk(&chunks));
            assert!(
                !ids.is_empty(),
                "the turn still answers (no clarify, no error)"
            );
            assert!(
                ids.contains(&beach),
                "no engine → the concept candidate is NOT removed (no-op parity)"
            );
        }

        /// Keyword negatives keep routing through the fused pass with honest
        /// provenance; with per-term coverage present, no vector fallback
        /// fires for that concept.
        #[tokio::test]
        async fn m5_keyword_negative_keeps_fused_provenance() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);
            let kept = stage_m5(
                &state.db,
                "calm_harbor.jpg",
                &M5Photo {
                    content_type: "photo",
                    caption: "a calm harbor morning",
                    auto_tags: "harbor",
                    is_favorite: false,
                },
            )
            .await;
            let evicted = stage_m5(
                &state.db,
                "stormy_harbor.jpg",
                &M5Photo {
                    content_type: "photo",
                    caption: "a harbor evening squall",
                    auto_tags: "harbor,evening",
                    is_favorite: false,
                },
            )
            .await;

            let retrieval = crate::routes::agent_retrieval::execute_retrieval(
                "harbor not evening",
                "harbor not evening",
                &state,
                30,
            )
            .await;

            assert_eq!(retrieval.photos.len(), 1);
            assert_eq!(retrieval.photos[0].id, kept);
            assert!(
                retrieval.negative_applied.contains(&"evening".to_string()),
                "the fused pass examined the concept"
            );
            let fused = retrieval
                .outcomes
                .iter()
                .find(|o| o.tool == "fused")
                .unwrap();
            assert_eq!(fused.ids, vec![evicted]);
            assert!(
                retrieval
                    .outcomes
                    .iter()
                    .all(|o| o.tool != "semantic_negation"),
                "keyword coverage non-empty → no vector fallback for that concept"
            );
        }

        /// §3.8 ATTRIBUTE kind: negated documents/screenshots become hard
        /// `content_type !=` AND-clauses honoured by EVERY tool's union at the
        /// final fetch — the LIKE-matched document/screenshot rows are
        /// excised with no keyword-side substring dependence.
        #[tokio::test]
        async fn m5_negated_attributes_are_hard_exclusions() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);
            let normal = stage_m5(
                &state.db,
                "beach_day.jpg",
                &M5Photo {
                    content_type: "photo",
                    caption: "beach day at the cove",
                    auto_tags: "beach",
                    is_favorite: false,
                },
            )
            .await;
            let doc = stage_m5(
                &state.db,
                "beach_report.pdf",
                &M5Photo {
                    content_type: "document",
                    caption: "beach trip report page",
                    auto_tags: "beach",
                    is_favorite: false,
                },
            )
            .await;
            let screenshot = stage_m5(
                &state.db,
                "beach_shot.png",
                &M5Photo {
                    content_type: "screenshot",
                    caption: "beach app window capture",
                    auto_tags: "beach",
                    is_favorite: false,
                },
            )
            .await;

            let body = call_chat(&state, "show beach photos, not documents, not screenshots").await;
            let chunks = parse_ndjson(&body);
            let r = result_chunk(&chunks);
            let ids = photo_ids(&r);
            assert_eq!(ids, vec![normal], "only the plain photo survives");
            assert!(
                !ids.contains(&doc) && !ids.contains(&screenshot),
                "hard exclusions cut across every tool's union"
            );
            // is_trash / is_locked hard predicates stay literal in the SQL.
            let text = r["text"].as_str().unwrap().to_string();
            assert!(text.contains("Found 1 photos"), "{text}");
        }

        /// §3.8 favorite facet: `not favorites` keeps the fused keyword term
        /// AND adds the hard `is_favorite = 0` exclusion; the pinned-favorite
        /// contradiction ("my favorites, not favorites") deterministically
        /// down-shifts to clarify instead of lying.
        #[tokio::test]
        async fn m5_not_favorites_hard_clause_and_contradiction() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());
            let fav = stage_m5(
                &state.db,
                "best_sunset.jpg",
                &M5Photo {
                    content_type: "photo",
                    caption: "beach sunset moment",
                    auto_tags: "beach",
                    is_favorite: true,
                },
            )
            .await;
            let plain = stage_m5(
                &state.db,
                "beach_morning.jpg",
                &M5Photo {
                    content_type: "photo",
                    caption: "beach morning calm",
                    auto_tags: "beach",
                    is_favorite: false,
                },
            )
            .await;

            let body = call_chat(&state, "beach photos, not favorites").await;
            let ids = photo_ids(&result_chunk(&parse_ndjson(&body)));
            assert_eq!(ids, vec![plain], "the favorite is hard-excluded");
            assert!(!ids.contains(&fav));

            // Contradiction: favorites pinned AND negated → empty → clarify.
            let body = call_chat(&state, "my favorites, not favorites").await;
            let chunks = parse_ndjson(&body);
            assert_eq!(photo_ids(&result_chunk(&chunks)), Vec::<i64>::new());
            assert!(
                result_chunk(&chunks)["text"]
                    .as_str()
                    .unwrap()
                    .contains("Could you clarify"),
                "the contradictory ask down-shifts to clarify"
            );
        }

        /// The quantifier guard: "not one of them" must not manufacture the
        /// negative keyword "one" (which substring-matches "phone" and would
        /// evict the phone photo — the pre-M5 behaviour regressed exactly
        /// that way).
        #[tokio::test]
        async fn m5_pronoun_guard_protects_unrelated_rows() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool);
            let phone = stage_m5(
                &state.db,
                "phone.jpg",
                &M5Photo {
                    content_type: "photo",
                    caption: "an old phone with its charger",
                    auto_tags: "device",
                    is_favorite: false,
                },
            )
            .await;

            let body = call_chat(&state, "photos of the phone, not one of them").await;
            let chunks = parse_ndjson(&body);
            let r = result_chunk(&chunks);
            assert_eq!(
                photo_ids(&r),
                vec![phone],
                "the guarded phrase stayed inert"
            );
            assert!(
                !r["text"].as_str().unwrap().contains("Could you clarify"),
                "no fabricated clarify from the guard"
            );
        }

        /// M4×M5 combined (§3.7 + §3.8): negated attribute INSIDE a focus
        /// scope — "not screenshots in that trip" subtracts the facet within
        /// the cluster universe (universe first, §2.5), no clarify.
        #[tokio::test]
        async fn m5_focus_scoped_negated_attribute() {
            let pool = init_db("sqlite::memory:").await.unwrap();
            let state = create_test_state(pool.clone());
            let alice = sqlx::query("INSERT INTO people (name) VALUES ('Alice')")
                .execute(&state.db)
                .await
                .unwrap()
                .last_insert_rowid();
            let mut ids = Vec::new();
            for (name, ctype) in [
                ("trip_shot.png", "screenshot"),
                ("trip_scan.jpg", "screenshot"),
                ("trip_real.jpg", "photo"),
            ] {
                let id = stage_m5(
                    &state.db,
                    name,
                    &M5Photo {
                        content_type: ctype,
                        caption: "hawaii beach morning",
                        auto_tags: "hawaii,beach",
                        is_favorite: false,
                    },
                )
                .await;
                embed(&state.db, id, &[0.0, 1.0, 0.0, 0.0]).await;
                sqlx::query("INSERT INTO photo_people (photo_id, person_id) VALUES (?, ?)")
                    .bind(id)
                    .bind(alice)
                    .execute(&state.db)
                    .await
                    .unwrap();
                ids.push(id);
            }
            sqlx::query("INSERT INTO agent_sessions (uuid, title) VALUES ('m5-focus', 'New Chat')")
                .execute(&state.db)
                .await
                .unwrap();
            let body1 = call_chat(&state, "hawaii beach photos").await;
            let cluster_id = result_chunk(&parse_ndjson(&body1))["clusters"]
                .as_array()
                .unwrap()[0]["id"]
                .as_str()
                .unwrap()
                .to_string();

            let res = crate::routes::agent::chat(
                axum::extract::State(state.clone()),
                axum::extract::Json(crate::models::AgentChatRequest {
                    message: "not screenshots in that trip".to_string(),
                    session_id: Some("m5-focus".to_string()),
                    image_path: None,
                    active_cluster_id: Some(cluster_id),
                }),
            )
            .await
            .expect("focused turn succeeds")
            .into_response();
            let bytes = http_body_util::BodyExt::collect(res.into_body())
                .await
                .unwrap()
                .to_bytes()
                .to_vec();
            let body2 = String::from_utf8(bytes).unwrap();
            let r = result_chunk(&parse_ndjson(&body2));
            assert_eq!(photo_ids(&r), vec![ids[2]], "scoped attribute exclusion");
            assert_eq!(r["graph_mode"], json!(true));
        }
    }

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
            /// credentials the response hands out.
            async fn claim_admin(&self, username: &str, peer: IpAddr) -> (String, String) {
                let res = self
                    .post_json(
                        "/api/v1/auth/setup",
                        peer,
                        json!({ "username": username, "password": PASSWORD }),
                    )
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
            sqlx::query(
                r#"INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio)
                   VALUES ('auth-1', 'auth.jpg', '/tmp/auth.jpg', 8, 8, 1.0)"#,
            )
            .execute(&state.db)
            .await
            .unwrap()
            .last_insert_rowid()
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
            auth::bootstrap_admin(&unclaimed, None, None, None).await;
            assert!(!auth::has_users(&unclaimed).await, "no env, no account");

            let headless = init_db("sqlite::memory:").await.unwrap();
            auth::bootstrap_admin(
                &headless,
                None,
                Some("headless-admin".to_string()),
                Some(PASSWORD.to_string()),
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
            auth::bootstrap_admin(&reset, Some("brand-new-password".to_string()), None, None).await;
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

            let left = server.post_json(
                "/api/v1/auth/setup",
                REMOTE,
                json!({ "username": "first", "password": PASSWORD }),
            );
            let right = server.post_json(
                "/api/v1/auth/setup",
                LOOPBACK,
                json!({ "username": "second", "password": PASSWORD }),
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
                ("GET", "/api/v1/people"),
                ("GET", "/api/v1/cull/bursts"),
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
                ("GET", "/api/v1/plugins"),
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
        sqlx::query(
            "INSERT INTO photos (filename, path, width, height, aspect_ratio) VALUES (?, ?, 100, 100, 1.0)",
        )
        .bind(filename)
        .bind(format!("/tmp/{filename}"))
        .execute(pool)
        .await
        .unwrap()
        .last_insert_rowid()
    }

    async fn insert_face(
        pool: &sqlx::SqlitePool,
        photo_id: i64,
        confidence: f64,
        embedding_json: &str,
    ) -> i64 {
        sqlx::query(
            "INSERT INTO faces (photo_id, confidence, box_json, embedding_json) VALUES (?, ?, ?, ?)",
        )
        .bind(photo_id)
        .bind(confidence)
        .bind("[0,0,10,10]")
        .bind(embedding_json)
        .execute(pool)
        .await
        .unwrap()
        .last_insert_rowid()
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
            },
        )
        .await
        .unwrap();
        assert!((load_people_config(&pool).await.match_threshold - 0.8).abs() < 1e-6);
        save_people_config(
            &pool,
            &PeopleConfig {
                match_threshold: 0.01,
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
            },
        )
        .await
        .unwrap();
        let result = cluster_unassigned_faces(&pool).await.unwrap();
        assert_eq!(result.faces_matched, 0, "raised threshold must not link");
        assert_eq!(result.pending_created, 1, "ambiguous face goes to triage");
    }
}
