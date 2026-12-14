---
type: object
cluster: ai
universe: live
status: verified
entity: backend_rust/src/services/analyzers; `AnalyzerRegistry`,`worker`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/analyzers/mod.rs, backend_rust/src/services/analyzers/face.rs, backend_rust/src/services/analyzers/siglip.rs, backend_rust/src/services/analyzers/ocr_bbox.rs, backend_rust/src/services/analyzers/vision.rs, backend_rust/src/services/worker.rs, backend_rust/src/main.rs]
---

# Analyzer

Product analyzer; no `Analyzer` struct in `models.rs`. `services/analyzers`,`AnalyzerRegistry`. `worker`. `analyzers` `face`,`florence2_analyzer`,`ocr_bbox`,`siglip`,`vision`. 

## Why this shape

Background analysis stages; `AnalyzerRegistry`,`wants`,`plan`,`names`,`stages`,`background_jobs`. `AppState.registry`. `photos_ai`. 

## Shape

- `services/analyzers`,`AnalyzerRegistry`,`worker`,`JobScheduler`,`WorkerState`,`spawn_worker_loop`,`AppState.registry`. `background_jobs`. Not claim each analyzer. 

## Connected to

- **owns:** nothing.
- **owned-by:** `AnalyzerRegistry`,`worker`,`AppState`.
- **joins:** `onnx-model`,`background-job`,`scheduler`,`worker`,`photos_ai`,`face`,`ocr`,`siglip`,`florence2`,`vision`.
- **looks-like-but-is-not:** `model`,`background_jobs`,`routes/photos_ai`,`feature-flag`.

## If you change this

- **Hits:** `AnalyzerRegistry`,`worker`,`background_jobs`,`photos_ai`,`onnx`,`frontend`,`routes`. 
- **Does not hit:** `auth`,`vault`,`photos_fts`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/analyzers`,`worker`,`routes/photos_ai`,`AppState` |

## See

- Source: `backend_rust/src/services/analyzers/`, `backend_rust/src/services/worker.rs`.
