---
type: object
cluster: search
universe: live
status: verified
entity: backend_rust/src/services/vector_index.rs; `hnsw_rs`; `prism_hnsw*`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/vector_index.rs, backend_rust/src/models.rs:14, backend_rust/src/db.rs, backend_rust/src/services/embeddings.rs, backend_rust/src/services/siglip.rs]
---

# Vector Index

Product vector search; `VectorIndex`,`hnsw_rs` **HNSW**. `EMBEDDING_DIM=768`. Persisted `prism_hnsw`. **hybrid with `photos_fts`.** `services/vector_index`. 

## Why this shape

Semantic recall; in-memory HNSW + persisted dump; `embedding`; `prism_hnsw`. `MAX_NB_CONNECTION=16`,`MAX_LAYER=16`,`EF_CONSTRUCTION=200`,`DEFAULT_EF=100`,`DUMP_VERSION=1`,`DumpManifest`. `init_global`,`get_vector_index`. `OnceLock`. `RwLock`. `prism_hnsw` artifacts gitignored. 

## Shape

- `VectorIndex`,`VectorInner`,`hnsw_rs`, `EMBEDDING_DIM=768`,`decode_blob_to_f32_vec`. `DUMP_BASENAME="prism_hnsw"`, `prism_hnsw.hnsw.data`,`prism_hnsw.hnsw.graph`,`prism_hnsw.idmap`,`prism_hnsw.json`. `DumpManifest version/basename/count/max_photo_id`. `embedding`,`embedding_blob`. `services/embeddings`,`siglip`,`embedding_gemma2`. 
- `PHOTO_LIST_COLUMNS` omits `embedding`,`embedding_blob`. `photos_fts`. 

## Connected to

- **owns:** in-memory + `prism_hnsw` dump.
- **owned-by:** `AppState`,`services/vector_index`.
- **joins:** `embedding`,`embedding_blob`,`Photo`,`photos_fts`,`embeddings`,`siglip`,`embedding_gemma2`,`search`,`onnx`.
- **looks-like-but-is-not:** `photos_fts`,`face_embedding`,`face_clustering`,`models/`,`prism.db`,`library`.

## If you change this

- **Hits:** `embedding`,`embedding_blob`,`Photo`,`photos`,`services/embeddings`,`siglip`,`vector_index`,`prism_hnsw`,`search`,`import`,`frontend`,`PHOTO_LIST_COLUMNS`. 
- **Does not hit:** `photos_fts`,`face_embedding`,`face_clustering`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/vector_index`,`embeddings`,`siglip`,`Photo`,`db` |

## See

- Source: `backend_rust/src/services/vector_index.rs`, `backend_rust/src/services/embeddings.rs`, `backend_rust/src/models.rs`.
