# Performance

This document tracks where Prism spends time and memory, what has been fixed, and what is
still worth attacking. It is a working document, not a marketing page: every row names the
hot path and the mechanism, so a future change can re-check it rather than trust it.

Targets: **speed** (per-photo CPU, request latency), **memory** (peak RSS/VRAM, transient
allocations), **scalability** (behaviour at 10k–200k photos).

> Cost figures are source-derived estimates. They are useful for prioritisation, not as
> benchmark results. See [Measurement playbook](#measurement-playbook) to verify on your
> hardware.

## Performance matrix

Status: **Fixed** = changed in this pass · **Mitigated** = cheaper but the structural limit
remains · **Open** = known, deliberately not changed yet.

### Database and query paths

| Area | Hot path | Problem | Status | Lever / expected gain |
|------|----------|---------|--------|-----------------------|
| Connection pragmas | `db.rs` | `PRAGMA synchronous` ran on **one** pooled connection; the other 9 used `FULL` and fsynced every commit | **Fixed** | Pragmas moved to `SqliteConnectOptions`, plus `busy_timeout=10s`, 128 MB cache, 256 MB mmap, `temp_store=MEMORY`. Removes ~5–8 fsyncs per photo job |
| Photo listing payload | `photos/listing.rs:63` | `Photo.embedding` (768-float JSON, 8–15 KB) serialized on every row | **Fixed** | Field removed from the DTO; ~0.4–0.75 MB less JSON per 50-photo page. DB still reads the column (`SELECT *`) — see Open |
| Thumbnail fast path | `photos/listing.rs` | Every tile did `SELECT *` + full-row mapping before hitting the on-disk cache | **Fixed** | 7-column `ThumbnailMeta` lookup; full row only on cache miss. 50 tiles/page no longer read OCR/embedding payloads |
| Exact duplicates | `utilities.rs` `get_duplicates` | Unindexed `GROUP BY hash` + one full-table `SELECT *` per group | **Fixed** | `idx_photos_hash` + single grouped join |
| Visual duplicates | `utilities.rs` `get_visual_duplicates` | O(n²): ~5×10⁹ pairs at 100k, two hex parses per pair, on a Tokio worker | **Fixed** | Multi-index hashing (6 blocks, pigeonhole-exact for Hamming ≤ 5), parse once, union-find clusters, `spawn_blocking`. Roughly ~10⁷ candidate ops at 100k |
| Deep pagination | `photos/listing.rs:69` | `LIMIT ? OFFSET ?` is O(offset) | **Open** | Keyset pagination (`date_taken,id < ?`) — requires frontend cursor support |
| Listing column list | `models.rs` `PHOTO_LIST_COLUMNS` | `SELECT *` made SQLite read `embedding`, `embedding_blob`, `ocr_bboxes` and `adjustments_json` overflow pages for every row, even though no listing consumer reads them | **Fixed** | Named projection on the gallery, explore, agent and cull reads. Single-photo detail keeps `SELECT *` because export/XMP do need the full row. 24 `SELECT * FROM photos` remain: 16 are deliberate full-row updates, 8 are small bounded listings (*Open*, see priority matrix) |
| Explore aggregations | `routes/explore.rs` | Originally `explore_insights`, `explore_themes` and the season/timeline feeds ran `SELECT *` with **no LIMIT**. Insights and themes now use `PHOTO_LIST_COLUMNS` (`explore.rs:111,209`) and the timeline feed has `LIMIT 60` (`explore.rs:257-259`); the season feed still runs `SELECT *` unbounded | **Partially resolved** | The narrow projection cuts the bytes for insights/themes and the timeline feed is now bounded. Pushing the `HashMap` counting into SQL `GROUP BY` remains the real fix for insights/themes — a 100k library still allocates 100k rows per request |
| Trash purge | `utilities.rs` `purge_trash` | Loaded every trashed row in full to use one field | **Fixed** | `SELECT id` — the loop only needs the id |
| Search | `utilities.rs` `fused_search` | `LIKE '%term%'` over 5 columns = full scan per term | **Fixed** | FTS5 **trigram** external-content index (`photos_fts`) + sync triggers. Substring semantics preserved; 1–2 char patterns still scan |
| Per-stage job writes | `services/worker.rs` | `current_stage` UPDATE ran for every planned stage, including analyzers that `should_run` was about to skip | **Mitigated** | The write now happens only when an analyzer actually executes, so skipped stages cost nothing. One commit per executing stage remains; keeping progress in memory and flushing once per job is the rest |
| Telemetry writes | `routes/mod.rs` + `services/telemetry.rs` | Sampled request inserts use one standalone INSERT each | **Open** | Batch through a channel (`log_events_batch` already exists) |
| `VACUUM INTO` backups | `utilities.rs` | Holds the write lock for the whole copy | **Open** | Schedule during idle; use a dedicated connection and report progress |

### Search and vector index

| Area | Hot path | Problem | Status | Lever / expected gain |
|------|----------|---------|--------|-----------------------|
| Boot time | `services/vector_index.rs` | Rebuilt HNSW from every blob on every boot, blocking `axum::serve` | **Fixed** | Persisted graph + id map + manifest; loads when the DB has not shrunk, then applies `id > max_photo_id` delta. 100k vectors ≈ 300 MB: minutes → ~1 s on an unchanged library |
| Rebuild blocking | `services/vector_index.rs` | Graph construction ran on the async runtime | **Fixed** | `spawn_blocking` for build and dump |
| Duplicate inserts | `services/vector_index.rs` | Re-embedding a photo appended a second internal id | **Fixed** | `indexed: HashSet<i64>` guard; next full rebuild picks up the newer blob |
| Index invalidation | `routes/settings.rs` `reset_library` | In-memory and persisted vectors survived a reset | **Fixed** | `clear_persisted_index` + synchronous rebuild after `DELETE FROM photos` |
| Recall/latency tuning | `vector_index.rs` | `M=16`, `ef_construction=200`, `ef_search=100` fixed | **Open** | Measure recall@10 vs `ef_search` on a sample; expose as config |
| Startup search window | `agent_search.rs` | Falls back to loading every blob and brute-force cosine while HNSW is empty | **Open** | Return “index warming” instead of scanning 300 MB+ of blobs |

### AI pipeline

| Area | Hot path | Problem | Status | Lever / expected gain |
|------|----------|---------|--------|-----------------------|
| Redundant captions | `services/worker.rs` | Vision (pri 100) wrote `ai_summary`, then Florence-2 (pri 90) still ran a full caption + object detection whose `COALESCE` write was discarded | **Fixed** | `has_summary` refreshed after vision, so Florence is skipped. Avoids an estimated 2–8 s GPU / 10–30 s CPU per photo |
| Redundant decodes | `services/worker.rs` + analyzers | Each of 5 analysers independently decoded the full-resolution source (up to ~6 decodes/photo, ~96 MB each for 24 MP) | **Mitigated** | One temporary 2048 px working copy per job (`generate_working_copy`), shared by all analysers, deleted after the job. ~3–5× less decode CPU and transient RAM. True single-decode requires passing an owned image through the `Analyzer` trait |
| LLM process churn | `services/llm_server.rs` | Agent↔Vision “mode switch” killed and reloaded the **same** GGUF, 2–8 s per switch | **Fixed** | One server on :9090; `LlmMode` is now descriptive only |
| Vision payload | `services/llm_client.rs` | Full JPEG read + base64 **twice** per photo (~19 MB for a 7 MB file) | **Fixed** | Encode once, downscale to 896 px before base64. Payload drops to ~0.1–0.3 MB |
| Florence logits | `services/florence2.rs` | Copied the whole vocabulary row per generated token | **Fixed** | Argmax directly over the last-position slice |
| Florence tensors | `services/florence2.rs` | Rebuilds/clones encoder states and cross-attention KV per decode step | **Open** | `ort` 2.0-rc.13 accepts only owned tensors; needs an upstream borrowed/shared input or a custom binding. ~29 MB memcpy/step today |
| Batch inference | `services/siglip.rs` | `embed_images_batch` exists, worker uses single-image `embed_image` | **Open** | Batch 8–16 photos per `session.run`; requires scheduler batching over multiple jobs. Largest remaining CPU lever on GPU |
| Inference slot | `services/inference_slot.rs` | One global async mutex; interactive edits queue behind batch work | **Open** | Priority-aware slot (interactive > background) instead of FIFO |
| `-np 1` | `llm_server.rs` | A single llama-server slot serializes agent chat and captioning | **Open** | Raise `-np` or add a request priority queue; memory cost is KV cache per slot |

### Media and I/O

| Area | Hot path | Problem | Status | Lever / expected gain |
|------|----------|---------|--------|-----------------------|
| Watcher sweep | `services/watcher.rs` | Full recursive walk + `SELECT path FROM photos` (all 100k rows) every 60 s, on an async worker | **Mitigated** | 60 s → 300 s (notify events still import immediately) and the walk runs in `spawn_blocking`. A persisted `(path, mtime, size)` cache is the next step |
| Range requests | `photos/listing.rs` `get_photo_file` | Original-file route did not advertise `Accept-Ranges`, so a browser could not seek into video without buffering the file | **Fixed** | Plaintext branch now goes through `media_stream::serve_seekable_file` (206 + `Content-Range`), the same responder `/local` uses; `/lan/photos/:id/file` forwards the header too. Vault media stays whole-body because it is decrypted in memory |
| Proxy generation | `services/video_proxy.rs` | ffmpeg process spawn per uncached video | **Mitigated** by cache | Keep proxies warm at import; surface progress |
| Thumbnail variants | `services/thumbnail.rs` | 400 px only; HiDPI was upscaled | **Fixed** (frontend) | Grid now supplies `1x=400 / 2x=800` `srcSet`; backend generates variants on demand |
| Lightbox prefetch | `viewers/Lightbox.tsx` | Prefetched six 400 px thumbnails, then loaded full-res separately | **Fixed** | Prefetch ±1 at the URL the viewer actually uses (`/local` or HEIC 2048) |

### Frontend

| Area | Hot path | Problem | Status | Lever / expected gain |
|------|----------|---------|--------|-----------------------|
| Shell re-renders | `hooks/appState/useFilters.ts` | `setCurrentView` recreated each render → `onNavigate` unstable → `React.memo(MainContent)` never bailed out | **Fixed** | `useCallback`; shell no longer re-renders on unrelated App state |
| NLE playback | `VideoEditor/*`, `PreviewArea` | Whole store destructured; playhead updated every animation frame re-rendered the editor | **Fixed** | Playhead subscribed inside `PreviewArea` and an isolated `TimelinePlayhead`; panels use field selectors; active clips keyed by visible clip ids; keyboard listener no longer re-bound per frame |
| Map time-lapse | `MapView/index.tsx` | Progress committed at 60 Hz; each commit re-filtered photos and rebuilt every Leaflet marker | **Mitigated** | Committed at 4 Hz (`commitIntervalMs = 250`, `MapView/index.tsx:339-341`; 60 Hz thrashes Leaflet). Incremental marker diffing is still the proper fix |
| Map markers | `MapView/components/PhotoMarkers.tsx` | Effect depends on `geoPhotos` identity and callback props; full teardown/rebuild | **Open** | Keyed marker map (add/remove diff), memoised `divIcon`, stable callbacks |
| Gallery filtering | `hooks/usePhotoSorting.ts` | Filter + sort every accumulated photo in the client | **Open** | Server-side filter/sort + query cache; today cost grows with scroll depth |
| Photo updates | `usePhotos.ts`, `App.tsx` | `photo_updated` had two subscribers, each re-mapping the whole gallery array and cache-busting the same thumbnail twice per save. A third subscription (`update_photo`) had no emitter at all | **Fixed** | Single handler in `usePhotos`; `App` keeps only `onPhotoLocationUpdate` (a live prop). The Lightbox already pushes the cache-busted payload into `selectedPhoto` via `onPhotoSelect`, so nothing was lost |
| Jobs polling | `store/jobsStore.ts`, `DashboardView` | 3 s polling committed `isLoading` twice per interval and fresh array/object identities every time, so whole-store subscribers re-rendered on an idle queue | **Mitigated** | `isSameSnapshot` suppresses the commit when a poll changes nothing observable. Polling still overlaps SSE: `NotificationsButton` keeps its own copy of `background_job_status` instead of feeding `jobsStore`, which is the prerequisite for dropping the interval |
| Dead code | `components/activity/ActivityCenter.tsx` | Never imported; unreachable, including its 2 s/8 s poll | **Fixed** | Deleted. The folder is gone; `jobsStore` now has one consumer (`DashboardView`) |

## Improvement priority matrix

Every lever still open, scored so the next pass can pick without re-reading the code.
Scores are judgement calls grounded in the rows above, not measurements — the
[measurement gate](#measurement-gate) is what converts them into facts.

Rubric, 1–5, **higher impact/cliff = more valuable, higher effort/risk = more expensive**:

- **Impact** — perceptible time or memory recovered.
- **Cliff** — how the cost grows with library size (1 = flat, 5 = unbounded or superlinear).
- **Effort** — 1 = local edit, 5 = cross-cutting redesign.
- **Risk** — odds of changing behaviour you must not change (auth, media loss, visible regression).
- **Score** — `Impact × Cliff ÷ (Effort + Risk)`. Sort by it; break ties toward higher Cliff.

| Rank | Lever | Hot path | Impact | Cliff | Effort | Risk | Score |
|---|---|---|---|---|---|---|---|
| 1 | SQL-side aggregation for Explore (`GROUP BY` instead of `HashMap` over `Vec<Photo>`) | `explore.rs` ×3 unbounded | 4 | 5 | 3 | 2 | **4.0** |
| 2 | Server-side gallery filter/sort + query cache | `usePhotoSorting.ts` | 5 | 5 | 4 | 3 | **3.6** |
| 3 | Return "index warming" instead of brute-forcing every blob at boot | `agent_search.rs` | 2 | 3 | 1 | 1 | **3.0** |
| 4 | Keyset pagination (kills O(offset)) | `photos/listing.rs:69` | 3 | 4 | 3 | 2 | **2.4** |
| 5 | Named projection on the 8 remaining read-only `SELECT *` listings | `albums.rs`, `utilities.rs`, `explore.rs` | 2 | 2 | 1 | 1 | **2.0** |
| 6 | Batch telemetry inserts through a channel | `telemetry.rs` | 2 | 3 | 2 | 1 | **2.0** |
| 7 | Keyed Leaflet marker diff + memoised `divIcon` | `PhotoMarkers.tsx` | 3 | 3 | 3 | 2 | **1.8** |
| 8 | Persisted `(path, mtime, size)` index cache for the watcher | `watcher.rs` | 3 | 3 | 3 | 3 | **1.5** |
| 9 | Measure recall@10, expose `ef_search`/`M` as config | `vector_index.rs` | 3 | 2 | 2 | 2 | **1.5** |
| 10 | Batch SigLIP over multiple jobs (`embed_images_batch` is unused) | `worker.rs` + `siglip.rs` | 5 | 2 | 4 | 3 | **1.4** |
| 11 | Priority-aware inference slot (interactive beats batch) | `inference_slot.rs` | 4 | 2 | 3 | 3 | **1.3** |
| 12 | One owned decode shared through the `Analyzer` trait | `worker.rs` + 5 analyzers | 4 | 2 | 4 | 3 | **1.1** |
| 13 | Job progress in memory, one commit per job | `worker.rs` `update_stage` | 2 | 2 | 2 | 2 | **1.0** |
| 14 | Florence-2 KV/encoder tensor reuse | `florence2.rs` | 4 | 2 | 5 | 3 | **1.0** · blocked on `ort` owned-tensor API |
| 15 | `VACUUM INTO` off the write lock, with progress | `utilities.rs` | 2 | 2 | 3 | 3 | **0.7** |
| 16 | More `llama-server` slots than 1 | `llm_server.rs` `-np` | 3 | 1 | 1 | 3 | **0.7** · costs KV-cache RAM per slot |
| 17 | Feed SSE job events into `jobsStore`, then delete the 3 s poll | `NotificationsButton.tsx` | 2 | 1 | 3 | 2 | **0.4** |

### Read the ranking twice: it optimises one axis

Score orders by **scalability risk** — what breaks as a library grows toward 100k–200k. It
deliberately underranks the two levers that dominate *throughput* on a healthy machine:

- **Indexing speed** is bounded by rank 10 (batch inference) and rank 12 (single decode), not
  by anything in the top five. If the goal is "import my library faster", start there.
- **Perceived responsiveness** is dominated by rank 11 (the global inference mutex makes the
  app feel frozen during indexing) and rank 2.

Pick the axis first, then read down the matching column.

### Attack order

- **Now (an afternoon, no behaviour change):** 3, 5, 13.
- **Next (needs a design decision):** 1, then 4 and 2 together — both need a cursor contract
  between `listing.rs` and `usePhotos`, and doing one without the other leaves the O(n) work
  in place.
- **Only after measurement:** 10, 11, 12, 14. These are the expensive ones; each should be
  justified by a profile line, not by this table.

### Measurement gate

No row in this file has been benchmarked on a real library. Before committing to anything
above rank 9, capture the baseline the [playbook](#measurement-playbook) describes: cold boot
on an indexed 100k library, one full AI sweep, and a scroll-to-bottom of 10k photos. Ranks 1–4
are predictions; ranks 10–14 are predictions about hardware this project has not profiled.

## Behavioural changes from this pass

These are intentional and worth knowing when reviewing diffs:

1. `Photo.embedding` is no longer part of the JSON API. Nothing in `frontend/`, `cli/`, or
   `scripts/` read it; internal consumers use `embedding_blob`.
2. Lexical search now goes through FTS5 trigram when available and falls back to the old
   `LIKE` scan automatically. Substring matching is preserved.
3. Analyzers receive a temporary 2048 px JPEG for still images. Very fine text (dense
   document scans) may lose a little OCR fidelity in exchange for a several-fold decode
   reduction; the original is still used if the working copy cannot be produced.
4. Vision captions are generated from an 896 px copy, not the original bytes.
5. `llama-server` always listens on **:9090**. `LlmMode` remains in the API but no longer
   changes ports or restarts the process.
6. The periodic watch-folder sweep is every **300 s**; `notify` still imports live changes
   immediately and “Rescan Now” is unchanged.
7. Visual-duplicate clusters are now transitive (union-find) instead of greedy seed order.
8. Listing responses (`/photos`, `/explore`, `/cull`, agent search) are built from
   `PHOTO_LIST_COLUMNS` and therefore no longer carry `ocr_bboxes` or `adjustments_json`;
   both serialize as absent. `GET /api/v1/photos/:id` still returns the full row, and the
   lightbox already fetches boxes from `POST /photos/:id/ocr-bboxes`. Out-of-tree consumers
   reading those fields off a *list* must switch to the detail route.
9. `/photos/:id/file` (and `/lan/photos/:id/file`) advertise `Accept-Ranges: bytes` and answer
   `Range` with `206` + `Content-Range` for plaintext originals. That route now also sends
   `Cache-Control: private, max-age=3600`, which it previously omitted entirely.
10. `background_jobs.current_stage` is written only when an analyzer actually executes, so a
    stage gated out by `should_run` no longer appears as the current stage.
11. `App.tsx` no longer subscribes to `photo_updated` (handled once in `usePhotos`) or to
    `update_photo`, which had no emitter anywhere in the repo.
12. `components/activity/ActivityCenter.tsx` is deleted — unreachable since the shell moved job
    status into `NotificationsButton`.

## Measurement playbook

### Commands

```bash
# Backend correctness + perf-sensitive paths
cd backend_rust && cargo test

# Query plans (look for "SCAN photos" on hot paths)
sqlite3 prism.db "EXPLAIN QUERY PLAN SELECT * FROM photos WHERE is_trash=0 AND is_locked=0 ORDER BY date_taken DESC, id DESC LIMIT 50;"
sqlite3 prism.db "EXPLAIN QUERY PLAN SELECT rowid FROM photos_fts WHERE photos_fts.ai_summary LIKE '%bicycle%';"

# Index health
sqlite3 prism.db "PRAGMA integrity_check; PRAGMA optimize;"

# Frontend
cd frontend && pnpm tsc && pnpm test -- --run
```

### Recommended benchmarks

Run each twice: once on the previous commit (“before”), once on the current tree. Keep the
same library and machine.

| Scenario | What to record | Suggested method |
|----------|----------------|------------------|
| Cold boot, fully indexed 100k library | time to `/health` 200; RSS | `time` around `cargo run --release`; `/usr/bin/time -v` |
| Import 1,000 photos | wall time, CPU, peak RSS | `time` + `/proc/<pid>/status` `VmHWM` |
| Full AI sweep | s/photo, WAL size, commits | `RUST_LOG=prism_backend_rust=debug` scheduler lines |
| Gallery scroll 10k photos | dropped frames, JS heap | Chrome Performance panel + Memory snapshot |
| Lexical search | p50/p95 latency | `curl -w` against `/api/v1/utilities/search/fused?q=...` |
| Visual duplicates | wall time | `curl -w` against `/api/v1/utilities/visual-duplicates` |
| NLE playback | commit count / frame time | React Profiler “highlight updates” |
| Map time-lapse | long tasks, marker count | Performance panel |

### Where to add instrumentation next

- `worker.rs`: emit per-stage durations (already logs Florence; add stages uniformly).
- `vector_index.rs`: log load vs rebuild counts and durations (partially present).
- `fused_search`: log whether the FTS branch was used and row counts.
- `/health`: expose index status (`hnsw vectors`, `fts rows`, `jobs pending`) for smoke tests.

## Verification status

### Earlier pass (pragmas, Florence skip, FTS5, HNSW persistence, visual dedup)

- Backend: `cargo check --all-targets` clean; **201 `#[test]`/`#[tokio::test]` attributes** across `backend_rust/src` at last count, including new
  `test_fts_index_tracks_searchable_columns` and `test_vector_index_persists_and_reloads`.
- Frontend: `tsc --noEmit` clean. `eslint` reports one pre-existing React Compiler
  memoization error in `PreviewArea` (present at `HEAD`) and warnings in untouched code.
- Not verified in a running app during that pass: NLE playback smoothness, map time-lapse
  feel, and HiDPI `srcSet` selection. These are type-checked and linted but should be eyeballed
  once.

### Projection and response pass

- Backend: `cargo check --all-targets` clean; **201 `#[test]`/`#[tokio::test]` attributes** across `backend_rust/src` at last count, after the projection,
  `Accept-Ranges`, `worker.rs` stage-write and `purge_trash` changes.
- Frontend: `tsc --noEmit` clean. Tests **244 passed / 9 failed** — the same counts and the same
  two files as before (`store/__tests__/mobileStore.test.ts`,
  `components/Editor/ImageEditor/__tests__/TransformPanel.test.tsx`); nothing here touches them.
- `eslint` on `App.tsx` went from 50 errors / 4 warnings at `HEAD` to 49 / 3, so the removed
  subscriptions added no problems (the `rules-of-hooks` errors are a pre-existing early-return
  structure in that component, not something this pass introduced).
- Still not exercised in a running app: `206` responses through a video seek, and whether any
  out-of-tree plugin reads `ocr_bboxes` / `adjustments_json` off a *listing* response
  (behavioural change 8).
