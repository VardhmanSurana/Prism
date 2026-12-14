---
type: object
cluster: library
universe: live
status: verified
entity: `Photo.is_trash`; `routes/photos` `/trash`,`/restore`,`purge.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs, backend_rust/src/routes/photos/mod.rs, backend_rust/src/routes/photos/purge.rs, backend_rust/src/models.rs:14]
---

# Trash

Product "trash"; no struct; `Photo.is_trash`. `/trash`,`/restore`,`purge`. **not `missing`,`is_locked`,`is_favorite`,`is_external`.** `PHOTO_LIST_COLUMNS`. 

## Why this shape

Soft-delete flag on `photos`; restore; purge. `toggle_trash`,`restore_photo`,`routes/photos/purge.rs`. Not claiming purge deletes source file unless source says; `purge.rs`. `is_trash` in `PHOTO_LIST_COLUMNS`. 

## Shape

- `is_trash` bool; `PHOTO_LIST_COLUMNS`; `routes/photos` `/photos/:id/trash`,`/restore`,`purge.rs`,`routes/photos/purge`. `PHOTO`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `Photo`.
- **joins:** `photos`,`PHOTO_LIST_COLUMNS`,`restore`,`purge`,`photos_fts`(source triggers),`frontend`,`library`.
- **looks-like-but-is-not:** `missing_since`,`is_locked`,`is_favorite`,`library reset`,`external`.

## If you change this

- **Hits:** `Photo`,`photos`,`PHOTO_LIST_COLUMNS`,`routes/photos`,`purge`,`restore`,`photos_fts`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `missing`,`is_locked`,`is_favorite`,`auth`,`vault`,`video_projects`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `Photo`,`routes/photos`,`purge` |
| `frontend` | trash/restore UI |

## See

- Source: `backend_rust/src/models.rs`, `backend_rust/src/routes/photos/purge.rs`, `backend_rust/src/routes/photos/mod.rs`.
