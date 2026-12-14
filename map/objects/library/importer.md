---
type: object
cluster: library
universe: live
status: verified
entity: backend_rust/src/services/importer.rs
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/importer.rs:32, backend_rust/src/services/importer.rs:40, backend_rust/src/services/importer.rs:46, backend_rust/src/services/importer.rs:52, backend_rust/src/services/importer.rs:91, backend_rust/src/services/importer.rs:122, backend_rust/src/services/importer.rs:132, backend_rust/src/services/importer.rs:162, backend_rust/src/services/importer.rs:328, backend_rust/src/services/importer.rs:357, backend_rust/src/routes/photos/upload.rs, backend_rust/src/routes/mod.rs]
---

# Importer

Product "importer"; no struct; `services/importer.rs`. **Process `processes/import.md`.** Scans/safety/EXIF/video/thumbnail/insert. 

## Why this shape

`file_extension`,`is_importable_media`,`is_video_extension`,`is_sensitive_path`,`ensure_importable_media_path`,`expand_tilde`,`collect_media_files_public`,`import_file`,`import_file_checked`,`import_batch`. `routes/photos/upload`. `watcher`. `Photo`. Not claiming `BatchImportStats` fields not read. 

## Shape

- `file_extension` `:32`; `is_importable_media` `:40`; `is_video_extension` `:46`; `is_sensitive_path` `:52`; `ensure_importable_media_path` `:91`; `import_file_checked` `:122`→`(Photo,bool)`; `expand_tilde` `:132`; `import_file` `:162`→`(Photo,bool)`; `collect_media_files_public` `:328`; `import_batch` `:357`→`BatchImportStats`. 
- `services/exif`,`video_probe`,`motion_photo`,`xmp`,`thumbnail`,`photos_fts`,`vector_index`,`embeddings`,`worker`. `routes/photos/upload`,`/upload-blob`,`/import-url`,`/expand-directory`. `UPLOAD_DIR`,`THUMBNAILS_DIR`,`is_external`. 

## Connected to

- **owns:** nothing; service.
- **owned-by:** `AppState`,`routes`,`watcher`.
- **joins:** `Photo`,`exif`,`video_probe`,`motion_photo`,`xmp`,`thumbnail`,`photos_fts`,`vector_index`,`background_jobs`,`external-location`,`watched-folder`,`processes/import`.
- **looks-like-but-is-not:** `watcher`,`routes/photos/upload`,`NLE`,`exif`.

## If you change this

- **Hits:** `Photo`,`photos`,`photos_fts`,`thumbnail`,`exif`,`video_probe`,`motion_photo`,`xmp`,`vector_index`,`embeddings`,`worker`,`background_jobs`,`watcher`,`frontend`,`processes/import`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `album`,`person`,`event`,`video_projects`,`auth`,`vault`,`settings`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/importer`,`routes/photos`,`watcher` |
| `frontend` | upload/import |

## See

- Source: `backend_rust/src/services/importer.rs`, `backend_rust/src/routes/photos/`.
- Process: `../../processes/import.md`.
