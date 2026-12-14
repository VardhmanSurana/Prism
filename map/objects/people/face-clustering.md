---
type: object
cluster: people
universe: live
status: verified
entity: backend_rust/src/services/face_clustering.rs; `routes/people.rs` `trigger_clustering`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/face_clustering.rs, backend_rust/src/routes/people.rs:494, backend_rust/src/routes/people.rs:573, backend_rust/src/db.rs, backend_rust/src/services/face_engine.rs]
---

# Face Clustering

Product service; no struct; `services/face_clustering.rs`. Cluster `pending_faces`→`faces`→`people`. `trigger_clustering`,`submit_pending_face_feedback`. **ArcFace 512-d.** 

## Why this shape

Group faces into `Person`; thresholds `FACE_MATCH_THRESHOLD=0.45`,`FACE_UNCERTAIN_MATCH_THRESHOLD=0.33`,`PERSON_SEED_MIN_CONFIDENCE=0.85`,`MIN_CORROBORATING_PHOTOS=2`; unknown/weak unassigned; human triage `pending_faces`. `Person` minted. Not claiming full algorithm beyond read. 

## Shape

- `services/face_clustering.rs`,`routes/people.rs:494` `trigger_clustering`,`:573` `submit_pending_face_feedback`. `pending_faces`,`faces`,`people`,`face_embedding`,`embedding_json`,`match_score`,`confidence`. `face_engine`. `photo_people`. 

## Connected to

- **owns:** nothing; service.
- **owned-by:** `AppState`,`routes/people`.
- **joins:** `Person`,`Face`,`pending-face`,`photo-person`,`vector_index`,`onnx`.
- **looks-like-but-is-not:** `vector_index`,`embeddings`,`auth`,`pending_faces` table vs service.

## If you change this

- **Hits:** `Person`,`faces`,`pending_faces`,`photo_people`,`routes/people`,`face_engine`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `User`,`auth`,`vault`,`photos_fts`,`background_jobs`(uses worker),`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/face_clustering`,`routes/people`,`face_engine`,`db` |

## See

- Source: `backend_rust/src/services/face_clustering.rs`, `backend_rust/src/routes/people.rs`.
