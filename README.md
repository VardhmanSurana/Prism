<div align="center">
<img src="./frontend/public/prism-logo.png" alt="Prism Logo" width="128" />

# Prism

[![Rust](https://img.shields.io/badge/Rust-2021-orange.svg?style=flat-square)](https://www.rust-lang.org/)
[![React](https://img.shields.io/badge/React-18.3-61DAFB.svg?style=flat-square)](https://react.dev/)
[![Tauri](https://img.shields.io/badge/Tauri-v2-FFC131.svg?style=flat-square)](https://tauri.app/)
[![SQLite](https://img.shields.io/badge/SQLite-WAL%2BFTS5-003B57.svg?style=flat-square)](https://www.sqlite.org/)

Privacy-first adaptive photo and video library application powered by Tauri v2, React, and a high-performance Rust backend.

[Quick Start](#quick-start) | [Features](#desktop-features) | [Image Editor](#image-editor) | [Video Editor](#video-editor-linear) | [Ecosystem Guide](docs/ECOSYSTEM.md) | [Documentation](#documentation)

</div>

---

> [!NOTE]
> **Prism** is a unified, adaptive photo & video library application. It runs natively as a desktop app (Tauri v2), as a web app, or via Docker container deployment (`prism-server`).

> [!IMPORTANT]
> **Is Prism ready for you?** Read the [honest readiness page](docs/READINESS.md) before investing in a library.
> Today: install via Docker or a local desktop build; first tagged desktop release (`0.1.0`) is prepared but not yet pushed; mobile requires a dev build and has no published APK.
> Not yet: multi-node replication, signed mobile releases, on-device verification of the native mobile modules, and library-wide admin scoping for face clustering.

---

## Download

> [!WARNING]
> **Nothing is published yet.** No GitHub release, no registry image, no signed APK exists
> as of `v0.1.0-rc.1`. The lines below describe where each artifact *will* appear the moment
> its release ships — until then, use the source/Docker paths in [Quick Start](#quick-start)
> and [docs/SETUP.md](docs/SETUP.md).

Planned install locations, once `v0.1.0` is tagged:

- **Desktop** — Linux (`.deb`, `.rpm`, `.AppImage`), macOS (`.dmg`, Apple Silicon and Intel), Windows (`.msi`/`.exe`) on the [Releases page](https://github.com/VardhmanSurana/Prism/releases/latest). Installed desktop builds will auto-update from the release's `latest.json`.
- **Android (Tauri shell)** — `prism-<version>-android.apk`, listed in `android-latest.json` on each release.
- **Docker** — one command, nothing to configure: `cd prism-server && ./quickstart.sh` (or `docker compose up -d` directly). Upgrade any time with `docker compose pull && docker compose up -d`; building from source is also supported (see [`prism-server/README.md`](prism-server/README.md)). The image is currently built locally, not pulled from a registry.
- **Mobile (Expo app)** — lives in the separate [Prism-Mobile](https://github.com/VardhmanSurana/Prism-Mobile) repository; its Android APK will be built on tagged releases via EAS and attached to the `Prism-Mobile` release (see [CONNECT.md](../prism-mobile/docs/CONNECT.md) for the feature checklist and [DEV-BUILD.md](../prism-mobile/docs/DEV-BUILD.md) for local dev builds). Until then, a local dev build is the only way to run it.

New to Prism and not sure which of those you want? [docs/GET_STARTED.md](docs/GET_STARTED.md) picks for you in one question.

Release notes live in [CHANGELOG.md](CHANGELOG.md); the release procedure is in [docs/RELEASE_CHECKLIST.md](docs/RELEASE_CHECKLIST.md).

## Mobile

The companion Expo app is in the separate [Prism-Mobile](https://github.com/VardhmanSurana/Prism-Mobile) repository (keep both cloned side by side). It pairs with the desktop server over LAN using mDNS/Bonjour `_prism._tcp`, the UDP beacon, or a QR code, and supports offline backup, server library browsing, sharing, server trash, and an encrypted `PRISMVA2` vault. Its EAS release workflow builds an Android APK on `v*` tags once `EXPO_TOKEN` is configured; until that first signed build ships, use a local dev build. See [CONNECT.md](../prism-mobile/docs/CONNECT.md) and the [readiness page](docs/READINESS.md) for current limits.

---

## Quick Start

### Prerequisites

- [Rust](https://rustup.rs/) (latest stable)
- [Node.js](https://nodejs.org/) v22+ and [pnpm](https://pnpm.io/)
- SQLite & `ffmpeg`/`ffprobe`

### Install and Run Desktop App

```bash
# Install frontend dependencies
cd frontend && pnpm install && cd ..

# Option A: Run in Web Dev Mode (Browser UI + Rust Backend)
./run-web.sh

# Option B: Run in Native Desktop Shell Mode (Tauri v2)
./run-desktop.sh
```

The Rust backend runs on port `8269`, and the Vite dev server on port `3005`. Open http://localhost:3005 in Web Mode or use the Tauri desktop window.

---

## Desktop Features

### Photo & Gallery Management

- **Smart Import & Folder Watching** — Automatically detects and indexes new photos from local media directories (debounced near-real-time watcher).
- **EXIF Extraction** — Parses camera, GPS, exposure, and time metadata.
- **Virtualized Photo Grid** — High-performance grid powered by TanStack Virtual for fluid scrolling through large media libraries.
- **Full-Text Search** — SQLite FTS5 index for fast discovery by filename, caption, AI summary, auto tags, OCR text, and location.
- **In-Process Face Recognition** — Local SCRFD + ArcFace face detection with person grouping.
- **Albums & Memories** — Smart albums (documents, screenshots, places) and automated highlights.

### Image Editor

Non-destructive professional photo editor built directly into the desktop UI:

| Category | Available Tools |
|----------|-----------------|
| **Light** | Exposure, brightness, contrast, highlights, shadows, whites, blacks |
| **Color** | HSL per-band, color wheels, temperature, tint, vibrance, saturation |
| **Tone** | Per-channel RGB curves with bezier spline interpolation |
| **Presets** | Curated cinematic, vintage, and creative look presets |
| **Selective** | Adjustment layers with custom drawn masks (lasso, AI segmentation) |
| **Portrait** | Skin smoothing, face brightness, AI-powered face enhancements |
| **Healing** | AI-powered object removal and inpainting (LaMa ONNX) |
| **Effects** | Annotations, frames, grain, light leaks, vignettes, tilt-shift, LUT support |
| **Transform** | Crop, rotate, flip with aspect ratio locks |
| **Export** | JPEG, PNG, WebP export with custom quality settings |

### Video Editor (Linear)

A fast, single-spine video editor for everyday edits — not a multi-track NLE:

- Fixed 3-lane timeline: magnetic video spine, text/sticker overlay lane, music/voiceover audio lane
- Split, trim, copy, paste, and delete clip operations
- Per-clip color grading, speed (0.1x–8x and freeze frames), and seam transitions
- Audio ducking, 3-band EQ, and subtitle generation
- Background video proxy generation for smooth preview rendering
- MP4 export with configurable codecs and quality presets

### Interactive Map View

- Leaflet-based map visualization with marker clustering by GPS EXIF coordinates.
- Route drawing, density heatmaps, and temporal time-slider filtering.

### Locked Folder Vault

- Argon2id-derived keys over AES-256-GCM encrypted storage for private media (encrypted at rest once the vault is initialized).
- Auto-locking session handling and hidden media state.

---

## Desktop Architecture

<p align="center">
  <img src="docs/diagrams/system-architecture.svg" alt="Prism Desktop Architecture" width="100%" />
</p>

---

## Documentation Links

| Document | Description |
|----------|-------------|
| [Ecosystem Guide](docs/ECOSYSTEM.md) | Overarching guide to the Prism platform topology, all ten pillars (including the mobile companion app and the WAN relay), the four supported usage modes, and the P2P mesh |
| [Product Coherence Roadmap](docs/PRODUCT_COHERENCE_ROADMAP.md) | Blueprint for turning the ecosystem into one unified, approachable product |
| [Architecture](docs/ARCHITECTURE.md) | Technical architecture, component layout, and data flow |
| [CLI Reference](docs/CLI.md) | Command-line interface and scripting |
| [Image Editor Guide](docs/IMAGE_EDITOR.md) | In-depth breakdown of the image editing tools |
| [Video Editor Guide](docs/VIDEO_EDITOR.md) | Linear 3-lane editor features and video pipeline |
| [AI Features](docs/AI_FEATURES.md) | Local ONNX models and AI capability documentation |
| [Setup Guide](docs/SETUP.md) | System dependency installation and troubleshooting |
| [Security Model](docs/SECURITY.md) | Locked folder, encryption, and privacy details |
| [API Reference](docs/API.md) | REST API endpoint documentation |
| [Database Schema](docs/DATABASE.md) | SQLite tables and indexes reference |
| [Release Checklist](docs/RELEASE_CHECKLIST.md) | Version bump, tagging, artifact verification |

---

## Configuration

Prism Desktop is configured via environment variables or runtime settings:

| Variable | Default | Description |
|----------|---------|-------------|
| `HOST` | `0.0.0.0` | Backend bind address |
| `PORT` | `8269` | Local backend port |
| `DATABASE_URL` | `sqlite://<cwd>/prism.db` | SQLite database URL |
| `UPLOAD_DIR` | `uploads` | Local directory for imported media |
| `THUMBNAILS_DIR` | `thumbnails` | Directory for generated thumbnails (JPEG by default, WebP optional) |
| `MODELS_DIR` | `models` | ONNX/GGUF model files (not shipped with the repo) |
| `WEB_STATIC_DIR` | `./frontend/dist` | Directory for standalone static web serving |
| `API_KEY` | *(empty)* | Seeds the optional `X-API-Key` credential for scripts |
| `PRISM_ADMIN_USERNAME` | *(empty)* | With the password below, creates the admin at boot instead of in the browser |
| `PRISM_ADMIN_PASSWORD` | *(empty)* | Only honoured while the `users` table is empty |
| `PRISM_RESET_ADMIN_PASSWORD` | *(empty)* | Forces the first admin's password and revokes its sessions |
| `PRISM_SETUP_TOKEN` | *(empty)* | Overrides the generated first-run setup code (min 8 chars, unclaimed libraries only) |
| `GPU_MODE` | `auto` | Inference mode: `auto` resolves to `cuda` when a usable NVIDIA GPU is detected, otherwise `cpu`; other values are passed through |
| `RUST_LOG` | `info` | Logging verbosity level |

## Who Has To Sign In

Running `./run-web.sh` or the desktop app on the machine that hosts the library stays
password-free — the server trusts its own loopback address, exactly as before. Any *other*
device reaching it (`http://192.168.x.x:8269`, a phone, a domain behind a proxy) is shown a
login screen first.

The first time a server has no accounts, that screen is a setup form: Prism generates a one-time
setup code on first boot (printed in the server log and saved to `setup-code.txt` next to the
database), and remote clients must enter it along with the new administrator username and
password. A browser on the server machine claims without a code while loopback trust is on.
Prism has no default password, and nothing needs to be generated in advance.

Sessions last 30 days (sliding, capped at 90) and can be revoked per device from
*Utilities → Security*. To make the server's own machine sign in too — shared workstation, hosted
VPS — turn off **Trust this machine** there. See [Security Model](docs/SECURITY.md) for the
tradeoffs this design accepts.

## Desktop Development Commands

```bash
# Frontend type check
cd frontend && pnpm tsc

# Frontend linter
cd frontend && pnpm lint

# Frontend tests
cd frontend && pnpm test

# Build frontend production bundle
cd frontend && pnpm build

# Rust backend tests
cd backend_rust && cargo test
```

