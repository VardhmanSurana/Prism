---
type: object
cluster: ai
universe: live
status: verified
entity: `GPU_MODE`; `services/hardware.rs`; `LlmServer::new gpu_mode`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/hardware.rs, backend_rust/src/services/llm_server.rs, backend_rust/src/routes/system.rs, backend_rust/src/main.rs, README.md]
---

# GPU Mode

Product inference mode; `GPU_MODE`,`gpu_mode`. `auto`,`cpu`,`cuda`,`rocm`,`sycl`,`vulkan`,`metal`. **not hardware detection struct.** `services/hardware`,`routes/system`. `LlmServer`. 

## Why this shape

ONNX/llm acceleration; `GPU_MODE`,`hardware`,`gpu`,`system hardware`. README table. `services/hardware`. `routes/system`. Not claim provider success. 

## Shape

- `GPU_MODE` default `auto`,`gpu_mode`,`services/hardware`,`routes/system`,`LlmServer`,`ort`. 

## Connected to

- **owns:** nothing.
- **owned-by:** config,`hardware`,`llm_server`.
- **joins:** `onnx-model`,`llm-server`,`hardware`,`capability`,`prism-server`.
- **looks-like-but-is-not:** `TAURI_*`,`WEBKIT_*`,`render`,`GPU` vs `GPU_MODE`.

## If you change this

- **Hits:** `hardware`,`llm_server`,`ort`,`routes/system`,`AppState`,`prism-server`,`frontend`. 
- **Does not hit:** `photos`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `hardware`,`llm_server`,`routes/system`,`AppState` |
| `prism-server` | `GPU_MODE`,`docker-compose.gpu.yml` |

## See

- Source: `backend_rust/src/services/hardware.rs`, `backend_rust/src/services/llm_server.rs`, `prism-server/docker-compose.gpu.yml`.
