---
type: object
cluster: library
universe: live
status: verified
entity: `Photo.missing_since`/`last_verified`; `routes/library_health.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs, backend_rust/src/models.rs:14, backend_rust/src/routes/library_health.rs, backend_rust/src/routes/photos/listing.rs]
---

# Missing

Product "missing"; no struct; `Photo.missing_since`,`Photo.last_verified`. `routes/library_health`. **not `is_trash`,`is_external`,`is_locked`.** `PHOTO_LIST_COLUMNS`. 

## Why this shape

Track source file missing + last verification; library health. `missing_since`,`last_verified`. `PHOTO_LIST_COLUMNS`. `routes/library_health`. Not claiming exact scan logic. 

## Shape

- `missing_since?`,`last_verified?`; `PHOTO_LIST_COLUMNS`; `routes/library_health.rs`,`listing`. `photos`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `Photo`.
- **joins:** `photos`,`library_health`,`watcher`,`importer`,`last_verified`,`PHOTO_LIST_COLUMNS`,`frontend`.
- **looks-like-but-is-not:** `is_trash`,`is_external`,`is_locked`,`external_locations`,`library reset`.

## If you change this

- **Hits:** `Photo`,`photos`,`PHOTO_LIST_COLUMNS`,`routes/library_health`,`watcher`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `is_trash`,`is_locked`,`is_favorite`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `Photo`,`routes/library_health`,`watcher` |

## See

- Source: `backend_rust/src/models.rs`, `backend_rust/src/routes/library_health.rs`.
