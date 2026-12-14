---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/media/photo.md, ../objects/media/video.md, ../objects/media/exif.md, ../objects/library/library-root.md, ../objects/vault/locked-vault.md]
produces: []
---

# thumbnail

Movement: decode original → resize → cached thumbnail (`WebP` default; `JPEG`/`PNG`/`WebP` formats; vault thumb) + `/thumbnail`,`/animated`. **`produces: []` (file cache, not `Photo` mutation).** `services/thumbnail.rs`,`routes/photos`,`thumb_inflight`,`THUMBNAILS_DIR`. 

## Input → Movement → Output

**Input** `Photo`, `max_dim`, `ThumbFormat`, `quality_preset`, source path, `THUMBNAILS_DIR`, `set_runtime_thumb_format`. **Movement** `thumb_filename`,`vault_thumb_filename`,`generate_cached_preview`,`generate_thumbnail`,`generate_working_copy`,`generate_thumbnail_from_bytes`,`generate_vault_thumbnail`,`repair_exif_orientations_once`,`get_image_info`; `thumb_inflight` `(photo_id,max_dim)` `ThumbGenerationLock` coalesce concurrent; `ffmpeg`. **Output** cached thumbnail file; `/api/v1/photos/{key}/thumbnail`,`/animated`; `normalize_display_fields` `url`. 

## Why this shape

Duplicate requests (grid+lightbox+prefetch) coalesce; `thumb_inflight`; not regenerate; `THUMBNAILS_DIR`; not own `Photo`. `repair_exif_orientations_once`. Not claiming `ThumbFormat` variants beyond `as_str`,`ext`,`content_type`,`from_str` `:19-41`. 

## Steps

1. `services/thumbnail.rs:52` `set_runtime_thumb_format`; `:62` `runtime_thumb_format`; `:71` `thumb_filename`; `:81` `vault_thumb_filename`; `:85` `generate_cached_preview`; `:174` `quality_preset`; `:194` `thumb_size_estimate`; `:206` `get_image_info`; `:225` `generate_thumbnail`; `:268` `generate_working_copy`; `:308` `generate_thumbnail_from_bytes`; `:352` `generate_vault_thumbnail`; `:413` `repair_exif_orientations_once`. `ThumbFormat` `:19`. 
2. `routes/photos/listing.rs`,`routes/photos/mod.rs` `/photos/:id/thumbnail`,`/photos/:id/animated`,`/photos/:id/motion`. `Photo::normalize_display_fields` `models.rs:120`. 
3. `AppState.thumb_inflight` `main.rs`, `ThumbGenerationLock`. `THUMBNAILS_DIR`,`UPLOAD_DIR`. `vault`. Citations `services/thumbnail.rs`,`routes/photos`,`models.rs`,`main.rs`. 

## If you change this

- **Hits:** `Photo::normalize_display_fields`,`/thumbnail`,`/animated`,`/motion`,`PHOTO_LIST_COLUMNS`,`frontend`,`THUMBNAILS_DIR`,`thumb_inflight`,`vault_thumb`,`exif`,`repair_exif_orientations_once`. 
- **Does not hit:** `Photo` source file content unless regen, `photos_fts`,`vector_index`,`video_projects`,`auth`,`settings`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/thumbnail`,`routes/photos`,`AppState.thumb_inflight`,`THUMBNAILS_DIR` |
| `frontend` | `/thumbnail`,`/animated`,`url`,`withMediaToken` |

## See

- Objects: `../objects/media/photo.md`, `../objects/vault/locked-vault.md`.
- Source: `backend_rust/src/services/thumbnail.rs`, `backend_rust/src/routes/photos/`, `backend_rust/src/models.rs`, `backend_rust/src/main.rs`.
