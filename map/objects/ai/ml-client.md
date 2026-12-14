---
type: object
cluster: ai
universe: live
status: verified
entity: backend_rust/src/services/ml_client.rs `MlClient`; `AppState.ml_client`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/ml_client.rs, backend_rust/src/services/llm_server.rs, backend_rust/src/main.rs, backend_rust/src/services/llm_client.rs]
---

# ML Client

Product `MlClient`; no separate table. `services/ml_client`. `get_vision_caption`. `AppState.ml_client`. 

## Why this shape

Wrapper over `LlmClient`/`LlmServer`; `MlClient::new(llm)`,`get_vision_caption`. **not `LlmClient`,`LlmServer`.** 

## Shape

- `MlClient`,`VisionResponse`,`MlClient::new`,`get_vision_caption`,`AppState.ml_client`,`services/ml_client`,`llm_server`,`llm_client`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `services`,`AppState`.
- **joins:** `llm-server`,`llm_client`,`vision`,`caption`,`onnx`.
- **looks-like-but-is-not:** `llm_client`,`llm_server`,`ort`,`cloud`.

## If you change this

- **Hits:** `ml_client`,`llm_server`,`llm_client`,`AppState`,`caption`,`vision`,`frontend`. 
- **Does not hit:** `photos`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/ml_client`,`AppState`,`routes` |

## See

- Source: `backend_rust/src/services/ml_client.rs`, `backend_rust/src/services/llm_server.rs`.
