---
type: object
cluster: sharing
universe: live
status: verified
entity: backend_rust/src/models.rs:214 (ResourceShare); table `shares`; `routes/shares.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs:206, backend_rust/src/models.rs:214, backend_rust/src/db.rs:286, backend_rust/src/routes/shares.rs, backend_rust/src/routes/mod.rs]
---

# Resource Share

Product share link; `ResourceShare`,table `shares`. `share_token`,`resource_type`,`resource_id`,`password_hash`,`expires`,`max_downloads`,`hide_exif`,`hide_gps`,`download_original`. **not `sync-peer`,`lan`,`auth`,`webhook`.** 

## Why this shape

Public/private share link with expiration,download limits,privacy toggles; `password_hash`,`download_count`. `ResourceShare`. `routes/shares`. 

## Shape

- `ResourceShare` `models.rs:214`,`shares`. `id`,`share_token`,`resource_type`,`resource_id`,`password_hash?`,`expires_at?`,`max_downloads?`,`download_count`,`hide_exif`,`hide_gps`,`download_original`,`created_at`. `db.rs:286`. `routes/shares`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** `shares`.
- **owned-by:** `routes/shares`.
- **joins:** `Photo`,`resource_type`,`resource_id`,`hide_exif`,`hide_gps`,`password`,`frontend`.
- **looks-like-but-is-not:** `sync-peer`,`lan`,`webhook`,`auth`,`api-key`,`is_locked`,`hide_exif`≠`ocr` deletion.

## If you change this

- **Hits:** `ResourceShare`,`shares`,`routes/shares`,`hide_exif`,`hide_gps`,`Photo`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `sync_peers`,`webhooks`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `models`,`db`,`routes/shares`,`Photo` |

## See

- Source: `backend_rust/src/models.rs`, `backend_rust/src/db.rs`, `backend_rust/src/routes/shares.rs`.
