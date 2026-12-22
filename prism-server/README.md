<div align="center">

# Prism Server

**Full-stack self-hosted photo & video library — React UI + Rust API in a single Docker container**

[![Rust](https://img.shields.io/badge/Rust-2021-orange.svg)](https://www.rust-lang.org/)
[![React](https://img.shields.io/badge/React-18.3-61DAFB.svg)](https://react.dev/)
[![Docker](https://img.shields.io/badge/Docker-24-2496ED.svg)](https://www.docker.com/)
[![SQLite](https://img.shields.io/badge/SQLite-WAL+FTS5-003B57.svg)](https://www.sqlite.org/)

*Deploy once. Access the full Prism UI from any browser on your network — phone, tablet, laptop, desktop. No app install required.*

</div>

---

## How it works

The Dockerfile uses three build stages so the final image only contains what's needed at runtime:

<p align="center">
  <img src="../docs/diagrams/docker-build-pipeline.svg" alt="Prism Server Multi-Stage Docker Build Pipeline" width="100%" />
</p>

The Rust backend serves the React build from `WEB_STATIC_DIR`. All routes not matched by the API fall through to `index.html`, so React Router works normally.

<p align="center">
  <img src="../docs/diagrams/server-network-ingress.svg" alt="Prism Server Network Ingress and Routing" width="100%" />
</p>

---

## Quick Start

**In a hurry? One command:**

```bash
./quickstart.sh
```

It creates `.env` for you, asks once whether you want to configure anything (press Enter to skip
and take every safe default, or type `y` to go through each setting — each one is its own
"press Enter to skip this one, or type a value" prompt, so partial customization is as easy as
full defaults), starts everything, waits for it to be healthy, and prints the URL and setup code.
Windows: double-click `quickstart.bat` instead — same behavior, no terminal typing required to
get there. Piped into `bash` non-interactively (`curl ... | bash`) or invoked by a script/agent,
it skips every question automatically and just uses the defaults — it never blocks on input it
can't get. Skip to [Updating](#updating) once it's running, or keep reading for what it's doing
under the hood.

### 1. Configure

```bash
cd prism-server
cp .env.example .env
```

No secrets need to be generated — the vault master key is created from OS entropy on first boot
and written to `.prism-vault.key` beside the database with `0600` permissions (the key file itself is
plaintext; only the secrets sealed with it are AES-256-GCM ciphertext). Two settings are worth a look before you expose the container:

| Setting | Why |
|---|---|
| `PRISM_ADMIN_USERNAME` / `PRISM_ADMIN_PASSWORD` | Creates the administrator on boot. Headless convenience; leave unset and claim the account in the browser instead. |
| `API_KEY` | An additional credential for scripts. Not required for the web UI, which signs in with a session. |

### 2. Build and start

```bash
docker compose up -d
```

This pulls the published `ghcr.io/vardhmansurana/prism-server` image. Building from source instead? See [Building from source](#building-from-source-instead-of-pulling) below.

### 3. Open

**http://localhost:8269** — or `http://<server-ip>:8269` from any device on the network.

There is no default password. Prism generates a one-time **setup code** (`XXXX-XXXX`) on first
boot: remote devices see a setup screen that asks for that code, while a browser on the machine
running the server claims without one. The code is printed in the startup log and written to
`setup-code.txt` next to the database:

```bash
docker compose logs prism-server | grep "setup code"
docker compose exec prism-server cat /data/db/setup-code.txt
```

The code is cleared on the first successful claim. Set `PRISM_SETUP_TOKEN` in `.env` to supply
your own code instead, or `PRISM_ADMIN_USERNAME` / `PRISM_ADMIN_PASSWORD` to create the
administrator on boot with no claim step at all.

If you upgraded from a build that created an unreachable `admin` account, reset its password
from inside the container:

```bash
docker exec prism-server curl -X POST http://127.0.0.1:8269/api/v1/auth/recover-admin \
  -H 'Content-Type: application/json' \
  -d '{"username":"admin","new_password":"your-new-password"}'
```

`username` is optional; `new_password` is required.

`PRISM_RESET_ADMIN_PASSWORD=x` on the next boot does the same thing without the shell.

---

## Updating

Prism Server images are published to GHCR on every tagged release. To upgrade in place:

```bash
docker compose pull
docker compose up -d
```

Your data (database, uploads, thumbnails, models) lives in named volumes and is untouched by a
pull — only the application image changes. Check the running version against the latest release
before and after:

```bash
curl -s http://localhost:8269/health | grep -o '"version":"[^"]*"'
```

To pin a specific version instead of always tracking `latest`, set `PRISM_VERSION=0.2.0` in `.env`
before `docker compose pull && docker compose up -d`. See [Rolling back](../docs/RELEASE_CHECKLIST.md#rolling-back)
if an upgrade causes a problem.

### Building from source instead of pulling

```bash
docker compose -f docker-compose.yml -f docker-compose.build.yml up -d --build
```

---

## Common Commands

```bash
# Pull the latest published image and restart
docker compose pull && docker compose up -d

# Start without rebuilding
docker compose up -d

# Stop (data volumes preserved)
docker compose down

# Force full image rebuild from scratch
docker compose build --no-cache

# Follow logs
docker compose logs -f

# Last 100 lines of logs
docker compose logs --tail=100

# Container status
docker compose ps

# Live resource usage
docker stats prism-server

# Health check
curl http://localhost:8269/health

# Open a shell inside the running container
docker exec -it prism-server bash

# Restart the container
docker compose restart

# End-to-end smoke test (compose on port 18269, waits for /health, claims with the setup code)
pnpm server:smoke   # from the repository root
```

---

## GPU Acceleration (NVIDIA)

For GPU-accelerated AI inference (face detection, semantic search, OCR):

```bash
# 1. Install nvidia-container-toolkit on the host
#    https://docs.nvidia.com/datacenter/cloud-native/container-toolkit/install-guide.html

# 2. Verify it works
docker run --rm --gpus all nvidia/cuda:12.0-base nvidia-smi

# 3. Start with the GPU override file
docker compose -f docker-compose.yml -f docker-compose.gpu.yml up -d --build
```

---

## Configuration

Copy `.env.example` to `.env` and adjust:

| Variable | Default | Description |
|---|---|---|
| `PRISM_PORT` | `8269` | Host port to expose |
| `PRISM_ADMIN_USERNAME` | *(unset)* | With the password below, creates the administrator on boot |
| `PRISM_ADMIN_PASSWORD` | *(unset)* | Only read while the user table is empty |
| `PRISM_RESET_ADMIN_PASSWORD` | *(unset)* | Forces the first administrator's password and revokes its sessions |
| `API_KEY` | *(empty)* | `X-API-Key` credential for scripts, enforced when key protection is on |
| `GPU_MODE` | `cpu` | `cpu` or `cuda` in the container (`auto` also accepted; it resolves to `cuda` only when a usable NVIDIA GPU is detected, otherwise `cpu`) |
| `RUST_LOG` | `info` | Log verbosity |

`MODELS_DIR`, `WEB_STATIC_DIR` and `DATABASE_URL` are not read from `.env`; `docker-compose.yml`
sets them directly (`/data/models`, `/app/frontend/dist`, `sqlite:///data/db/prism.db`).

Sign-in state lives in the database (`auth_sessions`), not in an environment variable, so
restarting or recreating the container does not sign anyone out. `JWT_SECRET` appeared in
earlier versions of this file; the backend never read it and it has been removed.

### Mounting your own media folder

To index an existing photos folder on the host instead of using a Docker volume, edit `docker-compose.yml`:

```yaml
volumes:
  # Replace:
  - prism_uploads:/data/uploads
  # With:
  - /path/to/your/photos:/data/uploads
```

---

## Backup & Restore

### Backup

Reads directly from Docker volumes — container can keep running:

```bash
docker run --rm \
  --volumes-from prism-server \
  -v $(pwd):/backup \
  debian:bookworm-slim \
  tar czf /backup/prism-backup-$(date +%Y%m%d-%H%M%S).tar.gz -C /data .
```

### Restore

```bash
# Stop the container first
docker compose down

# Restore into the volumes
docker run --rm \
  -v prism-server_prism_db:/data/db \
  -v prism-server_prism_uploads:/data/uploads \
  -v prism-server_prism_thumbnails:/data/thumbnails \
  -v prism-server_prism_models:/data/models \
  -v $(pwd)/prism-backup.tar.gz:/backup/archive.tar.gz \
  debian:bookworm-slim \
  tar xzf /backup/archive.tar.gz -C /data

# Restart
docker compose up -d
```

---

## Accessing from the Network

### Find your server IP

```bash
# Linux
ip addr show | grep 'inet ' | grep -v 127.0.0.1

# macOS
ipconfig getifaddr en0
```

### Open firewall (if needed)

```bash
# Ubuntu/Debian
sudo ufw allow 8269/tcp

# CentOS/RHEL
sudo firewall-cmd --add-port=8269/tcp --permanent && sudo firewall-cmd --reload
```

| Device | URL | Sign-in |
|---|---|---|
| Same machine | http://localhost:8269 | Trusted — nothing to enter |
| Any LAN device | http://192.168.x.x:8269 | Username and password |
| Custom domain | https://photos.yourdomain.com | Username and password |

To make the machine running the server sign in too — a shared workstation, or a server you
access over SSH forwarding you'd rather not trust — turn **Trust this machine** off in
*Utilities → Security*.

---

## Reverse Proxy

**Caddy** (automatic HTTPS):
```
photos.yourdomain.com {
    reverse_proxy localhost:8269
}
```

**Nginx:**
```nginx
server {
    listen 443 ssl;
    server_name photos.yourdomain.com;

    # Media tokens travel in a query string; keep them out of the access log.
    log_format prism_auth '$remote_addr - $request_method $uri '
                          '$status "$http_user_agent"';
    access_log /var/log/nginx/prism.access.log prism_auth;

    location / {
        proxy_pass http://localhost:8269;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        client_max_body_size 0;       # no upload size limit
        proxy_buffering off;          # required for SSE event stream
        proxy_read_timeout 3600s;
    }
}
```

**Set `X-Forwarded-For`, and do not let the proxy swallow it.** Prism decides "is this client the
machine the server runs on?" from the TCP peer address. A request that arrives from `127.0.0.1`
*with* an `X-Forwarded-For` header is demoted to the address the proxy names, so every browser
behind the proxy still has to sign in. A proxy that forwards without the header makes every
client look like the server itself, which is the one configuration that turns loopback trust
into open access. The header can only ever remove trust, never grant it — a remote peer sending
a forged `X-Forwarded-For` is still treated as remote.

---

## Troubleshooting

**Port already in use:**
```bash
# Change PRISM_PORT in .env, then restart
docker compose down && docker compose up -d
```

**Can't connect from another device:**
```bash
# 1. Check the server is running
curl http://localhost:8269/health
# 2. Check firewall (see above)
# 3. Use the server's LAN IP — not localhost — from the other device
```

**Blank page after opening:**
```bash
# Verify the React build was copied into the image
docker exec prism-server ls /app/frontend/dist
# Should show: index.html  assets/  ...
```

**Database errors on startup:**
```bash
docker compose logs --tail=50
# Common cause: stale lock file from a previous crash
docker compose down && docker compose up -d
```

**Clean slate (removes all data):**
```bash
docker compose down -v   # -v removes named volumes too
docker compose up -d --build
```

---

## Resource Requirements

| Library size | RAM | Storage |
|---|---|---|
| < 10K photos | 1 GB | 20 GB |
| 10K–50K | 2 GB | 100 GB |
| 50K+ | 4 GB | 500 GB+ |
