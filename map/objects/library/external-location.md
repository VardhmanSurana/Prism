---
type: object
cluster: library
universe: live
status: verified
entity: backend_rust/src/db.rs:269 (`external_locations`); `Photo.is_external`; `routes/utilities.rs` `ExternalLocationCreate`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:269, backend_rust/src/routes/utilities.rs:154, backend_rust/src/routes/utilities.rs:254, backend_rust/src/routes/utilities.rs:1667, backend_rust/src/routes/utilities.rs:1680, backend_rust/src/routes/utilities.rs:1702, backend_rust/src/routes/utilities.rs:1733, backend_rust/src/routes/utilities.rs:1755, backend_rust/src/routes/photos/listing.rs:315, backend_rust/src/routes/mod.rs:1350, backend_rust/src/services/media_stream.rs:187, backend_rust/src/models.rs:54]
---

# External Location

Product "external location"; table `external_locations`; no `ExternalLocation` struct in `models.rs`; `ExternalLocationCreate` `routes/utilities.rs:1667`. `Photo.is_external`. **not `watched_folders`.**

## Why this shape

External media roots + `mount_path`; `enabled`; `provider` `local_path`; list/create/update/delete; `Photo.is_external`; serve/list `mount_path`. `external_locations`. 

## Shape

- `id`,`name`,`provider` NOT NULL default `'local_path'`,`mount_path?`,`enabled` default 1,`created_at`. `db.rs:269`. 
- `Photo.is_external`. `routes/photos/listing.rs:315`,`services/media_stream.rs:187`. 
- `/api/v1` `routes/mod.rs:1350` `list_external_locations_api`.`create_external_location`,`update`,`delete`. `routes/utilities.rs:154`,`:254`,`:255`,`:1667`,`:1680`,`:1702`,`:1733`,`:1755`. `ExternalLocationCreate`. 
- `CURRENT_SCHEMA_VERSION`. Not `external` provider non-local verified. 

## Connected to

- **owns:** `external_locations`.
- **owned-by:** `routes/utilities`,`library`.
- **joins:** `Photo.is_external`,`mount_path`,`watched_folders`,`media_stream`,`listing`,`photos`.
- **looks-like-but-is-not:** `watched_folders`,`library_root`,`external` cloud (not claimed),`sync_peers`.

## If you change this

- **Hits:** `external_locations`,`routes/utilities`,`routes/photos/listing`,`media_stream`,`Photo.is_external`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `watched_folders`,`Photo.path`,`sync_peers`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`routes/utilities`,`media_stream`,`listing`,`Photo` |
| `frontend` | external locations UI |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/routes/utilities.rs`, `backend_rust/src/models.rs`.
