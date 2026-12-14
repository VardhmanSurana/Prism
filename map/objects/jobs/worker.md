---
type: object
cluster: jobs
universe: live
status: verified
entity: backend_rust/src/services/worker.rs `WorkerState`,`spawn_worker_loop`,`AnalyzerRegistry`; `AppState.worker`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/worker.rs, backend_rust/src/main.rs, backend_rust/src/services/scheduler.rs]
---

# Worker

Product worker; `WorkerState`,`spawn_worker_loop`,`AnalyzerRegistry`,`JobScheduler`,`AppState.worker`,`AppState.scheduler`,`AppState.registry`. 

## Why this shape

Background processing; pause/resume stages,counters,status; `AnalyzerRegistry`; `JobScheduler`; `background_jobs`. **`JobScheduler` `worker.rs`, separate `services/scheduler.rs`.** 

## Shape

- `WorkerState`,`spawn_worker_loop`,`AnalyzerRegistry`,`JobScheduler`,`WorkerStatusSnapshot`,`pause_stage`,`resume_stage`,`is_stage_paused`,`get_paused_stages`,`increment_counter`,`get_counter`,`reset`,`status_snapshot`,`status_snapshot_with_scheduler`,`get_system_state`,`check_system`,`get_pause_reason`,`plan`,`wants`,`names`. `AppState`. `scheduler`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `AppState`,`services/worker`.
- **joins:** `background-job`,`scheduler`,`analyzer`,`Photo`,`onnx`.
- **looks-like-but-is-not:** `scheduler`,`analyzer`,`background_jobs`.

## If you change this

- **Hits:** `worker`,`scheduler`,`background_jobs`,`analyzer`,`routes/jobs`,`frontend`,`AppState`. 
- **Does not hit:** `auth`,`vault`,`photos_fts`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/worker`,`AppState`,`routes/jobs` |

## See

- Source: `backend_rust/src/services/worker.rs`, `backend_rust/src/main.rs`.
