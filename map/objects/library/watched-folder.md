---
type: object
cluster: library
universe: live
status: verified
entity: backend_rust/src/services/watcher.rs; `settings.watched_folders`/`excluded_folders`/`sync_enabled`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/watcher.rs:4, backend_rust/src/services/watcher.rs:9, backend_rust/src/services/watcher.rs:36, backend_rust/src/services/watcher.rs:46, backend_rust/src/services/watcher.rs:124, backend_rust/src/services/watcher.rs:140, backend_rust/src/services/watcher.rs:149, backend_rust/src/services/watcher.rs:179, backend_rust/src/services/watcher.rs:202, backend_rust/src/services/watcher.rs:221, backend_rust/src/services/watcher.rs:236, backend_rust/src/services/watcher.rs:278, backend_rust/src/services/watcher.rs:297, backend_rust/src/services/watcher.rs:366, backend_rust/src/db.rs:264]
---

# Watched Folder

Product "watched folder"; no struct; `services/watcher.rs`. Folder in `settings.watched_folders`; `excluded_folders`; `sync_enabled`. **not `external_locations`.** `notify`, debounce, periodic rescan, near-real-time.

## Why this shape

Watched folders recursively import new media in place; debounced saves; periodic rescan; live FS events + `event_path_is_watched`; `is_path_excluded`; `collect_media_files`; `snapshot_status`,`request_rescan`,`clear_watch_config`,`run_scan`. `watched`+`excluded`+`sync_enabled`; `settings`. `is_importable_media`. Not claiming `notify` version internals. `watcher.rs`. 

## Shape

- `watched_folders`,`excluded_folders`,`sync_enabled` in `settings` `db.rs:264`. `read_list`. `WatcherConfig`,`WatcherSnapshot`. `watcher.rs:124` `snapshot_status`; `:140` `request_rescan`; `:149` `clear_watch_config`; `:179`,`:202`,`:215`,`:221`,`:236`,`:278`,`:284`,`:297`,`:305`,`:313`,`:331`,`:335`,`:342`,`:344`,`:366`. `notify`. `services/importer`. 
- `is_path_excluded`,`collect_media_files`,`event_path_is_watched`. `request_rescan`. re-read config mid-scan; `watched_folders` cleared stops. `sync_enabled`. `settings`. 

## Connected to

- **owns:** reads `settings`.
- **owned-by:** `settings`,`library-root`.
- **joins:** `importer`,`photos`,`excluded_folders`,`is_importable_media`,`background_jobs`,`library reset`,`frontend`.
- **looks-like-but-is-not:** `external_locations`,`uploads`,`library_backup`,`PHOTO` file itself.

## If you change this

- **Hits:** `services/watcher`,`settings`,`importer`,`routes/utilities`,`library reset`,`frontend`,`background_jobs`,`photos_fts`,`photos`. 
- **Does not hit:** `external_locations`,`auth`,`vault`,`video_projects`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/watcher`,`settings`,`importer` |
| `frontend` | folder picker |

## See

- Source: `backend_rust/src/services/watcher.rs`, `backend_rust/src/db.rs`.
