---
type: object
cluster: organization
universe: live
status: verified
entity: backend_rust/src/models.rs:165 (Event); table `events` (backend_rust/src/db.rs:213); `Photo.event_id`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs:165, backend_rust/src/db.rs:213, backend_rust/src/models.rs, backend_rust/src/routes/explore.rs, backend_rust/src/db.rs:248]
---

# Event

Product "event"; `Event`, table `events`; `Photo.event_id`. **not `telemetry_events`,`background_jobs` `events`,`event` crate.** `event_type` default `'trip'`. 

## Why this shape

Group photos into event (`trip`,...); `start/end`,`location`,`cover_photo_id`,`summary`. `Photo.event_id`. `events`. 

## Shape

- `Event` `models.rs:165`: `id`,`title`,`event_type`,`start_date?`,`end_date?`,`location?`,`cover_photo_id?`,`summary?`. `events` `db.rs:213` default `'trip'`. `Photo.event_id`. `PHOTO_LIST_COLUMNS`. `routes/explore`,`stories`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** `events`.
- **owned-by:** `routes/explore`,`stories`.
- **joins:** `Photo.event_id`,`cover_photo_id`,`photos`,`story`,`album`.
- **looks-like-but-is-not:** `telemetry_events`,`background_jobs`,`job event`,`album`,`story`,`memory`.

## If you change this

- **Hits:** `Event`,`events`,`Photo.event_id`,`routes/explore`,`stories`,`frontend`,`PHOTO_LIST_COLUMNS`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `telemetry_events`,`background_jobs`,`Album`,`Person`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `models`,`db`,`routes/explore`,`stories`,`Photo` |
| `frontend` | event UI |

## See

- Source: `backend_rust/src/models.rs`, `backend_rust/src/db.rs`, `backend_rust/src/routes/explore.rs`.
