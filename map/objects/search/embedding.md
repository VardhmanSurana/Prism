---
type: object
cluster: search
universe: live
status: verified
entity: `Photo.embedding`/`embedding_blob`; `backend_rust/src/services/embeddings.rs`,`siglip.rs`,`embedding_gemma2.rs`,`vector_index.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs, backend_rust/src/models.rs:14, backend_rust/src/services/vector_index.rs, backend_rust/src/services/embeddings.rs, backend_rust/src/services/siglip.rs, backend_rust/src/services/embedding_gemma2.rs]
---

# Embedding

Product embedding; no struct; `Photo.embedding`,`embedding_blob`. **`embedding` 768-float JSON + `embedding_blob` ~3KB f32** `EMBEDDING_DIM=768`. **not `face_embedding`.** Omitted `PHOTO_LIST_COLUMNS`. 

## Why this shape

Semantic vector for HNSW; two storage forms; `PHOTO_LIST_COLUMNS` omits for grid; detail route; SigLIP/embedding-gemma; in-process ONNX; `vector-index`. Not claiming model details not read. 

## Shape

- `embedding`,`embedding_blob` on `photos`; `PHOTO_LIST_COLUMNS` `:14` omits. `services/vector_index::decode_blob_to_f32_vec` little-endian f32. `services/embeddings`,`siglip`,`embedding_gemma2`,`onnx`. `prism_hnsw`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `Photo`,`vector-index`.
- **joins:** `vector-index`,`prism_hnsw`,`siglip`,`embedding_gemma2`,`onnx`,`search`,`photos-fts`.
- **looks-like-but-is-not:** `face_embedding`,`embedding_json`,`photos_fts`,`caption`,`ai_summary`,`ocr`,`auto_tags`.

## If you change this

- **Hits:** `Photo`,`photos`,`vector-index`,`prism_hnsw`,`embeddings`,`siglip`,`PHOTO_LIST_COLUMNS`,`import`,`search`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `photos_fts`,`face_embedding`,`pending_faces`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `Photo`,`vector_index`,`embeddings`,`siglip`,`embedding_gemma2`,ONNX |

## See

- Source: `backend_rust/src/models.rs`, `backend_rust/src/services/vector_index.rs`, `backend_rust/src/services/embeddings.rs`.
