---
type: object
cluster: ai
universe: live
status: verified
entity: backend_rust/src/services/llm_server.rs `LlmServer`,`LlmMode`; `services/llm_client.rs` `LlmClient`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/llm_server.rs, backend_rust/src/services/llm_client.rs, backend_rust/src/main.rs, backend_rust/src/services/ml_client.rs]
---

# LLM Server

Product local LLM server; `LlmServer`,`LlmMode`,`LlmClient`,`MlClient`. **local; no cloud.** `LlmServer::new`,`base_url`,`stop`,`port`. `AppState.llm`. `ml_client`. 

## Why this shape

Local model server; `GPU_MODE`,`models_dir`,`LlmMode`,`base_url`,`stop`,`port`. `LlmClient`. `MlClient`. `services/llm_server`,`llm_client`,`ml_client`. 

## Shape

- `LlmServer`,`LlmMode`,`LlmClient`,`MlClient`,`LlmServer::new(models_dir,gpu_mode)`,`port`,`base_url`,`stop`,`get_vision_caption`,`MlClient::new(llm)`. `AppState.ml_client`. `llm_server`,`llm_client`,`ml_client`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `services`,`AppState`.
- **joins:** `onnx-model`,`ml-client`,`caption`,`vision`,`GPU_MODE`,`models/`,`feature-flag`.
- **looks-like-but-is-not:** `llm_client`,`ml_client`,`prism-server`,`external LLM`,`cloud`,`local-server`.

## If you change this

- **Hits:** `llm_server`,`llm_client`,`ml_client`,`caption`,`vision`,`AppState`,`frontend`,`prism-server`. 
- **Does not hit:** `photos_fts`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/llm_server`,`llm_client`,`ml_client`,`AppState` |

## See

- Source: `backend_rust/src/services/llm_server.rs`, `backend_rust/src/services/llm_client.rs`, `backend_rust/src/services/ml_client.rs`.
