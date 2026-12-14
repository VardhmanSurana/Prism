---
type: object
cluster: people
universe: live
status: verified
entity: backend_rust/src/db.rs (`photo_people` table); `faces.person_id`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs, backend_rust/src/db.rs:169, backend_rust/src/db.rs:467, backend_rust/src/routes/people.rs, backend_rust/src/routes/photos/mod.rs]
---

# Photo Person

Product join; table `photo_people`. `Photo`↔`Person`. **not `faces`,`pending_faces`,`photo_albums`.** 

## Why this shape

Many-to-many photo-person; `confidence`,`face_box_json`,`PK(photo_id,person_id)`,`idx_photo_people_person`. `faces.person_id`. `tag-face`. 

## Shape

- `photo_people` `photo_id`,`person_id`,`confidence` default 1.0,`face_box_json?`,PK,`db.rs:169`,`:467`. `routes/people`,`routes/photos` `/tag-face`. `faces`. 

## Connected to

- **owns:** `photo_people`.
- **owned-by:** `Photo`,`Person`.
- **joins:** `photos`,`people`,`faces`,`frontend`.
- **looks-like-but-is-not:** `faces`,`pending_faces`,`photo_albums`,`photo_people`.

## If you change this

- **Hits:** `photo_people`,`Person`,`Photo`,`routes/people`,`routes/photos`,`faces`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `User`,`auth`,`photos_fts`,`background_jobs`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`routes/people`,`routes/photos` |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/routes/people.rs`.
