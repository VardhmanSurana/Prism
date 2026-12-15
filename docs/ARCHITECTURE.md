# Architecture

Prism is a privacy-first, local-only desktop photo and video library application. This document describes the system architecture, design decisions, and data flow. For an overarching guide to the broader multi-surface platform, CLI, and P2P network, see the [Prism Ecosystem Guide](ECOSYSTEM.md).

## Overview

<p align="center">
  <img src="diagrams/system-architecture.svg" alt="Prism System Architecture" width="100%" />
</p>

## Core Design Principles

### 1. Local-first
All data stays on the user's machine. No cloud dependencies, no external API calls for core features. The application works completely offline.

### 2. Desktop-native
Tauri v2 provides a lightweight, secure native shell. The frontend runs in a WebView, while the backend is a native Rust process.

### 3. High-performance Backend
Rust (Axum) runs as the core backend with in-process ONNX/ML inference. The backend handles all media processing, database operations, and AI tasks.

### 4. SQLite WAL
Write-Ahead Logging (`PRAGMA journal_mode = WAL`, `synchronous = NORMAL`) for concurrent read/write performance. Search is a hybrid of tokenised SQL matching and in-memory HNSW vector recall — see [ML/AI Pipeline](#mlai-pipeline). Lexical matching is backed by an **FTS5 trigram** virtual table (`photos_fts`, `db.rs:809`) with insert/delete/update triggers; it degrades to the old `LIKE` scan when the build lacks FTS5.

### 5. REST API
Frontend communicates with backend via HTTP REST API. This enables web mode (browser) and desktop mode (Tauri) with the same backend.

### 6. Opt-in AI
All AI features are behind feature flags, disabled by default. AI models run in-process or via local llama-server instances.

### 7. Single-writer AI pipeline
Heavy processing is parallelised across a bounded set of worker tasks (default 2, `WORKER_CONCURRENCY`, max 8), and heavyweight in-process models share a global inference slot. This keeps throughput up while still bounding resource use on a desktop machine — see [Background Worker Pipeline](#background-worker-pipeline).

## Frontend Architecture

### Component Hierarchy

<p align="center">
  <img src="diagrams/frontend-component-hierarchy.svg" alt="Frontend Component Hierarchy" width="100%" />
</p>

### State Management

Zustand v5 stores live in `store/`. Note that **the photo list is not in a store** —
gallery state is ordinary React state (see *Gallery data path* below).

| Store | File | Purpose |
|-------|------|---------|
| `jobsStore` | `store/jobsStore.ts` | Background job list and status counts |
| `nleStore` | `store/nleStore.ts` | Video editor (NLE), composed of project/timeline/playback/ui/history/actions slices |
| `editStore` | `store/editStore.ts` | Image editor adjustment clipboard |
| `editDraftStore` | `store/editDraftStore.ts` | Editor drafts persisted to `localStorage` per photo |
| `uiStore` | `store/uiStore.ts` | UI state (sidebar, modals, theme, editor zoom) |
| `settingsStore` | `store/settingsStore.ts` | App settings |
| `syncStore` | `store/syncStore.ts` | Scan/sync progress |
| `galleryLayoutStore` | `store/galleryLayoutStore.ts` | Grid layout mode |
| `capabilitiesStore` | `store/capabilitiesStore.ts` | Model load/unload state |
| `aiLoadingStore` | `store/aiLoadingStore.ts` | Busy flag for in-flight AI operations |
| `mobileStore` | `store/mobileStore.ts` | Mobile pairing, backup queue, offline-cache switch and cached-media count; re-exports `uploadWithProgress` from `services/backupUpload.ts` |
| `safeModeStore` | `store/safeModeStore.ts` | Persisted safe-mode flag |
| `videoPlayerStore` | `store/videoPlayerStore.ts` | Video player state |

Store convention: each store calls `fetch` or `apiClient` directly; there are no shared
selectors, and components typically subscribe by destructuring the whole store object,
which re-renders on any field change.

### Server-Client Transport

Three mechanisms coexist, and it is worth knowing which one serves which need:

- **SSE** on `/api/v1/settings/events` via the `EventService` singleton
  ([`services/EventService.ts:92`](file:///home/vardhmans/Projects/Prism/frontend/services/EventService.ts#L92)),
  with a manual fan-out registry and 5s backoff reconnect. Carries `new_photo`,
  `photo_updated`, `photo_trashed`, `status`, `background_job_status`, and `library_reset`.
- **Polling** for job progress — `ActivityCenter` and `DashboardView` hit `/api/v1/jobs`
  every 2–8s. This overlaps with the SSE job events.
- **NDJSON streaming** for agent chat, via manual `fetch` + `response.body.getReader()`.

No Tauri events are used for data flow; Tauri's only runtime responsibility is spawning the
backend as a sidecar when port 8269 is idle ([`src-tauri/src/lib.rs:16-39`](file:///home/vardhmans/Projects/Prism/frontend/src-tauri/src/lib.rs#L16-L39); port check at line 11).

Tauri's WebView has no service workers, so offline media is a hand-rolled cache instead:
`services/offlineMediaCache.ts` keeps media blobs in IndexedDB (`prism-offline-cache`,
200 entries, 7-day expiry, LRU eviction). `components/ui/LazyImage.tsx` writes every image
that loads into it and, when a request fails, re-serves the cached blob through an object
URL. The cache is skipped while `mobileStore.offlineCacheEnabled` is false.

### Routing Model

There is a `BrowserRouter` but **no `<Routes>` table**. `currentView` is derived from
`location.pathname.split('/')[1]`, defaulting to `gallery`, and `setCurrentView` simply
calls `navigate('/<view>')`. `components/layout/MainContent.tsx` is a `switch (currentView)`
over the 14 `ViewMode` strings defined in `types.ts:117`. Unknown paths render `NotFound`.

Two URL modes bypass the app shell entirely: `/share/*` → `SharePortalView`, and
`?view=quicklook` → `QuickLookView`. The editors (ImageEditor, VideoEditor, MobileEditor)
are **not views** — they mount inside the `Lightbox` modal.

### View Modes

Every dedicated view below is `React.lazy`-imported in `MainContent.tsx`.

| ViewMode | Component | Notes |
|----------|-----------|-------|
| `gallery` | `PhotoGrid` | Reached via the `default` branch when the view is in `GRID_VIEWS` |
| `favorites` | `PhotoGrid` (filtered) | Same `default` branch |
| `sharing` | `PhotoGrid` (filtered) | Same `default` branch |
| `explore` | `ExploreView` | AI-powered discovery |
| `albums` | `AlbumsView` | Album management |
| `people` | `PeopleView` | Face clustering and people |
| `map` | `MapView` | Leaflet map view |
| `settings` | `SettingsView` | App settings |
| `utilities` | `UtilitiesView` | System utilities |
| `appearance` | `Appearance` | Theme/appearance settings |
| `locked` | `LockedViewAuth` → `LockedFolderView` | Two-stage: auth gate, then the unlocked folder |
| `trash` | `TrashView` | Trash |
| `toolbox` | `ImageToolboxView` | Image editing tools |
| `dashboard` | `DashboardView` | Metrics and job overview |

A `default` branch that is *not* in `GRID_VIEWS` renders `NotFound` plus a telemetry event,
which is how unknown paths are handled without a router table.

### Gallery data path

```
GET /api/v1/photos/?limit=50&offset=N
  → usePhotos.ts (useState<Photo[]>, dedup-append by id)
  → useAppState.ts → usePhotoSorting.ts (client-side filter + sort over the full array)
  → displayedPhotos → App.tsx → MainContent → PhotoGrid
  → @tanstack/react-virtual row virtualizer, React.memo'd PhotoItem
```

Pagination is offset-based infinite scroll, triggered within 500px of the bottom by a
rAF-throttled handler. Filter and sort run **client-side over everything accumulated so
far**, not on the server — a large library progressively re-filters an ever-growing array.

## Backend Architecture

### Application Startup

<p align="center">
  <img src="diagrams/backend-startup-flow.svg" alt="Backend Startup Flow" width="100%" />
</p>

`main.rs` bootstraps in a deliberate order, and the ordering is load-bearing — the vector
index needs the restored DB config, the worker needs the registry, and the watcher needs
the finished `AppState`:

1. Create working directories (`uploads`, `thumbnails`, `map_cache`)
2. `recover_interrupted_operations` — walks `uploads` and `thumbnails`, restoring any
   `*.prism_backup` file over its original and clearing `*.prism_backup.lock` stragglers
3. SQLite pool + schema creation
4. Vault master key — `load_or_create_master_key` beside the DB, falling back to an
   ephemeral in-memory key on failure
5. `app_config::apply_overrides` — DB-stored advanced settings override `Config`;
   `HOST`/`PORT` stay bootstrap-only
6. API key provisioning — legacy plaintext migrated into the vault, then auto-generated
   and encrypted if absent
7. HNSW vector index built from `photos.embedding_blob`
8. `AnalyzerRegistry` → `WorkerState` → `JobScheduler` → `spawn_worker_loop`
9. `ModelManager` (+ dynamic pack-registered models, licence acknowledgements restored),
   `PackManager`
10. LAN beacon start, `AppState` assembly, then `spawn_watcher`
11. Router + bind; graceful shutdown on Ctrl-C also stops `llama-server`

Everything is reachable from one `AppState` ([`main.rs:42`](file:///home/vardhmans/Projects/Prism/backend_rust/src/main.rs#L42)):
`config`, `db`, `vault_key`, `ml_client`, `telemetry`, `worker`, `scheduler`, `registry`,
`model_manager`, `pack_manager`, `lan_beacon`.

### Service Architecture

<p align="center">
  <img src="diagrams/service-architecture.svg" alt="Service Architecture" width="100%" />
</p>

### Background Worker Pipeline

The background worker processes photos through a **sequential analysis plan driven by five
registered analyzers** — not a fixed four-stage chain. The dispatcher spawns each job as its
own task, running up to `WORKER_CONCURRENCY` jobs at once (default 2, clamped to 1–8), and
only waits when every slot is busy. It polls every 2s (`JOB_POLL_INTERVAL_SECS`) or wakes
immediately when a producer calls `WorkerState.notify`.

<p align="center">
  <img src="diagrams/background-worker-flow.svg" alt="Background Worker Pipeline" width="100%" />
</p>

```
upload / watcher / importer / Google Takeout / LAN peer
        │
        ├─ thumbnail generated synchronously (spawn_blocking), before AI
        └─ enqueue_photo → background_jobs row (job_type='sequential_analysis')
                     │
              worker loop ── fetch batch of 20 ORDER BY priority DESC, runnable_at ASC
                     ▼
        plan each candidate, run the first whose analyzers are all gated open:

  sequential_analysis (DEFAULT_PIPELINE — runs automatically)
          siglip     300  CpuHeavy → photos.embedding / embedding_blob → HNSW insert
          face       200  CpuHeavy → faces rows
          ocr_bbox     0  CpuLight → ocr_text / ocr_bboxes / ocr_attempted_at

  ai_caption (CAPTION_PIPELINE — opt-in from Utilities → AI Captions)
          vision     100  Gpu      → ai_summary / caption / auto_tags
          florence2   90  Gpu      → same columns, COALESCE (never overwrites)
```

Default-pipeline jobs are the search-critical path: SigLIP embeddings, faces, and OCR run
automatically on import. Vision/Florence captioning is deliberately *not* part of it — it is
enqueued on demand via `POST /api/v1/utilities/ai-captions` (`scope` = `uncaptioned` |
`album` | `ids`), runs as `job_type='ai_caption'`, and is idempotent (already-captioned
photos are not requeued).

`fetch_pending_jobs` JOINs `photos` to pull completion flags (`has_embedding`, `has_faces`,
`has_summary`, `has_ocr`, `ocr_attempted`) in one query, and the `Analyzer` trait
(`name` / `resource_need` / `priority` / `should_run` / `execute`) is what
`AnalyzerRegistry` sorts by priority
([`worker.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/services/worker.rs)).
`DEFAULT_PIPELINE` / `CAPTION_PIPELINE` select which analyzers a job type may run; the flags
decide which of those still have work.

Operational characteristics worth knowing before changing this code:

- **Retry**: `attempt_count` increments per pass; delay is
  `min(30 · 2^attempt, 600)` seconds, parked in `next_attempt_at` (`created_at` stays
  immutable). `MAX_RETRIES = 5` then marks the job `failed` with the failed stage names in
  `last_error` ([`worker.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/services/worker.rs)).
  A manual retry resets `attempt_count` and a DB trigger clears `next_attempt_at`.
- **Missing file** fails immediately with no retry.
- **Cancellation** sets `status='cancelled'`, which only ever affects `pending` jobs — the
  worker never reads that state, so a running job is not preempted. Individual stages can
  also be paused at runtime via a `paused_stages` set checked before each analyzer.
- **Resource gating**: the loop refuses work above 85% CPU, below 20% battery, or under 2 GB
  free disk, with per-analyzer gates layered on top. A throttled high-priority job does not
  block runnable lower-priority jobs: the loop plans a batch and runs the first that fits.
- **Claiming** is atomic (`UPDATE ... WHERE id = ? AND status = 'pending'`), so duplicate
  workers cannot both start the same job.
- **Startup recovery** resets any `processing` row back to `pending`.

Thumbnails are not queued jobs. `importer.rs` generates them synchronously before enqueueing
AI work, and for videos the worker then *reuses that thumbnail* as analyzer input
(`resolve_media_image_path`), which is why embedding can never race the thumbnail.

This serialisation is the throughput ceiling of the whole AI pipeline. Anything that needs
"make indexing faster" is a scheduler design question, not an inference one — and
`background_jobs_v2` ([`db.rs:1060`](file:///home/vardhmans/Projects/Prism/backend_rust/src/db.rs#L1060))
indicates a rework of this table is already in progress.

### Import and Watch Folders

`services/watcher.rs` reads `watched_folders`, `excluded_folders`, and `sync_enabled` from
the `settings` table, then runs a startup scan, a 60s rescan, and live `notify` filesystem
events with a 2s debounce. New files go through `filter_unindexed` → `import_batch` →
`import_file`, which enqueues the job and pokes `worker.notify` so the next poll is instant.
`external_locations` records mount paths for libraries that stay in place rather than being
copied into `uploads` (`photos.is_external`).

### Middleware Stack

Layers are added last-to-first in `create_router`, so request order is outermost → innermost.
Tower semantics mean the **last** `.layer()` call runs **first**:

1. **Telemetry Layer** — samples API requests, logs errors; restores its own
   enabled/sample-rate settings from the `settings` table at boot
2. **Rate Limit Layer** — 20 req/min per IP+path, but **only** for `/api/v1/video/*`,
   `/api/v1/photos/inpaint/process`, and `/api/v1/photos/magic-eraser/process`
3. **Extension(AppState)** — makes shared state reachable by handlers
4. **TraceLayer** — HTTP request tracing, **path only**. `DefaultMakeSpan` formats the full
   URI, and media credentials travel in `?auth_token=`, so the default would write live
   credentials into `backend.log`
5. **CORS Layer** — defaults to loopback, Tauri (`tauri://localhost`,
   `http://tauri.localhost`), and private-network origins (RFC 1918 / link-local),
   so the UI works when opened from another device on the LAN; overridable with
   `ALLOWED_ORIGINS` (a literal `*` selects `very_permissive`). No `allow_credentials()`:
   tokens are sent in headers and query parameters, never cookies
6. **Auth Gate Layer** — the one place that decides whether a request may proceed
7. **DefaultBodyLimit** — 1 GB max body

The gate sits directly under CORS so that a preflight `OPTIONS` — which carries no credential
by design — is answered by CORS before the gate sees it, while the rate limiter and telemetry
above it still record the 401 that follows.

**How the gate decides** ([`routes/mod.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/routes/mod.rs)):

- A **principal** is resolved for every request, including public ones, so `/auth/status` and
  `/auth/logout` can act on who is asking. Kinds: `Loopback`, `Session`, `Media`, `ApiKey`.
- **Loopback is trusted.** A peer address of `127.0.0.1`/`::1` is answered on its network
  address alone, which is what keeps the desktop app and `run-web.sh` unchanged. Turn it off
  with the `auth_trust_loopback` setting (Utilities → Security).
- **`X-Forwarded-For` can only remove trust, never grant it.** A loopback peer that presents
  the header is demoted to the first hop it names — this is what stops a reverse proxy from
  turning every browser into "the server itself". A non-loopback peer's header is used as a
  rate-limit label only. If `ConnectInfo` is missing entirely the request is treated as
  loopback and a one-time warning is logged; `main.rs` uses
  `into_make_service_with_connect_info::<SocketAddr>()` so production always has it.
- **Deny-by-prefix.** `GATED_PREFIXES` covers `/api/v1`, `/admin`, `/local`, `/transcode`,
  `/hls/playlist`, `/thumbnails`. `is_public(path, method)` exempts the sign-in endpoints,
  the anonymous share portal (`GET`/`HEAD` on `/shares/{token}`), health, and LAN discovery.
  Because a new root is open by default, `test_gate_covers_all_registered_routes` asserts the
  whole surface 401s from a fake remote peer.
- **Four credentials, one decision.** Session tokens (`Authorization: Bearer …`), media tokens
  (`?auth_token=…`, `GET`/`HEAD` only), the optional API key, and loopback trust are all
  accepted here. The API key is *an additional credential for scripts*, not a requirement on
  every request — making it required was what broke the SPA before, and it no longer does.
- Root-level media routes are covered by the gate now, but path validation in
  `services/media_stream.rs` (`resolve_media_path`, `is_sensitive_filename`,
  `under_allowed_roots`) is still the second line of defence and any new file-serving route
  must adopt it explicitly — it is not inherited
  ([`media_stream.rs:84-144`](file:///home/vardhmans/Projects/Prism/backend_rust/src/services/media_stream.rs#L84-L144)).

Static frontend assets are served from `WEB_STATIC_DIR` (default `./frontend/dist`) as a
fallback, so one backend process can host both API and UI in web mode.

### Route Surface

`routes/mod.rs` is the single composition point: 283 explicit `.route()` registrations plus
`nest()`ed sub-routers (`models`, `packs`, `capabilities`, `jobs`) under `/api/v1`, with `/admin` nested at the root. There are 32 route modules and 59 service modules (excluding `mod.rs`).

Two conventions worth noticing:

- Handlers are registered as flat paths with a mix of trailing-slash duplicates
  (`/photos` and `/photos/`), because the frontend calls both forms.
- REST-ish and RPC-ish coexist. Editing endpoints are verbs
  (`/photos/enhance/upscale`, `/photos/magic-eraser/process`, `/settings/vacuum`) rather than
  sub-resources, so route discovery by pattern alone is unreliable — `routes/mod.rs` is the
  authoritative list, and Swagger is mounted at `/swagger-ui`.

## Database Schema

### Core Tables

Schema is created idempotently in `db.rs:47` — there are no versioned migration files; new
columns are added with `ALTER TABLE ... ok()`-style statements at startup, so schema drift is
invisible until queried.

- **photos** — Main photo/video metadata. A wide single table (~45 columns) holding EXIF,
  GPS, AI output (`ai_summary`, `auto_tags`, `ocr_text`), both embedding representations
  (`embedding` JSON *and* `embedding_blob` f32-LE bytes), editor state (`adjustments_json`),
  quality signals (`blur_score`, `phash`), video probe data (`duration`, `fps`, `codec`), and
  lifecycle flags (`is_favorite`, `is_locked`, `is_trash`, `is_external`)
- **albums** / **photo_albums** — Album definitions and the many-to-many join; `albums` also
  carries `is_smart` + `smart_type` for rule-driven smart albums
- **people** / **photo_people** — Identified people and their photo links
- **faces** — Per-photo detected faces with bbox JSON and ArcFace embedding
- **pending_faces** — Faces awaiting clustering confirmation, with feedback
- **background_jobs** — Queue table; see *Background Worker Pipeline*
- **background_jobs_v2** — Replacement queue shape created by the migration at `db.rs:1060` (renamed to `background_jobs` at `db.rs:1097`)
- **events** — Event groupings (trips, bursts) referenced by `photos.event_id`
- **video_projects** — Video editor project state
- **agent_sessions** / **agent_messages** — AI agent chat
- **settings** — Key-value store that doubles as the app's real configuration source
- **telemetry_events** — Locally-stored request/AI telemetry, sampled and opt-in
- **external_locations** — Mount paths for in-place libraries
- **sync_peers** — LAN pairing registry
- **shares** — Ephemeral share tokens with expiry, download caps, `hide_exif` / `hide_gps`
- **webhooks** — Outbound event hooks
- **users** — Sign-in accounts: `username`, `email`, Argon2id `password_hash`, `role`
  (`admin` / `user`). Read per request, so a demotion takes effect on the next call rather than
  when a token was minted
- **auth_sessions** — One row per signed-in device: `token_hash` (SHA-256 of an opaque
  32-byte token, never the token itself), `created_at` / `last_seen_at` / `expires_at` /
  `absolute_max`, `revoked_at`, and `label` / `client_ip` / `user_agent` for the device list
  in *Utilities → Security*. Timestamps are unix seconds so sliding-window arithmetic is
  integer math — a deliberate departure from the `DATETIME` columns elsewhere. Deleting a user
  cascades; a 6-hour sweeper drops rows expired or revoked more than a day ago
- **library_backups** — Backup catalogue for restore/rollback

Secrets are **not** a plaintext table: the vault stores AES-256-GCM ciphertext keyed by a
master key file beside the database.

### Search

Two complementary paths:

- **Lexical** — `GET /api/v1/utilities/search/fused` tokenises the query, supports `-term`
  negation, and matches `filename`, `caption`, `ai_summary`, `city`/`state`/`country` and
  `ocr_text`. It goes through the FTS5 trigram index when the table is present and falls back
  to `LIKE` scans otherwise, which preserves substring semantics but leaves 1–2 character
  patterns unindexed ([`utilities.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/routes/utilities.rs)).
- **Semantic** — SigLIP text tower embeds the query, the in-memory HNSW index returns
  top-k, falling back to brute-force cosine over all blobs with a 0.15 threshold.

Indexes are tuned for the gallery hot path, notably
`idx_photos_listing ON photos(is_trash, is_locked, date_taken DESC, id DESC)` and the queue
index `idx_background_jobs_queue ON background_jobs(status, job_type, priority DESC, created_at ASC)`.

### Entity Relationships

<p align="center">
  <img src="diagrams/database-schema.svg" alt="Entity Relationships" width="100%" />
</p>

## ML/AI Pipeline

Inference crosses two different boundaries, and conflating them is the most common
misreading of this codebase.

### Boundary 1 — In-process ONNX (majority of features)

Sessions run inside the Rust process via `ort`, built by `services/onnx_helper.rs` with
CUDA-EP detection, intra-op thread throttling, and automatic CPU fallback. CUDA is only
attempted when `GPU_MODE=cuda` **and** a healthy NVIDIA GPU is verified, because a bad
provider initialisation aborts the process (`SIGABRT`) rather than returning an error
([`onnx_helper.rs:31-44`](file:///home/vardhmans/Projects/Prism/backend_rust/src/services/onnx_helper.rs#L31-L44)).

Engines are lazily loaded and cached as process-global singletons — SigLIP behind a
`OnceLock<Mutex<Option<Arc<Engine>>>>`, Florence-2 behind a per-model-path session cache.

- **SigLIP2** — Semantic image + text embeddings (768-dim), written to both
  `photos.embedding` and `photos.embedding_blob`
- **face-id** — Detection (SCRFD) + embeddings (ArcFace)
- **BiSeNet** — Face parsing / portrait segmentation
- **SegFormer** — Semantic segmentation (ADE20K-150)
- **LaMa** — Inpainting / object removal
- **PP-OCRv4** — Text detection & recognition. Deliberately in-process so OCR never has to
  touch the `llama-server` process
- **SAM** — Interactive selection; **ESRGAN** upscale; **GFPGAN** face restore;
  **Depth** and **Denoise**

### Boundary 2 — Subprocess `llama-server` (text + vision captions)

`MlClient` → `LlmClient` POSTs to `/v1/chat/completions` on a Rust-managed `llama-server`
child. There is **one shared server process** on port 9090
(`const SHARED_PORT: u16 = 9090`, [`llm_server.rs:19`](file:///home/vardhmans/Projects/Prism/backend_rust/src/services/llm_server.rs#L19)).
`LlmMode` still distinguishes the request's intent (agent chat vs. image captioning) but is
used for logging only: both modes load the *same* GGUF and mmproj, so a mode change never
restarts the process. This is precisely why embeddings and OCR were moved in-process.

### Contention: the global inference slot

`services/inference_slot.rs` exposes `acquire(job_name)`, an async-mutex RAII guard that
serialises heavyweight ONNX features (LaMa, SAM, ESRGAN, GFPGAN, Florence-2, depth,
denoise). A `Drop` impl releases it, and `status()` reports the current holder for
diagnostics. Light tier-1 sessions route to CPU while the slot is busy, and the background
worker intentionally does **not** take the slot — otherwise a long sequential AI run would
block every interactive edit.

### Vector Index

`services/vector_index.rs` maintains an in-memory `hnsw_rs` HNSW graph (cosine, 768-dim),
rebuilt from `photos.embedding_blob` at startup and inserted into incrementally after each
SigLIP job. Semantic search embeds the query with the SigLIP text tower, over-fetches
`k*2`, and degrades to brute-force parallel cosine with a 0.15 threshold if the index is
unavailable.

## Dual-Mode Media Sharing & Device Discovery

Prism supports zero-configuration local network media sharing through two complementary mechanisms:

<p align="center">
  <img src="diagrams/media-sharing-topology.svg" alt="Prism Dual-Mode Media Sharing Architecture" width="100%" />
</p>

### 1. EasyShare (Direct Device-to-Device Push)
- **UDP Beacon Discovery (`LanBeaconService`)**: Background service running on UDP port `8272`. Broadcasts lightweight JSON presence beacons every 3 seconds to `255.255.255.255:8272`.
- **Peer Liveness & Auto-Expiry**: In-memory registry tracking discovered hostnames, device types, IPs, and ports. Peers not seen for 10 seconds are automatically evicted.
- **Direct Push (`POST /api/v1/lan/push-to-peer`)**: Streams selected photo files directly across the LAN to the peer's upload endpoint with real-time transfer progress feedback.

### 2. Web Link & QR Code
- **Tokenized Ephemeral Shares (`/api/v1/shares`)**: Generates cryptographically secure, time-limited tokens (1h, 24h, 7d, never) with optional password protection.
- **Privacy Controls**: Strips camera metadata (EXIF) and GPS location coordinates dynamically before serving.
- **Integrated Canvas QR Generator**: Renders scannable QR codes in-client using the server's detected LAN IP, allowing immediate phone camera scanning.
- **Recipient Portal (`SharePortalView`)**: Responsive standalone web viewer served directly at `/share/:token` with passcode verification, thumbnail preview, and full-resolution media downloads.

## Security Model

- **Local-first** — No data leaves the machine; LAN features are opt-in
- **Locked Folder** — Argon2id password derivation into a 256-bit key, AES-256-GCM media
  encryption ([`vault_crypto.rs:53-65`](file:///home/vardhmans/Projects/Prism/backend_rust/src/services/vault_crypto.rs#L53-L65)).
  Locked thumbnails are written as `{id}_thumb.jpg.thumb_enc` so nothing plaintext lands on
  disk
- **Secrets vault** — Settings secrets (API keys, tokens) encrypted with a master key file
  created next to the database on first boot; a legacy plaintext `api_key_value` row is
  migrated and deleted automatically
- **Credentials** — Four kinds, one decision point (see *Middleware Stack*):

  | Credential | Wire form | Accepted for | Lifetime | Revoked by |
  |---|---|---|---|---|
  | Loopback trust | nothing — the peer address | all methods | while `auth_trust_loopback` is on | the setting |
  | Session token | `Authorization: Bearer <64 hex>` | all methods | 30 d sliding, 90 d hard cap | logout, sign-out-everywhere, password change |
  | Media token | `?auth_token=<payload>.<mac>` | `GET` / `HEAD` only | 7 d | ≤60 s after its session dies |
  | API key | `X-API-Key: prism_live_…` | all methods, when key protection is on | until rotated | rotation |

  Sessions are opaque random strings held as SHA-256 hashes, not stateless JWTs — requirement
  "revoked means revoked now" rules out anything the server cannot look up. Media tokens exist
  because `<img>`, `<video>`, and `EventSource` cannot set headers: they are HMAC-SHA256 over
  `{user_id}:{session_id}:{expires_at}` keyed by the vault key, cross-checked against a 60-second
  session-liveness cache. The 7-day TTL is deliberate — thumbnails are cached at `max-age=86400`
  keyed by full URL, so a short rotation would invalidate the entire gallery on every cycle.
- **API key** — an *additional* accepted credential, not a requirement on every request. The
  path-level `settings.api_key_enabled` flag is cached for 2 s (`resolve_api_key_gate`).
- **No cookies** — Tauri's origin (`tauri://localhost`) makes the API cross-site, so `SameSite=Lax`
  would be dropped and `SameSite=None` would need TLS Prism does not run. Tokens live in
  `localStorage`, which XSS can read; the CSP is the control, and loopback clients need neither.
- **Login throttling** — 5 failures per IP+username and 20 per IP per 15 minutes, plus 5 setups
  per IP, with `Retry-After`. Argon2 verification runs in `spawn_blocking`, never on the async
  core.
- **Path traversal defence** — Canonicalisation + allowed-roots + sensitive-filename checks
  on every file-serving path
- **CSP** — Strict Content Security Policy in Tauri
- **Share privacy** — Token expiry, download caps, and dynamic EXIF/GPS stripping
- **No telemetry by default** — Opt-in, sampled, and stored locally in `telemetry_events`

## Performance Optimizations

- **Virtualized Grid** — TanStack Virtual row virtualizer over justified grid rows,
  `React.memo`'d `PhotoItem`, overscan 5
- **JPEG thumbnails** — Encoded via `JpegEncoder` with a configurable quality preset at
  `{id}_thumb.jpg` or `{id}_thumb_{maxDim}.jpg`, served by a static `ServeDir` mount that
  bypasses handler overhead. (Not WebP — no WebP encoder exists in the backend.)
- **SQLite WAL** — `journal_mode = WAL`, `synchronous = NORMAL` for concurrent reads during
  writes
- **HNSW vector index** — Approximate nearest-neighbour semantic recall instead of a full
  table scan
- **Background Processing** — Non-blocking AI pipeline with resource-aware gating
- **Proxy Videos** — Automatic proxy transcode for smooth NLE editing
- **Blocking work off the async core** — Thumbnail generation and image decoding run in
  `spawn_blocking` so the Axum runtime is not starved
- **mimalloc** — Set as the global allocator in `main.rs`

## Known Gaps

Observations from reading the code, recorded so the next reader does not rediscover them:

- **Serialised indexing.** One worker task, one job, one analyzer at a time. Library-sized
  backlogs are bounded by this, not by model speed.
- **Client-side filtering of an accumulating array.** `usePhotoSorting` sorts and filters
  every photo fetched so far; the server-side filter parameters are not used for the gallery
  path. On very large libraries this re-does work on each scroll.
- **Two transport mechanisms for the same job state.** SSE emits
  `background_job_status` while `ActivityCenter`/`DashboardView` also poll `/api/v1/jobs`.
- **`apiClient` is only partially adopted.** Many callers use raw `fetch`. Credentials are
  attached by one install-time `window.fetch` wrapper (`services/apiFetch.ts`) rather than per
  caller, so the spread is no longer an auth problem — but it does mean a caller that replaces
  `fetch` after boot bypasses them.
- **Shared SSE connection lifecycle.** `EventService.disconnect()` is called on `usePhotos`
  unmount, tearing down a connection other subscribers depend on.
- **Docs drift.** `docs/DATABASE.md` describes numbered migration files in
  `backend_rust/migrations/`; that directory does not exist. Trust `db.rs` and
  `routes/mod.rs` over it. `AGENTS.md`'s FTS5 claim is now accurate — the trigram index
  exists.

## See Also

- [PRISM_MASTER_SPECIFICATION.md](PRISM_MASTER_SPECIFICATION.md) — exhaustive schema/API reference
- [THUMBNAIL_SYSTEM.md](THUMBNAIL_SYSTEM.md) — thumbnail pipeline detail
- [AI_FEATURES.md](AI_FEATURES.md), [VIDEO_EDITOR.md](VIDEO_EDITOR.md)
- [SECURITY.md](SECURITY.md), [ECOSYSTEM.md](ECOSYSTEM.md), [QUICK_LOOK.md](QUICK_LOOK.md)

