---
type: object
cluster: people
universe: live
status: verified
entity: backend_rust/src/models.rs:177 (Person); table `people` (backend_rust/src/db.rs:161); `routes/people.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs:177, backend_rust/src/db.rs:161, backend_rust/src/routes/people.rs:14, backend_rust/src/routes/people.rs:54, backend_rust/src/routes/people.rs:170, backend_rust/src/routes/people.rs:201, backend_rust/src/routes/people.rs:229, backend_rust/src/db.rs:169]
---

# Person

Product "person"; `Person`, table `people`. `photo_people`. **not `User`,not `auth`,not `Face`.** `routes/people.rs`. `frontend Photo.people`. 

## Why this shape

Person identity grouped from faces; `name`,`uuid`,`cover_face_thumbnail`,`face_embedding`; `photo_people`. list/get/rename/delete. `Person`. 

## Shape

- `Person` `models.rs:177`: `id`,`uuid?`,`name`,`cover_face_thumbnail?`,`face_embedding?`. `people` `db.rs:161`. 
- `routes/people.rs:14` `find_person_by_id_or_uuid`,`:54` `list_people`,`:170` `get_person_photos`,`:201` `rename_person`,`:229` `delete_person`,`:437` `scan_photo_faces`,`:494` `trigger_clustering`,`:573` `submit_pending_face_feedback`. 
- `photo_people`. `faces`. `pending_faces`. `PHOTO_LIST_COLUMNS` no `people`; `frontend Photo.people`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** `people`.
- **owned-by:** `face_clustering`,`face_engine`,`routes/people`.
- **joins:** `Face`,`pending-face`,`photo-person`,`Photo`,`face_embedding`,`vector`,`frontend`.
- **looks-like-but-is-not:** `User`/`UserRecord`,`auth`,`Face`,`photo_people`,`frontend people` not source.

## If you change this

- **Hits:** `Person`,`people`,`photo_people`,`faces`,`pending_faces`,`face_clustering`,`routes/people`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `User`,`auth`,`vault`,`Album`,`Event`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `models`,`db`,`routes/people`,`face_clustering`,`face_engine` |
| `frontend` | People, `Photo.people`,`cover_face_thumbnail` |

## See

- Source: `backend_rust/src/models.rs`, `backend_rust/src/db.rs`, `backend_rust/src/routes/people.rs`.
