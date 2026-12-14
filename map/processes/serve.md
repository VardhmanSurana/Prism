---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/auth/user.md, ../objects/auth/auth-session.md, ../objects/auth/api-key.md, ../objects/media/photo.md, ../objects/settings/setting.md, ../objects/settings/capability.md, ../objects/jobs/background-job.md, ../objects/search/photos-fts.md, ../objects/search/vector-index.md]
produces: []
---

# serve

Movement: Axum REST `/api/v1` + SPA static + auth + SSE/REST → responses. **Local-first; no cloud; `/api/v1`; `WEB_STATIC_DIR`.** `main.rs`,`routes/mod.rs`,`frontend services apiFetch/platformFetch`, `prism-server`. 

## Input → Movement → Output

**Input** HTTP `/api/v1/*` (+ auth), `PORT`/`HOST`, `DATABASE_URL`, `WEB_STATIC_DIR`, `API_KEY`, `MODELS_DIR`, `GPU_MODE`; frontend `getApiBase`. **Movement** `tokio` Axum; `AppState`; routes; `tower-http` cors/fs/trace/compression; `init_db`; nested `/api/v1`; non-API fallthrough `index.html` SPA; `normalize_display_fields`; `apiFetch` attaches session/media token own-server. **Output** JSON `Photo` etc; static SPA; swagger `utoipa`; SSE `tokio-stream`. `produces: []` (no object mutation by serve itself). 

## Why this shape

Same backend for web/desktop/Docker; `/api/v1`; `PHOTO_LIST_COLUMNS`; `prism-server` serves `WEB_STATIC_DIR` `index.html`; loopback+auth; `apiFetch` token only own server; **not source** `frontend/dist`. Not claiming every route; `routes/mod.rs`. 

## Steps

1. `main.rs` `tokio::main`, `tracing`, `init_db`, `AppState`, `next_state_id`, `mimalloc`, `RUST_LOG`. 
2. `routes/mod.rs` `.nest("/api/v1", …)` `routes/mod.rs:959`; routes `/photos`,`/auth`,`/albums`,`/people`,`/nle`,`/vault`,`/jobs`,... `routes/mod.rs:1029`. 
3. `PORT=8269`,`HOST`,`DATABASE_URL`,`WEB_STATIC_DIR`,`UPLOAD_DIR`,`THUMBNAILS_DIR`,`MODELS_DIR`,`API_KEY`,`GPU_MODE`. 
4. `frontend` `getApiBase` `127.0.0.1:8269`,`VITE_API_BASE`,`localStorage prism_server_url`; `services/apiFetch.ts`,`apiClient`,`platformFetch`; `apiFetch` `isOwnServer`,`AUTH_PATHS`,`withMediaToken`. 
5. `prism-server/Dockerfile`,`docker-compose`, `WEB_STATIC_DIR`,`/data`, SPA fallthrough. `frontend` build `frontend/dist`. Citations `main.rs`,`routes/mod.rs`,`frontend`,`prism-server`. 

## If you change this

- **Hits:** `AppState`,`routes/mod.rs`,`routes/*`,`apiFetch`,`getApiBase`,`PORT`,`WEB_STATIC_DIR`,`auth`,`apiFetch`,`prism-server`,`frontend/dist`. `CURRENT_SCHEMA_VERSION` if `init_db`. 
- **Does not hit:** `Photo` row content unless route, `vault` unless vault, `background_jobs` unless job, `.agents/skills`,`map/`,`docs`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `main`,`routes`,`services`,`db`,`WEB_STATIC_DIR` |
| `frontend` | `apiFetch`,`apiClient`,`getApiBase`,`platformFetch`,`frontend/dist` |
| `cli` | REST `PRISM_API_URL` |
| `prism-server` | Docker `WEB_STATIC_DIR` SPA |

## See

- Source: `backend_rust/src/main.rs`, `backend_rust/src/routes/mod.rs`, `frontend/services/apiFetch.ts`, `frontend/constants.ts`, `prism-server/docker-compose.yml`, `prism-server/Dockerfile`.
