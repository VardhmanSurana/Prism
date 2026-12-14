---
type: object
cluster: settings
universe: live
status: verified
entity: backend_rust/src/db.rs (`settings`); `routes/settings.rs`; `services/app_config.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:264, backend_rust/src/routes/settings.rs, backend_rust/src/services/app_config.rs, backend_rust/src/routes/capabilities.rs, backend_rust/src/services/watcher.rs]
---

# Setting

Product setting; table `settings`; no `Setting` struct. `key`,`value`. `routes/settings`,`app_config`. **not `Capability`,not `secret`,not `env`.** `feature_*`,`watched_folders`,`excluded_folders`,`sync_enabled`. 

## Why this shape

Key-value config persisted SQLite; `get/save` advanced/general/map/folders/sync/telemetry/onboarding; `feature_<feature>_enabled`; `watched_folders`; `excluded_folders`; `sync_enabled`; `services/secrets` sealed values in `settings`. `reset_library`,`clear_cache`,`vacuum_db`,`purge_folder`. `SSE`. 

## Shape

- `settings` `key TEXT PRIMARY KEY`,`value TEXT NOT NULL`. `routes/settings`,`app_config`. `feature_{feature}_enabled`,`watched_folders`,`excluded_folders`,`sync_enabled`,`trust_loopback`,`sealed:`. `Capability`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** `settings`.
- **owned-by:** `routes/settings`,`app_config`,`services`.
- **joins:** `capability`,`feature-flag`,`secret`,`watched-folder`,`loopback`,`library`,`sync`,`telemetry`,`map-style`,`frontend`.
- **looks-like-but-is-not:** `env`,`secret` plaintext,`Capability`,`external_locations`,`PRISM_ADMIN`,`DATABASE_URL`,`UPLOAD_DIR`.

## If you change this

- **Hits:** `settings`,`routes/settings`,`app_config`,`capabilities`,`watcher`,`secrets`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `Photo`,`auth` users,`vault-key`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`routes/settings`,`app_config`,`secrets`,`capabilities`,`watcher` |
| `frontend` | settings UI |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/routes/settings.rs`, `backend_rust/src/services/app_config.rs`.
