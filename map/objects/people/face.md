---
type: object
cluster: people
universe: live
status: verified
entity: backend_rust/src/db.rs:177 (`faces` table); `services/face_engine.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:177, backend_rust/src/services/face_engine.rs, backend_rust/src/services/face_clustering.rs, backend_rust/src/routes/people.rs, backend_rust/src/models.rs:88]
---

# Face

Product "face"; no `Face` struct in `models.rs`; table `faces`. `services/face_engine`,`face_clustering`. **not `Person`,`pending_face`,`photo_people`.** 

## Why this shape

Detected face on a `Photo`; optional `person_id`; `confidence`,`box_json`,`embedding_json`,`created_at`,`ON DELETE CASCADE`. `Photo.video_faces_scanned`. `face_embedding`. 

## Shape

- `faces` `db.rs:177`: `id`,`photo_id`,`person_id?`,`confidence` default 1.0,`box_json?`,`embedding_json?`,`created_at`,FK `photos(id) ON DELETE CASCADE`. 
- `routes/people.rs:372` `get_photo_faces`,`:437` `scan_photo_faces`. `services/face_engine`,`face_clustering`. `Person`. `Photo.video_faces_scanned`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** `faces`.
- **owned-by:** `Photo`,`Person`,`face_engine`,`face_clustering`.
- **joins:** `Person`,`pending-face`,`photo-person`,`Photo`,`embedding_json`,`photos_fts` no.
- **looks-like-but-is-not:** `Person`,`pending_faces`,`photo_people`,`User`,`video_faces_scanned`(flag).

## If you change this

- **Hits:** `faces`,`Person`,`pending_faces`,`photo_people`,`routes/people`,`face_engine`,`face_clustering`,`Photo`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `User`,`auth`,`photos_fts`,`Album`,`Event`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`routes/people`,`face_engine`,`face_clustering`,`Photo` |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/services/face_engine.rs`, `backend_rust/src/routes/people.rs`.
