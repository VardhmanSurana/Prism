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
  - `save_as_path` / `original_path` now go through `resolve_blob_target_path()` →
    `safe_resolve_library_path`; rejects `..`/absolute escapes, sanitizes stems, allows only
    media extensions. Tests cover traversal + extension rejection.
- [x] `A1` **Arbitrary local file read via JSON upload** ✅
  - JSON uploads use `importer::import_file_checked()` /
    `ensure_importable_media_path()`, which requires an allowed library root and an
    importable media extension before indexing.
- [x] `A1` **Quick Look reads any path on disk** ✅
  - Both `quicklook_info` and `quicklook_stream` call
    `media_stream::ensure_streamable_path`; stream handler gained `State`.
- [x] `A1` **`/admin` sat outside the API-key middleware** ✅
  - Superseded: `api_key_auth_layer` is gone entirely. One `auth_gate_layer` on the outer router
    now covers `/admin` along with `/api/v1`, `/local`, `/transcode`, `/hls/playlist`, and
    `/thumbnails` — deny-by-prefix, so a new root is open until it is added to `GATED_PREFIXES`
    and a test proves a remote peer 401s on it.
  - Closed: the `/thumbnails` `ServeDir` LAN exposure was accepted risk while credentials were a
    per-subtree opt-in; media now needs a session or a `?auth_token=`.
  - Still true: `safe_resolve_library_path` / `ensure_streamable_path` remain the second line of
    defence, and `HOST` still defaults to `0.0.0.0` (LAN sync is a feature).
- [x] `A1` **`llama-server` bound `0.0.0.0`** ✅ — now binds `127.0.0.1`.
- [x] `A3` **`restore_backup` could overwrite the live DB from an arbitrary path** ✅
  - Restricts to canonical `backups/*.db`, runs `PRAGMA integrity_check`, refuses while jobs
    are processing, checkpoints WAL, pauses the worker, returns `restart_required`.
- [x] `A3` **`reset_library` ran 11 DELETEs with no transaction** ✅
  - Single transaction, errors propagated, `VACUUM` after commit.

## P1 — Broken features

- [x] `A3` **Export contained zero albums/faces** ✅ — queries use real columns
  (`albums.name/type/smart_type/cover_url/photo_count/metadata_json`, `faces.box_json`);
  query errors propagate instead of `unwrap_or_default()`.
- [x] `A4` **Favorite button targeted the selection, not the clicked photo** ✅
  - `handleBulkFavorite(ids?: Set<string>)` defaults to `selectedIds`; prop types updated.
- [x] `A4` **Photo stats froze after first load** ✅ — `isLoading` cleared in `finally`.
- [x] `A4` **Import progress permanently idle** ✅
  - `normalizeSyncStatus` maps `is_running/queue_size/processed_count` →
    `is_scanning/total_files/processed_files/progress`.
- [x] `A5` **Utilities maintenance buttons were placebo** ✅
  - Wired to `POST /settings/vacuum`, `POST /settings/clear-cache`, and
    `GET/POST /settings/general` (GPU mode + proxy quality) with confirm + error surfaces.
- [x] `A5` **Keyboard selection toggled twice** ✅ — `stopPropagation` on Space/Enter.
- [x] `A5` **Grid rows ignored favorite/thumbnail changes** ✅ — memo comparator includes
  `isFavorite`, `url`/hash, `isLocked`, caption.
- [x] `A5` **Map date-range start thumb unreachable** ✅ — stacked inputs get
  `pointer-events-none` (thumbs remain interactive).
- [x] `A5` **Lightbox hotkeys fought focused controls** ✅ — ignores BUTTON,
  `contentEditable`, and `role` widgets; `alert()` replaced with `ToastService`.
- [x] `A5` **AISettings had no error state** ✅ — renders error + Retry.
- [x] `A2` **UTF-8 panic in the worker task** ✅ — `chars().take(120)`.
- [x] `A3` **UTF-8 panic in agent search** ✅ — `chars().take(30)`.
- [x] `A3` **`is_favorite=false` ignored; `search` never bound** ✅ — both bound;
  `search` routes through FTS trigram with LIKE fallback.
- [>] **Realtime events are fake** — `/settings/events` emits a hardcoded status every 5 s;
  `new_photo`, `photo_trashed`, `job_completed`, `reconnected` never fire.
  Deferred: needs a real broadcast bus (backend `tokio::sync::broadcast` + emit points in
  routes/worker). Separate feature-sized change.
- [>] **Video editor text/overlays never render in preview or export**, and overlay clips are
  added to `tracks[0]` (may be the video track).
  Deferred: requires a renderer (canvas/WebCodecs) + dedicated overlay track.
- [>] **CLI broken commands** — `prism export` sends a rejected payload, `prism config` wipes
  other settings, `prism import` never indexes.
  Deferred: needs product decisions on CLI semantics.

## P2 — Data integrity & scheduler correctness

- [x] `A2` **Analyzers reported success after failed DB writes** ✅ — write results are
  propagated; SigLIP inserts into HNSW only after the UPDATE succeeds; face inserts are
  transactional.
- [x] `A2` **`ocr_attempted_at` stamped on transient failure** ✅ — stamped only on
  success/no-text; failures stay retryable (bounded by `MAX_RETRIES`).
- [x] `A2` **Head-of-line blocking** ✅ — batch-fetch 20 candidates, plan each, run the first
  runnable; a throttled job no longer blocks lower-priority work.
- [x] `A2` **Job claim not atomic** ✅ — `UPDATE ... WHERE id = ? AND status = 'pending'`;
  zero rows → skip.
- [x] `A2` **Retry backoff clobbered `created_at`** ✅ — additive `next_attempt_at` column
  (`.ok()` migration), fetch gates/orders on `COALESCE(next_attempt_at, created_at)`;
  a trigger clears the backoff on manual retry.
- [x] `A2` **`update_stage` keyed on `photo_id`** ✅ — now keyed on job id; new test.
- [x] `A2` **Florence-2 ran blocking decode on the async runtime** ✅ — uses
  `caption_async` / `detect_async`.
- [>] **HNSW index drifts from SQLite** — max-id watermark misses backfilled older photos;
  deletes never remove vectors. Deferred: needs full reconciliation on load + tombstone policy.
- [>] **ONNX sessions pinned to CPU** — `is_busy_sync()` is checked while the inference slot
  is already held. Deferred: changes slot semantics; needs benchmarking.

## P3 — Performance

- [x] `A3` **`background-jobs/status` rescanned photos every poll** ✅ — derived counts are
  cached for 2 s on `AppState.background_counts_cache` (per-database, so tests stay isolated);
  one scheduler snapshot feeds the whole payload.
- [x] `A5` **Map rebuilt every marker/cluster each ~100 ms** ✅ — throttled to 250 ms;
  `savingPhotoIds` no longer recreates marker geometry.
- [x] `A5` **PhotoGrid corner-radius logic inverted** ✅.
- [>] **NLE editor re-renders at 60 fps** — whole-store subscriptions while the playhead
  moves. Deferred: selector refactor across the editor; needs careful playback testing.
- [>] **Lightbox filmstrip mounts all photos.** Deferred: virtualization. The second half of this
  item — 92 `fetch(API_BASE…)` sites bypassing the API-key header — is closed: one install-time
  `window.fetch`/`EventSource` wrapper (`services/apiFetch.ts`) attaches credentials for our own
  URLs, so no call site needed editing.
- [>] **`PROXY_QUALITY` is stored but never consumed** — the Utilities select offers
  ProRes/HEVC/AV1 while `video_proxy` is H.264-only with a caller-supplied height. Deferred:
  either wire encoder selection through `run_ffmpeg_with_encoder` or trim the option list;
  needs a product decision on supported codecs.

## P4 — Dead / duplicate code

- [x] `A3` **Duplicate job-control endpoints** ✅ — `/jobs` and `/utilities` both delegate to
  `pause_worker` / `resume_worker`; `resume_background_jobs` now returns `paused: false`.
- [x] `A3` **`total_enqueued` never incremented** ✅ — field removed; queue/completed/failed
  figures are derived from `background_jobs`, with a comment explaining why.
- [x] `A2` **`enqueue_video_proxy_if_needed` dead; `video_proxy` jobs never fetched** ✅ —
  function removed (proxy generation runs on demand via `video_proxy::start_or_reuse`).
- [x] `A2` **Stale stage aliases / unknown stages silently succeeded** ✅ — unknown stages now
  fail with a warning; `thumbnail` alias remains only for pause-control compatibility.
- [>] Unused deps (`chrono` in CLI, `framer-motion` at root); dead `agent_planner` module.

## Docs / tests

- [x] `A0` **Pipeline docs stale** ✅ — `docs/ARCHITECTURE.md` and
  `docs/PRISM_MASTER_SPECIFICATION.md` now describe `sequential_analysis` =
  siglip/face/ocr_bbox vs `ai_caption` = vision/florence2, `next_attempt_at` backoff, batch
  planning/atomic claim, and `GPU_MODE=auto`. `AGENTS.md` and `README.md` env tables updated.
- [x] `A2` **Worker test gaps** ✅ — coverage for atomic claim, backoff/created_at,
  manual-retry trigger, `update_stage` keying, unknown-stage failure, no-work vs unavailable
  planning, and caption-pipeline isolation/idempotency.
- [>] `docs/QUICK_LOOK.md` promises <80 ms cold start but the launcher boots the backend +
  Vite; `scripts/prism-view` passes file args to the browser.

---

## Verification for fix pass 1

- `cd backend_rust && cargo test` → 104 passed / 0 failed (62 s).
- `cd frontend && pnpm tsc` → clean; `pnpm test` → 244 passed / 9 pre-existing failures in
  untouched suites (`store/__tests__/mobileStore.test.ts`,
  `components/Editor/ImageEditor/__tests__/TransformPanel.test.tsx`).
- Manual smoke still recommended: upload/save-as rejection, Quick Look on an outside path,
  restore-backup guard, Utilities maintenance buttons, AI Captions on-demand run.
