---
type: object
cluster: search
universe: live
status: verified
entity: backend_rust/src/db.rs:535 (`photos_fts` FTS5 trigram); `create_search_index`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:530, backend_rust/src/db.rs:535, backend_rust/src/db.rs:543, backend_rust/src/models.rs:14, backend_rust/src/models.rs:24, backend_rust/src/routes/photos/listing.rs]
---

# photos_fts

Product FTS; SQLite **FTS5 trigram** virtual table `photos_fts`. **external-content** `content='photos'`,`content_rowid='id'`,`tokenize='trigram'`. Hybrid with HNSW `vector-index`. **degrades to `LIKE` if no FTS5.** `photos` triggers.

## Why this shape

Fast lexical search; external-content (only index stored); triggers keep sync; **non-fatal** fallback `LIKE` if table absent/FTS5 missing. Indexed `filename`,`caption`,`ai_summary`,`auto_tags`,`ocr_text`,`city`,`state`,`country`. Not separate content. `photos`. `docs/ARCHITECTURE` says trigram + `db.rs:414` stale → code `db.rs:535`. 

## Shape

- `CREATE VIRTUAL TABLE IF NOT EXISTS photos_fts USING fts5(filename, caption, ai_summary, auto_tags, ocr_text, city, state, country, content='photos', content_rowid='id', tokenize='trigram')`. `create_search_index` `db.rs:534`. 
- triggers `photos_fts_ai` AFTER INSERT ...; `db.rs:543`. insert/delete/update. `LIKE`. `PHOTO_LIST_COLUMNS`. `Photo`. `ocr_text`. 

## Connected to

- **owns:** `photos_fts`.
- **owned-by:** `photos`,`create_search_index`.
- **joins:** `Photo`,`caption`,`ai_summary`,`auto_tags`,`ocr`,`city/state/country`,`filename`,`LIKE`,`vector-index`,`search`.
- **looks-like-but-is-not:** `prism_hnsw`,`vector-index`,`LIKE`,`docs` stale `db.rs:414`, `embedding`.

## If you change this

- **Hits:** `photos`,`photos_fts`,`triggers`,`search route`,`LIKE`,`ocr`,`caption`,`PHOTO_LIST_COLUMNS`,`importer`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `prism_hnsw`,`embedding`,`auth`,`vault`,`video_projects`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`routes/photos`,`Photo`,`ocr`,`embeddings` no |
| `SQLite` | FTS5 |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/routes/photos/listing.rs`.
