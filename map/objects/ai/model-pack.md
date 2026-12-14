---
type: object
cluster: ai
universe: live
status: verified
entity: backend_rust/src/services/packs.rs `PackManager`; `routes/packs.rs`; `backend_rust/packs`; `backend_rust/models/packs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/packs.rs, backend_rust/src/routes/packs.rs, backend_rust/src/main.rs, backend_rust/src/services/packs.rs, backend_rust/src/routes/mod.rs]
---

# Model Pack

Product model pack; `PackManager`,`Pack`,`packs`. **not `onnx-model`,`plugin`.** `routes/packs`. 

## Why this shape

Bundle models/assets; `PackManager`; `packs/`; `models/packs`. `routes/packs`. `AppState.pack_manager`. 

## Shape

- `PackManager`,`routes/packs`,`AppState.pack_manager`,`packs`,`models/packs` no `plugins` separate. `packs`. Not claim pack schema. 

## Connected to

- **owns:** nothing separate.
- **owned-by:** `services/packs`,`AppState`.
- **joins:** `onnx-model`,`analyzer`,`model-manager`,`routes/packs`.
- **looks-like-but-is-not:** `onnx-model`,`plugin`,`frontend/components/plugins`,`packs` dir vs `models/packs`.

## If you change this

- **Hits:** `PackManager`,`routes/packs`,`packs`,`models`,`AppState`,`frontend`. 
- **Does not hit:** `plugin`,`auth`,`vault`,`photos`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/packs`,`routes/packs`,`AppState`,`packs/` |

## See

- Source: `backend_rust/src/services/packs.rs`, `backend_rust/src/routes/packs.rs`.
