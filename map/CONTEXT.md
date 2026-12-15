# Prism system map — how to walk

Subject = Prism repo. Source of truth; this map cites `path:line`. **Reads current working tree; `main @96e6d92` clean commit + pre-existing dirty `M/D/??` + additive ICM; verified≠clean commit.** **Cards were verified at `96e6d92`; the tree is now ~345 commits ahead (`99b1914`), so line citations may have drifted.** **Never edit subject; never create a second spec.** Cold agent, no memory: root `AGENTS.md` → one hop → `map/AGENTS.md` → cluster `_index.md` → one card → source.

## Universes

- **live** — in force; implement & cite.
- **leftover** — present, not main path; touch only if in scope.
- **ghost** — named/filed, not wired (stubs, dead types, docs of nonexistent things, aspiration docs); **do not implement against**.

## Product language vs file/type names (state both once)

| Product word | Code/file name | Note |
|---|---|---|
| `prism` | root pkg `prism`, `frontend` pkg `prism`, backend `prism-backend-rust`, CLI `prism`, server `prism-server`, DB `prism.db` | **name collision**: say which |
| `Photo` | `Photo` `backend_rust/src/models.rs:23` + `frontend/types.ts:1` `Photo`; table `photos`; `PHOTO_LIST_COLUMNS` narrower | video lives on `Photo` fields (`file_type`, `duration`, `fps`, `codec`, `audio_codec`, `rotation`, `motion_video_path`, `is_motion_photo`, `animated_url`) |
| `Event` | `Event` `models.rs:164` + table `events`; distinct from telemetry `telemetry_events`, job `events`, `event` crate | which `event`? |
| `Person` | `Person` `models.rs:176` + table `people`; `Face`+`faces`; `pending_faces`; `photo_people` | `pending_faces`→`faces`→`people` |
| `User` / `Admin` | `UserRecord` `services/auth.rs:251` + table `users`; **no `User` struct** | `is_locked`≠`is_trash`; vault `is_locked` vs user-lock |
| `Vault` / `Locked Folder` | `is_locked` flag + `services/vault_crypto.rs` + `routes/vault.rs` + `.prism-vault.key` + `frontend/components/LockedViewAuth` | Argon2id + AES-256-GCM; separate from `auth` |
| `Job` | `background_jobs` `db.rs:434` (v2 migration DROP `:1094`, RENAME `:1097`); `services/worker.rs`,`scheduler.rs` | **final `background_jobs`; `background_jobs_v2` transient created→migrated→dropped→renamed `background_jobs`; v1 dropped** |
| `Search` | FTS5 `photos_fts` `db.rs:809` + `prism_hnsw` HNSW + embeddings `siglip`/`embedding_gemma2` + `ocr_text` | hybrid; degrades to `LIKE` if no FTS5 |
| `NLE` / `VideoProject` | `video_projects` + `routes/nle.rs` + `frontend/store/nleStore` + `nle/` | video editing vs `editing` image editor |
| `Share` | `ResourceShare` `models.rs:213`+`shares`; `SyncPeer`+`sync_peers`; `lan_sync`; `webhooks` | share-link vs P2P sync vs webhook |
| `Model` | ONNX `models/` (`backend_rust/models/*`, gitignored, downloaded) + `model_manager` + `packs` | not `prism` pkg, not `models/` root, not HNSW `prism_hnsw` |
| `process` | ICM verb card vs OS process vs `processes/` | disambiguate |

## Leftover (not main path)

`background_jobs` v1 dropped/`background_jobs_v2` transient renamed, `frontend/dashboard-demo.html`, `.commandcode`, `.freebuff`, `docs/intent`, `docs/codebase_analysis`, `frontend/src-tauri/gen`(generated), `prism-server`(packaging vs app). **Verify at slice 5.**

## Ghost (named, not wired / aspiration; do not implement against)

`docs/PRISM_MASTER_SPECIFICATION`, `docs/PRODUCT_COHERENCE_ROADMAP`, `docs/AUDIT_TODO`, `docs/QUICK_LOOK`, `docs/ECOSYSTEM`(P2P claims until verified `lan_sync`), `DESIGN.md`(tokens not type), `PRODUCT.md`. **Verify at slice 5.**

## Generated / runtime (not source; not mapped as facts)

`frontend/dist`, `*target/`, `uploads/`, `thumbnails/`, `models/`, `backend_rust/models/*`, `*.db`,`*-wal`,`*-shm`,`*.key`,`.prism-vault.key`, `backend.pid`, `*.log`, `.agent/`, `backend_rust/map_cache`, `prism_hnsw.*`, `docs/diagrams`. **Gitignored local state, never commit.**

## What points into the tree from outside (ask owner; not visible inside)

Tauri `frontend/src-tauri` sidecar, `prism-server` Docker (`WEB_STATIC_DIR`, `DATABASE_URL`, `MODELS_DIR`), `.github/workflows/release.yml`, `scripts/*`, `cli/`→REST, `PRISM_API_*`, `VITE_API_BASE`, `localStorage prism_server_url`, `.agents/skills/*`. Recorded on cards where known; confirm with owner.

## Slices

0 inventory ✓ · 1 catalog+stubs ✓ · 2 nouns ✓ (all 12 clusters verified; not exhaustive) · 3 verbs ✓ (`auth`,`serve`,`import`,`thumbnail`,`edit`,`render-export`,`scan-faces`,`index`,`run-job`,`backup-export`,`vault`,`share-sync`,`hydrate`; not exhaustive) · 4 effects ✓ (`effects/CONTEXT.md`, not exhaustive; outside→owner) · 5 re-verify ✓ (`links.py`,`--graph`,cites/Hits re-check,walk test,`effects` consistency; **not exhaustive; outside→owner; unknown≠nothing**). **Stop after each; no source moved.**
