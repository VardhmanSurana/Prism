# Prism Audit TODO

Source: six parallel code audits (worker/DB, HTTP routes, AI/media services, UI components, state/data layer, CLI/docs), 2026-10-27.
Verification legend: ✅ = claim confirmed by direct code read; ⑂ = agent-reported, verified during the fix pass.
Status: `[ ]` open · `[~]` in progress · `[x]` done · `[>]` deferred (reason noted).

Fix pass 1 was split across disjoint file sets so agents could not clobber each other:
`A1` backend security · `A2` worker/analyzers · `A3` backend routes · `A4` frontend data · `A5` frontend UI.

Verification (coordinator): `cargo test` → **104 passed, 0 failed**; `cargo check --tests` clean;
`pnpm tsc` clean; `pnpm test` → 244 passed, 9 failures confined to two pre-existing,
untouched suites (`mobileStore.test.ts`, `TransformPanel.test.tsx`).

---

## P0 — Security / data loss

- [x] `A1` **Arbitrary file write in `upload_blob`** ✅
  - `save_as_path` / `original_path` now go through `resolve_blob_target_path()`
    (`backend_rust/src/routes/photos/upload.rs:80`) → `safe_resolve_library_path`
    (`backend_rust/src/routes/photos/listing.rs:271`); rejects `..`/absolute escapes,
    sanitizes stems, allows only media extensions. Tests cover traversal + extension rejection.
- [x] `A1` **Arbitrary local file read via JSON upload** ✅
  - JSON uploads use `importer::import_file_checked()` /
    `ensure_importable_media_path()` (`backend_rust/src/services/importer.rs:99,130`), which
    requires an allowed library root and an importable media extension before indexing.
- [x] `A1` **Quick Look reads any path on disk** ✅
  - Both `quicklook_info` and `quicklook_stream` (`backend_rust/src/routes/quicklook.rs:107,212`)
    call `media_stream::ensure_streamable_path`; stream handler gained `State`.
- [x] `A1` **`/admin` sat outside the API-key middleware** ✅
  - Superseded: `api_key_auth_layer` is gone entirely. One `auth_gate_layer`
    (`backend_rust/src/routes/mod.rs:969`, mounted at `:1584`) on the outer router now covers
    `/admin` along with `/api/v1`, `/local`, `/transcode`, `/hls/playlist`, and `/thumbnails` —
    deny-by-prefix via `GATED_PREFIXES` (`:630`), so a new root is open until it is added there
    and a test proves a remote peer 401s on it.
  - Closed: the `/thumbnails` `ServeDir` LAN exposure was accepted risk while credentials were a
    per-subtree opt-in; media now needs a session or a `?auth_token=`.
  - Still true: `safe_resolve_library_path` / `ensure_streamable_path` remain the second line of
    defence, and `HOST` still defaults to `0.0.0.0` (`backend_rust/src/config.rs:27`; LAN sync is
    a feature).
- [x] `A1` **`llama-server` bound `0.0.0.0`** ✅ — now binds `127.0.0.1`
  (`backend_rust/src/services/llm_server.rs:197-198`).
- [x] `A3` **`restore_backup` could overwrite the live DB from an arbitrary path** ✅
  - `validate_backup_for_restore` (`backend_rust/src/routes/utilities.rs:1456`) restricts to a
    canonical file directly inside `backups/`, runs `PRAGMA integrity_check`, refuses while jobs
    are processing, checkpoints WAL, pauses the worker; handler (`:1548`) returns
    `restart_required`.
- [x] `A3` **`reset_library` ran its DELETEs with no transaction** ✅
  - Single transaction over 13 DELETEs (`backend_rust/src/routes/settings.rs:258`), errors
    propagated, `VACUUM` after commit.

## P1 — Broken features

- [x] `A3` **Export contained zero albums/faces** ✅ — `backend_rust/src/routes/library_export.rs`
  queries use real columns (`albums.name/type/smart_type/cover_url/photo_count/metadata_json`,
  `faces.box_json`); query errors propagate instead of `unwrap_or_default()`. (The
  `/photos/export` handler in `routes/photos_ai.rs:779` is a separate path-listing endpoint.)
- [x] `A4` **Favorite button targeted the selection, not the clicked photo** ✅
  - `handleBulkFavorite(ids?: Set<string>)` (`frontend/hooks/useBulkActions.ts:169`) defaults to
    `selectedIds`; prop types updated.
- [x] `A4` **Photo stats froze after first load** ✅ — `isLoading` cleared in `finally`
  (`frontend/hooks/useStats.ts:58`).
- [x] `A4` **Import progress permanently idle** ✅
  - `normalizeSyncStatus` (`frontend/store/syncStore.ts:43`) maps `is_running/queue_size/processed_count`
    → `is_scanning/total_files/processed_files/progress`.
- [x] `A5` **Utilities maintenance buttons were placebo** ✅
  - Wired to `POST /settings/vacuum`, `POST /settings/clear-cache`, and
    `GET/POST /settings/general` (GPU mode + proxy quality) with confirm + error surfaces
    (`frontend/components/utilities/UtilitiesView.tsx:161,183,208`).
- [x] `A5` **Keyboard selection toggled twice** ✅ — `stopPropagation` on Space/Enter
  (`frontend/components/PhotoGrid/PhotoItem.tsx:110-124`; `PhotoListItem.tsx` still lacks the
  stopPropagation but is not a child of the grid's keydown handler).
- [x] `A5` **Grid rows ignored favorite/thumbnail changes** ✅ — `PhotoGridRow` memo comparator
  (`frontend/components/PhotoGrid/PhotoGridRow.tsx:67`) includes `isFavorite`, `url`/`hash`,
  `isLocked`, caption.
- [x] `A5` **Map date-range start thumb unreachable** ✅ — stacked inputs get
  `pointer-events-none` (`frontend/components/MapView/components/MapTemporalSlider.tsx:126,135`;
  thumbs remain interactive).
- [x] `A5` **Lightbox hotkeys fought focused controls** ✅ — ignores BUTTON,
  `isContentEditable`, and `role` widgets (`frontend/components/viewers/Lightbox.tsx:491-493`);
  `alert()` replaced with `ToastService`.
- [x] `A5` **AISettings had no error state** ✅ — renders error + Retry
  (`frontend/components/utilities/AISettings.tsx:175-187,225-236`).
- [x] `A2` **UTF-8 panic in the worker task** ✅ — the truncation now lives in
  `backend_rust/src/services/llm_client.rs:74` (`chars().take(120)`), the helper the worker's
  analyzers call; no byte-slice truncation remains in `services/worker.rs`.
- [x] `A3` **UTF-8 panic in agent search** ✅ (moot) — `/agent` routes were removed entirely;
  no `chars().take(30)` remains in the tree.
- [x] `A3` **`is_favorite=false` ignored; `search` never bound** ✅ — both bound
  (`backend_rust/src/routes/photos/listing.rs:76-78`); `search` routes through FTS trigram with
  LIKE fallback (`:106-128`).
- [x] **Realtime events are fake** ✅ (status stream) / [ ] remaining: broadcast bus
  - The `status` SSE event now carries live queue/scan state (`status_event` in
    `backend_rust/src/routes/settings.rs`), replacing the hardcoded idle payload.
  - Still open: `new_photo`, `photo_trashed`, `job_completed` never fire from the server (a
    `tokio::sync::broadcast` bus + emit points in routes/worker is a separate feature-sized
    change). The frontend emits `reconnected`/`photo_trashed` locally.
- [x] **Video editor text/overlays never render in preview or export** ✅
  - Preview draws active overlays on a 2D canvas (`frontend/components/Editor/VideoEditor/PreviewArea.tsx:61,103,694`);
    export renders text via `drawtext` and stickers via PNG overlay
    (`backend_rust/src/services/video_export.rs:1587-1629`). Overlays are a dedicated
    `overlays` lane, not `tracks[0]` (`store/nle/types.ts`, `Timeline.tsx` lanes
    `spine`/`overlays`/`audio`).
- [x] **CLI broken commands** ✅
  - `prism export` now resolves `--album-id` (or the new `--photo-ids`) to ids, asks the server
    for the existing file paths, and copies them into `--output-dir` locally.
  - `prism config` reads `/settings/general` and merges a single key instead of replacing the
    whole blob.
  - `prism import` indexes the expanded files through the new `POST /photos/import-batch`
    (and `expand-directory` now honours `recursive`).

## P2 — Data integrity & scheduler correctness

- [x] `A2` **Analyzers reported success after failed DB writes** ✅ — write results are
  propagated (`backend_rust/src/services/analyzers/siglip.rs:70-88`); SigLIP inserts into HNSW
  only after the UPDATE succeeds; face inserts are transactional
  (`backend_rust/src/services/analyzers/face.rs:92,120`).
- [x] `A2` **`ocr_attempted_at` stamped on transient failure** ✅ — stamped only on
  success/no-text (`backend_rust/src/services/analyzers/ocr_bbox.rs:59,81,104`); failures stay
  retryable (bounded by `MAX_RETRIES`).
- [x] `A2` **Head-of-line blocking** ✅ — batch-fetch 20 candidates
  (`backend_rust/src/services/worker.rs:877`), plan each, run the first runnable; a throttled job
  no longer blocks lower-priority work.
- [x] `A2` **Job claim not atomic** ✅ — `UPDATE ... WHERE id = ? AND status = 'pending'`
  (`backend_rust/src/services/worker.rs:1209`); zero rows → skip.
- [x] `A2` **Retry backoff clobbered `created_at`** ✅ — additive `next_attempt_at` column
  (`.ok()` migration), fetch gates/orders on `COALESCE(next_attempt_at, created_at)`
  (`backend_rust/src/services/worker.rs:1150-1153`); a trigger clears the backoff on manual
  retry (`backend_rust/src/db.rs:787`).
- [x] `A2` **`update_stage` keyed on `photo_id`** ✅ — now keyed on job id
  (`backend_rust/src/services/worker.rs:1303`); test at `:1680`.
- [x] `A2` **Florence-2 ran blocking decode on the async runtime** ✅ — uses
  `caption_async` / `detect_async` (`backend_rust/src/services/florence2.rs:577,616`).
- [x] **HNSW index drifts from SQLite** ✅
  - On load the dump's id set is reconciled with the live one: missing live ids force a
    rebuild, stale ids are tombstoned (filtered from search) and a >10% stale share rebuilds.
  - `purge_photo_app_data` tombstones the deleted rows, and an empty rebuild drops the old
    dump instead of resurrecting deleted photos (`backend_rust/src/services/vector_index.rs`).
- [x] **ONNX sessions pinned to CPU** ✅
  - Callers that already hold the inference slot (SAM decoder, U2NetP, face parsing, OCR
    request path) use `build_tier1_session_reserved`, which no longer mistakes their own guard
    for contention.
  - The unslotted OCR analyzer keeps the busy check, now logged instead of a silent CPU
    fallback. The TOCTOU window between the check and the CUDA allocation remains (needs a load
    permit).

## P3 — Performance

- [x] `A3` **`background-jobs/status` rescanned photos every poll** ✅ — derived counts are
  cached for 2 s on `AppState.background_counts_cache`
  (`backend_rust/src/routes/utilities.rs:809-816,876`; per-database, so tests stay isolated);
  one scheduler snapshot feeds the whole payload.
- [x] `A5` **Map rebuilt every marker/cluster each ~100 ms** ✅ — throttled to 250 ms
  (`frontend/components/MapView/index.tsx:341`); `savingPhotoIds` no longer recreates marker
  geometry (`:260`).
- [x] `A5` **PhotoGrid corner-radius logic inverted** ✅
  (`frontend/components/PhotoGrid/PhotoItem.tsx:51-54`).
- [x] **NLE editor re-renders at 60 fps** ✅ (selector refactor done) — every one of the 99
  `useNLEStore` reads in the editor uses a selector; no whole-store subscriptions remain
  (`frontend/store/nleStore.ts` is sliced into project/timeline/playback/ui/history/actions).
- [x] **Lightbox filmstrip mounts all photos.** ✅ The filmstrip now renders a window of ±80
  items with spacer placeholders (`frontend/components/viewers/lightbox/Filmstrip.tsx:15,30-39`).
  The second half of this item — `fetch(API_BASE…)` sites bypassing the API-key header (now 199
  sites) — is closed: one install-time `window.fetch`/`EventSource` wrapper
  (`frontend/services/apiFetch.ts`) attaches credentials for our own URLs, so no call site
  needed editing.
- [x] **`PROXY_QUALITY` is stored but never consumed** ✅
  - The dead `PROXY_QUALITY` select (Utilities and Library settings) is gone; the real
    `video_codec` option (h264/hevc/vp9/av1) lives in Video Transcoding Settings.
  - `video_proxy` reads it: non-H.264 proxies use libx265/libvpx-vp9/libaom-av1, error out
    when ffmpeg lacks the encoder instead of silently producing H.264, and the proxy filename
    includes the codec extension (`backend_rust/src/services/video_proxy.rs`, `ProxyCodec`).

## P4 — Dead / duplicate code

- [x] `A3` **Duplicate job-control endpoints** ✅ — `/jobs` and `/utilities` both delegate to
  `pause_worker` / `resume_worker` (`backend_rust/src/routes/jobs.rs:306,322`);
  `resume_background_jobs` now returns `paused: false`
  (`backend_rust/src/routes/utilities.rs:1139-1142`).
- [x] `A3` **`total_enqueued` never incremented** ✅ — field removed; queue/completed/failed
  figures are derived from `background_jobs`, with a comment explaining why.
- [x] `A2` **`enqueue_video_proxy_if_needed` dead; `video_proxy` jobs never fetched** ✅ —
  function removed (proxy generation runs on demand via `video_proxy::start_or_reuse`,
  `backend_rust/src/services/video_proxy.rs:299`).
- [x] `A2` **Stale stage aliases / unknown stages silently succeeded** ✅ — unknown stages now
  fail with a warning (`backend_rust/src/services/worker.rs:1263-1271`); `thumbnail` alias
  remains only for pause-control compatibility (`:685`).
- [>] Unused deps (`chrono` in `cli/Cargo.toml:19` though unused by `cli/src`; `framer-motion`
  declared at root but imported by `frontend/`). The dead `agent_planner` module is gone.

## Docs / tests

- [x] `A0` **Pipeline docs stale** ✅ — `docs/ARCHITECTURE.md:191-204` and
  `docs/PRISM_MASTER_SPECIFICATION.md:356-373` now describe `sequential_analysis` =
  siglip/face/ocr_bbox vs `ai_caption` = vision/florence2, `next_attempt_at` backoff, batch
  planning/atomic claim, and `GPU_MODE=auto`. `AGENTS.md` and `README.md:144` env tables updated.
- [x] `A2` **Worker test gaps** ✅ — coverage for atomic claim, backoff/created_at,
  manual-retry trigger, `update_stage` keying (`backend_rust/src/services/worker.rs:1680`),
  unknown-stage failure (`:1763`), no-work vs unavailable planning, and caption-pipeline
  isolation/idempotency.
- [>] `docs/QUICK_LOOK.md` promises <80 ms cold start (`docs/QUICK_LOOK.md:9`) but the launcher
  boots the backend + Vite (`scripts/prism-view:26-55`) and `scripts/prism-view` passes file
  args to the browser (`"$@"`).

---

## Verification for fix pass 1

- `cd backend_rust && cargo test` → 104 passed / 0 failed (62 s).
- `cd frontend && pnpm tsc` → clean; `pnpm test` → 244 passed / 9 pre-existing failures in
  untouched suites (`store/__tests__/mobileStore.test.ts`,
  `components/Editor/ImageEditor/__tests__/TransformPanel.test.tsx`).
- Manual smoke still recommended: upload/save-as rejection, Quick Look on an outside path,
  restore-backup guard, Utilities maintenance buttons, AI Captions on-demand run.
