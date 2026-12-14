---
type: object
cluster: ai
universe: live
status: verified
entity: `ort` ONNX Runtime; `backend_rust/models/*` (gitignored, downloaded); `services/model_manager.rs` `ModelManager`,`ModelDefinition`; `services/onnx_helper.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/Cargo.toml, backend_rust/src/services/model_manager.rs, backend_rust/src/services/onnx_helper.rs, backend_rust/src/services/editor_models.rs, backend_rust/src/services/model_cache.rs, .gitignore, docs/SETUP.md]
---

# ONNX Model

Product model; no `OnnxModel` struct. **in-process ONNX `ort`** `ort=2.0.0-rc.15`. **models not in repo**, download `backend_rust/models/*`,`MODELS_DIR`,gitignored. `ModelManager`,`ModelDefinition`. `GPU_MODE`. 

## Why this shape

Local AI; `models/`; `ModelManager::check_model_on_disk`,`register_dynamic`,`models_dir`,`new_with_db`,`GPU_MODE`; `onnx_helper`,`model_cache`,`editor_models`. `CapabilityItem model_not_installed`. Not claim model list. `docs/SETUP` download not verified URLs. 

## Shape

- `ort`,`ndarray`,`tokenizers`,`face_id`,`Cargo`. `ModelManager`,`ModelDefinition`. `models_dir`,`MODELS_DIR`,`backend_rust/models/*`. `GPU_MODE`. `services/onnx_helper`,`model_cache`,`editor_models`,`model_manager`,`llm_server`,`ml_client`. `hardware`. 

## Connected to

- **owns:** nothing in repo; `models/` artifacts.
- **owned-by:** `model-manager`,`services`.
- **joins:** `model-pack`,`analyzer`,`llm-server`,`ml-client`,`feature-flag`,`capability`,`GPU_MODE`,`vector-index`(separate model?) `prism_hnsw` separate.
- **looks-like-but-is-not:** `models` pkg root vs `backend_rust/models`,`prism_hnsw`,`prism.db`,`pack`,`llm-server`,`photos_fts`.

## If you change this

- **Hits:** `model_manager`,`models`,`onnx`,`GPU_MODE`,`capabilities`,`photos_ai`,`face`,`ocr`,`siglip`,`inpaint`,`frontend`,`prism-server`. **not commit `models/`.** 
- **Does not hit:** `prism_hnsw`,`photos_fts`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | ONNX `ort`,`model_manager`,`models/`,`services/*` |
| `prism-server` | `MODELS_DIR` `/data/models` |

## See

- Source: `backend_rust/Cargo.toml`, `backend_rust/src/services/model_manager.rs`, `backend_rust/src/services/onnx_helper.rs`, `.gitignore`.
