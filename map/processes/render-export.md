---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/media/photo.md, ../objects/editing/image-adjustment.md, ../objects/editing/video-project.md, ../objects/editing/nle-timeline.md, ../objects/editing/keyframe.md, ../objects/editing/lut.md, ../objects/editing/video-proxy.md, ../objects/media/xmp.md, ../objects/library/library-backup.md]
produces: [../objects/editing/export.md, ../objects/media/xmp.md, ../objects/library/library-backup.md]
---

# render-export

Movement: render edited media → export file. JPEG/PNG/WebP + MP4; `ffmpeg`. **not `library-backup`,not `video-proxy`,not `XMP` metadata only,not `edit`.** 

## Input → Movement → Output

**Input** `Photo`,`adjustments_json`,`video_projects`,`project_json`,`LUT`,`keyframe`,`proxy`,`subtitle`,`quality`. **Movement** render; `routes/nle`,`routes/video`,`routes/library_export`,`services/video_proxy`,`subtitle_gen`,`xmp`,`frontend`,`ffmpeg`,`mp4-muxer`,`mediabunny`. **Output** exported JPEG/PNG/WebP/MP4; `editing/export`; `xmp`; `library-backup`. 

## Why this shape

Non-destructive original + exported artifact; `ffmpeg`. `library_export` separate `library-backup`. not claim full codec list. 

## Steps

1. image `frontend` export JPEG/PNG/WebP `adjustments_json`. 
2. NLE `routes/nle`,`routes/video`,`video_proxy`,`subtitle_gen`,`ffmpeg`,`stream_transcode`,`thumbnail_strip`,`get_timeline_thumbnails`. 
3. `routes/library_export`,`xmp`,`library_backup`. 
4. `processes/edit`. Citations `routes/nle`,`routes/video`,`routes/library_export`,`services`,`frontend`. 

## If you change this

- **Hits:** `routes/nle`,`routes/video`,`routes/library_export`,`xmp`,`video_proxy`,`subtitle`,`frontend`,`ffmpeg`,`Photo`,`adjustments_json`,`video_projects`. 
- **Does not hit:** `original`,`library-backup` unless chosen,`video-proxy`,`photos_fts`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/nle`,`routes/video`,`routes/library_export`,`xmp`,`video_proxy`,`subtitle_gen`,`ffmpeg` |
| `frontend` | export UI,`mp4-muxer`,`mediabunny` |

## See

- Objects `../objects/editing/export.md`. Source `backend_rust/src/routes/nle.rs`,`backend_rust/src/routes/video.rs`,`backend_rust/src/routes/library_export.rs`.
