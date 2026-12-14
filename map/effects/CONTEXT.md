# Change-impact index — effects

Catalog: **if you are changing X, open these cards.** No waterfalls copied here; **if this index and a card disagree, fix the card.** First-order inside-tree; **not exhaustive**; re-run `python -I _tools/links.py` + `grep`. Subject source-of-truth; no subject files moved. **Slice 4; slice 2 all 12 verified; slice 3 all 13 verbs; `_meta/graph.json` generated `links.py --graph`; walk backwards; not exhaustive; outside→owner.**

## What this answers / does not

- **Answers:** "I am changing X, what inside the tree moves?" → linked object + process cards + `Hits`. 
- **Does NOT answer:** "what outside the tree points in?" → not visible from inside; **ask owner** for absolute paths (configs, issue trackers, agents, scheduled jobs); recorded on card when known; **unknown ≠ nothing**. See **Outside consumers**.

## By change — nouns (objects)

| Changing… | Open |
|---|---|
| `Photo` shape / `photos` schema | `../objects/media/photo.md`, `../processes/import.md`, `../processes/thumbnail.md`, `../processes/serve.md`, `../objects/search/photos-fts.md`, `../objects/search/vector-index.md`, `../objects/editing/image-adjustment.md`, `../objects/media/cull.md`, `../objects/organization/photo-album.md`, `../objects/people/photo-person.md`, `../objects/jobs/background-job.md`, `../objects/library/trash.md`, `../objects/library/missing.md`, `../objects/search/embedding.md`, `../objects/media/exif.md`. **`CURRENT_SCHEMA_VERSION`; no migration files.** |
| video fields / `is_video` | `../objects/media/video.md`, `../objects/media/photo.md`, `../objects/editing/video-project.md`, `../objects/editing/nle-timeline.md`, `../objects/editing/video-proxy.md`, `../objects/editing/export.md`, `../objects/media/motion-photo.md`. |
| motion photo | `../objects/media/motion-photo.md`, `../objects/media/photo.md`, `../processes/thumbnail.md`. |
| EXIF / `photos` metadata | `../objects/media/exif.md`, `../objects/media/photo.md`, `../objects/media/xmp.md`, `../objects/search/photos-fts.md`, `../objects/library/importer.md`, `../processes/import.md`, `../processes/thumbnail.md`. |
| XMP | `../objects/media/xmp.md`, `../objects/media/exif.md`, `../objects/library/library-backup.md`, `../objects/editing/export.md`. |
| cull / rating / burst (**leftover** columns only; feature removed `f56fbc5`) | `../objects/media/cull.md`, `../objects/media/photo.md`. **not `is_favorite`/`is_trash`/`is_locked`.** |
| `adjustments_json` / image editing | `../objects/editing/image-adjustment.md`, `../objects/media/photo.md`, `../objects/editing/lut.md`, `../objects/editing/export.md`, `../objects/search/photos-fts.md`. |
| NLE `video_projects` | `../objects/editing/video-project.md`, `../objects/editing/nle-timeline.md`, `../objects/editing/keyframe.md`, `../objects/editing/export.md`, `../objects/media/video.md`, `../objects/editing/video-proxy.md`. **not `Photo`.** |
| `Album` | `../objects/organization/album.md`, `../objects/organization/photo-album.md`, `../objects/media/photo.md`, `../processes/serve.md`. |
| `Event` | `../objects/organization/event.md`, `../objects/media/photo.md`, `../objects/search/photos-fts.md`. **not `telemetry_events`.** |
| `Person` / `Face` | `../objects/people/person.md`, `../objects/people/face.md`, `../objects/people/pending-face.md`, `../objects/people/photo-person.md`, `../objects/people/face-clustering.md`, `../objects/search/vector-index.md`, `../objects/media/photo.md`. |
| library / import / watcher | `../objects/library/importer.md`, `../objects/library/watched-folder.md`, `../objects/library/external-location.md`, `../objects/library/library-root.md`, `../objects/library/library-backup.md`, `../objects/library/trash.md`, `../objects/library/missing.md`, `../processes/import.md`. |
| `photos_fts` | `../objects/search/photos-fts.md`, `../objects/media/photo.md`, `../objects/search/embedding.md`, `../objects/search/ocr.md`, `../objects/search/caption-tags.md`, `../processes/import.md`, `../processes/serve.md`. |
| HNSW / embeddings | `../objects/search/vector-index.md`, `../objects/search/embedding.md`, `../objects/search/photos-fts.md`, `../objects/ai/onnx-model.md`, `../objects/media/photo.md`, `../processes/import.md`. |
| OCR / caption / ai tags | `../objects/search/ocr.md`, `../objects/search/caption-tags.md`, `../objects/media/photo.md`, `../objects/search/photos-fts.md`, `../objects/ai/analyzer.md`. |
| `User` / `users` / `auth_sessions` | `../objects/auth/user.md`, `../objects/auth/auth-session.md`, `../objects/auth/admin.md`, `../objects/auth/api-key.md`, `../objects/auth/session-token.md`, `../objects/auth/media-token.md`, `../objects/auth/loopback-trust.md`, `../processes/auth.md`. **`UserRecord`, not `User`.** |
| API key / session / media token | `../objects/auth/api-key.md`, `../objects/auth/session-token.md`, `../objects/auth/media-token.md`, `../objects/auth/auth-session.md`, `../processes/auth.md`, `../processes/serve.md`. |
| Locked Vault | `../objects/vault/locked-vault.md`, `../objects/vault/vault-key.md`, `../objects/media/photo.md`, `../processes/thumbnail.md`, `../objects/auth/user.md`. **not `auth`.** |
| Share / Sync / webhook | `../objects/sharing/resource-share.md`, `../objects/sharing/sync-peer.md`, `../objects/sharing/lan-sync.md`, `../objects/sharing/lan-beacon.md`, `../objects/sharing/webhook.md`, `../objects/media/photo.md`. |
| background jobs / worker / scheduler | `../objects/jobs/background-job.md`, `../objects/jobs/background-job-v1.md`, `../objects/jobs/worker.md`, `../objects/jobs/scheduler.md`, `../objects/jobs/telemetry-event.md`, `../processes/import.md`, `../processes/serve.md`. **`background_jobs` final; `background_jobs_v2` transient renamed/dropped; v1 dropped.** |
| settings / capabilities / secrets | `../objects/settings/setting.md`, `../objects/settings/capability.md`, `../objects/settings/secret.md`, `../objects/ai/feature-flag.md`, `../objects/ai/gpu-mode.md`, `../processes/serve.md`. |
| ONNX model / pack / LLM | `../objects/ai/onnx-model.md`, `../objects/ai/model-pack.md`, `../objects/ai/analyzer.md`, `../objects/ai/llm-server.md`, `../objects/ai/ml-client.md`, `../objects/ai/gpu-mode.md`, `../objects/search/vector-index.md`. **`models/` not repo.** |
| `LibraryBackup` | `../objects/library/library-backup.md`, `../objects/media/xmp.md`, `../objects/editing/export.md`. |

## By change — verbs (processes)

| Changing… | Open |
|---|---|
| **auth** | `../processes/auth.md`, `../objects/auth/`, `../objects/vault/locked-vault.md`, `../processes/serve.md`. |
| **serve** `/api/v1` / static | `../processes/serve.md`, `../objects/auth/`, `../objects/media/photo.md`, `../objects/settings/`, `prism-server`, `frontend`. |
| **import** | `../processes/import.md`, `../objects/library/`, `../objects/media/`, `../objects/search/`, `../processes/thumbnail.md`, `../objects/jobs/`. |
| **thumbnail** | `../processes/thumbnail.md`, `../objects/media/photo.md`, `../objects/media/video.md`, `../objects/vault/locked-vault.md`, `../processes/serve.md`. |
| **hydrate** | `../processes/hydrate.md`, `../objects/media/photo.md`, `../objects/search/photos-fts.md`, `../processes/serve.md`. |
| **edit** | `../processes/edit.md`, `../objects/editing/`, `../processes/render-export.md`. |
| **render-export** | `../processes/render-export.md`, `../objects/editing/export.md`, `../objects/media/xmp.md`, `../objects/library/library-backup.md`, `../processes/backup-export.md`. |
| **scan-faces** | `../processes/scan-faces.md`, `../objects/people/`, `../processes/index.md`, `../processes/run-job.md`. |
| **index** | `../processes/index.md`, `../objects/search/`, `../processes/import.md`, `../processes/run-job.md`. |
| **run-job** | `../processes/run-job.md`, `../objects/jobs/`, `../objects/ai/analyzer.md`, `../processes/import.md`, `../processes/index.md`, `../processes/scan-faces.md`. |
| **backup-export** | `../processes/backup-export.md`, `../objects/library/library-backup.md`, `../objects/media/xmp.md`, `../processes/render-export.md`. |
| **vault** | `../processes/vault.md`, `../objects/vault/`, `../objects/media/photo.md`, `../processes/thumbnail.md`, `../objects/settings/secret.md`. |
| **share-sync** | `../processes/share-sync.md`, `../objects/sharing/`, `../processes/serve.md`. |

## Outside the tree — what points in (not visible inside; ask owner)

Known-from-source + recorded where cards allow; **not exhaustive; unknown ≠ nothing**. See `../CONTEXT.md`. `_meta/graph.json`.
- `.github/workflows/release.yml`; `scripts/setup-updates.sh`,`scripts/prism-view`; `frontend/src-tauri` sidecar `prism-backend-rust`, Tauri plugins, `tauri.conf.json`,`capabilities`,`gen`; `prism-server` Docker (`DATABASE_URL`,`UPLOAD_DIR`,`THUMBNAILS_DIR`,`MODELS_DIR`,`WEB_STATIC_DIR`,`PRISM_ADMIN_*`,`API_KEY`,`PRISM_PORT`); `cli`→REST `PRISM_API_URL`,`PRISM_API_KEY`,`PRISM_AUTH_TOKEN`.
- env `PORT`,`HOST`,`DATABASE_URL`,`UPLOAD_DIR`,`THUMBNAILS_DIR`,`MODELS_DIR`,`WEB_STATIC_DIR`,`API_KEY`,`GPU_MODE`,`RUST_LOG`,`PRISM_ADMIN_*`,`PRISM_RESET_ADMIN_PASSWORD`,`VITE_API_BASE`,`TAURI_*`,`WEBKIT_*`,`TAURI_SIGNING_PRIVATE_KEY`.
- `localStorage prism_server_url`, session/media token, `.prism-vault.key`,`*.key`,`backend_rust/models/*`,`luts`, `frontend/src-tauri/gen`. 
- run scripts `run-web.sh`,`run-desktop.sh`,`stop-web.sh`, root pnpm `pnpm test`,`backend_rust`,`cli`. `.agents/skills/icm-architect`,`.agents/skills/*`. 
- **owner to confirm:** issue trackers, scheduled jobs, agents, other repos, **absolute paths** into `/home/vardhmans/Projects/Prism`, outside consumers not visible here; **record each on card it lands on**.

## Rules

No waterfall copied; **fix card if index vs card disagree**; **no outside-pointing claims from inside alone**; `python -I _tools/links.py`; slice 5 ✓ re-verify Hits/Does-not-hit + inside refs + `cites` + `links.py` + walk test + `effects` consistency + `_meta/graph.json`; **not exhaustive; outside list w/ owner; unknown≠nothing**; `_meta/graph.json` generated not hand-edited. `map/` not subject; no source moved.
