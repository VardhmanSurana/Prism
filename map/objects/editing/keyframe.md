---
type: object
cluster: editing
universe: live
status: verified
entity: NLE keyframe in `project_json`; `frontend/store/nle*`; bezier velocity
checked: 2026-12-06
branch: main @ 96e6d92
cites: [frontend/store/nleStore.ts, frontend/store/nle, backend_rust/src/db.rs:224, backend_rust/src/routes/nle.rs]
---

# Keyframe

Product keyframe; no separate table/struct; inside `video_projects.project_json`. **not `pending_faces`,not `EXIF`.** bezier velocity. 

## Why this shape

Animation keyframes; bezier velocity curves; per-clip; `nle`. `project_json`. not claim serialization. 

## Shape

- `nle`,`video-project.project_json`,`nle-timeline`,`video_projects`,`frontend`. `nleStore`. 

## Connected to

- **owns:** nothing separate.
- **owned-by:** `nle-timeline`,`video-project`.
- **joins:** `nle-timeline`,`video-proxy`,`export`,`frontend`.
- **looks-like-but-is-not:** `EXIF`,`pending_faces`,`event`,`adjustment`. 

## If you change this

- **Hits:** `nle`,`project_json`,`video_projects`,`nleStore`,`frontend`,`export`. 
- **Does not hit:** `photos`,`photos_fts`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `frontend` | `nleStore`,`nle` |
| `backend_rust` | `video_projects`,`routes/nle` |

## See

- Source: `frontend/store/nleStore.ts`, `backend_rust/src/db.rs`, `backend_rust/src/routes/nle.rs`.
