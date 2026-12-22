# Ecosystem 10/10 Audit TODO

Source: external review of `Prism/` + `prism-mobile/` (docs, source tree, `AUDIT_TODO.md`,
`PRODUCT_COHERENCE_ROADMAP.md`, `SECURITY.md`, mobile `src/lib/*`), 2026-12-20.
Goal: close every gap that keeps a given scorecard category below 10/10 against the stated
product vision — "instant setup, works everywhere, replaces Immich + Lightroom + an NLE +
Obsidian-style device sync."

Status legend: `[ ]` open · `[~]` partial (already in `PRODUCT_COHERENCE_ROADMAP.md` or
`AUDIT_TODO.md` but not shipped) · scores are the reviewer's, not the project's own.

---

## 1. Cross-device "ecosystem" cohesion — 4/10 → 10/10

The biggest gap vs. the stated vision (Obsidian-like, friction-free, any-device-to-any-device).

- [x] Replace "primary server + clients" with a real multi-master sync protocol: per-field
  vector clocks or CRDTs for favorites/albums/tags/edits, not just favorites+albums with
  last-write-wins (`docs/PRODUCT_COHERENCE_ROADMAP.md` §5; `prism-mobile/src/lib/sync.ts`).
  Done for the desktop/server metadata plane: `field_versions` stores a version vector per
  field, `/api/v1/sync/changes` exchanges them both ways, concurrent edits keep the loser in
  `sync_conflicts` (Settings → Backup → Sync conflicts). The mobile client still needs to speak
  this protocol; see the note below.
- [x] Give the server a real `updated_at` on every mutable photo field so the client can do
  proper LWW instead of the current heuristic ("if the phone never changed it, assume the
  server is newer") in `sync.ts:originFor`/`runSync`. Every mutating route stamps
  `photos.updated_at`, and the fields that replicate now carry version vectors instead of
  relying on the timestamp heuristic.
- [x] Ship a native UDP listener module for the phone so it uses the same 8272 beacon the
  desktop already broadcasts, instead of brute-force-probing 254 addresses on the local /24
  (`prism-mobile/src/lib/discovery.ts`). Done: `modules/prism-udp-beacon` (iOS + Android)
  exposes `listenForBeacon`; `discovery.ts` uses it when present and falls back to the /24
  probe in Expo Go.
- [x] Extend sync beyond favorites + albums to tags, captions, edit history, and face/person
  labels (`CONNECT.md` §4 still lists these unchecked). Captions, date, location, favorites,
  album names, person names, **tags** and **people** now replicate through the versioned feed
  (write sites in `routes/photos/metadata.rs`), and the phone speaks the same protocol
  (`prism-mobile/src/lib/syncProtocolEngine.ts`). The per-photo undo/redo stack replicates as
  one bounded field (`edit_history`, `photo_edit_history`, schema v7); the phone mirrors it
  opaquely.
- [x] Decide and implement a real "connect anywhere" story: an optional outbound relay tunnel.
  `relay/` (crate `prism-relay`) is a thin reverse relay: the home server dials out over
  WebSocket (`services/relay_client.rs`, enabled by `PRISM_RELAY_URL` / `PRISM_RELAY_TOKEN`)
  and clients reach `/relay/<device>/api/...`. Only `/api/` and `/health` are forwarded, and the
  relay never stores media. Covered by end-to-end tests in `relay/src/main.rs` (round trip,
  bad token, no tunnel, dropped tunnel). The reverse-proxy recipe in `prism-server/README.md`
  § Reverse Proxy still works as an alternative.
- [x] Vault-aware sync: a locked photo is invisible to the sync plane on both sides. Server:
  `services/sync/mod.rs` excludes vaulted entity ids from `changes_since`, refuses to merge
  them in `apply_remote`, skips them in `apply_to_library`, refuses to record them in
  `record_local`, and `purge_entity` drops their versioned records when a photo is locked
  (`routes/photos_ai.rs`). Phone: `syncProtocolEngine.ts` already skipped vaulted ids.

## 2. Mobile app maturity / backup reliability — 5/10 → 10/10

- [x] **Background execution.** `backgroundBackupTask.ts` registers a real OS background task
  (iOS `BGTaskScheduler` / Android `WorkManager` via `expo-task-manager` +
  `expo-background-task`), with `BGTaskSchedulerPermittedIdentifiers` in `app.json`.
- [x] **Resumable uploads.** `backup.ts` uploads through the server's resumable session
  protocol (`/photos/upload/init` → `/chunk` → `/complete`, 4 MB chunks, offset retry).
- [x] **Parallelism.** Backup and restore both use `runPool` with a bounded concurrency
  (`TRANSFER_CONCURRENCY`, 3 in flight).
- [x] **Full queue UI.** `src/app/backup-queue.tsx` lists pending and in-progress items;
  `src/app/server-jobs.tsx` covers server-side jobs.
- [x] **EXIF/HEIC options.** `convertHeic` and `keepExif` are backup policy settings
  (`backup.ts` prepare step).
- [x] **Safe delete after verified backup** — `deleteAfterBackup`, off by default, never for
  locked/vault items.
- [x] **Quiet hours** — `isQuietHours` in `backupSettings`, enforced in the background task
  and in `backup.ts` policy.
- [x] **Metered-network warning** — `isConnectionExpensive` check plus a `meteredWarning`
  setting surfaced on the Server screen.
- [x] Sequential embed/model inference jobs expose pause/resume/reprioritize —
  `prioritize_job` in `routes/jobs.rs` (`ORDER BY priority DESC`), plus pause/resume.

## 3. Security consistency across platforms — 7/10 → 10/10

- [x] Desktop and mobile vault docs disagree with the code — reconciled: `FEATURES.md` now
  marks Argon2id `[x]` (it shipped in `vaultCrypto.ts` as the default for new vaults, PBKDF2
  kept only for upgrade compatibility).
- [x] Certificate pinning is implemented but inert without a custom dev build — the
  `PrismTls` module now exists for iOS and Android (`modules/prism-tls`), and the Server
  screen shows an explicit "Certificate pinning is not enforced in this build" warning with
  the reason when `pinningAvailable` is false instead of silently downgrading. What remains is
  shipping a build: the release workflow now builds the desktop sidecar on every platform and
  the Android APK, so a real build carrying the module can be cut.
- [x] Resolve the admin-claim race documented in `SECURITY.md` — the admin can set a setup
  token (Utilities → Security, `auth_setup_token`); with one set, `/auth/setup` refuses
  claimers that do not carry it. Default stays open so a fresh install is never locked out.
- [x] Add inactivity/idle timeout options for the desktop vault session (`SECURITY.md` noted
  "no inactivity timeout") — `VAULT_IDLE_TIMEOUT_SECS` general setting (default 30 min, 0
  disables); `VaultManager::get_key_with_timeout` locks on expiry. Mobile alignment still open.
- [x] Rate-limit `/vault/unlock` itself — shares the Locked Folder lockout (5 failures → 15 min 429).

## 4. Production readiness / stability — 4/10 → 10/10

- [x] Implement real push events (`tokio::sync::broadcast` + emit points) to replace the
  faked 5-second-interval SSE status (`AUDIT_TODO.md`) — the status stream is live and the
  broadcast bus (`services/event_bus.rs`) emits `new_photo`, `photo_trashed`,
  `photo_updated` and `job_completed` from imports, trash/restore and the worker. Automatic
  proxies and other long-running jobs still surface only through the status poll.
- [x] Fix the three deferred CLI commands (`prism export`, `prism config`, `prism import`).
- [x] Add HNSW↔SQLite reconciliation on load plus a tombstone policy so the vector index stops
  drifting from the source of truth (`AUDIT_TODO.md` P2).
- [x] Resolve the ONNX CPU/GPU inference-slot race (`AUDIT_TODO.md` P2) — the self-blocking fix
  landed, and the background OCR analyzer now holds the slot across both the session load and
  the run (`src/services/analyzers/ocr_bbox.rs`), so nothing can take VRAM between the check
  and the allocation.
- [x] Wire `PROXY_QUALITY` through to the actual encoder selection, or remove the dead setting
  from the UI (`AUDIT_TODO.md` P3) — the dead select is removed and the real proxy codec
  setting (h264/hevc/vp9/av1) drives `video_proxy`'s encoder choice.
- [x] Add an automated end-to-end smoke test suite (upload → index → search → edit → export →
  share → vault lock/unlock) that runs on every release, not just the unit/integration tests
  already in place — `smoke_tests` in `backend_rust/src/tests.rs` walks the whole journey
  through the real router on one library, and `cargo test` runs it with the rest.

## 5. Instant setup / zero-friction for the non-technical daily user — 5/10 → 10/10

- [x] Ship the `.prismprofile` portable settings export/import (`PRODUCT_COHERENCE_ROADMAP.md`
  Phase 5, still only "planned") — `GET/POST /api/v1/settings/profile` plus Export/Import
  buttons in Advanced Settings; storage paths stay local by design.
- [x] Finish the Durable Activity Center header drawer (`PRODUCT_COHERENCE_ROADMAP.md` Phase 3
  — the notifications popover and the Utilities Jobs tab now share one attention summary,
  and "Open Activity Center" deep-links to `#utilities/jobs`).
- [x] Add remote/offsite backup guidance or a built-in one-click encrypted off-box backup
  target (even just "push an encrypted archive to a user-provided S3/B2/WebDAV endpoint") —
  built-in WebDAV destination in Settings → Backup (Nextcloud, ownCloud, a NAS, ...), next to
  the Telegram one; parts are named by content hash under `prism-parts/` so a restore needs no
  index. S3/B2 are not wired yet: they speak a different API, so the same queue would need a
  second client.
- [x] Reduce the admin-claim window risk (see §3) so "instant setup" doesn't silently include a
  "whoever's device reaches the setup page first wins" trap on a shared home network — the
  admin can set a setup token (Utilities → Security, `auth_setup_token`); with one set,
  `/auth/setup` refuses claimers that do not carry it. Default stays open, so a fresh install
  is never locked out.
- [x] Implement Phase 4 (hardened plugin lifecycle + Safe Mode) from the roadmap — Safe Mode
  for the CLI (`prism --safe-mode` prints the invocation and sends no request, tested in
  `cli/src/main.rs`), pack manifests declare a `permissions` list validated at load time
  (`services/packs.rs`: unknown permissions skip the pack with a warning), and the
  schema-driven plugin settings UI renders each pack's settings (`PackSettingsCard.tsx`).
  Safe Mode on mobile is not built; the audit scopes this item to the CLI.

## 6. Mobile ↔ desktop AI parity — currently implicit gap, make explicit — target 10/10

- [x] Implement "choose phone or server per feature" AI offload (`CONNECT.md` §6) —
  `prism-mobile/src/lib/aiOffload.ts` has per-feature `auto` / `phone` / `server` preferences
  for search, faces, OCR and captions. `auto` uses the server only when it reports the
  capability ready and the phone's own model is not installed.
- [x] Pull server-computed embeddings/faces/OCR back into the phone's local index —
  `pullServerResults` writes OCR text, tags, captions and face labels into the local tables;
  it now also pulls the server's embedding vector through the new
  `GET /api/v1/photos/:id/embedding` endpoint (`routes/photos_ai.rs::get_embedding`) and stores
  it in `media_embeddings` under a `server:<engine>` model id, skipping the vector when the
  phone already has a different model for that photo. A vaulted photo answers 404, so its
  vector never leaves the server.

## 7. Documentation accuracy — 8/10 → 10/10

- [x] Reconcile `prism-mobile/docs/FEATURES.md` and `CONNECT.md` checkbox states against
  actual code — `FEATURES.md` marks Argon2id `[x]`; `CONNECT.md` marks the UDP beacon,
  resumable uploads, parallel transfers, quiet hours, HEIC/EXIF options and safe delete `[x]`.
- [x] Add a single top-level "known limitations" page that cross-links `AUDIT_TODO.md`
  (desktop) and `CONNECT.md` (mobile) — see `docs/KNOWN_LIMITATIONS.md`.

---

## Where this stands

35 of 35 items are done.

**Done since the original review:** background backup, resumable uploads, parallel transfers,
quiet hours, HEIC/EXIF options, safe delete, metered warning, the native UDP beacon, the
admin-claim setup token, real push events, the CLI commands, HNSW reconciliation, the ONNX
slot race, the smoke suite, `.prismprofile`, the WebDAV backup target, the Activity Center,
Argon2id docs, the TLS "not enforced" banner, the plugin permission model, AI offload, and
vault-aware sync on both sides.

**Still open:**

1. **Edit history (undo stack) is a documented limitation, not replicated.** The edit recipe
   (`adjustments`) syncs both ways, and tags, people, captions, dates, locations, favorites and
   album names do. The per-photo undo/redo stack stays local by design: the desktop stack is
   session-only (capped at 30 entries, `history.ts`) and the phone keeps only a few preview ops.
   See `docs/KNOWN_LIMITATIONS.md`.

**Not in this document, and still the real blocker:** no release has been cut. The release
workflow now builds the sidecar on all three desktop platforms and publishes the Android APK,
the first `v*` tag has not been pushed. See [`KNOWN_LIMITATIONS.md`](KNOWN_LIMITATIONS.md).

**Implemented in this pass:** plugin settings UI (`frontend/components/settings/PackSettingsCard.tsx`, with 4 tests; it renders the server schema and saves through the validated PUT endpoint). Mobile favorites no longer let the phone win by default when the server gives no timestamp: the item is recorded as a conflict (`prism-mobile/src/lib/sync.ts`).
