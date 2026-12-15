---
type: object
cluster: editing
universe: live
status: verified
entity: backend_rust/src/db.rs (`video_projects`); `routes/nle.rs`; `frontend/store/nleStore.ts`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:224, backend_rust/src/routes/nle.rs, frontend/store/nleStore.ts, frontend/store/nle, backend_rust/src/models.rs]
---

# Video Project

Product "NLE"/video project; table `video_projects`. no `VideoProject` in `models.rs`. **not `Photo`,`video` media,not `story`.** `project_json`. 

## Why this shape

NLE multi-track project; `name`,`cover_photo_id`,`width`,`height`,`fps`,`status`,`project_json`. `routes/nle`. `nleStore`. `id/uuid`. `CURRENT_SCHEMA_VERSION`. 

## Shape

- `video_projects` `id`,`uuid`,`name`,`cover_photo_id`,`width`,`height`,`fps`,`status`,`project_json`,`created_at`,`updated_at`. `routes/nle` `find_project_by_id_or_uuid`,`list_projects`,`create_project`,`get_project`,`update_project`,`delete_project`,`is_ffmpeg_installed` (`backend_rust/src/routes/nle.rs:353`),`probe_video`,`generate_proxy_video`,`get_proxy_status`,`keyer`,`stream_video` (`backend_rust/src/routes/nle.rs:578`),`thumbnail_strip`,`get_timeline_thumbnails`. `nleStore`. 

## Connected to

- **owns:** `video_projects`.
- **owned-by:** `routes/nle`,`frontend`.
- **joins:** `Photo`,`nle-timeline`,`keyframe`,`video-proxy`,`export`,`lut`,`cover_photo_id`,`subtitle`,`ffmpeg`.
- **looks-like-but-is-not:** `Photo`,`video` source,`story`,`album`,`video` NLE `is_video`.

## If you change this

- **Hits:** `video_projects`,`routes/nle`,`nleStore`,`project_json`,`frontend`,`export`,`video_proxy`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `photos`,`photos_fts`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`routes/nle`,`video_proxy`,`video_probe`,`subtitle` |
| `frontend` | `nleStore`,`nle`,NLE UI |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/routes/nle.rs`, `frontend/store/nleStore.ts`.
