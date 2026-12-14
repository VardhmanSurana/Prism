---
type: object
cluster: media
universe: live
status: verified
entity: backend_rust/src/services/exif.rs; EXIF/XMP fields on `Photo`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/exif.rs, backend_rust/src/services/xmp.rs, backend_rust/src/routes/photos/metadata.rs, backend_rust/src/models.rs:39, backend_rust/src/models.rs:46, backend_rust/src/routes/photos/listing.rs, backend_rust/src/routes/photos/metadata.rs]
---

# EXIF

Product "EXIF"; no struct; `kamadak-exif` `exif`; `services/exif.rs`. Extracted into `Photo` + `photos`. **Code wins over comments.**

## Why this shape

EXIF = camera/exposure/time/location metadata; `services/exif.rs`; `routes/photos/metadata.rs`; `xmp.rs`. Stored on `photos` (not separate table). PHOTO_LIST_COLUMNS includes subset `exif_make/model/focal_length/iso`,`date`,`date_taken`,`upload_date`,`lat/long`,`location`. Not claiming every EXIF tag stored; `services/exif.rs` source.

## Shape

- Fields `exif_make?`,`exif_model?`,`exif_focal_length?`,`exif_iso?`, `date?`,`date_taken?`,`upload_date?`, `city/state/country/location`,`latitude/longitude`, `date_taken`←`upload_date` fallback `normalize_display_fields`. `photos` `db.rs:92`. `services/exif.rs`,`routes/photos/metadata.rs`,`xmp.rs`. `kamadak-exif` `Cargo.toml`. Not a separate `exif` table. (Some `mime`/`file_type`.)

## Connected to

- **owns:** nothing; uses `Photo`.
- **owned-by:** `Photo`,`importer`,`services/exif`,`routes/photos/metadata`.
- **joins:** `photos_fts`,`map`(lat/long Leaflet),`xmp`,`PHOTO_LIST_COLUMNS`,`frontend`,`search`.
- **looks-like-but-is-not:** `XMP`, `video probe`, `photos_fts`, `caption/ai`. `date_taken` vs `date` vs `upload_date` distinct.

## If you change this

- **Hits:** `Photo`,`photos`,`PHOTO_LIST_COLUMNS`,`services/exif`,`routes/photos/metadata`,`xmp`,`importer`,`thumbnail?`,`map`,`frontend`,`photos_fts`. `CURRENT_SCHEMA_VERSION` if `photos` cols.
- **Does not hit:** `auth`,`vault`,`video_projects`,`background_jobs`,`settings`,`map/`,`docs`. `exif_bboxes` no; `ocr_bboxes` separate.

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/exif`,`routes/photos/metadata`,`importer`,`Photo` |
| `frontend` | reads fields; `exifr`,`piexifjs` |

## See

- Source: `backend_rust/src/services/exif.rs`, `backend_rust/src/models.rs:39`.
