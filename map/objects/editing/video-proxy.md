---
type: object
cluster: editing
universe: live
status: verified
entity: backend_rust/src/services/video_proxy.rs; `routes/nle.rs` `generate_proxy_video`,`get_proxy_status`; `frontend/services/videoProxy.ts`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/video_proxy.rs, backend_rust/src/routes/nle.rs, frontend/services/videoProxy.ts, backend_rust/src/services/video_thumb.rs]
---

# Video Proxy

Product proxy; `services/video_proxy`,`frontend/services/videoProxy`,`generate_proxy_video`,`get_proxy_status`. background smooth preview. **not `export`,not `thumbnail`,not `animated`.** 

## Why this shape

Background proxy generation; preview; `routes/nle`; `ffmpeg`. `video_proxy`,`video_thumb`,`frontend`. 

## Shape

- `services/video_proxy`,`routes/nle`,`generate_proxy_video`,`get_proxy_status`,`frontend/services/videoProxy`,`video_thumb`,`ffmpeg`. 

## Connected to

- **owns:** proxy files.
- **owned-by:** `routes/nle`,`services`,`frontend`.
- **joins:** `video-project`,`nle-timeline`,`Photo`,`export`,`video_thumb`.
- **looks-like-but-is-not:** `export`,`thumbnail`,`animated`,`motion`,`original`.

## If you change this

- **Hits:** `video_proxy`,`routes/nle`,`frontend`,`video_thumb`,`video-project`,`nle`. 
- **Does not hit:** `photos`,`photos_fts`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/video_proxy`,`routes/nle`,`video_thumb`,`ffmpeg` |
| `frontend` | `services/videoProxy`,NLE |

## See

- Source: `backend_rust/src/services/video_proxy.rs`, `backend_rust/src/routes/nle.rs`, `frontend/services/videoProxy.ts`.
