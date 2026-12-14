---
type: object
cluster: editing
universe: live
status: verified
entity: frontend/store/nleStore.ts; frontend/store/nle; `video_projects.project_json`; `routes/nle.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [frontend/store/nleStore.ts, frontend/store/nle, backend_rust/src/db.rs:224, backend_rust/src/routes/nle.rs]
---

# NLE Timeline

Product multi-track timeline; `nleStore`,`frontend/store/nle`,`project_json`. **not `Photo`,not `video_project` table itself.** Multi-track video/audio/text. 

## Why this shape

Timeline state; split/trim/copy/paste/delete,keyframes,multicam,mix,speed,proxies; `project_json`. `nleStore`. not claim serialization. 

## Shape

- `frontend/store/nleStore`,`nle`,`video_projects.project_json`,`routes/nle`,`keyframe`,`video_proxy`. `nle`. 

## Connected to

- **owns:** timeline in project.
- **owned-by:** `video-project`,`frontend`,`nleStore`.
- **joins:** `Photo`,`keyframe`,`video-proxy`,`lut`,`export`,`subtitle`,`multicam`.
- **looks-like-but-is-not:** `video_project` table,`Photo`,`story`,`image editor`.

## If you change this

- **Hits:** `nleStore`,`video_projects.project_json`,`routes/nle`,`keyframe`,`video_proxy`,`export`,`frontend`. 
- **Does not hit:** `photos`,`photos_fts`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `frontend` | `nleStore`,`nle` |
| `backend_rust` | `video_projects`,`routes/nle`,`video_proxy` |

## See

- Source: `frontend/store/nleStore.ts`, `frontend/store/nle/`, `backend_rust/src/routes/nle.rs`.
