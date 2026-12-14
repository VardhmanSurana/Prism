---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/jobs/background-job.md, ../objects/jobs/worker.md, ../objects/jobs/scheduler.md, ../objects/jobs/telemetry-event.md, ../objects/ai/analyzer.md, ../objects/media/photo.md, ../objects/ai/onnx-model.md]
produces: [../objects/jobs/background-job.md, ../objects/jobs/telemetry-event.md, ../objects/search/photos-fts.md, ../objects/search/vector-index.md, ../objects/people/face.md, ../objects/people/pending-face.md, ../objects/media/video.md, ../objects/editing/video-proxy.md]
---

# run-job

Movement: enqueue `background_jobs` → `JobScheduler`/`worker` → analyzers → update outputs → status. **final `background_jobs`,not `_v2`,not `telemetry_events`.** `routes/jobs`,`worker`,`scheduler`. 

## Input → Movement → Output

**Input** `background_jobs`,`job_type`,`photo`,`stages`,`analyzers`,`metadata`. **Movement** `spawn_worker_loop`,`WorkerState`,`JobScheduler`,`AnalyzerRegistry`,`plan`,`wants`,`names`,`pause/resume`,`counter`,`snapshot`,`status`,`progress`,`attempt`,`last_error`. **Output** updated `background_jobs`, derived `photos_fts`,`embeddings`,`faces`,`proxies`,`telemetry`,`events`. 

## Why this shape

Async; `background_jobs` final; `worker`,`scheduler`; `attempt_count`,`last_error`,`current_stage`,`stage_progress`,`progress`,`total`,`processed`. not claim scheduling policy. 

## Steps

1. `db.rs` `background_jobs`, transient `_v2` renamed. 
2. `worker`,`scheduler`,`spawn_worker_loop`,`JobScheduler`,`WorkerState`,`AnalyzerRegistry`,`routes/jobs`. 
3. `analyzers`,`onnx`,`Photo`. 
4. `processes/index`,`processes/scan-faces`,`processes/thumbnail`,`processes/edit`. `telemetry`. 

## If you change this

- **Hits:** `background_jobs`,`worker`,`scheduler`,`AnalyzerRegistry`,`routes/jobs`,`telemetry`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `background_jobs_v2` no,`events` no,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`routes/jobs`,`worker`,`scheduler`,`analyzers` |

## See

- Objects `../objects/jobs/`,`../objects/ai/analyzer.md`. Source `backend_rust/src/services/worker.rs`,`backend_rust/src/services/scheduler.rs`,`backend_rust/src/db.rs`,`backend_rust/src/routes/jobs.rs`.
