---
type: object
cluster: settings
universe: live
status: verified
entity: backend_rust/src/routes/capabilities.rs `CapabilityItem`,`routes/capabilities`; `frontend/components/capabilities`; `capabilitiesStore`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/routes/capabilities.rs, frontend/components/capabilities, frontend/store/capabilitiesStore.ts, backend_rust/src/db.rs, backend_rust/src/services/model_manager.rs]
---

# Capability

Product capability; `CapabilityItem`,`routes/capabilities`,`capabilitiesStore`. `state`,`enabled`,`installed`,`resident_ram`,`model_id`,`download_size`,`description`. `/capabilities`,`/toggle`,`/unload`. **not `feature flag` only; not `setting` only.** 

## Why this shape

3-state lifecycle `ready|model_not_installed|disabled`,`enabled`,`installed`,`resident`,`model`; `feature_*`,`toggle`,`unload`,`unload-all`. `get_capabilities`. 

## Shape

- `CapabilityItem`,`TogglePayload`,`routes/capabilities`,`get_capabilities`,`toggle_capability`,`unload_capability`,`unload_all_capabilities`,`frontend capabilitiesStore`,`feature_*`,`settings`,`model_manager`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `routes/capabilities`,`frontend`.
- **joins:** `setting`,`feature-flag`,`onnx-model`,`model_not_installed`,`frontend`,`unload`.
- **looks-like-but-is-not:** `feature-flag`,`setting`,`onnx-model`,`model-pack`,`enabled` vs `installed`.

## If you change this

- **Hits:** `routes/capabilities`,`settings`,`model`,`frontend`,`capabilitiesStore`,`feature_*`. 
- **Does not hit:** `auth`,`vault`,`photos`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/capabilities`,`settings`,`model_manager` |
| `frontend` | `capabilitiesStore`,`components/capabilities` |

## See

- Source: `backend_rust/src/routes/capabilities.rs`, `frontend/store/capabilitiesStore.ts`.
