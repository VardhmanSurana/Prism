---
type: object
cluster: media
universe: live
status: verified
entity: backend_rust/src/routes/cull.rs; `Photo.cull_status`/`rating`/`burst_group_id`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/routes/cull.rs, backend_rust/src/models.rs:88, backend_rust/src/models.rs:90, backend_rust/src/models.rs:92, backend_rust/src/models.rs:14, frontend/types.ts:51, frontend/types.ts:52]
---

# Cull

Product "cull"; no struct; `routes/cull.rs`. Per-`Photo` `cull_status?`,`rating?`,`burst_group_id?`. **Not `is_favorite`,`is_trash`,`is_locked`.** `PHOTO_LIST_COLUMNS`. `editing` separate.

## Why this shape

Culling = flag/pick/reject + rating + burst grouping on `photos`; `routes/cull.rs`. `cull_status?`,`rating?`,`burst_group_id?` `#[serde(default)]`. `frontend` `rating`,`burst_group_id`. No `Cull` table/struct. `PHOTO_LIST_COLUMNS` includes. Not claiming exact `cull_status` enum values not read in `routes/cull.rs`.

## Shape

- `cull_status?` `models.rs:88`; `rating?` `:90`; `burst_group_id?` `:92`; `routes/cull.rs`; `PHOTO_LIST_COLUMNS:14`; `types.ts:51-52`. `burst_group_id` `String`. No `cull` table. (Not `frontend` `isFavorite`.)

## Connected to

- **owns:** nothing.
- **owned-by:** `Photo`.
- **joins:** `photos`,`PHOTO_LIST_COLUMNS`,`frontend`,`burst`,`search`,`editing` separate.
- **looks-like-but-is-not:** `is_favorite`,`is_trash`,`is_locked`,`rating`(within cull but separate col),`event`,`editing`.

## If you change this

- **Hits:** `Photo`,`photos`,`routes/cull`,`PHOTO_LIST_COLUMNS`,`frontend`,`burst`. `CURRENT_SCHEMA_VERSION` if `photos`.
- **Does not hit:** `is_favorite`,`is_trash`,`is_locked`,`auth`,`vault`,`video_projects`,`album`,`background_jobs`,`map/`.

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/cull`,`Photo` |
| `frontend` | cull UI |

## See

- Source: `backend_rust/src/routes/cull.rs`, `backend_rust/src/models.rs:88`.
