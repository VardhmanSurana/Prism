---
type: object
cluster: search
universe: live
status: verified
entity: backend_rust/src/services/ocr_engine.rs; `Photo.ocr_text`/`ocr_bboxes`; `backend_rust/models/PaddleOCR`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/ocr_engine.rs, backend_rust/src/models.rs, backend_rust/src/models.rs:14, backend_rust/src/db.rs:535, backend_rust/src/routes/photos/metadata.rs]
---

# OCR

Product OCR; no struct; `services/ocr_engine`. `Photo.ocr_text`,`ocr_bboxes`. **`ocr_text` in `PHOTO_LIST_COLUMNS` + `photos_fts`; `ocr_bboxes` not in grid.** `PaddleOCR`. 

## Why this shape

Text in images searchable; `ocr_text`,`ocr_bboxes`; `PHOTO_LIST_COLUMNS` keeps `ocr_text`; `ocr_bboxes` detail; `photos_fts`. `services/ocr_engine`,`PaddleOCR`. Not claiming OCR pipeline details. 

## Shape

- `ocr_text?`,`ocr_bboxes?`; `ocr_bboxes` `#[serde(default)]`; `PHOTO_LIST_COLUMNS` `:14`; `photos_fts`. `routes/photos/metadata`. `models/ocr`,`PaddleOCR`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `Photo`,`services/ocr_engine`,`importer`.
- **joins:** `photos_fts`,`caption`,`ai_summary`,`auto_tags`,`search`,`PHOTO_LIST_COLUMNS`,`metadata`.
- **looks-like-but-is-not:** `caption`,`ai_summary`,`auto_tags`,`ocr` bbox vs text,`vector-index`,`PaddleOCR` model vs data.

## If you change this

- **Hits:** `Photo`,`photos`,`photos_fts`,`PHOTO_LIST_COLUMNS`,`ocr_engine`,`metadata`,`frontend`,`search`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `vector-index`,`face`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/ocr_engine`,`Photo`,`routes/photos/metadata`,`photos_fts` |

## See

- Source: `backend_rust/src/services/ocr_engine.rs`, `backend_rust/src/models.rs`, `backend_rust/src/db.rs`.
