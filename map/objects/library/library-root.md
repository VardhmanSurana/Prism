---
type: object
cluster: library
universe: live
status: verified
entity: no `LibraryRoot` type; conceptual library root = watched folder + `watched_folders` setting + `Photo.path`; `services/watcher.rs`,`services/importer.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/watcher.rs:4, backend_rust/src/services/watcher.rs:9, backend_rust/src/services/watcher.rs:179, backend_rust/src/services/watcher.rs:202, backend_rust/src/services/importer.rs, backend_rust/src/db.rs:264, backend_rust/src/db.rs:269]
---

# Library Root

Product "library root"; **no `LibraryRoot` struct/table.** `grep LibraryRoot/library_root`→none. Root = **watched source folder(s)** + `watched_folders`/`excluded_folders`/`sync_enabled` in `settings` + `Photo.path`; `external_locations` separate. **Not `prism.db` location `DATABASE_URL`, not `uploads/`, not `external_locations`.**

## Why this shape

Local-first scan in place; `watcher` reads `watched_folders` + `excluded_folders` + `sync_enabled` from `settings` `watcher.rs:179-215`,`db.rs:264`; `importer` imports new media; `Photo.path`; `watched_folders` **not separate table**. `clear_watch_config` `watcher.rs:149-154` resets `watched_folders`,`excluded_folders`,`sync_enabled`; fresh install nothing watched,`sync_enabled`. `external_locations` for external `mount_path`. 

## Shape

- `settings` keys `watched_folders`,`excluded_folders`,`sync_enabled`; `read_list`. `settings` table `db.rs:264`. `watcher` `watched Vec<PathBuf>`,`excluded`,`sync_enabled`. 
- `Photo.path`,`Photo.is_external`,`Photo.device_id`; `UPLOAD_DIR`,`DATABASE_URL`,`THUMBNAILS_DIR`,`WEB_STATIC_DIR`,`MODELS_DIR`. `external_locations`. `docs` prose not source. Citations `watcher.rs`,`importer`,`db.rs`,`settings`. **No `LibraryRoot`.**

## Connected to

- **owns:** nothing separate; `settings` keys + `Photo.path`.
- **owned-by:** `settings`,`watcher`,`importer`,`external-location`.
- **joins:** `watched-folder`,`importer`,`photos`,`external-location`,`trash`,`missing`,`library-backup`,`photos_fts`.
- **looks-like-but-is-not:** `DATABASE_URL`/`prism.db`,`UPLOAD_DIR`,`external_locations`,`library_backup`, `watched_folders` setting vs folder itself.

## If you change this

- **Hits:** `services/watcher`,`importer`,`settings`,`watched_folders`,`excluded_folders`,`sync_enabled`,`clear_watch_config`,`run_scan`,`Photo.path`,`routes/utilities`,`frontend FileFolderBrowser`,`library reset`. 
- **Does not hit:** `external_locations` table (separate),`auth`,`vault`,`video_projects`,`photos_fts` triggers except import,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `watcher`,`importer`,`settings`,`Photo`,`routes/utilities` |
| `frontend` | choose folder, `watched_folders`, FileFolderBrowser |
| `prism-server` | `/data`,`UPLOAD_DIR`,`DATABASE_URL` |

## See

- Source: `backend_rust/src/services/watcher.rs`, `backend_rust/src/services/importer.rs`, `backend_rust/src/db.rs`.
