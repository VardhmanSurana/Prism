---
type: object
cluster: editing
universe: live
status: verified
entity: render/export; `routes/nle.rs`,`routes/video.rs`,`routes/library_export.rs`; `frontend`; `services/xmp.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/routes/nle.rs, backend_rust/src/routes/video.rs, backend_rust/src/routes/library_export.rs, backend_rust/src/services/xmp.rs, backend_rust/src/services/video_proxy.rs, backend_rust/src/services/subtitle_gen.rs]
---

# Export

Product export; no `Export` struct. Render/export JPEG/PNG/WebP/MP4 + XMP + library export. **not `library-backup`,not `video-proxy`,not `Photo`.** `routes/nle`,`routes/video`,`routes/library_export`. 

## Why this shape

Output artifact; image editor export; NLE MP4; XMP; `library_export`. `ffmpeg`. not claim codecs full. 

## Shape

- `routes/nle`,`routes/video`,`routes/library_export`,`services/xmp`,`video_proxy`,`subtitle_gen`,`frontend`,`image-adjustment`,`video-project`,`library-backup`. 

## Connected to

- **owns:** output files.
- **owned-by:** `routes`,`frontend`.
- **joins:** `image-adjustment`,`video-project`,`nle`,`xmp`,`lut`,`library-backup`,`subtitle`,`ffmpeg`.
- **looks-like-but-is-not:** `library-backup`,`video-proxy`,`original`,`Photo`,`XMP` metadata vs export.

## If you change this

- **Hits:** `routes/nle`,`routes/video`,`routes/library_export`,`xmp`,`video_proxy`,`frontend`,`subtitle`,`ffmpeg`. 
- **Does not hit:** `photos_fts`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/nle`,`routes/video`,`routes/library_export`,`xmp`,`video_proxy`,`subtitle_gen`,`ffmpeg` |
| `frontend` | export UI |

## See

- Source: `backend_rust/src/routes/nle.rs`, `backend_rust/src/routes/video.rs`, `backend_rust/src/routes/library_export.rs`.
