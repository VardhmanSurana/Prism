---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/media/photo.md, ../objects/media/video.md, ../objects/people/face.md, ../objects/people/pending-face.md, ../objects/people/person.md, ../objects/ai/onnx-model.md, ../objects/search/embedding.md]
produces: [../objects/people/face.md, ../objects/people/pending-face.md, ../objects/people/person.md, ../objects/people/photo-person.md, ../objects/people/face-clustering.md]
---

# scan-faces

Movement: detect faces → embed → `pending_faces`/`faces` → cluster `people`. `video_faces_scanned`. **not `auth`,not `photos_fts`,not `NLE`.** `routes/people`,`services/face_engine`,`face_clustering`. 

## Input → Movement → Output

**Input** `Photo`, video, `video_faces_scanned`, `people settings`, face model. **Movement** `scan_photo_faces`,`get_photo_faces`,`trigger_clustering`,`submit_pending_face_feedback`,`face_engine`,`face_clustering`,**ArcFace 512-d**,thresholds. **Output** `faces`,`pending_faces`,`people`,`photo_people`,`Person`,`Face`. `PERSON_SEED_MIN_CONFIDENCE=0.85`,`MIN_CORROBORATING_PHOTOS=2`,`FACE_MATCH_THRESHOLD=0.45`,`FACE_UNCERTAIN_MATCH_THRESHOLD=0.33`. `video_faces_scanned`. 

## Why this shape

Local ONNX; uncertain triage `pending_faces`; cluster. `person.face_embedding`,`face.embedding_json`,`photo_people`. not claim full algorithm. 

## Steps

1. `routes/people.rs:437` `scan_photo_faces`; `:372` `get_photo_faces`; `:353`,`:361`,`:494`,`:573`. 
2. `services/face_engine`,`face_clustering`,`onnx`. `faces`,`pending_faces`,`people`,`photo_people`. 
3. `video_faces_scanned`,`people_settings`. `get_people_settings`,`save_people_settings`,`trigger_face_sync`. 
4. **`processes/index`.** Citations `routes/people`,`services/face_*`,`db.rs`. 

## If you change this

- **Hits:** `Photo`,`faces`,`pending_faces`,`people`,`photo_people`,`face_engine`,`face_clustering`,`routes/people`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `auth`,`vault`,`photos_fts`,`background_jobs`(worker uses),`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/people`,`face_engine`,`face_clustering`,`onnx`,`db` |
| `frontend` | People,`pending`,`tag-face` |

## See

- Objects `../objects/people/`. Source `backend_rust/src/routes/people.rs`,`backend_rust/src/services/face_engine.rs`,`backend_rust/src/services/face_clustering.rs`.
