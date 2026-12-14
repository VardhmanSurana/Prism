---
type: object
cluster: library
universe: live
status: verified
entity: backend_rust/src/models.rs:142 (LibraryBackup); table `library_backups` (backend_rust/src/db.rs:345); `routes/library_export.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs:142, backend_rust/src/db.rs:345, backend_rust/src/routes/library_export.rs, backend_rust/src/services/xmp.rs, backend_rust/src/routes/library_health.rs]
---

# Library Backup

Product "library backup"; `LibraryBackup`, table `library_backups`. **not `export` NLE, not `XMP`, not `is_trash`, not `sync`.** `routes/library_export.rs`.

## Why this shape

Backup artifact + `integrity_status`; `library_export`; `library_health`. `LibraryBackup`. Not claiming backup pipeline details not read. 

## Shape

- `id`,`filename`,`path`,`size_bytes`,`integrity_status`,`created_at?`. `models.rs:142`,`db.rs:345`,`routes/library_export.rs`,`routes/library_health.rs`,`services/xmp`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** `library_backups`.
- **owned-by:** `routes/library_export`,`library_health`.
- **joins:** `Photo`,`xmp`,`library reset`,`library_health`,`external_locations`.
- **looks-like-but-is-not:** `editing/export`,`sync`,`trash`,`xmp`,`video_proxy`,`prism-server` volumes.

## If you change this

- **Hits:** `LibraryBackup`,`library_backups`,`routes/library_export`,`library_health`,`xmp`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `editing/export`,`video_projects`,`sync_peers`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `models`,`db`,`routes/library_export`,`library_health` |

## See

- Source: `backend_rust/src/models.rs`, `backend_rust/src/db.rs`, `backend_rust/src/routes/library_export.rs`.
