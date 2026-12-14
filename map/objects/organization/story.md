---
type: object
cluster: organization
universe: live
status: verified
entity: backend_rust/src/routes/stories.rs; backend_rust/src/services/stories.rs
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/routes/stories.rs:24, backend_rust/src/routes/stories.rs:86, backend_rust/src/services/stories.rs:8, backend_rust/src/services/stories.rs:182, backend_rust/src/models.rs:165, backend_rust/src/routes/mod.rs]
---

# Story

Product "story"; no `Story` struct; `routes/stories.rs`,`services/stories.rs`. `generate_story`,`get_event_story`,`build_event_context`,`generate_story_for_context`. **not `memory`,`event`,`album`.** AI-generated narrative. 

## Why this shape

Story generation from event/context; `event`; `Event`; `album`. `/api/v1`. `services/stories`. Not claiming output schema not read; `stories.rs`. 

## Shape

- `routes/stories.rs:24` `generate_story`; `:86` `get_event_story`. `services/stories.rs:8` `build_event_context`; `:182` `generate_story_for_context`. `Event`,`photos`. `routes/mod`. 

## Connected to

- **owns:** nothing separate.
- **owned-by:** `routes/stories`,`services/stories`.
- **joins:** `Event`,`Photo`,`memory`,`album`,`ai`.
- **looks-like-but-is-not:** `memory`,`event`,`album`,`summary`,`ai_summary`.

## If you change this

- **Hits:** `routes/stories`,`services/stories`,`Event`,`Photo`,`ai`,`frontend`,`event`. 
- **Does not hit:** `memory`,`Album`,`Person`,`photos_fts`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/stories`,`services/stories`,`Event`,`Photo`,`ai` |
| `frontend` | stories UI |

## See

- Source: `backend_rust/src/routes/stories.rs`, `backend_rust/src/services/stories.rs`.
