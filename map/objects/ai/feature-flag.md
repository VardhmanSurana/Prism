---
type: object
cluster: ai
universe: live
status: verified
entity: `routes/capabilities.rs` `is_feature_enabled`,`CapabilityItem`,`feature_{feature}_enabled`,`/capabilities/:feature/toggle`; `settings`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/routes/capabilities.rs, backend_rust/src/db.rs, backend_rust/src/routes/capabilities.rs:23, backend_rust/src/routes/capabilities.rs:36, docs/ARCHITECTURE.md]
---

# Feature Flag

Product capability flag; `feature_{feature}_enabled`,`is_feature_enabled`,`CapabilityItem`,`TogglePayload`. `/capabilities/:feature/toggle`,`/unload`,`unload-all`. `settings`. **no global `ai_enabled`; docs "AI off by default" vs code conflict.** 

## Why this shape

Per-feature `settings.key=feature_<feature>_enabled` value `true`/`1`, **code `None=>true`**. `CapabilityItem state ready|model_not_installed|disabled`,`enabled`,`installed`,`resident_ram`,`model_id`,`download_size`,`description`. `toggle`. **model not installed** separate. `docs/ARCHITECTURE` says AI off by default; **not verified global; code `is_feature_enabled` defaults true.** Source wins; `model_not_installed`,`disabled`. 

## Shape

- `is_feature_enabled`,`feature_<feature>_enabled`,`settings`,`CapabilityItem`,`TogglePayload`,`routes/capabilities`,`unload`,`toggle`,`model_not_installed`,`enabled`. `CapabilityItem` name `feature_*`. `no global flag`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `routes/capabilities`,`settings`.
- **joins:** `capability`,`onnx-model`,`model_not_installed`,`settings`,`frontend`.
- **looks-like-but-is-not:** `is_feature_enabled` default true vs `model_not_installed`,`docs off by default`,`GPU_MODE`,`feature flag` global. 

## If you change this

- **Hits:** `routes/capabilities`,`settings`,`CapabilityItem`,`frontend`,`model`,`enabled`. 
- **Does not hit:** `auth`,`vault`,`photos`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/capabilities`,`settings`,`model` |
| `frontend` | `capabilities`,`components/capabilities` |

## See

- Source: `backend_rust/src/routes/capabilities.rs`, `backend_rust/src/db.rs`, `docs/ARCHITECTURE.md`.
