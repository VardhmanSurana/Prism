# Changelog

All notable changes to Prism will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-22

First tagged release.

**Is Prism ready for you?** Yes for a self-hosted, local-first library on one
machine or a trusted LAN; not yet for signed mobile releases or multi-node
replication. See [docs/READINESS.md](docs/READINESS.md) for the full goal →
status → gap table. Install via Docker or a desktop build; the Expo mobile app
lives in `prism-mobile` and currently requires a dev build.

### Added
- First-run onboarding wizard (model recommendations, LAN QR/URL), DB-backed
  advanced settings (relay, worker concurrency, CORS origins, model choices),
  stories UI wired to the local LLM, per-user library scoping in per-user mode,
  share-link list/revoke, and one-click hash-verified S3/WebDAV restore.
- LAN discovery over mDNS (`_prism._tcp.local.`) alongside the UDP beacon and
  `/24` probe fallback; `GET /api/v1/lan/nearby` merges both sources.
- First-run **setup code** (`XXXX-XXXX`) generated on first boot, logged, and written to
  `setup-code.txt` (`0600`) next to the database. Remote claimers must present it; loopback
  clients with loopback trust on still claim with no code. `PRISM_SETUP_TOKEN` overrides the
  generated code. The code is cleared after the first successful claim.
- `GET /api/v1/auth/status` now reports `setup_token_required`; the setup form shows a setup-code
  field when the server asks for one.
- CI workflow running docs-schema sync, backend tests, frontend typecheck and tests; release
  workflow now runs the same checks in a `preflight` job, smoke-tests the Linux sidecar, and
  initializes the Tauri Android project with an installed NDK.
- `scripts/bump-version.mjs` to bump every manifest (including Cargo lockfiles) together.
- `scripts/check-docs.mjs` to fail when `docs/DATABASE.md` drifts from the schema version.

### Changed
- Removed the dead `/api/v1/video/export*` stubs; video rendering lives under `/api/v1/nle/export`.
  Subtitle generation stays at `/api/v1/video/subtitles/generate`.
- Pinned pnpm 9 across `package.json`, Docker and CI to match `frontend/pnpm-lock.yaml`.
- Aligned repository manifests to `0.1.0`; mobile app version aligned to `0.1.0`.
- `docs/DATABASE.md` updated to schema v10 (field versions, sync conflicts, edit history,
  `photos.owner_id`, `shares.created_by`, `photos.content_sha256`, `backup_restore_jobs`);
  auth/setup documentation reflects the generated setup code.
- Android builds skip the desktop Rust sidecar; mobile Tauri shells talk to a server over the
  network.

### Fixed
- Setup-token gate could never be satisfied from the browser UI (no token field, `authStore`
  never sent `setup_token`); it is now wired end to end.
- Stories endpoint documentation corrected (implemented and LLM-backed, not a stub).
- Docker image label points at the correct source repository.

## [Unreleased]

### Added
- `docker-publish` release job: pushes `ghcr.io/vardhmansurana/prism-server:<version>` and
  `:latest` on every tagged release. `prism-server/docker-compose.yml` now pulls that image by
  default (`docker compose pull && docker compose up -d` is the upgrade path); building from
  source moved to `prism-server/docker-compose.build.yml`.
- `GET /api/v1/system/update-check`: explicit, user-triggered check against the GitHub Releases
  API for a newer tagged release. Surfaced as a "Check for Updates" card in
  Utilities → Diagnostics, and as a new `prism update` CLI command. Cached in memory for 6 hours;
  never polled automatically.
- Rollback guidance for desktop, Docker and the forward-only schema migrations
  (`docs/RELEASE_CHECKLIST.md#rolling-back`).
- New Tauri updater signing keypair generated and registered as `TAURI_SIGNING_PRIVATE_KEY` /
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` repository secrets; `tauri.conf.json`'s updater `pubkey`
  updated to match.
- Watcher status & manual rescan: `GET /api/v1/settings/watcher-status`
  (scanning flag, last-scan summary, lifetime import total) and
  `POST /api/v1/settings/watcher/rescan` (immediate manual scan); settings UI
  shows a live Indexer Status card with a "Rescan Now" button (3s polling)
- Global toast notifications (`ToastService` + `ToastHost`): manual rescans
  now fire a completion toast with the outcome (N imported / failures /
  nothing new); polite aria-live announcement, stacked cards, auto-dismiss
- Watch-folder auto-indexing (previously settings-only): startup + 60s
  periodic scans and live filesystem-event imports (notify crate) of media in
  watched folders, honoring `excluded_folders`, the `sync_enabled` toggle, and
  skipping hidden files and vault/backup artifacts
- Shared in-place import engine (`services::importer`) used by the upload API
  and the watcher; dedupes by absolute path and classifies image vs video
  file types correctly for indexed videos
- Purge-folder now also removes vault ciphertext artifacts (`<path>.prism_enc`)
  for locked photos
- Encrypted vault for the Locked Folder: AES-256-GCM encryption-at-rest
  (`.prism_enc` sidecars, plaintext shredding), in-memory decrypt-on-serve,
  Emergency Recovery Kit (armored token + downloadable document), and optional
  OS keyring escrow unlock (`/api/v1/vault/*`)
- Culling workspace backend: burst clustering (`/api/v1/cull/bursts`),
  tri-state cull status + star ratings, purge-rejected with undo token
- Library Health & Recovery endpoints (`/api/v1/library/health/*`): missing
  media scanner, batch relinker, checksum verification, storage breakdown
- `library_backups` table plus `cull_status`, `rating`, `burst_group_id`,
  `missing_since`, `last_verified` photo columns and culling indexes
### Fixed
- Purge-folder response contract: frontend read `data.deleted` while the API
  returned `deleted_count`, so successful purges reported "Removed undefined
  photos"; also handles non-OK responses and partial failures
- Purge-folder now performs full per-photo cleanup (relational rows in
  `photo_albums` / `photo_people` / `faces` / `background_jobs`, dangling
  `cover_photo_id` references, thumbnails and segmentation masks on disk)
  instead of a bare `DELETE FROM photos`, matching the canonical photo purge
- Purge-folder scope is an exact path prefix (`/a/b` no longer over-matches
  sibling `/a/bc`; `%`/`_` in folder names are escaped) with `~` expansion
- First-run onboarding wizard, keyboard shortcuts cheatsheet (`?`), and undo
  toast for bulk actions
- Full documentation suite (docs/)
- AGENTS.md for AI coding agents
- CONTRIBUTING.md for contributors
- CHANGELOG.md for tracking changes
- In-process PP-OCRv4 ONNX text extraction with bounding boxes and Text Actions overlay
- `ocr_attempted_at` tracking column to skip re-running text-less photos
- Automatic backfill scheduling when OCR models complete downloading

### Changed
- Migrated OCR from external `llama-server` PaddleOCR-VL (:9092) to in-process PP-OCRv4 ONNX engine
- Enhanced OCR recognition quality: unclip box expansion (1.6 ratio), horizontal projection multi-line splitting, and dynamic recognition aspect ratio
- Hardened `fused_search` and agent search with parameterized SQL bindings and wildcard escaping
- Migrated InfoPanel OCR extraction to `/api/v1/photos/:id/ocr-bboxes`
- Removed legacy `LlmMode::Ocr` and dead `OcrAnalyzer`

### Removed
- Deprecated `llama-server` PaddleOCR-VL mode, port 9092, and `/photos/:id/ocr` route

## [0.1.0] - 2024-01-XX

### Added

#### Core Features
- Photo library management with automatic import
- EXIF metadata extraction and parsing
- WebP thumbnail generation
- Full-text search with FTS5
- Virtualized photo grid with timeline dial
- Album management (custom, smart, memories)
- People detection and face recognition
- Map view with Leaflet integration
- Locked Folder with Argon2id encryption
- Trash with auto-purge after 30 days

#### Image Editor (19 Tools)
- Light adjustments (exposure, brightness, contrast, etc.)
- Color grading (HSL, color wheels, temperature)
- Tone curves with bezier interpolation
- Presets (film looks, vintage, creative)
- Selective adjustments with AI segmentation
- Healing and inpainting (LaMa ONNX)
- Portrait retouching with face detection
- Annotations (text, shapes, doodles, emoji)
- Frames and effects (grain, light leaks, vignettes)
- LUT support (.cube files)
- Transform (crop, rotate, flip)
- Auto-enhance with AI
- History panel with undo/redo
- Palette extraction
- Color matching

#### Video Editor (NLE)
- Multi-track timeline (video, audio, text)
- Clip editing (split, trim, copy, paste)
- Keyframe animation with bezier curves
- Color grading per clip
- Text overlays
- Transitions with animated previews
- Multi-cam editing
- Audio mixer with volume and pan
- Speed ramping with keyframes
- Proxy video generation
- Export to MP4 with customizable settings

#### AI Features (Optional)
- SigLIP2 semantic embeddings for similarity search
- face-id for face detection and recognition
- BiSeNet for face parsing/portrait segmentation
- SegFormer for semantic segmentation
- LaMa for inpainting/object removal
- Agent chat for natural language photo search
- OCR text extraction (PaddleOCR-VL)
- Background removal
- Auto-tagging

#### Utilities
- Storage cleanup (duplicates, blurry, documents)
- Batch rename with pattern templates
- Backup and restore
- Diagnostics and monitoring
- Telemetry (opt-in)

#### CLI
- Thin REST client for backend
- Commands: status, stats, photos, search, people, albums
- Import/export functionality
- Config management
- JSON output mode

#### Backend
- Rust (Axum) high-performance backend
- SQLite with WAL mode and FTS5
- Background processing pipeline
- Rate limiting and CORS
- API key authentication
- Telemetry tracking
- LAN sync support
- Docker containerization

#### Frontend
- React 18 + TypeScript 5.8
- Vite 6 for fast development
- Tailwind CSS for styling
- Zustand for state management
- Tauri v2 for desktop shell
- Leaflet for map view
- Framer Motion for animations
- TanStack Virtual for virtualization

### Changed
- Migrated from Python backend to Rust
- Improved performance with in-process ML
- Enhanced security with local-first architecture

### Fixed
- Thumbnail generation issues
- Database migration errors
- Memory leaks in video processing
- CORS configuration issues

## [0.0.1] - 2023-12-XX

### Added
- Initial project setup
- Basic photo import and viewing
- Simple metadata extraction
- SQLite database
- Vite + React frontend

---

## Versioning

- **Major**: Breaking changes or significant feature additions
- **Minor**: New features without breaking changes
- **Patch**: Bug fixes and minor improvements

## Release Process

1. Update version in `package.json` and `Cargo.toml`
2. Update CHANGELOG.md
3. Create git tag: `git tag v1.0.0`
4. Push tag: `git push origin v1.0.0`
5. Create GitHub release with release notes

## Support

- **Documentation**: See `docs/` directory
- **Issues**: [GitHub Issues](https://github.com/yourusername/prism/issues)
- **Discussions**: [GitHub Discussions](https://github.com/yourusername/prism/discussions)
