---
type: object
cluster: search
universe: live
status: verified
entity: `Photo.caption`/`ai_summary`/`auto_tags`; `photos_fts`; `routes/photos_ai.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs, backend_rust/src/models.rs:14, backend_rust/src/db.rs:535, backend_rust/src/routes/photos_ai.rs, backend_rust/src/routes/photos/mod.rs]
---

# Caption Tags

Product caption/ai summary/tags; no struct; `Photo.caption`,`ai_summary`,`auto_tags`. `photos_fts`. **not `ocr`,`event.summary`,`story`.** AI outputs. `routes/photos_ai`. 

## Why this shape

Searchable derived text; `caption`,`ai_summary`,`auto_tags`,`ocr_text`; `PHOTO_LIST_COLUMNS`; `photos_fts`. `/photos/caption`,`/summary`,`/detect`. `ai` in-process ONNX. Not claiming model output format. 

## Shape

- `caption?`,`ai_summary?`,`auto_tags?`,`PHOTO_LIST_COLUMNS`,`photos_fts`,`Photo`. `routes/photos_ai` `/caption`,`/detect`,`/summary`,`caption_photo`,`get_summary`,`detect_photo`. `ai`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `Photo`,`photos_ai`,`ai`.
- **joins:** `photos_fts`,`PHOTO_LIST_COLUMNS`,`search`,`ocr`,`event` separate `summary`,`story` `ai_summary` no.
- **looks-like-but-is-not:** `ocr`,`event.summary`,`story`,`memory`,`album`.

## If you change this

- **Hits:** `Photo`,`photos`,`photos_fts`,`PHOTO_LIST_COLUMNS`,`photos_ai`,`search`,`frontend`,`ai`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `ocr`,`event`,`story`,`memory`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `Photo`,`routes/photos_ai`,`ai`,`photos_fts` |

## See

- Source: `backend_rust/src/models.rs`, `backend_rust/src/db.rs`, `backend_rust/src/routes/photos_ai.rs`.
