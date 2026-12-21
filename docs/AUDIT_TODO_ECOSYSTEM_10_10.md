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
- [ ] Ship a native UDP listener module for the phone so it uses the same 8272 beacon the
  desktop already broadcasts, instead of brute-force-probing 254 addresses on the local /24
  (`prism-mobile/src/lib/discovery.ts`). The current approach is slow, drains battery, and
  misses non-/24 subnets.
- [~] Extend sync beyond favorites + albums to tags, captions, edit history, and face/person
  labels (`CONNECT.md` §4 still lists these unchecked). Captions, date, location, favorites,
  album names and person names now replicate through the versioned feed, and the phone speaks
  the same protocol (`prism-mobile/src/lib/syncProtocolEngine.ts`); tags, edit history and
  face/person assignments still need their write sites wired in.
- [ ] Decide and implement a real "connect anywhere" story: today everything is LAN-only; add
  an optional relay/remote-access mode (e.g. WireGuard-style tunnel or a thin relay server)
  so "my devices find each other" also works off the home network, which Obsidian Sync and
  Immich-behind-a-domain both do today.
- [ ] Vault-aware sync: CONNECT.md §4 flags "locked items never sync in the clear" as still
  unchecked — implement before advertising vault + sync together.

## 2. Mobile app maturity / backup reliability — 5/10 → 10/10

- [ ] **Background execution.** `prism-mobile/src/lib/autoBackup.ts` only runs while the JS
  app is alive (library-change + NetInfo listeners); there is no registered OS background
  task (iOS `BGTaskScheduler` / Android `WorkManager`/foreground service). A backup that only
  runs while the app is open is not "automatic" in the way Immich's is. Add a real background
  upload worker.
- [ ] **Resumable uploads.** `backup.ts`/`restore.ts` transfer whole files one at a time with
  no chunked/resumable protocol; a half-sent file restarts from zero (`CONNECT.md` §2, §3 —
  both explicitly unchecked). Add range-resumable upload/download.
- [ ] **Parallelism.** Backup and restore loops are strictly sequential (`for (const item of
  items)` in both `backup.ts` and `restore.ts`); batch with bounded concurrency for large
  libraries.
- [ ] **Full queue UI.** `CONNECT.md` §2 lists "resumable uploads and a full queue screen" as
  in progress — ship the queue screen (pending + in-flight + failed, not just a count).
- [ ] **EXIF/HEIC options.** "Convert HEIC to JPEG / keep original quality" and "keep or strip
  EXIF/GPS" on backup are unchecked in `CONNECT.md` §2 — needed before recommending this as a
  daily-driver backup tool for iPhone users (HEIC is the iOS default).
- [ ] **Safe delete after verified backup** (`CONNECT.md` §2) — unchecked; without it, "backup"
  cannot be the basis for freeing phone storage, a top use case for a photo backup app.
- [ ] **Quiet hours** for backup scheduling (`CONNECT.md` §2) — unchecked.
- [ ] **Metered-network warning** (`CONNECT.md` §9) — unchecked; today a misconfigured
  Wi-Fi-only toggle is the only protection against a mobile-data bill surprise.
- [ ] Sequential embed/model inference jobs should also expose pause/resume/reprioritize per
  `CONNECT.md` §6 ("reprioritize still pending").

## 3. Security consistency across platforms — 7/10 → 10/10

- [ ] Desktop and mobile vault docs disagree with the code: `FEATURES.md` still lists
  "Argon2id key derivation in a native module" as unchecked, but `vaultCrypto.ts` already
  ships Argon2id (pure JS via `@noble/hashes`, 64 MiB / 3 passes) as the **default** for new
  vaults, with PBKDF2 kept only for upgrade compatibility (`db.ts` migration `kdf` column).
  **Update `FEATURES.md`/`CONNECT.md` to stop under-selling a feature that's already shipped** —
  this is a documentation debt, not a code gap.
- [ ] Certificate pinning is implemented but inert without a custom dev build (`tls.ts` reports
  `pinningAvailable=false` in Expo Go). Ship a default dev/prod build that includes the
  `PrismTls` native module so pinning is actually enforced out of the box, and surface a clear
  "not enforced" banner in Expo Go instead of silently downgrading security.
- [ ] Resolve the admin-claim race documented in `SECURITY.md` ("first client to reach
  `/auth/setup` owns the library") with an actual fix, not just a warning banner: e.g. require
  the claim request to originate from loopback for the first N seconds after a fresh install,
  or generate a one-time setup code printed to the server console/log.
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
- [~] Implement Phase 4 (hardened plugin lifecycle + Safe Mode) from the roadmap — currently
  "Next," not started — so third-party customization doesn't risk the whole app on first try.
  Safe Mode for the CLI half is done (`prism --safe-mode` prints the invocation and sends no
  request); manifest permission checks and schema-driven plugin settings are still open.

## 6. Mobile ↔ desktop AI parity — currently implicit gap, make explicit — target 10/10

- [ ] Implement "choose phone or server per feature" AI offload (`CONNECT.md` §6, unchecked) —
  right now the phone's on-device models and the server's are fully separate systems with no
  way to pick one source of truth or pull results back to the other index.
- [ ] Pull server-computed embeddings/faces/OCR back into the phone's local index (`CONNECT.md`
  §6, unchecked) so search quality doesn't depend on which device you're holding.

## 7. Documentation accuracy — 8/10 → 10/10

- [ ] Reconcile `prism-mobile/docs/FEATURES.md` and `CONNECT.md` checkbox states against actual
  code — at least one item (mobile Argon2id) is already done but marked `[ ]`; an inaccurate
  checklist undermines the project's otherwise unusual honesty about what's broken.
- [ ] Add a single top-level "known limitations" page that cross-links `AUDIT_TODO.md` (desktop)
  and `CONNECT.md` (mobile) so a new contributor or evaluator doesn't have to independently
  discover both.

---

## Suggested sequencing

1. **P0 (blocks the "replace Immich" claim for any real user):** background backup execution,
   resumable upload/download, admin-claim race fix, real push events.
2. **P1 (blocks "frictionless ecosystem" claim):** native UDP discovery on mobile, cross-device
   sync beyond favorites/albums, AI offload/parity, vault-aware sync.
3. **P2 (polish / trust):** documentation reconciliation, CLI fixes, HNSW drift, PROXY_QUALITY,
   `.prismprofile`, Safe Mode.
4. **P3 (reach):** remote/off-LAN access mode, built-in offsite backup target.
