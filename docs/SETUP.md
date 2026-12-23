# Setup Guide

This guide covers installing Prism (two ways: Docker or the desktop app), configuring it, and
developing it from source. If you are unsure whether Prism fits your setup, start with the
[honest readiness page](READINESS.md).

## User install

You do not need Rust, Node or a repository clone to run Prism. Pick one of the two options below.

### Option A — Docker (one command)

Requires Docker with the Compose plugin. From a checkout of this repository:

```bash
cd prism-server
cp .env.example .env          # optional — nothing in it is required
docker compose up -d
```

Open **http://localhost:8269** and enter the one-time setup code shown in the logs:

```bash
docker compose logs prism-server | grep "setup code"
# or
docker compose exec prism-server cat /data/db/setup-code.txt
```

The code is printed on first boot, written to `setup-code.txt` next to the database, and cleared
after the first successful claim. If you prefer no code step at all, set
`PRISM_ADMIN_USERNAME` and `PRISM_ADMIN_PASSWORD` in `.env` before the first start and the
administrator exists before the first request.

> [!IMPORTANT]
> Inside a container the loopback address belongs to the container, so "the machine running the
> server" is not your desktop: the first browser that claims the library also needs the setup
> code. See [`prism-server/README.md`](../prism-server/README.md) for the reverse-proxy settings
> that keep `X-Forwarded-For` from turning every browser into the server itself.

### Option B — Desktop app

Download the installer for your platform from the GitHub Releases page, run it, and pick a
library folder on first launch. The desktop app runs the same server on your own machine, so
localhost needs no password and no setup code.

### After install

- **First sign-in** from another device (phone on your Wi-Fi, laptop on the LAN) uses the
  account you claimed during setup. See [First Sign-In](#first-sign-in) for the full rules.
- **Backups**: back up the database and uploads folder before importing a large library —
  see [Backup & Restore](../prism-server/README.md#backup--restore) for the Docker commands.
- **Releases** are cut from this repository with `scripts/bump-version.mjs`; the release
  process is documented in [RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md).

## Developer setup

Everything below is for running Prism from source.

## Prerequisites

### Required
- **Rust** (latest stable) — [Install Rust](https://rustup.rs/)
- **Node.js** (v20+ recommended for Vite 6; no engines field enforces it) — [Install Node.js](https://nodejs.org/)
- **pnpm** — [Install pnpm](https://pnpm.io/)
- **SQLite** — Usually pre-installed on most systems

### Optional (for video features)
- **ffmpeg** — Video metadata and thumbnails
- **ffprobe** — Video analysis

### Optional (for desktop mode)
- **Tauri CLI** — Desktop application shell
- **System dependencies** — See [Tauri prerequisites](https://tauri.app/v1/guides/getting-started/prerequisites)

## Installation

<p align="center">
  <img src="diagrams/dev-setup-pipeline.svg" alt="Prism Development Setup Pipeline" width="100%" />
</p>

### 1. Clone the Repository

```bash
git clone https://github.com/yourusername/prism.git
cd prism
```

### 2. Install Frontend Dependencies

```bash
cd frontend
pnpm install
cd ..
```

### 3. Build Backend

```bash
cd backend_rust
cargo build --release
cd ..
```

### 4. (Optional) Build CLI

```bash
cd cli
cargo build --release
cd ..
```

### 5. (Optional) Download AI Models

Download models to `backend_rust/models/`:

```bash
# Create model directories
mkdir -p backend_rust/models/{llm,face,segmentation,inpainting}

# Download models (example URLs - replace with actual links)
# SigLIP2
wget -O backend_rust/models/llm/siglip2_image.onnx <url>
wget -O backend_rust/models/llm/siglip2_text.onnx <url>
wget -O backend_rust/models/llm/tokenizer.json <url>

# Face-id
wget -O backend_rust/models/face/det_10g.onnx <url>
wget -O backend_rust/models/face/w600k_mbf.onnx <url>

# Segmentation
wget -O backend_rust/models/segmentation/segformer.onnx <url>
wget -O backend_rust/models/segmentation/face_parsing.onnx <url>

# Inpainting
wget -O backend_rust/models/inpainting/lama.onnx <url>
```

## Running Prism

<p align="center">
  <img src="diagrams/packaging-matrix.svg" alt="Prism Execution Modes and Packaging Architecture" width="100%" />
</p>

### Web Mode (Recommended for Development)

Start both backend and frontend:

```bash
./run-web.sh
```

This will:
1. Start the Rust backend on port `8269`
2. Start the Vite dev server on port `3005`
3. Serve the app at `http://localhost:3005` (open it in your browser)

### Desktop Mode

Start with Tauri desktop shell:

```bash
./run-desktop.sh
```

**Note:** Requires Tauri CLI and system dependencies. See [Tauri prerequisites](https://tauri.app/v1/guides/getting-started/prerequisites).

### First Sign-In

Both modes above run the server on your machine, and the server trusts its own loopback address:
`http://localhost:3005` and `http://localhost:8269` need no password, and the desktop app never
shows a login screen.

Opening the same server from another device — a phone on your Wi-Fi at
`http://<server-ip>:8269`, a laptop over the LAN — is where sign-in starts. The first time, that
device sees a **setup form**, not a login form: it asks for the **setup code** printed in the
server log (or saved in `setup-code.txt` next to the database) along with the username and
password. Submitting it creates the administrator account and closes the form for everyone
(`409 already_initialized`). A browser on the server machine itself claims without a code while
loopback trust is on.

The code is generated on first boot and cleared after the first claim. To pick your own, set
`PRISM_SETUP_TOKEN` (at least 8 characters) before starting the server.

If you are restoring an older install whose `admin` account was created with a generated password
nobody was shown, set a known one from the server machine:

```bash
curl -X POST http://127.0.0.1:8269/api/v1/auth/recover-admin \
  -H 'Content-Type: application/json' \
  -d '{"username":"admin","new_password":"…"}'
```

Unsigned-in clients can reach `/health`, the sign-in endpoints, and anonymous share links —
nothing else. Every device that signs in gets its own row under
*Utilities → Security*, revocable individually or all at once.

### Docker Mode

Run the backend as a Docker container from the repository root:

```bash
pnpm server
```

That script is `cd prism-server && docker compose up -d --build` (the compose file lives in
`prism-server/`, not the repository root).

This will:
1. Build the backend Docker image
2. Start the container on port `8269`
3. Create persistent volumes for data

> [!IMPORTANT]
> Inside a container the loopback address belongs to the container, so "the machine running the
> server" is no longer your desktop: connect to `http://localhost:8269` once and enter the setup
> code from `docker compose logs prism-server | grep "setup code"` (or
> `docker compose exec prism-server cat /data/db/setup-code.txt`), then use that password
> everywhere. Alternatively set `PRISM_ADMIN_USERNAME` / `PRISM_ADMIN_PASSWORD` in `.env` and the
> account exists before the first request. See
> [`prism-server/README.md`](../prism-server/README.md) for the reverse-proxy settings that keep
> `X-Forwarded-For` from turning every browser into the server itself.

## Configuration

### Environment Variables

Nothing loads a `.env` file: the backend reads real process environment variables only. Export
these in your shell (or prefix the command) before starting it.

**Bootstrap-only** — needed before the database exists, so they stay environment variables:

```bash
export HOST=0.0.0.0
export PORT=8269
export DATABASE_URL=sqlite://prism.db
export WEB_STATIC_DIR=frontend/dist
export RUST_LOG=info  # debug, info, warn, error
```

**Optional environment fallbacks** — every runtime knob below can also be set in
*Settings → Advanced → Server & Network* (or the rest of Advanced Settings); the database value
wins over the environment when both are set:

```bash
# Security
export API_KEY=your-secret-api-key        # X-API-Key credential for scripts (Security UI)
export PRISM_SETUP_TOKEN=your-code        # override the generated first-run setup code

# Storage / AI / network
export UPLOAD_DIR=uploads
export THUMBNAILS_DIR=thumbnails
export MODELS_DIR=models
export PACKS_DIR=models/packs
export MAP_CACHE_DIR=map_cache
export GPU_MODE=cpu                        # auto, cuda, rocm, sycl, vulkan, cpu
export WORKER_CONCURRENCY=2               # parallel analysis jobs (1–64, default 2)
export ALLOWED_ORIGINS=https://photos.example.com  # comma-separated CORS origins, or *
export WHISPER_MODEL=models/ggml-small.en.bin      # subtitle model path
export PRISM_EMBEDDING_MODEL=siglip2       # embeddinggemma2 or siglip2
export PRISM_SEMANTIC_MAX_DISTANCE=0.92   # cosine-distance ceiling (0–2)
export PRISM_RELAY_URL=wss://relay.example.com    # relay tunnel (Settings → Advanced, off by default)
export PRISM_RELAY_TOKEN=…                       # shared with the relay
export PRISM_RELAY_SECRET=…                      # E2E secret shared with your remote clients, never with the relay
export PRISM_RELAY_DEVICE=prism
```

The relay tunnel only starts when **all three** of `PRISM_RELAY_URL`, `PRISM_RELAY_TOKEN`
and `PRISM_RELAY_SECRET` are present. `PRISM_RELAY_SECRET` must be a strong random
string (e.g. `openssl rand -hex 32`); it is never sent to the relay. See
[ECOSYSTEM.md](ECOSYSTEM.md) Pillar 10 for the encrypted framing protocol.

### Running your own relay

The relay is a separate crate with its own image:

```bash
cd relay
openssl rand -hex 32 > relay-token.txt          # the relay token
docker build -t prism-relay .
docker run -d --name prism-relay \
  -e PRISM_RELAY_TOKEN="$(cat relay-token.txt)" \
  -p 127.0.0.1:8270:8270 prism-relay
```

Put a TLS terminator in front of it (Caddy, nginx, a cloud load balancer) and point
`PRISM_RELAY_URL` at `wss://relay.example.com`. The relay stores nothing and opens
no port on your home network: the server dials out to it. See
[relay/README.md](../relay/README.md) for the full protocol and the guards.

### Pairing a phone or browser

With the relay running, set the relay URL, token and E2E secret in **Settings →
Advanced**, then press **Show QR code**. The code contains a
`prism-relay://connect?…` pairing link with the relay URL, the relay token and the
E2E secret. Scan it in the Prism app (Server tab → *Scan QR*) or paste it into the
browser's *Remote access* dialog. The E2E secret stays on the paired device; the
relay never receives it.

| Where to change it | Variables |
|---|---|
| Environment only (bootstrap) | `HOST`, `PORT`, `DATABASE_URL`, `WEB_STATIC_DIR`, `HOME`, `LD_LIBRARY_PATH`, `RUST_LOG` |
| Settings → Advanced (DB, falls back to env) | `UPLOAD_DIR`, `THUMBNAILS_DIR`, `MODELS_DIR`, `MAP_CACHE_DIR`, `PACKS_DIR`, `GPU_MODE`, `WORKER_CONCURRENCY`, `ALLOWED_ORIGINS`, `WHISPER_MODEL`, `PRISM_EMBEDDING_MODEL`, `PRISM_SEMANTIC_MAX_DISTANCE`, `PRISM_RELAY_URL`, `PRISM_RELAY_TOKEN`, `PRISM_RELAY_SECRET`, `PRISM_RELAY_DEVICE` |
| Settings → Security | `API_KEY` |
| Environment or first-run claim | `PRISM_SETUP_TOKEN`, `PRISM_ADMIN_USERNAME`, `PRISM_ADMIN_PASSWORD`, `PRISM_RESET_ADMIN_PASSWORD` |

For Docker deployments, `prism-server/.env.example` documents the variables the container
reads (including `PRISM_PORT`, `GPU_MODE`, and the optional admin bootstrap settings).

### Configuration Files

| File | Purpose |
|------|---------|
| `frontend/vite.config.ts` | Vite dev server configuration |
| `frontend/tailwind.config.js` | Tailwind CSS configuration |
| `frontend/src-tauri/tauri.conf.json` | Tauri desktop configuration |
| `backend_rust/Cargo.toml` | Rust backend dependencies |

## Directory Structure

```
prism/
├── backend_rust/
│   ├── prism.db          # SQLite database
│   ├── uploads/          # Imported media files
│   ├── thumbnails/       # Generated thumbnails
│   └── models/           # ML model files
│       ├── llm/          # SigLIP2, LLM models
│       ├── face/         # Face detection models
│       ├── segmentation/ # Segmentation models
│       └── inpainting/   # Inpainting models
├── frontend/
│   ├── dist/             # Built frontend
│   └── public/           # Static assets
└── cli/
    └── target/           # Built CLI binary
```

## Troubleshooting

### Backend Won't Start

**Port already in use:**
```bash
# Check what's using port 8269
lsof -i :8269

# Kill existing process
pkill -f "prism-backend-rust"
```

**Database errors:**
```bash
# Check database file permissions
ls -la backend_rust/prism.db

# Reset database (WARNING: deletes all data)
rm backend_rust/prism.db
```

### Frontend Won't Start

**Node modules missing:**
```bash
cd frontend
rm -rf node_modules
pnpm install
```

**Port 3005 in use:**
```bash
# Check what's using port 3005
lsof -i :3005

# Kill existing process
pkill -f "vite"
```

### Thumbnail Generation Fails

**ffmpeg not found:**
```bash
# Install ffmpeg
# Ubuntu/Debian
sudo apt install ffmpeg

# macOS
brew install ffmpeg

# Windows
winget install ffmpeg
```

**Permission errors:**
```bash
# Check upload directory permissions
ls -la uploads/
chmod -R 755 uploads/
```

### AI Features Not Working

**Models not found:**
```bash
# Check model directory
ls -la backend_rust/models/

# Download models (see Installation section)
```

**GPU not available:**
```bash
# Check CUDA installation
nvidia-smi

# Use CPU mode instead
export GPU_MODE=cpu
```

**LLM services not running:**
```bash
# Check if llama-server is running
ps aux | grep llama-server

# Start LLM services (see AI Features documentation)
```

### Desktop Mode Issues

**Tauri build fails:**
```bash
# Install Tauri CLI
pnpm add -D @tauri-apps/cli

# Check system dependencies
# See https://tauri.app/v1/guides/getting-started/prerequisites
```

**WebKitGTK issues (Linux):**
```bash
# Install WebKitGTK
sudo apt install libwebkit2gtk-4.1-dev

# Set environment variables
export WEBKIT_DISABLE_DMABUF_RENDERER=1
export WEBKIT_DISABLE_COMPOSITING_MODE=0
export WEBKIT_USE_GLDOM=1
```

## Performance Optimization

### Database
```bash
# Vacuum database (POST /api/v1/settings/vacuum)
curl -X POST http://127.0.0.1:8269/api/v1/settings/vacuum

# Check database size
ls -lh backend_rust/prism.db
```

### Thumbnails
```bash
# Regenerate thumbnails
rm -rf thumbnails/*
# Restart backend to regenerate
```

### Memory
```bash
# Monitor memory usage
top -p $(pgrep -f "prism-backend-rust")

# Pause background processing (resume with /api/v1/jobs/resume)
curl -X POST http://127.0.0.1:8269/api/v1/jobs/pause
```

## Updating

### Update Code
```bash
git pull origin main
```

### Update Dependencies
```bash
# Frontend
cd frontend
pnpm update

# Backend
cd backend_rust
cargo update
```

### Rebuild
```bash
# Frontend
cd frontend
pnpm build

# Backend
cd backend_rust
cargo build --release
```

## Getting Help

- **Documentation**: See `docs/` directory
- **Issues**: Open a GitHub issue
- **Discussions**: Join GitHub Discussions
- **Logs**: Check `backend_rust/backend.log` for error details
