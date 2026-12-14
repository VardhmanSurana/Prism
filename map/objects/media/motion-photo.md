---
type: object
cluster: media
universe: live
status: verified
entity: backend_rust/src/services/motion_photo.rs; `Photo.is_motion_photo`/`motion_video_path`/`motion_video_url`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/motion_photo.rs, backend_rust/src/models.rs:98, backend_rust/src/models.rs:100, backend_rust/src/models.rs:102, backend_rust/src/models.rs:120, frontend/types.ts:53, frontend/types.ts:54]
---

# Motion Photo

Product "motion photo"; no struct. `Photo.is_motion_photo` + `motion_video_path` + `motion_video_url`. **`motion_video_path` not serialized; `motion_video_url` computed.** Not a separate `photos` row; video not own `video_project`.

## Why this shape

One `Photo` image + embedded/sidecar motion video; `services/motion_photo.rs`; `normalize_display_fields()` `models.rs:120` sets `/api/v1/photos/{key}/motion`. `motion_video_path` `#[serde(skip_serializing)]`, `motion_video_url` `#[serde(default)]`. Frontend `is_motion_photo?`,`motion_video_url?`. Distinct from `is_video()` (not main video) and `animated_url`.

## Shape

- `is_motion_photo` bool; `motion_video_path?` (skip_serializing); `motion_video_url?`; `services/motion_photo.rs`; `routes/photos` `/motion`; `models.rs:98-103`; `types.ts:53-54`. Citations `models.rs`,`services/motion_photo.rs`. Not claiming internal motion extraction details not read.

## Connected to

- **owns:** nothing separate.
- **owned-by:** `Photo`.
- **joins:** `/motion`, `motion_video_path`, `motion_video_url`, `is_motion_photo`, `normalize_display_fields`.
- **looks-like-but-is-not:** `video`(is_video), `animated_url`, separate `photos` row, `video_project`.

## If you change this

- **Hits:** `Photo`, `normalize_display_fields`, `routes/photos` `/motion`, `services/motion_photo`, `frontend` `motion_video_url`/`is_motion_photo`. `photos` schema if cols; `CURRENT_SCHEMA_VERSION`.
- **Does not hit:** `is_video`, `video_projects`, `animated_url`, `exif`, `photos_fts`, `auth`, `vault`, `map/`.

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/motion_photo`, `Photo`, `/motion` |
| `frontend` | `is_motion_photo`,`motion_video_url` |

## See

- Source: `backend_rust/src/services/motion_photo.rs`, `backend_rust/src/models.rs:98`.
