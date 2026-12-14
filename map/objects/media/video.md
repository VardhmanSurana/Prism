---
type: object
cluster: media
universe: live
status: verified
entity: backend_rust/src/models.rs:115 (Photo::is_video); `file_type`/`mime_type`; `photos`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs:115, backend_rust/src/models.rs:54, backend_rust/src/routes/video.rs, backend_rust/src/services/video_probe.rs, backend_rust/src/services/video_proxy.rs, backend_rust/src/services/video_thumb.rs, backend_rust/src/db.rs:92, frontend/types.ts:1]
---

# Video

Product "video"; **not a `struct`.** A `Photo`/`photos` row is video iff `is_video()` `models.rs:115`. **`editing`→`video_project`(NLE `video_projects`) is separate.**

## Why this shape

Same `Photo` row + source file; video-specific fields nullable; `ffmpeg`/`ffprobe` probe; thumbnails/animated/proxy derived. `is_video` `file_type=="video" || mime_type.starts_with("video/")`; **MIME fallback for legacy rows** (comment + code `models.rs:113-118`). `motion_photo` separate. No `Video` struct. `pix_fmt`/`color_range` **not** backend `Photo` (frontend `types.ts` optional).

## Shape

- `file_type` (`"video"`→`is_video`), `mime_type starts_with("video/")`.
- `duration?`,`fps?`,`codec?`,`audio_codec?`,`rotation?`, `video_faces_scanned`, `animated_url?`, `url?`, `/api/v1/photos/{key}/animated`,`/thumbnail`.
- `services/video_probe.rs`; `services/video_thumb.rs`,`video_proxy.rs`,`media_stream.rs`,`subtitle_gen.rs`; `routes/video.rs`. `ffmpeg`/`ffprobe`. `backend_rust/src/services/video_proxy.rs`, `frontend/services/videoProxy.ts`.
- Citations `models.rs:115`; `routes/video.rs`; table `photos`. `frontend/types.ts` `type?`,`pix_fmt`,`color_range`,`duration`,`fps`,`codec`,`audio_codec`,`rotation`,`animated_url`.

## Connected to

- **owns:** nothing separate; uses `Photo::is_video`.
- **owned-by:** `Photo`; `photos`.
- **joins:** `photos_fts`,`thumbnails`,`animated`,`motion`,`video_proxy`,`video_thumb`,`nle video_project`,`subtitle`,`video_faces_scanned`,`faces`.
- **looks-like-but-is-not:** `video_project`(NLE separate `video_projects`), `motion_photo`, `animated_url`(derived), `pix_fmt`(frontend-only), `video media` vs `nle/editing`.

## If you change this

*First-order; not exhaustive.*
- **Hits:** `Photo::is_video`, `normalize_display_fields`, `routes/video.rs`, `services/video_*`, `media_stream`, `subtitle_gen`, `photos_fts`, `thumbnail`, `animated`, `motion`, `frontend` video playback, NLE ingest (but `video_projects` separate). No schema change here unless `photos` cols. `CURRENT_SCHEMA_VERSION` if `photos`.
- **Does not hit:** `Album`,`Person`,`Event`,`auth`,`vault`,`settings`,`background_jobs_v2`, `video_projects` row schema (separate `editing`), `prism-server`, `map/`, `docs`. `pix_fmt`/`color_range` backend no-op.

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `Photo::is_video`,`video_*`,`routes/video`,`importer`,`video_probe`; `ffmpeg` |
| `frontend` | playback, `animated`,`motion`,`videoProxy`, NLE |
| `cli` | REST |

## See

- Source: `backend_rust/src/models.rs:115`, `backend_rust/src/routes/video.rs`, `frontend/types.ts:1`.
