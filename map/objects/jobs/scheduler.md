---
type: object
cluster: jobs
universe: live
status: verified
entity: backend_rust/src/services/scheduler.rs; `worker.rs` `JobScheduler`; `AppState.scheduler`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/scheduler.rs, backend_rust/src/services/worker.rs, backend_rust/src/main.rs, backend_rust/src/routes/jobs.rs]
---

# Scheduler

Product scheduler; `services/scheduler.rs`,`JobScheduler`,`AppState.scheduler`. **`JobScheduler` in `worker.rs`.** `routes/jobs`. 

## Why this shape

Schedule/order background jobs; `JobScheduler`,`worker`,`background_jobs`. `resolve_media_image_path`,`create_working_copy`,`check_system`,`get_pause_reason`,`get_system_state`,`plan`. 

## Shape

- `services/scheduler`,`JobScheduler::new`,`resolve_media_image_path`,`create_working_copy`,`check_system`,`get_pause_reason`,`get_system_state`,`AppState.scheduler`,`routes/jobs`,`background_jobs`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `AppState`,`services`,`worker`.
- **joins:** `worker`,`background-job`,`analyzer`,`routes/jobs`,`Photo`.
- **looks-like-but-is-not:** `worker`,`background-job`,`cron`,`automation`,`LifeOS Workflows` not this repo.

## If you change this

- **Hits:** `scheduler`,`worker`,`background_jobs`,`routes/jobs`,`AppState`,`frontend`. 
- **Does not hit:** `auth`,`vault`,`photos_fts`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/scheduler`,`worker`,`AppState`,`routes/jobs` |

## See

- Source: `backend_rust/src/services/scheduler.rs`, `backend_rust/src/services/worker.rs`.
