---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/media/photo.md, ../objects/search/photos-fts.md, ../objects/search/vector-index.md, ../objects/search/embedding.md, ../objects/search/ocr.md, ../objects/search/caption-tags.md, ../objects/people/face.md, ../objects/ai/onnx-model.md, ../objects/jobs/background-job.md]
produces: [../objects/search/photos-fts.md, ../objects/search/vector-index.md, ../objects/search/embedding.md, ../objects/search/ocr.md, ../objects/search/caption-tags.md]
---

# index

Movement: update derived search. **`photos_fts` FTS5 trigram + `prism_hnsw` HNSW + embeddings + OCR + caption/ai tags.** **`LIKE` fallback.** `photos` triggers + `vector_index`. **not `import`,not `edit`,not `scan-faces`.** 

## Input → Movement → Output

**Input** `photos`, `Photo` fields, `embedding*`, `ocr`,`caption`,`ai_summary`,`auto_tags`,`city/state/country`,`filename`. **Movement** `create_search_index`,`photos_fts_*` triggers,`vector_index`,`embeddings`,`siglip`,`embedding_gemma2`,`ocr_engine`,`worker`,`analyzer`,`background_jobs`. **Output** `photos_fts`,`prism_hnsw`,`embedding`,`embedding_blob`,`ocr_text`,`caption`,`ai_summary`,`auto_tags`. hybrid `LIKE`. 

## Why this shape

Lexical + semantic; external content; no copy. `PHOTO_LIST_COLUMNS` omits heavy embedding. `prism_hnsw`. not claim embedding model details. 

## Steps

1. `db.rs:534` `photos_fts` `tokenize='trigram'`,triggers; `LIKE`. 
2. `vector_index`,`embedding`,`embedding_blob`,`services/embeddings`,`siglip`,`embedding_gemma2`,`EMBEDDING_DIM=768`. `prism_hnsw`. 
3. `services/ocr_engine`,`photos_ai`,`caption`,`ai_summary`,`auto_tags`. 
4. `worker`,`scheduler`,`background_jobs`. **`processes/scan-faces`.** Citations `db.rs`,`services`,`routes`. 

## If you change this

- **Hits:** `photos`,`photos_fts`,`triggers`,`LIKE`,`prism_hnsw`,`embedding`,`ocr`,`caption`,`PHOTO_LIST_COLUMNS`,`worker`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `original`,`video_projects`,`auth`,`vault`,`face`clustering separate,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`vector_index`,`embeddings`,`siglip`,`ocr`,`photos_ai`,`worker`,SQLite FTS5 |
| `frontend` | search |

## See

- Objects `../objects/search/`. Source `backend_rust/src/db.rs`,`backend_rust/src/services/vector_index.rs`,`backend_rust/src/services/embeddings.rs`.
