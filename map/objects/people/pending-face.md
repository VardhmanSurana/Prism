---
type: object
cluster: people
universe: live
status: verified
entity: backend_rust/src/db.rs:238 (`pending_faces` table); `routes/people.rs` `submit_pending_face_feedback`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:238, backend_rust/src/routes/people.rs:353, backend_rust/src/routes/people.rs:361, backend_rust/src/routes/people.rs:573, backend_rust/src/services/face_clustering.rs]
---

# Pending Face

Product "pending face"; table `pending_faces`. Human triage queue. **not `faces`,`photo_people`.** `pending_faces`→`faces`→`people`. 

## Why this shape

Uncertain/unmatched faces queued for review; `face_embedding`,`match_score`,`person_id?`. `FACE_UNCERTAIN_MATCH_THRESHOLD=0.33`,`FACE_MATCH_THRESHOLD=0.45`,`PERSON_SEED_MIN_CONFIDENCE=0.85`,`MIN_CORROBORATING_PHOTOS=2`. `submit_pending_face_feedback`. 

## Shape

- `pending_faces` `db.rs:238`: `id`,`photo_id`,`person_id?`,`face_embedding?`,`match_score?`,`created_at`. 
- `routes/people.rs:353` `list_pending_faces`,`:361` `get_pending_faces`,`:573` `submit_pending_face_feedback`,`:494` `trigger_clustering`. `services/face_clustering`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** `pending_faces`.
- **owned-by:** `face_clustering`,`routes/people`.
- **joins:** `Face`,`Person`,`Photo`,`submit_pending_face_feedback`,`trigger_clustering`.
- **looks-like-but-is-not:** `faces`,`photo_people`,`Person`,`vector_index`.

## If you change this

- **Hits:** `pending_faces`,`faces`,`Person`,`face_clustering`,`routes/people`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `User`,`auth`,`photos_fts`,`background_jobs`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`routes/people`,`face_clustering` |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/routes/people.rs`, `backend_rust/src/services/face_clustering.rs`.
