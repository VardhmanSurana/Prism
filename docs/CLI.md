# CLI Reference

Prism provides a command-line interface for interacting with the backend REST API. The CLI is a thin client that communicates with the running backend server.

## Installation

The CLI is built with the project:

```bash
cd cli
cargo build --release
```

The binary will be available at `target/release/prism`.

## Usage

<p align="center">
  <img src="diagrams/cli-architecture.svg" alt="Prism CLI Architecture" width="100%" />
</p>

```bash
prism [OPTIONS] <COMMAND>
```

### Global Options

| Option | Description |
|--------|-------------|
| `--api-url <URL>` | Backend base URL (default: `http://127.0.0.1:8269`). Also via `PRISM_API_URL` env var |
| `--api-key <KEY>` | Sent as `X-API-Key`. Also via `PRISM_API_KEY` env var |
| `--auth-token <TOKEN>` | Sent as `Authorization: Bearer <TOKEN>`. Also via `PRISM_AUTH_TOKEN` env var |
| `--json` | Print raw JSON instead of human-readable tables |
| `-v, --verbose` | Show request URL and full error detail |

### Credentials

The default `--api-url` is `http://127.0.0.1:8269`, and the server trusts its own loopback
address, so the CLI needs no credential when it runs on the machine hosting the library — the
same as before.

Pointing it at **another** machine works once you supply a credential: pass a session token with
`--auth-token` (or `PRISM_AUTH_TOKEN`) or an API key with `--api-key` (or `PRISM_API_KEY`). The CLI
sends the token as `Authorization: Bearer …` and the key as `X-API-Key` on every request. Without
one of them, every gated route on a remote server answers `401`. You can also mint a token by hand
from `POST /api/v1/auth/login`:

```bash
TOKEN=$(curl -s -X POST http://<server>:8269/api/v1/auth/login \
  -H 'Content-Type: application/json' \
  -d '{"username":"…","password":"…"}' | jq -r .token)

curl -H "Authorization: Bearer $TOKEN" http://<server>:8269/api/v1/photos?limit=5
```

## Commands

### status
Backend health and library statistics.

```bash
prism status
```

**Output:**
```
Prism backend: OK ✅
  service      : prism-backend-rust
  version      : 0.1.0
  database     : sqlite:prism.db

┌─────────────┬───────────┐
│ Metric      │ Value     │
├─────────────┼───────────┤
│ Photos      │ 1,234     │
│ Videos      │ 56        │
│ Favorites   │ 89        │
│ In trash    │ 12        │
│ Locked      │ 5         │
│ Storage used│ 45.2 GB   │
└─────────────┴───────────┘
```

### stats
Library statistics only.

```bash
prism stats
```

### photos
List recent photos.

```bash
prism photos [OPTIONS]
```

| Option | Default | Description |
|--------|---------|-------------|
| `--limit` | 25 | Number of photos to list |

**Example:**
```bash
prism photos --limit 50
```

**Output:**
```
┌────┬──────────────┬────────────┬──────────────┬───────┬─────┐
│ ID │ Filename     │ Date       │ Location     │ Type  │ Fav │
├────┼──────────────┼────────────┼──────────────┼───────┼─────┤
│ 1  │ IMG_001.jpg  │ 2024-01-15 │ Paris, FR    │ image │ ★   │
│ 2  │ VID_002.mp4  │ 2024-01-14 │ London, UK   │ video │     │
│ 3  │ IMG_003.png  │ 2024-01-13 │ —            │ image │ ★   │
└────┴──────────────┴────────────┴──────────────┴───────┴─────┘

3 photo(s).
```

### photo
Show a single photo's metadata.

```bash
prism photo <ID>
```

**Example:**
```bash
prism photo 42
```

**Output:**
```
┌─────────────┬──────────────────────────────────┐
│ Field       │ Value                            │
├─────────────┼──────────────────────────────────┤
│ ID          │ 42                               │
│ UUID        │ a1b2c3d4-e5f6-7890-abcd-ef123456│
│ Filename    │ IMG_042.jpg                      │
│ Caption     │ Sunset at the beach              │
│ Dimensions  │ 4032×3024                        │
│ File type   │ image                            │
│ Content type│ photo                            │
│ File size   │ 4.5 MB                           │
│ Date taken  │ 2024-01-15T18:30:00Z             │
│ Location    │ Malibu, California, US           │
│ Camera      │ Canon EOS R5                     │
│ Favorite    │ yes                              │
│ Locked      │ no                               │
│ Trashed     │ no                               │
└─────────────┴──────────────────────────────────┘
```

### search
Fused metadata search across photos.

```bash
prism search [OPTIONS] [QUERY]
```

| Option | Default | Description |
|--------|---------|-------------|
| `--limit` | 25 | Maximum results |

**Example:**
```bash
prism search "sunset beach"
prism search --limit 10
```

### people
List known people.

```bash
prism people
```

**Output:**
```
┌────┬────────────────────────────────────┬──────────┐
│ ID │ UUID                               │ Name     │
├────┼────────────────────────────────────┼──────────┤
│ 1  │ a1b2c3d4-e5f6-7890-abcd-ef123456 │ Alice    │
│ 2  │ b2c3d4e5-f6a7-8901-bcde-f1234567 │ Bob      │
└────┴────────────────────────────────────┴──────────┘

2 person(s).
```

### albums
List albums.

```bash
prism albums
```

**Output:**
```
┌────┬─────────────────┬───────────────────┬────────┐
│ ID │ Name            │ Type              │ Photos │
├────┼─────────────────┼───────────────────┼────────┤
│ 1  │ Vacation 2024   │ custom            │ 45     │
│ 2  │ Screenshots     │ smart (screenshots)│ 123    │
│ 3  │ Documents       │ smart (documents) │ 67     │
└────┴─────────────────┴───────────────────┴────────┘

3 album(s).
```

### view
Open a photo or video in a standalone Quick Look window.

```bash
prism view <PATH>
```

If `scripts/prism-view` is present it is used; otherwise the CLI opens the media at
`http://localhost:3005/?view=quicklook&path=<PATH>` in a browser app window.

**Example:**
```bash
prism view ~/Pictures/IMG_042.jpg
```

### import
Import a directory tree and scan for photos.

```bash
prism import [OPTIONS] <PATH>
```

| Option | Default | Description |
|--------|---------|-------------|
| `-r, --recursive` | true | Recursively scan subdirectories |

**Example:**
```bash
prism import /home/user/Photos
prism import --no-recursive /home/user/Photos
```

### export
Export photos to an output directory.

```bash
prism export [OPTIONS] -o <OUTPUT_DIR>
```

| Option | Description |
|--------|-------------|
| `--album-id <ID>` | Optional album ID to export |
| `-o, --output-dir` | Output directory path (required) |

**Example:**
```bash
prism export -o /home/user/Export
prism export --album-id 1 -o /home/user/Vacation
```

### config
Read or update backend settings.

```bash
prism config [KEY] [VALUE]
```

**Examples:**
```bash
# View all settings
prism config

# View a specific setting
prism config telemetry_enabled

# Update a setting
prism config telemetry_enabled true
```

### purge-trash
Permanently purge trashed photos.

```bash
prism purge-trash
```

**Warning:** This permanently deletes all photos in the trash.

### diagnostics
Fetch system diagnostics and metrics.

```bash
prism diagnostics
```

**Output:**
```
┌──────────────────────┬───────────────┐
│ Diagnostic Metric    │ Value         │
├──────────────────────┼───────────────┤
│ total_photos         │ 1,234         │
│ total_size_bytes     │ 45.2 GB       │
│ thumbnail_count      │ 1,234         │
│ database_size_bytes  │ 12.5 MB       │
│ uptime_seconds       │ 3,456         │
└──────────────────────┴───────────────┘
```

### update
Explicit, user-triggered check for a newer Prism release (never automatic — the CLI makes no
network request to GitHub except when you run this command).

```bash
prism update
```

**Output:**
```
A newer Prism release is available: 0.1.0 → 0.2.0
Download it from: https://github.com/VardhmanSurana/Prism/releases/tag/v0.2.0
Docker/self-hosted server: `docker compose pull && docker compose up -d`
Desktop app: the built-in auto-updater will offer this release on next launch.
```

## JSON Output

All commands support `--json` flag for machine-readable output:

```bash
prism stats --json
```

**Output:**
```json
{
  "total_photos": 1234,
  "total_videos": 56,
  "favorites_count": 89,
  "trash_count": 12,
  "locked_count": 5,
  "storage_used_bytes": 48318382080
}
```

## Environment Variables

| Variable | Description |
|----------|-------------|
| `PRISM_API_URL` | Backend URL (default: `http://127.0.0.1:8269`) |
| `PRISM_API_KEY` | API key sent as `X-API-Key` |
| `PRISM_AUTH_TOKEN` | Session token sent as `Authorization: Bearer <TOKEN>` |

## Error Handling

The CLI returns clear error messages:

```
Error: backend returned 404: {"error": "Photo not found"}
```

Use `--verbose` for more details:

```bash
prism --verbose photo 999
```

## Examples

### Batch Export
```bash
# Export all photos
prism export -o /backup/photos

# Export specific album
prism export --album-id 5 -o /backup/vacation
```

### Quick Stats
```bash
# Get stats as JSON for scripting
prism stats --json | jq '.total_photos'
```

### Find Photos
```bash
# Search for specific photos
prism search "birthday party" --limit 10
```

### Maintenance
```bash
# Check system health
prism status

# Purge old trash
prism purge-trash

# View diagnostics
prism diagnostics
```
