---
type: object
cluster: organization
universe: live
status: verified
entity: no `Memory` struct; `memories` in `routes/albums.rs` `get_memories_highlights`; `/albums/memories/highlights`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/routes/albums.rs, backend_rust/src/routes/mod.rs, backend_rust/src/models.rs:152, backend_rust/src/services/stories.rs]
---

# Memory

Product "memories"; **no `Memory` struct/table.** `memories` `get_memories_highlights` `routes/albums.rs`; `/albums/memories/highlights`. **not `memory` vault,not `story`,not `album`,not `event`.** Smart memories/highlights over `photos`. 

## Why this shape

Memories highlights from photos; `albums`. `get_memories_highlights`. No `Memory` model. `memory` `leftover`? corrected `live`. Not claiming algorithm. 

## Shape

- `routes/albums.rs` `get_memories_highlights`,`routes/mod.rs` `/albums/memories/highlights`. `Album.is_smart`/`smart_type`,`photos`,`event`,`story`. No `Memory`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `routes/albums`,`album`.
- **joins:** `Photo`,`Album`,`Event`,`Story`.
- **looks-like-but-is-not:** `story`,`event`,`album`,`memory vault`,`LifeOS memory`,`knowledge`.

## If you change this

- **Hits:** `routes/albums`,`memories`,`Album`,`Photo`,`Event`,`Story`,`frontend`. 
- **Does not hit:** `story`,`auth`,`vault`,`background_jobs`,`photos_fts`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/albums`,`Album`,`Photo` |
| `frontend` | memories UI |

## See

- Source: `backend_rust/src/routes/albums.rs`, `backend_rust/src/models.rs`.
