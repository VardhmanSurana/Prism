---
type: object
cluster: media
universe: leftover
status: verified
entity: `Photo.cull_status`/`rating`/`burst_group_id` columns only; culling feature removed
checked: 2026-12-14
branch: simplify @ f56fbc5
cites: [backend_rust/src/models.rs:19, backend_rust/src/models.rs:79, backend_rust/src/models.rs:82, backend_rust/src/models.rs:85, backend_rust/src/db.rs:650, backend_rust/src/db.rs:654, backend_rust/src/db.rs:658, frontend/types.ts:53, frontend/types.ts:54]
---

# Cull

**Leftover.** Culling (pick/reject, star rating, burst grouping) was removed in `f56fbc5`: `routes/cull.rs`, its four `/cull/*` routes and the culling shortcuts are gone. Only the per-`Photo` columns `cull_status?`,`rating?`,`burst_group_id?` remain. **Not `is_favorite`,`is_trash`,`is_locked`.** **Do not implement against.**

## Why this shape

Columns kept on purpose: schema lives in `db.rs create_tables` with **no migration files**, so dropping columns risks existing libraries. Nothing writes them now; they are still read via `PHOTO_LIST_COLUMNS` and serialised `#[serde(default)]`.

## Shape

- `cull_status?` `models.rs:79`; `rating?` `:82`; `burst_group_id?` `:85`; `PHOTO_LIST_COLUMNS` `models.rs:19`; `ALTER TABLE` `db.rs:650`,`:654`,`:658` + indexes `idx_photos_cull_status`,`idx_photos_burst_group`; `frontend` `types.ts:53-54`. No route, no UI.

## Connected to

- **owns:** nothing.
- **owned-by:** `Photo`.
- **joins:** `photos`,`PHOTO_LIST_COLUMNS`,`frontend` `Photo` type.
- **looks-like-but-is-not:** `is_favorite`,`is_trash`,`is_locked`,`event`,`editing`.

## If you change this

- **Hits:** dropping the columns → `Photo`,`photos`,`PHOTO_LIST_COLUMNS`,`db.rs` indexes, `tests.rs` reliability-schema test, `frontend/types.ts`, `CURRENT_SCHEMA_VERSION`.
- **Does not hit:** routes (none), UI (none), `auth`,`vault`,`video_projects`,`album`,`background_jobs`.

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | columns on `Photo` only |
| `frontend` | optional fields on `Photo` type only |

## See

- Source: `backend_rust/src/models.rs:79`, `backend_rust/src/db.rs:650`. Removal: commit `f56fbc5`.
