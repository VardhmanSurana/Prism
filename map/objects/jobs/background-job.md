---
type: object
cluster: jobs
universe: live
status: verified
entity: backend_rust/src/db.rs (`background_jobs` final); `background_jobs_v2` transient; `services/worker.rs`; `routes/jobs.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:188, backend_rust/src/db.rs:786, backend_rust/src/db.rs:812, backend_rust/src/db.rs:827, backend_rust/src/db.rs:832, backend_rust/src/routes/jobs.rs, backend_rust/src/services/worker.rs, backend_rust/src/models.rs]
---

# Background Job

Product job; no `BackgroundJob` struct; **final table `background_jobs`.** `background_jobs_v2` **transient** created→migrated→dropped→`ALTER ... RENAME TO background_jobs`. v1 `background_jobs` dropped. `routes/jobs`,`worker`. 

## Why this shape

Async work queue; `photo_id`,`job_type`,`status`,`priority`,`current_stage`,`stage_progress`,`progress`,`items`,`metadata`,`attempt`,`last_error`,`timestamps`. `background_jobs`. `JobScheduler`,`WorkerState`,`spawn_worker_loop`. `routes/jobs`. 

## Shape

- `background_jobs` `db.rs`: `id`,`photo_id?`,`job_type`,`title?`,`status`,`priority`,`current_stage?`,`stage_progress?`,`progress_pct`,`total_items`,`processed_items`,`metadata_json?`,`attempt_count`,`last_error?`,`created_at`,`updated_at`,FK cascade,`idx_status`,`idx_photo`. 
- `db.rs:786` `CREATE background_jobs_v2`,`:812` `INSERT...SELECT`,`:827` `DROP TABLE background_jobs`,`:829` `ALTER TABLE background_jobs_v2 RENAME TO background_jobs`,`:832` `idx`. **final `background_jobs`.** `routes/jobs`,`worker`,`scheduler`. `CURRENT_SCHEMA_VERSION`. **no `background_jobs_v1` final.** 

## Connected to

- **owns:** `background_jobs`.
- **owned-by:** `worker`,`scheduler`,`routes/jobs`,`Photo`.
- **joins:** `Photo`,`analyzer`,`worker`,`scheduler`,`telemetry`,`events`,`import`,`face`,`nle`.
- **looks-like-but-is-not:** `background_jobs_v2` transient,`background-job-v1` historical,`telemetry_events`,`events`,`pending_faces`.

## If you change this

- **Hits:** `background_jobs`,`routes/jobs`,`worker`,`scheduler`,`analyzer`,`import`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `telemetry_events`,`events`,`pending_faces`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`routes/jobs`,`worker`,`scheduler`,`Photo` |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/routes/jobs.rs`, `backend_rust/src/services/worker.rs`.
