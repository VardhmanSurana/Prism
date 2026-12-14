---
type: object
cluster: organization
universe: live
status: verified
entity: backend_rust/src/models.rs:152 (Album); tables `albums`,`photo_albums` (backend_rust/src/db.rs:143,155); `routes/albums.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs:152, backend_rust/src/db.rs:143, backend_rust/src/db.rs:155, backend_rust/src/routes/albums.rs, backend_rust/src/routes/mod.rs]
---

# Album

Product "album"; `Album`, table `albums`; join `photo_albums`. `routes/albums.rs`. **not `event`,`story`,`memory`.** `is_smart`,`smart_type`. 

## Why this shape

Album + smart album; `photo_albums` join; `memories` highlights. `Album`. `type`,`is_smart`,`smart_type`,`cover_url`,`photo_count`,`metadata_json`. `photo_albums` composite PK `(photo_id,album_id)`. `albums`. 

## Shape

- `Album` `models.rs:152`: `id`,`uuid?`,`name`,`r#type`/`type`,`is_smart`,`smart_type?`,`cover_url?`,`photo_count`,`metadata_json?`. `albums` `db.rs:143`. 
- `photo_albums` `db.rs:155` `photo_id`,`album_id`,PK,`idx_photo_albums_album`. `routes/albums.rs`. `memories` `/albums/memories/highlights`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** `albums`.
- **owned-by:** `routes/albums`.
- **joins:** `photo-album`,`Photo`,`memory`,`event`,`story`,`frontend`.
- **looks-like-but-is-not:** `event`,`story`,`memory`,`external-location`,`video_project`.

## If you change this

- **Hits:** `Album`,`albums`,`photo_albums`,`routes/albums`,`frontend`,`memories`,`PHOTO_LIST_COLUMNS` no,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `Event`,`Photo` row (only join),`Person`,`background_jobs`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `models`,`db`,`routes/albums` |
| `frontend` | albums UI, `components/albums` |

## See

- Source: `backend_rust/src/models.rs`, `backend_rust/src/db.rs`, `backend_rust/src/routes/albums.rs`.
