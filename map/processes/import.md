---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/library/importer.md, ../objects/library/watched-folder.md, ../objects/library/external-location.md, ../objects/library/library-root.md, ../objects/media/exif.md, ../objects/media/photo.md, ../objects/library/trash.md, ../objects/library/missing.md]
produces: [../objects/media/photo.md, ../objects/media/exif.md, ../objects/search/photos-fts.md, ../objects/search/vector-index.md, ../objects/media/video.md, ../objects/media/motion-photo.md]
---

# import

Movement: discover/scan media → safety-check → EXIF/hash/metadata → insert `photos` → thumbnails + index + proxies. **Not NLE `video_project`.** `services/importer.rs`,`watcher.rs`,`exif.rs`,`thumbnail.rs`,`routes/photos`,`photos_fts`,`worker`. 

## Input → Movement → Output

**Input** path/folder/URL/blob; `is_importable_media`,`is_video_extension`,`is_sensitive_path`,`ensure_importable_media_path`,`expand_tilde`,`collect_media_files_public`,`import_file`,`import_file_checked`,`import_batch`; `routes/photos/upload.rs`,`/photos/upload`,`/photos/upload-blob`,`/photos/import-url`,`/photos/expand-directory`; `services/watcher.rs`. **Movement** `file_extension`,`is_importable_media`,`is_video_extension`,`is_sensitive_path`,`ensure_importable_media_path`,`expand_tilde`,`import_file`,`import_file_checked`,`import_batch`,`collect_media_files_public`; `services/exif`,`video_probe`,`motion_photo`,`xmp`,`thumbnail`; insert `photos`; `photos_fts` triggers; `prism_hnsw`; `background_jobs`. **Output** `Photo` (+`bool`), `BatchImportStats`, `photos`, thumbnails/animated/motion/proxy, `photos_fts`, `external_locations`, `missing_since`, `is_external`. 

## Why this shape

Local-first scan; don't import sensitive; `external_locations`; `watcher`; `importer`; thumbnail not duplicate source; `PHOTO_LIST_COLUMNS`. Not claiming full importer internals. `is_importable_media` source. 

## Steps

1. `services/importer.rs:32` `file_extension`; `:40` `is_importable_media`; `:46` `is_video_extension`; `:52` `is_sensitive_path`; `:91` `ensure_importable_media_path`; `:122` `import_file_checked`; `:132` `expand_tilde`; `:162` `import_file`; `:328` `collect_media_files_public`; `:357` `import_batch`. 
2. `routes/photos/upload.rs`,`routes/photos/mod.rs`,`routes/photos/listing.rs`,`routes/photos/metadata.rs`. `/photos/upload`,`/photos/upload-blob`,`/photos/import-url`,`/photos/expand-directory`. 
3. `services/watcher.rs`,`external_locations`,`library`,`importer`. `services/exif`,`video_probe`,`motion_photo`,`xmp`. 
4. `services/thumbnail.rs`,`photos_fts`,`services/vector_index`,`services/embeddings`,`worker`,`scheduler`. `UPLOAD_DIR`,`THUMBNAILS_DIR`. 
5. `Photo::is_video`,`normalize_display_fields`,`PHOTO_LIST_COLUMNS`,`key`. **`video_projects` separate.** Citations `services/importer.rs`,`routes/photos`,`db.rs`. 

## If you change this

- **Hits:** `Photo`,`photos`,`exif`,`video_probe`,`motion_photo`,`xmp`,`thumbnail`,`photos_fts`,`vector_index`,`embeddings`,`worker`,`background_jobs`,`external_locations`,`watched-folder`,`frontend`,`routes/photos`,`library`. `CURRENT_SCHEMA_VERSION` if `photos`. 
- **Does not hit:** `album`,`person`(unless face scan),`event`(unless assigned),`video_projects`(NLE separate),`auth`,`vault`,`settings`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/importer`,`watcher`,`exif`,`video_probe`,`thumbnail`,`routes/photos`,`photos_fts`,`worker` |
| `frontend` | upload/import UI, FileFolderBrowser |
| `cli` | REST import |

## See

- Objects: `../objects/library/importer.md`, `../objects/media/photo.md`, `../objects/media/exif.md`, `../objects/search/photos-fts.md`.
- Source: `backend_rust/src/services/importer.rs`, `backend_rust/src/services/watcher.rs`, `backend_rust/src/routes/photos/`, `backend_rust/src/db.rs`.
