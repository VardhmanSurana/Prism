---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/media/photo.md, ../objects/media/xmp.md, ../objects/library/library-backup.md, ../objects/library/external-location.md, ../objects/library/watched-folder.md, ../objects/editing/export.md]
produces: [../objects/library/library-backup.md, ../objects/media/xmp.md, ../objects/editing/export.md]
---

# backup-export

Movement: library backup/export + health. `routes/library_export`,`library_health`,`LibraryBackup`,`XMP`. **not NLE `render-export`,not `trash`,not `sync`.** `reset_library`,`clear_cache`,`vacuum`. 

## Input → Movement → Output

**Input** `photos`, originals, metadata, `XMP`, `watched`, `external`, `adjustments`. **Movement** `routes/library_export`,`routes/library_health`,`services/xmp`,`backup`,`integrity`,`health`,`reset_library`,`clear_cache`,`vacuum_db`,`purge_folder`. **Output** `library_backup`,`LibraryBackup`,`integrity_status`,`XMP`,`export`. 

## Why this shape

Preserve library + verify; not conflate `render-export`. `library_health`. `reset`. not claim backup format. 

## Steps

1. `routes/library_export`,`routes/library_health`,`services/xmp`. `LibraryBackup`,`library_backups`. 
2. `routes/settings` `reset_library`,`clear_cache`,`vacuum_db`,`purge_folder`. 
3. `processes/render-export`. Citations `models.rs`,`db.rs`,`routes`. 

## If you change this

- **Hits:** `LibraryBackup`,`library_backups`,`routes/library_export`,`library_health`,`xmp`,`settings`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `editing/export`,`render-export`,`trash`,`sync`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/library_export`,`library_health`,`xmp`,`settings`,`db` |

## See

- Objects `../objects/library/library-backup.md`,`../objects/media/xmp.md`. Source `backend_rust/src/routes/library_export.rs`,`backend_rust/src/routes/library_health.rs`,`backend_rust/src/services/xmp.rs`.
