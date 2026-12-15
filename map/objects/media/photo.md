---
type: object
cluster: media
universe: live
status: verified
entity: backend_rust/src/models.rs:23 (Photo); table `photos` (backend_rust/src/db.rs:338)
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs:13, backend_rust/src/models.rs:23, backend_rust/src/models.rs:105, backend_rust/src/models.rs:114, backend_rust/src/models.rs:119, backend_rust/src/db.rs:338, frontend/types.ts:1]
---

# Photo

Product "photo"; code `Photo`, table `photos`. **Video is not a separate type** — same `Photo`/`photos`, `is_video()`. One row per media asset; source-of-truth. Frontend `Photo` `frontend/types.ts:1` **diverges** (snake+camel aliases, `type?:'image'|'video'`, extra `pix_fmt`/`color_range`/`people`/`summary`); backend wins.

## Why this shape

Single `photos` row carries identity + filesystem + EXIF + organization + derived search + editing state; `PHOTO_LIST_COLUMNS` `models.rs:13` deliberately omits huge `embedding`,`embedding_blob`,`ocr_bboxes`,`adjustments_json` from grid; **`ocr_text` kept**; detail route reads `ocr_bboxes`/`adjustments_json` off disk. `#[serde(default)]`/`#[sqlx(default)]` on newer fields for old rows. `PHOTO_LIST_COLUMNS` narrower than `SELECT *` for SQLite overflow.

## Shape

- Identity `id` i64 PK + `uuid?`, `filename`, `path`, `url?`, `device_id?`, `is_external`, `hash?`, `phash?`, `content_type`, `mime_type`, `file_type` (`"video"`→`is_video`, MIME `video/` fallback `models.rs:114`), `file_size?`.
- `key()` `models.rs:105` = `uuid` else `id`. `normalize_display_fields()` `models.rs:119` sets `/api/v1/photos/{key}/thumbnail`, `/animated`, `/motion`, `date_taken`←`upload_date`, `date`←`date_taken`. **`motion_video_path` `#[serde(skip_serializing)]`, `motion_video_url` computed.**
- Media `width`,`height`,`aspect_ratio`, `duration?`,`fps?`,`codec?`,`audio_codec?`,`rotation?`, `animated_url?`, `is_motion_photo`,`motion_video_path?`,`motion_video_url?`, `video_faces_scanned`. `pix_fmt`/`color_range` not in backend `Photo` (frontend-only).
- EXIF `date?`,`date_taken?`,`upload_date?`,`city?`,`state?`,`country?`,`latitude?`,`longitude?`,`location?`,`exif_make?`,`exif_model?`,`exif_focal_length?`,`exif_iso?`.
- Derived `caption?`,`ai_summary?`,`auto_tags?`,`ocr_text?`,`ocr_bboxes?`,`blur_score?`, `embedding`,`embedding_blob` (omitted `PHOTO_LIST_COLUMNS`).
- Org `is_favorite`,`is_locked`,`is_trash`, `event_id?`, `cull_status?`,`rating?`,`burst_group_id?`, `missing_since?`,`last_verified?`. (`is_locked` vault ≠ `auth`; trash ≠ missing.) Editing `adjustments_json?` (not in `PHOTO_LIST_COLUMNS`).
- Citations `models.rs:23-101`; table `db.rs:338`. Comment vs code disagreement: comment says `embedding` 768-float JSON + `embedding_blob` ~3KB f32 "never consumed by grid" + `adjustments_json` absent detail-only; code confirms `#[serde(skip_serializing)]` motion + `motion_video_url`. **Not claiming full `photos` DDL columns beyond struct + `PHOTO_LIST_COLUMNS`.**

## Connected to

- **owns:** `PHOTO_LIST_COLUMNS`; `key()`; `is_video()`; `normalize_display_fields()`.
- **owned-by:** `photos` table; `importer`; `watcher`.
- **joins:** `photo_albums`→`album`, `photo_people`→`person`, `faces.photo_id`, `event_id`→`event`, `photos_fts`, `prism_hnsw` embedding, `background_jobs` photo, `adjustments_json`, `cull`.
- **looks-like-but-is-not:** `video`(same `Photo`; NLE `video_project` separate `video_projects`), `frontend Photo`(not source), `album`, `external-location`, `motion-video`(not own row), `ghost` doc entries.

## If you change this

*First-order only; not exhaustive — re-run `python -I _tools/links.py` + `grep`. Source wins.*
- **Hits:** `PHOTO_LIST_COLUMNS` consumers (`routes/photos/listing.rs`, explore, insights); `key()` thumbnail/`/animated`/`/motion` URLs; `is_video()` `routes/video.rs`,`services/video_*`,`frontend`; `photos_fts` triggers + reindex; `prism_hnsw`/`embeddings`; `adjustments_json` `editing`; `cull`; `services/importer.rs`,`thumbnail.rs`,`exif.rs`,`motion_photo.rs`,`xmp.rs`; `frontend` `Photo` + `apiFetch`. Schema change needs `db.rs create_tables` + `CURRENT_SCHEMA_VERSION` bump + **no migration files** + back-compat `#[serde(default)]`.
- **Does not hit:** `album`/`person`/`event` rows (only `photo_*`/`event_id` joins), `video_projects`(NLE, separate), `background_jobs_v2` schema, `auth`, `vault` key, `settings`, `map/`, `.agents/skills`, `prism-server` packaging. **`motion_video_path` not serialized; `motion_video_url` computed.**

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | owns; `models.rs`,`db`,`routes/photos`,`routes/video`,`services/importer`,`thumbnail`,`exif`,`xmp`,`motion_photo`,`vector_index`,`embeddings`,`worker` read/write |
| `frontend` | reads via `/api/v1`, `apiFetch`,`Photo`,`PhotoGrid`,`ImageEditor`,`nleStore`; not source |
| `cli` | REST read |
| `prism-server` | served Docker; not source |

## See

- Source: `backend_rust/src/models.rs:23`, `backend_rust/src/db.rs:338`, `frontend/types.ts:1`.
