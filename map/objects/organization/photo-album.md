---
type: object
cluster: organization
universe: live
status: verified
entity: backend_rust/src/db.rs:155 (`photo_albums` table); `albums`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:155, backend_rust/src/db.rs:461, backend_rust/src/models.rs:152, backend_rust/src/routes/albums.rs]
---

# Photo Album

Product join; table `photo_albums`. No struct. `photo_id`,`album_id`. 

## Why this shape

Many-to-many `Photo`↔`Album`; composite PK; `idx_photo_albums_album`. 

## Shape

- `photo_id` NOT NULL,`album_id` NOT NULL,PK(`photo_id`,`album_id`). `db.rs:155`,`:461`. `albums`. `routes/albums`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** `photo_albums`.
- **owned-by:** `Photo`,`Album`.
- **joins:** `photos`,`albums`,`PHOTO_LIST_COLUMNS` no,`photos_fts` no.
- **looks-like-but-is-not:** `photo_people`,`event`,`story`.

## If you change this

- **Hits:** `photo_albums`,`Album.photo_count`,`routes/albums`,`frontend`,`photos_fts` no,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `Photo` row,`Person`,`Event`,`background_jobs`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`routes/albums`,`Photo` no |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/routes/albums.rs`.
