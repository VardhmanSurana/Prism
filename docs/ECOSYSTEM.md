# Prism Ecosystem Guide

The **Prism Ecosystem** is a privacy-first, local-only media management, creative editing, and intelligence platform. It seamlessly unifies desktop applications, local web surfaces, a native mobile companion, peer-to-peer local network sharing, WAN-reachable remote access, headless automation, and in-process deep learning into a coherent, zero-cloud architecture.

This document serves as the overarching guide to how the distinct components of the Prism ecosystem — spanning both the `prism-desktop-server` and `prism-mobile` repositories — operate, communicate, and scale together, and to the usage topologies that ecosystem is designed to support.

---

## 1. Ecosystem Vision & Philosophy

<p align="center">
  <img src="diagrams/ecosystem-vision-philosophy.svg" alt="Prism Ecosystem Vision & Philosophy" width="100%" />
</p>

1. **Local-First & Sovereign**: Core media processing, computer vision inference, and storage require zero cloud services and run completely offline. No external analytics or telemetry phoning home. Optional neural model downloads and software updates contact external registries only upon explicit user request.
2. **Poly-Surface Experience**: One unified Rust backend powers native desktop shells (Tauri v2), desktop and mobile browser clients (React 18 + Vite), a native mobile companion app (Expo/React Native, `prism-mobile`), headless command-line automation (Rust CLI), and standalone mobile-scannable web portals (`/share/:token`).
3. **Decentralized LAN Collaboration**: Devices discover each other over local Wi-Fi/Ethernet using mDNS/Bonjour (`_prism._tcp`) and UDP beacons (port `8272`), enabling instant AirDrop-style media transfers (EasyShare) and PIN-authenticated differential library synchronization without internet access. Note: Discovery identifies potential peers on the subnet; direct pushes and pairing require user authorization.
4. **Reachable Beyond the LAN, On Your Terms**: A home server is not confined to its subnet. The WAN relay (`relay/`) lets a server dial out to a tunnel endpoint so phones and browsers off-network can still reach it without an open inbound port — the relay forwards opaque, authenticated frames and never sees decrypted media or vault contents.
5. **In-Process Deep Learning**: Machine learning is treated as a first-class local capability. Neural networks (SigLIP2, ArcFace, SCRFD, LaMa, SegFormer, PP-OCRv4) execute directly in-process via ONNX Runtime without remote API latency or cost.

---

## 2. High-Level Ecosystem Topology

The diagram below illustrates how all entities within the Prism ecosystem interconnect:

<p align="center">
  <img src="diagrams/ecosystem-topology.svg" alt="Prism Ecosystem Topology" width="100%" />
</p>

---

## 3. Supported Usage Topologies

Prism's ecosystem is designed so each of the following is a complete, self-sufficient way to use it — not a degraded fallback while waiting to "graduate" to the others. A user picks one, or combines all four, and nothing about the install changes underneath them:

| Topology | What runs | What you get |
|---|---|---|
| **Desktop-only** | The Tauri shell + bundled Rust backend + SQLite, on one machine. No server, no phone. | The full gallery, editors, AI search/face/OCR, maps and memories — entirely offline, zero network dependency. |
| **Mobile-only** | `prism-mobile` (Expo app) on a phone, with its own SQLite index, importer, editor, vault, and on-device AI. | A complete gallery without ever pairing to a server — "Local-first. Everything works offline; the server is an optional bridge, never a requirement" (`prism-mobile/README.md`). |
| **Server-only (headless)** | `prism-server` (Docker) on a NAS/home server/VPS, reached from any browser — no app install on the client. | A self-hosted library any device on the network (or, via the relay, off it) can browse and upload to from a plain browser tab. |
| **Fully connected** | Desktop (or server) as the hub; mobile and other browsers pair to it over LAN discovery, WAN relay, or a QR code. | Two-way sync of albums/favorites/tags with per-field conflict resolution, phone-to-server backup/restore, AI offload in either direction, and EasyShare transfers between any two LAN peers. |

Each topology is backed by a real, separate pillar below (desktop shell, mobile app, headless server) rather than one app with optional modes bolted on — this is what lets someone start on just a phone or just a NAS and add the other surfaces later without migrating data or re-architecting anything.

---

## 4. The Ten Core Pillars of the Ecosystem

### Pillar 1: The Tauri v2 Desktop Shell
- **Directory**: `frontend/src-tauri/`
- **Role**: Native application wrapper for Linux (deb, rpm, AppImage), macOS (.dmg, .app), and Windows (.msi, .exe).
- **Capabilities**:
  - Direct native OS window chrome and frameless acrylic glass styling.
  - Native file picker and directory folder selection dialogues.
  - Process supervisor managing local backend lifecycles and background helpers.
  - Strict Content Security Policy (CSP) isolating the frontend WebView.

### Pillar 2: The Modern React Frontend Surface
- **Directory**: `frontend/` (source lives at the frontend root: `index.tsx`, `App.tsx`), `frontend/components/`
- **Tech Stack**: React 18.3, TypeScript 5.8, Vite 6, Tailwind CSS 3, Zustand 5, TanStack Virtual 3, Framer Motion 12.
- **Key Modules**:
  - **Virtualized Gallery**: Infinite-scrolling photogrid rendering collections with 100,000+ items smoothly at 60fps.
  - **Shared Portal View (`SharePortalView.tsx`)**: Standalone recipient interface loaded at `/share/:token` that unlocks password-protected media for guests.
  - **Centralized Share Modal (`ShareModal.tsx`)**: Multi-tab dialog switching between peer-to-peer EasyShare and QR code links.

### Pillar 3: The High-Performance Rust Backend Core
- **Directory**: `backend_rust/`
- **Tech Stack**: Rust 2021, Axum 0.7, Tokio 1.38 (multi-threaded async reactor), Mimalloc global memory allocator.
- **Key Capabilities**:
  - Sub-millisecond JSON REST API handling photo CRUD, searches, facial tagging, and metadata extraction.
  - SQLite WAL database engine with FTS5 lexical indexing and SIMD vector embeddings.
  - Memory-hard Argon2id KDF password authentication with database query isolation for private media.

### Pillar 4: In-Process AI & Shared Capability Registry
- **Directory**: `backend_rust/src/services/`, `backend_rust/src/routes/capabilities.rs`, `backend_rust/src/routes/jobs.rs`
- **Engine**: In-process ONNX Runtime (`ort` 2.0.0-rc.15, `ndarray` + `cuda` features) with CPU and CUDA execution providers; GPU mode resolution yields only `cuda` or `cpu`.
- **Capability Registry (`GET /api/v1/capabilities`)**:
  - Distinguishes the 3-state model lifecycle: `installed` (files on disk), `enabled` (feature toggle), and `resident_in_ram` (weights in memory).
  - Explicit RAM unloading (`POST /api/v1/capabilities/:feature/unload` & `/unload-all`) to return memory to the OS.
  - Progressive model onboarding via `CapabilitySheet`: missing models prompt an informative sheet explaining disk and hardware requirements with 1-click activation instead of errors.
- **Durable Background Jobs (`GET /api/v1/jobs`)**:
  - Unified SQLite job queue managing model downloads, sequential photo indexing, thumbnail generation, video exports, and LAN transfers.
  - Dedicated frontend jobs surface (`frontend/components/utilities/jobs/JobsView.tsx`, reached from the Utilities view) with a worker status badge, summary tiles (processing/queued/…), per-job task queue cards, worker/stage pause and resume, cancel, and failure retry, backed by `jobsStore` polling every 5 seconds.
- **Integrated Models**:
  - **SigLIP2 (`siglip.rs`)**: 768-dimensional multimodal vision embeddings enabling natural-language text search against images without any labels.
  - **Face Recognition (`face_engine.rs`)**: SCRFD ultra-fast face detection coupled with ArcFace 512-dim face recognition embeddings and cosine-distance clustering.
  - **PP-OCRv4 (`ocr_engine.rs`)**: On-device optical character recognition detecting and indexing text embedded within screenshots, receipts, and signs.
  - **Subject Segmentation (`segmentation.rs`, `sam.rs`)**: BiSeNet and MobileSAM neural background extraction and prompt-driven segmentation.
  - **Object Inpainting (`inpaint.rs`)**: LaMa neural diffusion model for non-destructive object erasure and defect correction.

### Pillar 5: Local Network & Peer-to-Peer Mesh (EasyShare & Remote Server Pairing)
- **Directory**: `backend_rust/src/services/lan_beacon.rs`, `backend_rust/src/services/mdns.rs`, `backend_rust/src/routes/lan_sync.rs`, `frontend/components/network/ServerConnectionModal.tsx`
- **Protocol Details**:
  - **Discovery**: mDNS/DNS-SD (`_prism._tcp.local.`) plus UDP broadcast on port `8272` emitting periodic heartbeats (`255.255.255.255:8272`), plus a `/24` probe fallback. Discovery establishes subnet visibility, not automated trust.
  - **Unified Desktop / Remote Identity**: Zero-config "Use this device" default, or "Connect to my Prism" discovering LAN servers and pairing without manual database or port entry.
  - **Liveness Cache**: Thread-safe peer cache pruning nodes absent for over 10 seconds.
  - **EasyShare Push**: One-click direct multipart HTTP transmission sending media binaries to `/api/v1/lan/receive` on target peers upon user initiation (content verified by SHA-256).
  - **Two-way Desktop-to-Desktop Media Sync**: `POST /api/v1/lan/peers/:peer_id/sync` exchanges manifests (`GET /api/v1/lan/manifest`), pulls missing files from `/api/v1/lan/photos/:id/file` and pushes files the peer lacks to `/api/v1/lan/receive`. Deduplication uses `photos.content_sha256` so repeated syncs are idempotent. Peers authenticate with a shared `lan_sync_pin` in `x-prism-lan-pin` (scoped to `/api/v1/lan/*`), and target addresses are restricted to private/loopback IPs. Metadata (albums/favorites/tags) still syncs separately through the multi-master `/api/v1/sync/*` protocol.
  - **Ephemeral QR Links**: In-browser QR code generation pointing to the server's detected LAN IP address (`http://<LAN_IP>:8269/share/<token>`) for devices connected to the same Wi-Fi/Ethernet subnet, with automatic EXIF and GPS redaction.

### Pillar 6: Creative Suite & Non-Destructive Editing
- **Directory**: `frontend/components/Editor/ImageEditor/`, `frontend/components/Editor/VideoEditor/`
- **Image Editor (19 Tools)**:
  - Non-destructive 32-bit floating point adjustment pipeline (Light, Color, RGB Curves, HSL, Presets, Selective Masking).
  - RAW camera format development engine (DNG, ARW, CR2, NEF) with Planckian Kelvin white balance and highlight recovery.
  - C2PA provenance and cryptographic edit history tracking.
- **Linear Video Editor**:
  - Fixed 3-lane timeline: magnetic video spine, text/sticker overlays, and a music/voiceover lane with auto-ducking.
  - Background proxy video transcoding for 4K/60fps playback.
  - In-browser WebCodecs hardware rendering with MP4-Muxer output.

### Pillar 7: AI Model Packs
- **Directory**: `backend_rust/src/services/packs.rs`, `backend_rust/src/routes/packs.rs`
- **Model Packs** (there is no third-party plugin system; the editor's capability panels are first-party code):
  - Schema-driven pack settings (`GET/PUT /api/v1/packs/:id/settings`) expose per-pack options such as background-removal quality.
  - License acknowledgement and model verification (`/packs/acknowledge-license`, `/packs/verify/:id`) gate non-commercial weights like `isnet-general-use`.
  - The image editor's AI panels (background removal, magic eraser, depth) and the color/LUT and metadata toolkits are built-in first-party modules, not dynamically injected plugins.

### Pillar 8: Automation CLI & Headless Deployment
- **Directory**: `cli/`, `prism-server/docker-compose.yml`
- **Native Rust CLI (`cli/src/main.rs`)**:
  - Direct terminal client for querying libraries, checking server health, running batch imports, and checking for a newer release (`prism update`).
  - Formatted terminal table outputs and machine-readable `--json` flags for pipeline scripting.
- **Dockerized Server (`prism-server`)**:
  - Headless container image bundling the Rust backend and static frontend build for deployment on home servers, Unraid, and NAS hardware, published to `ghcr.io/vardhmansurana/prism-server` on every tagged release.

### Pillar 9: The Mobile Companion App (`prism-mobile`)
- **Directory**: `../prism-mobile/` (separate repository, cloned alongside `prism-desktop-server`)
- **Tech Stack**: Expo (SDK 58), Expo Router, TypeScript, local SQLite (`prism.db`) as the on-device source of truth.
- **Role**: A standalone gallery first, a server bridge second — "the server is an optional bridge, never a requirement." It is a full pillar of the ecosystem in its own right, not a thin remote control for the desktop app.
- **Key Capabilities**:
  - On-device import, albums, search (text, semantic embeddings, OCR, face clustering), and a built-in editor/collage toolkit — all functional with no server at all.
  - An encrypted `PRISMVA2` vault (Argon2id-wrapped data key, XChaCha20-Poly1305 streaming encryption) independent of the desktop's vault.
  - A multi-master sync protocol (`src/lib/syncProtocolEngine.ts`) using per-field version vectors, so the phone and the server can each make independent edits without one silently overwriting the other — a materially more robust design than simple last-writer-wins.
  - Resumable, parallel, chunked backup/restore against the server's upload-session protocol, AI offload (choose phone or server per feature), and server trash/sharing management.
- **Discovery & pairing**: shares the same mDNS/UDP-beacon/`/24`-probe discovery as Pillar 5, plus QR-code pairing (`prism://pair?url=…&token=…`) and TLS certificate pinning for HTTPS servers.

### Pillar 10: The WAN Relay — Connect From Anywhere
- **Directory**: `relay/` (separate Rust/Axum crate, `relay/src/main.rs`)
- **Role**: A thin reverse tunnel so a home server behind NAT is reachable from the internet with **no inbound port opened** on the home network — the piece that turns "LAN mesh" into "connect everything, anywhere," not just on one subnet.
- **Protocol**: The home server dials out and holds a WebSocket open to the relay; a remote client (phone off-Wi-Fi, a browser anywhere) posts an encrypted request to `POST /relay/<device>` and receives a length-prefixed stream of encrypted response frames. The relay routes opaque frames by device id and request id; it never parses the HTTP method, path, headers or body.
- **Trust boundary (two secrets)**:
  - `PRISM_RELAY_TOKEN` is known to the relay and gates both the home server's tunnel registration and the remote client's HTTP request (`x-prism-relay-token`).
  - `PRISM_RELAY_SECRET` is shared **only** between the home server and its remote clients, never sent to the relay. The home server sends `client_auth = hex(SHA256("prism-relay-auth-v1:" || secret))` when connecting; clients send the same digest in `x-prism-relay-auth`, and the relay compares them in constant time. Every frame is AES-256-GCM encrypted with `SHA256("prism-relay-e2e-v1:" || secret)` and bound to the device id, request id and frame sequence as AAD.
  - The relay therefore cannot read session tokens, paths, media or vault items, and a client that does not know the E2E secret cannot send requests to a tunnel. Because the relay still sees the `client_auth` digest, a compromised relay can replay a captured request but cannot forge or decrypt one; use TLS (`wss://`) to protect metadata and keep the relay operator trusted for availability.
  - Replayed requests lose loopback machine-owner trust: `relay_client` injects `x-prism-relay-bridge: 1` after decryption, and the auth gate refuses loopback principal rights on those requests, so a real session or API key is still required.
  - The client's request id travels in `x-prism-relay-request-id` and is carried into the tunnel verbatim, because it is part of the AAD of every frame: the relay has to forward the client's id, not invent one, or the home server's answer would be sealed under an AAD the client cannot reproduce. A duplicate id in flight is refused with `409`.
- **Status**: The relay is off by default. Remote clients **are** shipped now: the browser and desktop shell (`frontend/services/relayClient.ts`) and the phone app (`prism-mobile/src/lib/relayClient.ts`) both speak the encrypted v2 protocol, and the home server shows the pairing link as a QR code (Settings → Advanced → *Show QR code*). The relay itself ships with a Dockerfile and `docker-compose.yml` (`relay/`), so an operator can run their own; there is still no public Prism-operated relay host. The framing protocol is documented in `relay/src/main.rs`, `relay/README.md` and `backend_rust/src/services/relay_client.rs`, and the three implementations are pinned to shared vectors in `docs/relay-test-vectors.json`.

---

## 5. Ecosystem Communication Protocols

The Prism ecosystem relies on six explicit communication protocols:

| Protocol | Transport | Endpoints / Ports | Purpose |
|---|---|---|---|
| **REST API** | HTTP/1.1 (JSON) | `127.0.0.1:8269/api/v1/*` | Photo CRUD, search, album grouping, share generation, settings |
| **Server-Sent Events** | HTTP Streaming | `/api/v1/settings/events`, `/api/v1/telemetry/stream` | Real-time settings/background progress and telemetry event streaming |
| **mDNS / UDP LAN Beacon** | mDNS (`_prism._tcp.local.`) + UDP Broadcast | Port `8272` (`255.255.255.255`) | Decentralized zero-config peer discovery and heartbeat presence |
| **P2P Media Sync** | HTTP/1.1 Multipart | `http://<peer_ip>:8269/api/v1/lan/{manifest,photos/:id/file,receive,sync}` | Two-way direct media transfer between desktop/server peers (EasyShare) |
| **WAN Relay Tunnel** | WebSocket (JSON frames) | Relay-hosted, home server dials out | Reaches a home server from off the LAN without an inbound port (`relay/`) |
| **Native Shell IPC** | Tauri IPC Bridge | `window.__TAURI__.invoke` | File system operations, native dialogs, window controls |

---

## 6. End-to-End Data Lifecycle in the Ecosystem

### A. Media Ingestion Flow

<p align="center">
  <img src="diagrams/media-ingestion-flow.svg" alt="Prism Media Ingestion Pipeline" width="100%" />
</p>

### B. Dual-Mode Sharing Flow

<p align="center">
  <img src="diagrams/media-sharing-topology.svg" alt="Prism Dual-Mode Media Sharing Architecture" width="100%" />
</p>

---

## 7. Repository & Workspace Map

Prism is one folder, two Git repositories, cloned side by side (see the root [`README.md`](../README.md)):

```
Prism/
├── prism-desktop-server/      This repository
│   ├── frontend/               React 18 + TS + Vite SPA (index.tsx, App.tsx at root; components/, services/, store/)
│   │   └── src-tauri/          Tauri v2 desktop shell (own lockfile)
│   ├── backend_rust/           Axum + sqlx SQLite backend (prism-backend-rust, own Cargo workspace)
│   ├── cli/                    prism-cli terminal client (separate crate)
│   ├── relay/                  WAN reverse-tunnel relay (separate crate, Pillar 10)
│   ├── prism-server/           Docker deployment (docker-compose.yml, published to ghcr.io on tag)
│   ├── docs/                   Ecosystem, specification, architecture and feature docs
│   ├── map/                    ICM system map of Prism nouns/verbs and change impact
│   ├── scripts/                Build, release and maintenance scripts
│   ├── run-web.sh               Runs backend (:8269) + Vite (:3005)
│   ├── run-desktop.sh           Runs the Tauri desktop shell
│   └── package.json             Root pnpm package (wrappers only)
└── prism-mobile/               Separate repository (Pillar 9): Expo/React Native companion app
    ├── src/app/                 Routes (Expo Router): Gallery, Albums, Search, Server, viewer, editor, vault
    ├── src/lib/                 db, importer, server client, sync protocol, crypto, discovery, backup/restore
    ├── modules/                 Native modules: mDNS, UDP beacon, TLS pinning, video trim, Argon2
    └── docs/                    ARCHITECTURE.md, FEATURES.md, CONNECT.md (server-bridge spec)
```

---

## 8. Documentation Ecosystem Navigation Map

| If you need information about... | Consult this document |
|---|---|
| **The complete high-level ecosystem overview, supported topologies, and all ten pillars** | **[ECOSYSTEM.md](ECOSYSTEM.md)** *(You are here)* |
| **"Which install do I want?" with no jargon, for a non-technical reader** | **[GET_STARTED.md](GET_STARTED.md)** |
| **Product coherence, friction reduction & roadmap** | **[PRODUCT_COHERENCE_ROADMAP.md](PRODUCT_COHERENCE_ROADMAP.md)** |
| **An honest, single-page "is this ready for you" status** | **[READINESS.md](READINESS.md)** |
| **The exhaustive, 100% verified technical specification** | **[PRISM_MASTER_SPECIFICATION.md](PRISM_MASTER_SPECIFICATION.md)** |
| **Backend services, middleware, and architectural design** | **[ARCHITECTURE.md](ARCHITECTURE.md)** |
| **HTTP endpoints, request/response bodies, and status codes** | **[API.md](API.md)** |
| **Headless terminal usage, automation, and batch commands** | **[CLI.md](CLI.md)** |
| **In-process ONNX models, face clustering, and local LLMs** | **[AI_FEATURES.md](AI_FEATURES.md)** |
| **The 19 image editing tools, RAW development, and curves** | **[IMAGE_EDITOR.md](IMAGE_EDITOR.md)** |
| **Linear 3-lane video timeline and WebCodecs export** | **[VIDEO_EDITOR.md](VIDEO_EDITOR.md)** |
| **Database schemas, SQLite WAL, FTS5, and migrations** | **[DATABASE.md](DATABASE.md)** |
| **Argon2id locked vault, API auth, and privacy redaction** | **[SECURITY.md](SECURITY.md)** |
| **Installing dependencies, building, and running tests** | **[SETUP.md](SETUP.md)** |
| **Cutting a release, the update/upgrade pipeline, and rollback** | **[RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md)** |
| **The mobile app's own architecture (Pillar 9, in depth)** | **[../prism-mobile/docs/ARCHITECTURE.md](../../prism-mobile/docs/ARCHITECTURE.md)** |
| **The phone ↔ server bridge: pairing, backup, sync, vault-over-the-wire** | **[../prism-mobile/docs/CONNECT.md](../../prism-mobile/docs/CONNECT.md)** |
| **Mobile feature roadmap by area (gallery, albums, vault, search)** | **[../prism-mobile/docs/FEATURES.md](../../prism-mobile/docs/FEATURES.md)** |
