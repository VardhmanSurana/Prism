# API Reference

Prism exposes a REST API for the frontend and external clients. The API runs on port `8269` by default.

## Base URL

```
http://127.0.0.1:8269/api/v1
```

## Authentication

<p align="center">
  <img src="diagrams/api-route-topology.svg" alt="Prism API Authentication and Dispatch Flow" width="100%" />
</p>

Every request to a gated prefix needs a credential unless it comes from the machine running the
server. Gated prefixes: `/api/v1`, `/admin`, `/local`, `/transcode`, `/hls/playlist`,
`/thumbnails`. Public by design: `/health`, `/api/v1/auth/{status,setup,login,recover-admin}`,
`GET`/`HEAD` on `/api/v1/shares/{token}`, and LAN discovery (`/lan/nearby`,
`/lan/network-info`, `/lan/pair/request`).

| Credential | Send it as | Works for |
|---|---|---|
| Loopback trust | nothing — judged from the peer address | everything |
| Session token | `Authorization: Bearer <token>` | everything |
| Media token | `?auth_token=<token>` on the URL | `GET` and `HEAD` only |
| API key | `X-API-Key: <key>` | everything, when key protection is on |

A missing, expired, or revoked credential answers `401` with the reason in both a header and the
body:

```
HTTP/1.1 401 Unauthorized
X-Prism-Auth-Reason: session_expired

{ "error": "unauthorized", "reason": "session_expired" }
```

`session_missing | session_expired | session_revoked | unauthorized | invalid_api_key` are the
reasons a client should act on. Anything else is an answer about the credential, not a signal to
sign out.

### Session endpoints

**`GET /api/v1/auth/status`** — what this caller needs to do, not what the server demands:

```json
{
  "has_users": true,
  "needs_setup": false,
  "auth_required": false,
  "is_loopback": true,
  "trust_loopback": true,
  "trusted": true,
  "setup_token_required": false,
  "session": { "kind": "loopback", "id": null, "username": "server", "role": "admin",
               "expires_at": null, "label": null }
}
```

`setup_token_required` is `true` while the library is unclaimed and this caller must present the
first-run setup code to claim it (a remote client while a code is set). A loopback client with
loopback trust on always sees `false`.

**`POST /api/v1/auth/setup`** `{ username, password, email?, setup_token? }` — claims the account
while `users` is empty. A first-run code (`XXXX-XXXX`) is generated at boot and stored as
`auth_setup_token`; remote claimers must send it as `setup_token` (case- and dash-insensitive),
while loopback clients with loopback trust on claim without one. Missing or wrong code answers
`403 setup_token_required`. After the first claim the code is cleared and the route answers
`409 already_initialized` (`reason`: `setup_taken`, or `username_taken` if the name is gone).
Rate limited to 5 per IP per 15 minutes for non-loopback callers.

**`POST /api/v1/auth/login`** `{ username, password }` → `200`:

```json
{
  "token": "…64 hex…",
  "media_token": "…payload.mac…",
  "media_expires_at": 1762000000,
  "user": { "id": 1, "uuid": "…", "username": "…", "email": "…", "role": "admin",
            "created_at": "2026-10-27 12:00:00" }
}
```

`401 invalid_credentials` on a wrong password (the same answer for an unknown username, at the
same speed — a throwaway hash is verified so a miss costs as much as a hit). `429
too_many_attempts` with `Retry-After` and `retry_after_secs` after 5 failures for that
IP+username, or 20 for that IP, in 15 minutes. A successful login clears the counters.

**`POST /api/v1/auth/logout`** — revokes the session that made the request. Always `204`, even
with nothing to revoke.

**`POST /api/v1/auth/media-token`** → `{ "media_token": "…", "media_expires_at": … }`. Session
credentials only: a media token cannot mint another one, and loopback/API-key clients need none.

**`GET /api/v1/auth/session`** — `{ kind, user_id, username, role, is_admin, session, user }`.

**`GET /api/v1/auth/sessions`** — live sessions for this account (an admin sees every account):
`[{ id, user_id, username, role, current, label, client_ip, created_at, last_seen_at,
expires_at }]`, timestamps in unix seconds.

**`DELETE /api/v1/auth/sessions/:id`** → `204`. Someone else's row is `403 not_yours` unless you
are admin.

**`POST /api/v1/auth/sessions/revoke-all`** → `{ "status": "success", "sessions_revoked": n }`,
keeping the caller's own session so the click that triggered it survives.

**`POST /api/v1/auth/password`** `{ current_password, new_password }` → `200` and
`sessions_revoked`. Every other device is signed out; this one stays. `401 invalid_credentials`
if `current_password` is wrong, `400 password_too_short` under 8 characters.

**`POST /api/v1/auth/recover-admin`** `{ new_password, username? }` — **loopback only** (`403
loopback_only`). Sets the first administrator's password and revokes its sessions. Exists because
earlier builds created an `admin` whose generated password was never shown to anyone:

```bash
curl -X POST http://127.0.0.1:8269/api/v1/auth/recover-admin \
  -H 'Content-Type: application/json' -d '{"new_password":"…"}'
```

**`GET|POST /api/v1/auth/users`**, **`DELETE /api/v1/auth/users/:user_id`** — admin-only account
management. `POST` takes `{ username, password, email?, role? }`; deleting an account cascades
to its sessions. Replaces the old unauthenticated `/api/v1/register`.

**`GET /api/v1/auth/settings`** → `{ trust_loopback, caller_is_loopback, caller_kind,
api_key_protection }`. **`POST /api/v1/auth/settings`** `{ trust_loopback }` — loopback-only: it
decides who needs a credential at all, so it is not reachable with a token someone might hold
remotely.

### API Key

An **additional** credential for scripts — not a replacement for sign-in, and not required on
every request:

```
X-API-Key: your-secret-key
```

Enable it in *Utilities → Security* (`settings.api_key_enabled`); the value is stored in the
encrypted vault and may be generated or replaced there. `API_KEY` in the environment seeds it.
A wrong key answers `401 invalid_api_key`.

## System Endpoints

### Health Check
```http
GET /health
```

**Response:**
```json
{
  "status": "ok",
  "service": "prism-backend-rust",
  "version": "0.1.0",
  "database": "sqlite:prism.db"
}
```

### Photo Statistics
```http
GET /api/v1/photos/stats
```

**Response:**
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

## Shared Capability Registry

Provides clients with a single machine-readable contract describing available features, installed neural models, RAM residency, and hardware compute backends. Distinguishes three states: `installed`, `enabled`, and `resident_in_ram`.

### Get Capabilities & Hardware
```http
GET /api/v1/capabilities
```

**Response:**
```json
{
  "capabilities": {
    "core_media": {
      "name": "Core Media & Library",
      "category": "core",
      "state": "ready",
      "installed": true,
      "enabled": true,
      "resident_in_ram": true,
      "model_id": null,
      "download_size_bytes": 0,
      "description": "Local library management, EXIF parsing, albums, timeline, and trash lifecycle"
    },
    "semantic_search": {
      "name": "Semantic Natural Language Search",
      "category": "ai",
      "state": "ready",
      "installed": true,
      "enabled": true,
      "resident_in_ram": true,
      "model_id": "siglip2",
      "download_size_bytes": 970900000,
      "description": "Natural language photo search via SigLIP2 image and text embeddings"
    },
    "magic_eraser": {
      "name": "Magic Eraser (Object Removal)",
      "category": "ai",
      "state": "model_not_installed",
      "installed": false,
      "enabled": true,
      "resident_in_ram": false,
      "model_id": "mobile_sam",
      "download_size_bytes": 45000000,
      "description": "Zero-shot segmentation and contextual texture inpainting via MobileSAM and LaMa"
    }
  },
  "hardware": {
    "gpu_name": "NVIDIA GeForce RTX 4070",
    "vram_mb": 12288,
    "ram_mb": 32768,
    "cpu_model": "AMD Ryzen 9 7900X",
    "cpu_threads": 24,
    "backend": "cuda",
    "supports_heavyweight_generative": true
  },
  "server_mode": "local_bundled",
  "ram_resident_models": ["siglip2"]
}
```

### Unload Capability Session
Frees RAM/VRAM by explicitly dropping loaded ONNX inference sessions from memory.
```http
POST /api/v1/capabilities/:feature/unload
```

### Unload All Models
```http
POST /api/v1/capabilities/unload-all
```

### Toggle Feature Flag
```http
POST /api/v1/capabilities/:feature/toggle
```
**Request:**
```json
{
  "enabled": false
}
```

## System Endpoints (continued)

### Hardware Profile
```http
GET /api/v1/system/hardware
```
Detected CPU/GPU/RAM/VRAM and the active compute backend.

### Update Check
```http
GET /api/v1/system/update-check
```
Explicit, user-triggered check against the GitHub Releases API for a newer tagged Prism release
than the one currently running. Never called automatically — only when a user clicks "Check for
Updates" in Utilities → Diagnostics or runs `prism update` in the CLI. Cached in memory for 6
hours to stay well under GitHub's unauthenticated rate limit. Returns `{checked, current_version,
latest_version, update_available, release_url, published_at, release_notes}` on success, or
`{checked: false, current_version, error}` if the check itself failed (e.g. offline).

### Sample Images
```http
GET /api/v1/sample-images/:filename
```
Serves a bundled sample image (public, no credential needed).

## Durable Background Jobs

Unified queue tracking all long-running tasks: neural model downloads, photo sequential analysis, thumbnail backfills, and video exports.

### List Background Jobs
```http
GET /api/v1/jobs?status=processing&limit=50&offset=0
```

**Response:**
```json
{
  "jobs": [
    {
      "id": 42,
      "photo_id": 12,
      "photo_filename": "IMG_0042.jpg",
      "job_type": "sequential_analysis",
      "title": "Analyze Photo (IMG_0042.jpg)",
      "status": "processing",
      "current_stage": "face_detection",
      "stage_progress": "Detected 2 faces",
      "progress_pct": 65.0,
      "total_items": 1,
      "processed_items": 0,
      "attempt_count": 1,
      "last_error": null,
      "created_at": "2026-09-11T12:00:00",
      "updated_at": "2026-09-11T12:00:05"
    }
  ],
  "counts": {
    "pending": 0,
    "processing": 1,
    "completed": 120,
    "failed": 2,
    "cancelled": 1
  },
  "is_worker_paused": false,
  "is_worker_processing": true
}
```

### Cancel Job
```http
POST /api/v1/jobs/:id/cancel
```

### Retry Job
```http
POST /api/v1/jobs/:id/retry
```

### Prune Finished Jobs
```http
DELETE /api/v1/jobs/prune
```

### Pause Worker Queue
```http
POST /api/v1/jobs/pause
```

### Resume Worker Queue
```http
POST /api/v1/jobs/resume
```

### Pause Stage
```http
POST /api/v1/jobs/pause-stage
Content-Type: application/json

{ "stage": "face_detection" }
```

### Resume Stage
```http
POST /api/v1/jobs/resume-stage
Content-Type: application/json

{ "stage": "face_detection" }
```

### Prioritize Album
```http
POST /api/v1/jobs/prioritize-album/:album_id
```

## Photo Endpoints

### List Photos
```http
GET /api/v1/photos?limit=25&offset=0
```

**Query Parameters:**
| Parameter | Default | Description |
|-----------|---------|-------------|
| `limit` | 25 | Number of photos to return |
| `offset` | 0 | Pagination offset |

**Response:**
```json
[
  {
    "id": 1,
    "uuid": "a1b2c3d4-e5f6-7890-abcd-ef123456",
    "filename": "IMG_001.jpg",
    "url": "/api/v1/photos/1/thumbnail",
    "path": "/uploads/IMG_001.jpg",
    "width": 4032,
    "height": 3024,
    "date_taken": "2024-01-15T18:30:00Z",
    "is_favorite": false,
    "is_locked": false,
    "is_trash": false,
    "file_type": "image",
    "city": "Paris",
    "state": "Île-de-France",
    "country": "France"
  }
]
```

### Get Single Photo
```http
GET /api/v1/photos/:id
```

### Get Photo Metadata
```http
GET /api/v1/photos/:id/metadata
```

### Serve Photo File
```http
GET /api/v1/photos/:id/file
```

### Serve Thumbnail
```http
GET /api/v1/photos/:id/thumbnail
```

### Serve Animated Photo/Video
```http
GET /api/v1/photos/:id/animated
```
Returns the animated rendition (Live Photo motion / animated image) for a photo.

### Serve Motion Clip
```http
GET /api/v1/photos/:id/motion
```
Returns the extracted motion video paired with a Live Photo.

### Serve Face Crop
```http
GET /api/v1/photos/:id/face-crop
```
Crops one face out of a photo; takes the face query parameters.

### Get Photo Faces
```http
GET /api/v1/photos/:id/faces
```

### Upload Photo
```http
POST /api/v1/photos/upload
Content-Type: multipart/form-data
```

**Body:**
- `file` — Photo file to upload

### Upload Blob
```http
POST /api/v1/photos/upload-blob
Content-Type: application/octet-stream
```

### Import From URL
```http
POST /api/v1/photos/import-url
Content-Type: application/json
```
Downloads a remote file and imports it into the library.

### Expand Directory
```http
POST /api/v1/photos/expand-directory
Content-Type: application/json
```

**Body:**
```json
{
  "path": "/home/user/Photos",
  "recursive": true
}
```

### Toggle Favorite
```http
POST /api/v1/photos/:id/favorite
```

### Toggle Trash
```http
POST /api/v1/photos/:id/trash
```

### Restore Photo
```http
POST /api/v1/photos/:id/restore
```

### Purge Photo
```http
DELETE /api/v1/photos/:uuid/purge
```
Permanently removes ALL app-side data for a photo (rows, faces, album links, jobs, thumbnails, proxies, masks, vault artifacts). Lookup is by UUID only; the original media file is not deleted.

### Rename Photo
```http
PUT /api/v1/photos/:id/rename
Content-Type: application/json

{ "filename_stem": "new-name" }
```
Renames the file on disk (extension preserved) and in the `photos` table.

### Update Photo Metadata
```http
PUT /api/v1/photos/:id/metadata
Content-Type: application/json
```

### Update Location
```http
PUT /api/v1/photos/:id/location
Content-Type: application/json
```

**Body:**
```json
{
  "latitude": 48.8566,
  "longitude": 2.3522,
  "city": "Paris",
  "country": "France"
}
```

### Update Adjustments
```http
PUT /api/v1/photos/:id/adjustments
Content-Type: application/json
```

**Body:**
```json
{
  "brightness": 10,
  "contrast": 5,
  "saturation": 20
}
```

### Tag Photo Face
```http
POST /api/v1/photos/:id/tag-face
Content-Type: application/json
```

**Body:**
```json
{
  "person_id": 1,
  "face_id": 123
}
```

### Bulk Update Adjustments
```http
POST /api/v1/photos/bulk-adjustments
Content-Type: application/json
```

**Body:**
```json
{
  "photo_ids": [1, 2, 3],
  "adjustments": {
    "brightness": 10
  }
}
```

## AI Photo Endpoints

### Extract OCR & Bounding Boxes
```http
POST /api/v1/photos/:id/ocr-bboxes
```

### Process Inpainting
```http
POST /api/v1/photos/inpaint/process
Content-Type: application/json
```

**Body:**
```json
{
  "photo_id": 1,
  "mask": "base64-encoded-mask"
}
```

### Process Magic Eraser
```http
POST /api/v1/photos/magic-eraser/process
Content-Type: application/json
```
Same handler and payload as inpainting.

### Process Depth Map
```http
POST /api/v1/photos/depth/process
Content-Type: application/json
```

### Upscale Photo
```http
POST /api/v1/photos/enhance/upscale
Content-Type: application/json
```

### Face Restore
```http
POST /api/v1/photos/enhance/face-restore
Content-Type: application/json
```

### Denoise Photo
```http
POST /api/v1/photos/denoise
Content-Type: application/json
```

### Caption Photo
```http
POST /api/v1/photos/caption
Content-Type: application/json
```

### Detect Objects
```http
POST /api/v1/photos/detect
Content-Type: application/json
```

### SAM Select
```http
POST /api/v1/photos/sam/select
Content-Type: application/json
```

### List Directory
```http
POST /api/v1/photos/directory
Content-Type: application/json
```

### Get AI Summary
```http
GET /api/v1/photos/:id/summary
```

### Generate AI Summary
```http
POST /api/v1/photos/:id/summary/generate
```

### XMP Operations
```http
POST /api/v1/photos/:id/xmp
Content-Type: application/json
```

### Toggle Lock
```http
POST /api/v1/photos/:id/lock
```

### Unload Inpaint / Magic Eraser Sessions
```http
POST /api/v1/photos/inpaint/unload
POST /api/v1/photos/magic-eraser/unload
```
Drops the loaded editor ONNX sessions and frees their RAM/VRAM.

### Unlock Photo
```http
POST /api/v1/photos/:id/unlock
```

### Get Semantic Masks
```http
GET /api/v1/photos/semantic-masks/:photo_id
```

### Get Background Mask
```http
GET /api/v1/photos/background-mask/:photo_id
```

### Get Portrait Masks
```http
GET /api/v1/photos/portrait-masks/:photo_id
```

### Auto-Enhance
```http
POST /api/v1/photos/auto-enhance/:photo_id
```

### XMP Export
```http
POST /api/v1/photos/xmp/export
Content-Type: application/json
```

### XMP Import
```http
POST /api/v1/photos/xmp/import
Content-Type: application/json
```

### XMP Upload Import
```http
POST /api/v1/photos/xmp/upload-import
Content-Type: application/json
```

### XMP Check
```http
GET /api/v1/photos/xmp/check/:photo_id
```

### Export Photos
```http
POST /api/v1/photos/export
Content-Type: application/json
```

**Body:**
```json
{
  "album_id": 1,
  "output_dir": "/home/user/Export"
}
```

## Album Endpoints

### List Albums
```http
GET /api/v1/albums
```

### Create Album
```http
POST /api/v1/albums
Content-Type: application/json
```

**Body:**
```json
{
  "name": "Vacation 2024",
  "type": "custom"
}
```

### Delete Album
```http
DELETE /api/v1/albums/:id
```

### Get Album Photos
```http
GET /api/v1/albums/:id/photos
```

### Rename Album
```http
POST /api/v1/albums/:id/rename
Content-Type: application/json
```

**Body:**
```json
{
  "name": "New Album Name"
}
```

### Add Photos to Album
```http
POST /api/v1/albums/:id/add-photos
Content-Type: application/json
```

**Body:**
```json
{
  "photo_ids": [1, 2, 3]
}
```

### Remove Photos from Album
```http
POST /api/v1/albums/:id/remove-photos
Content-Type: application/json
```

### Set Album Cover
```http
POST /api/v1/albums/:id/set-cover
Content-Type: application/json
```

**Body:**
```json
{
  "photo_id": 1
}
```

### List Smart Albums
```http
GET /api/v1/albums/smart
```

Also returns automatic trips & events (newest first) with `"category": "event"`,
`smart_type` `event-<id>`, `event_type` (`trip` | `day`), `start_date` and `end_date`.
Locked-folder and trashed photos are never counted.

### Get Smart Album Photos
```http
GET /api/v1/albums/smart/:smart_type/photos
```
`smart_type` is a system key (`favorites`, `videos`, `recent`, `pets`, `food`, `selfies`,
`nature`, `panoramas`, `screenshots`, `documents`, `places`) or `event-<id>`. Event photos are
in the order they were taken.

### Refresh Auto Albums
```http
POST /api/v1/albums/smart/refresh
```
Rebuilds trips & events and sorts new photos into content albums now. This also runs in the
background 90 s after start-up and every 30 minutes.

### Get Smart Album Photos By ID
```http
GET /api/v1/albums/smart/photos?album_id=1&limit=50
```
Returns photos for an album id passed as a query parameter (`album_id`, optional `limit`).

### Reclassify All Photos
```http
POST /api/v1/albums/smart/reclassify
```
Re-runs content classification over every non-trashed photo that has no `auto_tags` yet.

### Memory Highlights
```http
GET /api/v1/albums/memories/highlights
```
Returns up to 20 recent non-trashed photos as a highlight reel.

## Memories Endpoints

### Today's Memory
```http
GET /api/v1/memories/today?date=YYYY-MM-DD
```
One memory for the user's local `date` (defaults to the server's date), or `{"memory": null}`.
Picked in this order: photos from this day in an earlier year (`on_this_day`, at least 3),
a trip or event that started within 3 days of this date in an earlier year
(`trip_anniversary`), then an event at least 60 days old chosen by the date (`rediscover`).
Trashed and locked photos never appear; up to 60 photos are returned, `photo_count` is the total.

### Hide a Memory
```http
POST /api/v1/memories/hide
Content-Type: application/json

{ "key": "otd-2024-11-01" }
```
That memory is never shown again (stored in `memory_hidden`).

### Hidden Memories
```http
GET /api/v1/memories/hidden
POST /api/v1/memories/restore
```
`GET` returns `{"count": n}`; `POST` clears `memory_hidden` and returns `{"restored": n}`.

## People Endpoints

### List People
```http
GET /api/v1/people
```

### Get Person Photos
```http
GET /api/v1/people/:id/photos
```

### Delete Person
```http
DELETE /api/v1/people/:id
```

### Trigger Clustering
```http
POST /api/v1/people/cluster
```
Queues unscanned photos for face detection, then re-clusters faces into people.

### Rescan All Faces
```http
POST /api/v1/people/rescan-all
```
Re-runs face detection for every non-trashed, unlocked photo.

### Merge People
```http
POST /api/v1/people/merge
Content-Type: application/json

{ "source_ids": [2, 3], "target_id": 1 }
```

### List Pending Faces
```http
GET /api/v1/people/pending-faces
```
Unassigned faces across the whole library.

### People Settings
```http
GET /api/v1/people/settings
PUT /api/v1/people/settings
Content-Type: application/json
```
Reads or updates clustering parameters (e.g. `match_threshold`).

### Rename Person
```http
PUT /api/v1/people/:id/name
POST /api/v1/people/:id/name
Content-Type: application/json
```
Both methods hit the same handler.

**Body:**
```json
{
  "name": "Alice"
}
```

### Get Pending Faces
```http
GET /api/v1/people/:id/pending-faces
```

### Submit Face Feedback
```http
POST /api/v1/people/pending-faces/:pending_id/feedback
Content-Type: application/json
```

### Scan Photo Faces
```http
POST /api/v1/people/scan/:photo_id
```

## Explore Endpoints

### Explore Photos
```http
GET /api/v1/explore
```

### Explore Insights
```http
GET /api/v1/explore/insights
```

### Explore Themes
```http
GET /api/v1/explore/themes
```

### On This Day
```http
GET /api/v1/explore/on-this-day
```

### Rediscover Prompts
```http
GET /api/v1/explore/rediscover-prompts
```

### Timeline
```http
GET /api/v1/explore/timeline
```

### Seasons
```http
GET /api/v1/explore/seasons
```

### Activity
```http
GET /api/v1/explore/activity
```

### Capture Activity
```http
GET /api/v1/explore/capture-activity?days=30
```
Activity histogram of when photos were captured (`days` clamps to 0–3650; 0 = all time).

## NLE (Video Editor) Endpoints

### List Projects
```http
GET /api/v1/nle/projects
```

### Create Project
```http
POST /api/v1/nle/projects
Content-Type: application/json
```

### Get Project
```http
GET /api/v1/nle/projects/:id
```

### Update Project
```http
PUT /api/v1/nle/projects/:id
Content-Type: application/json
```

### Delete Project
```http
DELETE /api/v1/nle/projects/:id
```

### Relink Project Media
```http
POST /api/v1/nle/projects/:id/relink
Content-Type: application/json
```
Re-points a project's clips at new media paths.

### Package Project
```http
POST /api/v1/nle/projects/:id/package
```
Bundles the project and the media it references into a transferable package directory.

### Analyze Video Clip
```http
POST /api/v1/nle/clips/analyze
Content-Type: application/json
```

**Body:**
```json
{
  "photo_id": 1,
  "source_path": "/path/to/video.mp4"
}
```

### Generate Proxy
```http
POST /api/v1/nle/clips/proxy
Content-Type: application/json
```

### Get Proxy Status
```http
GET /api/v1/nle/clips/proxy/:job_id
```

### Probe Video
```http
POST /api/v1/nle/clips/probe
Content-Type: application/json

{ "source_path": "/path/to/video.mp4" }
```

### Key Clip (Background Removal)
```http
POST /api/v1/nle/clips/key
Content-Type: application/json
```
Starts a CorridorKey job and returns its job id.

### Cancel Key Job
```http
DELETE /api/v1/nle/clips/key/:job_id
```

### Keyer Runtime Status
```http
GET /api/v1/nle/keyer/runtime
```

### Install Keyer Runtime
```http
POST /api/v1/nle/keyer/install
```
Starts (or short-circuits) a runtime engine install; returns the install job.

### Keyer Job
```http
GET /api/v1/nle/keyer/jobs/:job_id
```

### Thumbnail Strip
```http
POST /api/v1/nle/clips/thumbnail-strip
Content-Type: application/json
```

### Timeline Thumbnail Strip
```http
POST /api/v1/nle/timeline/thumbnail-strip
Content-Type: application/json
```
Same handler as the clip thumbnail strip.

### Timeline Thumbnails
```http
POST /api/v1/nle/clips/timeline-thumbnails
Content-Type: application/json
```

### Get Waveform
```http
POST /api/v1/nle/clips/waveform
Content-Type: application/json
```

### Render Preview
```http
POST /api/v1/nle/preview/render
Content-Type: application/json
```

### Preview Frame
```http
POST /api/v1/nle/preview/frame
Content-Type: application/json
```

### Preview Segment
```http
POST /api/v1/nle/preview/segment
Content-Type: application/json
```
Renders a time-ranged segment of a video for preview playback.

### Export Project
```http
POST /api/v1/nle/export
Content-Type: application/json
```

### Get Export Status
```http
GET /api/v1/nle/export/:job_id
```

### Cancel Export
```http
DELETE /api/v1/nle/export/:job_id
```

### Download Export
```http
GET /api/v1/nle/export/:job_id/download
```

### Stream Video
```http
GET /api/v1/nle/stream?path=/path/to/video.mp4
```
Range-aware media streaming. Also served at `GET /transcode` and `GET /hls/playlist`.

### Stream Transcode
```http
GET /api/v1/nle/stream-transcode?path=/path/to/video.mp4
```
Streams through an on-the-fly transcode pipeline.

## Privacy Endpoints

### Get Privacy Status
```http
GET /api/v1/privacy/status
```

### Get Privacy Feature Detail
```http
GET /api/v1/privacy/feature/:feature_id
```

## Settings Endpoints

### Get Settings
```http
GET /api/v1/settings
```

### Get General Settings
```http
GET /api/v1/settings/general
```

### Save General Settings
```http
POST /api/v1/settings/general
Content-Type: application/json
```

### Get Map Style
```http
GET /api/v1/settings/map-style
```

### Save Map Style
```http
POST /api/v1/settings/map-style
Content-Type: application/json
```

### SSE Events
```http
GET /api/v1/settings/events
```

### Get Advanced Settings
```http
GET /api/v1/settings/advanced
```

Returns `{ config, secrets, vault_initialized, backend, port }`. `config` holds the DB-backed
non-secret settings: storage directories, `gpu_mode`, updater options, thumbnail settings, and the
runtime knobs `relay_url`, `relay_device`, `worker_concurrency` (1–64), `allowed_origins`,
`whisper_model`, `embedding_model` (`embeddinggemma2` | `siglip2`), `semantic_max_distance`
(0–2), and `packs_dir`. `secrets` contains only masks and flags: `api_key_masked`,
`relay_token_masked`, `relay_token_set`, `relay_secret_masked`, `relay_secret_set`.

### Save Advanced Settings
```http
POST /api/v1/settings/advanced
Content-Type: application/json
```

Body: `{ "config": { ... }, "api_key"?: "…", "relay_token"?: "…", "relay_secret"?: "…" }`. Empty secret strings
clear the stored secret; omitted secrets are kept. Secrets are encrypted at rest
(AES-256-GCM). Invalid values return `400` with a message: `worker_concurrency` outside 1–64,
`semantic_max_distance` outside 0–2, `relay_url` without an `http(s)://` or `ws(s)://` scheme,
an `allowed_origins` entry without `http(s)://`, or an unknown `embedding_model`. Storage,
network and compute changes apply after restart.

### Test Relay Connection
```http
POST /api/v1/settings/relay/test
```

Probes `{relay_url}/health` (5 s timeout) and returns
`{ ok, reachable, token_set, secret_set, message }` (plus `status` and `device` on success).
`400` when no relay URL is configured. The tunnel starts only when both `relay_token` and
`relay_secret` are set.

### Trigger Face Sync
```http
POST /api/v1/settings/trigger-face-sync
```
Kicks off a face-detection sync in the background.

### Get Onboarding Settings
```http
GET /api/v1/settings/onboarding
```

Returns `{ completed, storage_mode, ai_profile, preset, thumb_quality }`. Browsers use
`completed` to skip the first-run wizard on a new device.

### Save Onboarding Settings
```http
POST /api/v1/settings/onboarding
Content-Type: application/json
```

Body: `{ storage_mode?, ai_profile?, preset?, thumb_quality?, completed? }`. Setting
`completed: true` records completion server-side.

### Get Folders Settings
```http
GET /api/v1/settings/folders
```

### Save Folders Settings
```http
POST /api/v1/settings/folders
Content-Type: application/json
```

### Reset Library
```http
POST /api/v1/settings/reset-library
```

### Clear Cache
```http
POST /api/v1/settings/clear-cache
```

### Vacuum Database
```http
POST /api/v1/settings/vacuum
```

### Purge Folder
Removes all library records for photos under a folder. Scope is an exact path-prefix on the absolute photo path (`/a/b` purges `/a/b/**` but never sibling `/a/bc`); `~` is expanded. For each matched photo it removes relational data (`photo_albums`, `photo_people`, `faces`, `background_jobs`), clears dangling `cover_photo_id` references, deletes derived files (thumbnails, segmentation masks), and removes vault artifacts (`<path>.prism_enc`) for locked photos. Original media files are never touched.
```http
POST /api/v1/settings/purge-folder
Content-Type: application/json

{ "folder_path": "~/Pictures/OldTrip" }
```

**Response**
```json
{
  "status": "success",          // or "partial" when some photos failed
  "folder": "/home/user/Pictures/OldTrip",
  "deleted_count": 42,
  "failed_count": 0             // present only on "partial"
}
```

### Watch Folders (Automatic Indexing)
Watched folders are indexed automatically by the background watcher service:
- **Startup scan** — media under `watched_folders` is imported in place shortly after boot.
- **Periodic rescan** — every 60s, new files are picked up.
- **Live FS events** — newly created files are imported near-real-time (debounced ~2s) via OS file notifications.

Behavior:
- Imports are in place (no copying), deduped by absolute path.
- `excluded_folders` paths (and subfolders) are never imported.
- The **Automatic System File Watcher** toggle (`sync_enabled`) pauses both scanning and live events.
- Hidden entries, `*.prism_enc` / `*.prism_backup*` artifacts are skipped.

Settings endpoints (already existing):
```http
GET  /api/v1/settings/folders
POST /api/v1/settings/folders      # { watched_folders: [...], excluded_folders: [...] }
GET  /api/v1/settings/sync
POST /api/v1/settings/sync         # { is_enabled: true|false }
```

#### Watcher Status & Manual Rescan
```http
GET  /api/v1/settings/watcher-status
POST /api/v1/settings/watcher/rescan
```

`GET /watcher-status` returns a live snapshot for the settings UI:
```json
{
  "is_scanning": false,
  "auto_enabled": true,
  "total_imported": 128,
  "last_scan_imported": 4,
  "last_scan_skipped": 0,
  "last_scan_failed": 0,
  "last_scan_manual": true,
  "last_scan_started_ms": 1734000000000,
  "last_scan_finished_ms": 1734000001500
}
```

`POST /watcher/rescan` queues an immediate manual rescan of all watched
folders (bypasses the `sync_enabled` toggle since the user asked explicitly;
coalesces with any in-progress scan) and returns immediately:
```json
{ "status": "success", "message": "Rescan queued. Watched folders will be scanned now." }
```

### Locked Folder Endpoints
```http
GET /api/v1/settings/locked-folder/status
POST /api/v1/settings/locked-folder/setup
POST /api/v1/settings/locked-folder/verify
POST /api/v1/settings/locked-folder/lock-session
```

### Sync Settings
```http
GET /api/v1/settings/sync
POST /api/v1/settings/sync
Content-Type: application/json
```

### Telemetry Settings
```http
GET /api/v1/settings/telemetry
POST /api/v1/settings/telemetry
Content-Type: application/json
```

### Security Settings
```http
GET /api/v1/settings/security
POST /api/v1/settings/security
Content-Type: application/json
```
Reads or updates API-key protection settings. The key itself lives in the encrypted vault.

### Generate API Key
```http
POST /api/v1/settings/security/generate
```

### Reveal API Key
```http
GET /api/v1/settings/security/reveal
```
Returns the current API key from the vault.

### Embedding Engine
```http
GET /api/v1/settings/embedding
```
Reports the active embedding engine plus embedded/queued counts.

### Reindex Embeddings
```http
POST /api/v1/settings/embedding/reindex
Content-Type: application/json
```
Re-embeds the library with the active engine.

### Webhooks
```http
GET  /api/v1/settings/webhooks
POST /api/v1/settings/webhooks
DELETE /api/v1/settings/webhooks/:id
POST /api/v1/settings/webhooks/test
```
`POST /test` dispatches a `test.ping` event to every registered webhook.

## Maps Endpoints

### Map Tile
```http
GET /api/v1/maps/tiles/:provider/:z/:x/:y
```
Serves a cached tile (`z` ≤ 19) for the given provider, fetching and caching it on first request.

### Cache Stats
```http
GET /api/v1/maps/cache/stats
```

### Cache Progress
```http
GET /api/v1/maps/cache/progress
```

### Clear Cache
```http
POST /api/v1/maps/cache/clear
```

### Cache Photos
```http
POST /api/v1/maps/cache/photos
Content-Type: application/json
```
Pre-downloads tiles covering the geotagged photos.

### Cache Area
```http
POST /api/v1/maps/cache/area
Content-Type: application/json
```
Pre-downloads tiles for a bounding box / area.

## QuickLook Endpoints

### Info
```http
GET /api/v1/quicklook/info?path=/path/to/file.jpg
```
Metadata about a local file for the macOS QuickLook extension.

### Stream
```http
GET /api/v1/quicklook/stream?path=/path/to/file.jpg
```
Streams the file contents (range-aware) for QuickLook previews.

### Open In Prism
```http
POST /api/v1/quicklook/open-in-prism
Content-Type: application/json

{ "path": "/path/to/file.jpg" }
```

## Telegram Backup Endpoints

```http
GET  /api/v1/backups/telegram          # current backup settings (secrets redacted)
PUT  /api/v1/backups/telegram          # { enabled, bot_token?, chat_id?, ... } partial patch, token stored in the vault
POST /api/v1/backups/telegram/test     # verifies token/chat without sending anything
POST /api/v1/backups/telegram/run      # runs a backup now (requires enabled config)
POST /api/v1/backups/telegram/retry    # retries failed uploads and wakes the runner
GET  /api/v1/backups/telegram/status   # last run / queue status
```

## S3 / WebDAV Backup and Restore Endpoints

`<destination>` is `s3` or `webdav`. Secrets are written to the encrypted vault
and never returned by `GET`.

```http
GET  /api/v1/backups/:destination            # settings with secrets redacted + queue status
PUT  /api/v1/backups/:destination            # partial config patch
POST /api/v1/backups/:destination/test       # write / read / delete marker check
POST /api/v1/backups/:destination/run        # enqueue missing parts, requires enabled config
POST /api/v1/backups/:destination/retry      # retry failed parts and wake the runner
GET  /api/v1/backups/:destination/restore/plan      # files grouped by content_sha256
POST /api/v1/backups/:destination/restore           # start a background restore job
GET  /api/v1/backups/:destination/restore/:job_id   # poll job progress
POST /api/v1/backups/:destination/restore/:job_id/cancel # ask a running job to stop
```

`GET .../restore/plan` returns:

```json
{
  "destination": "s3",
  "files": 3,
  "already_present": 1,
  "items": [
    {
      "content_sha256": "<sha256>",
      "file_name": "IMG_0001.jpg",
      "mime_type": "image/jpeg",
      "file_size": 245760,
      "part_total": 1,
      "parts_uploaded": 1,
      "already_present": false
    }
  ]
}
```

`POST .../restore` accepts an optional `{ "content_sha256": "<sha256>" }` body
to restore one file; an empty body restores every complete, missing file. It
returns `{ "job_id": 1, "status": "running" }`. Poll `GET .../restore/:job_id`
until `status` is `completed`, `failed` or `cancelled`:

```json
{
  "id": 1,
  "destination": "s3",
  "status": "completed",
  "total": 2,
  "done": 2,
  "skipped": 1,
  "failed": 0,
  "bytes_restored": 491520,
  "current_file": null,
  "last_error": null,
  "cancel_requested": false
}
```

The restore reassembles parts by `part_index`, verifies the SHA-256 and size
before importing, and skips files whose `photos.content_sha256` is already in
the library. Files with incomplete parts are excluded from the job.

## Models Endpoints

```http
GET    /api/v1/models              # { models: [...] } known neural models
GET    /api/v1/models/progress     # { progress: [...] } download progress for all models
POST   /api/v1/models/download/:id # starts a download
POST   /api/v1/models/cancel/:id   # cancels an in-flight download
DELETE /api/v1/models/:id          # deletes the installed model files
```

## Model Packs Endpoints

```http
GET  /api/v1/packs                    # { packs: [...] } bundled model packs
POST /api/v1/packs/refresh            # re-scans packs and refreshes the model registry
POST /api/v1/packs/verify/:id         # verifies a pack model file on disk
POST /api/v1/packs/acknowledge-license # { acknowledged: true, ... } records a license acceptance
```

## Utilities Endpoints

### Get Duplicates
```http
GET /api/v1/utilities/duplicates
```

### Get Blurry Photos
```http
GET /api/v1/utilities/blurry
```

### Get Document Photos
```http
GET /api/v1/utilities/documents
```

### Get Diagnostics
```http
GET /api/v1/utilities/diagnostics
```

### Get Logs
```http
GET /api/v1/utilities/logs
```

### Browser Locations
```http
GET /api/v1/utilities/browser-locations
```
Lists common places to browse for media (home, Pictures, mounted volumes) for the folder picker.

### Removable Devices
```http
GET /api/v1/utilities/removable-devices
```
Lists currently attached removable disks.

### List Directory Contents
```http
POST /api/v1/utilities/list-dir
Content-Type: application/json
```

### External Locations
```http
GET /api/v1/utilities/external-locations
POST /api/v1/utilities/external-locations
PATCH /api/v1/utilities/external-locations/:loc_id
DELETE /api/v1/utilities/external-locations/:loc_id
```

### Visual Duplicates
```http
GET /api/v1/utilities/visual-duplicates
```

### Backup Export
```http
POST /api/v1/utilities/backup/export
Content-Type: application/json
```

### Backup Restore
```http
POST /api/v1/utilities/backup/restore
Content-Type: application/json
```

### Batch Rename
```http
POST /api/v1/utilities/batch-rename
Content-Type: application/json
```

### Fused Search
```http
GET /api/v1/utilities/search/fused?q=sunset&limit=25
```

### Multimodal Search
```http
POST /api/v1/utilities/search/multimodal
Content-Type: application/json
```
Accepts a text query and/or reference image and searches by combined embedding.

### Purge Trash
```http
POST /api/v1/utilities/purge-trash
Content-Type: application/json
```

### Background Jobs
```http
GET /api/v1/utilities/background-jobs/status
POST /api/v1/utilities/background-jobs/start
POST /api/v1/utilities/background-jobs/stop
POST /api/v1/utilities/background-jobs/pause
POST /api/v1/utilities/background-jobs/resume
POST /api/v1/utilities/background-jobs/pause-stage
POST /api/v1/utilities/background-jobs/resume-stage
POST /api/v1/utilities/background-jobs/prioritize-album/:album_id
```
`pause-stage` / `resume-stage` take `{ "stage": "face_detection" }`; `prioritize-album` moves
that album's queued jobs to the front of the queue.

### Enqueue AI Captions
```http
POST /api/v1/utilities/ai-captions
Content-Type: application/json

{ "scope": "uncaptioned" }
```
Queues caption generation jobs (`scope` defaults to `uncaptioned`).

### Backup List
```http
GET /api/v1/utilities/backup/list
```
Lists rows from `library_backups` (filename, path, size, integrity, created_at).

### Google Takeout Import
```http
POST /api/v1/utilities/google-import
Content-Type: multipart/form-data
```
Imports a Google Takeout archive upload.

### Open In OS Explorer
```http
POST /api/v1/utilities/open-in-os-explorer
Content-Type: application/json

{ "path": "/home/user/Pictures" }
```
Reveals the file (or its folder) in the OS file manager.

### Export Metadata
```http
POST /api/v1/utilities/export-metadata
```
Streams a metadata export of the library as a file download.

### Video Transcode Settings
```http
GET    /api/v1/utilities/video-transcode-settings
PUT    /api/v1/utilities/video-transcode-settings
DELETE /api/v1/utilities/video-transcode-settings/cache
```
Reads/updates the proxy transcode settings (with detected encoder and cache stats); `DELETE`
clears the video proxy cache and returns the files/size freed.

### System State
```http
GET /api/v1/utilities/system-state
```

## Telemetry Endpoints

### Get Telemetry Summary
```http
GET /api/v1/telemetry/summary
```

### Get Telemetry Events
```http
GET /api/v1/telemetry/events
```

### Get Telemetry Timeseries
```http
GET /api/v1/telemetry/timeseries?window_minutes=15
```
Bucketed counters over a window (default 15 minutes, clamped to 5–60).

### Clear Telemetry Events
```http
DELETE /api/v1/telemetry/events
```

### Telemetry SSE Stream
```http
GET /api/v1/telemetry/stream
```

### Log Frontend Event
```http
POST /api/v1/telemetry/log
Content-Type: application/json
```

### Log Frontend Event Batch
```http
POST /api/v1/telemetry/log-batch
Content-Type: application/json
```

## LAN Sync Endpoints

### Discover Peers
```http
GET /api/v1/lan/discover
```

### List Paired Devices
```http
GET /api/v1/lan/peers
```

Returns `{ peers, local_peer_id }`. Each peer carries `peer_id`, `hostname`,
`device_type`, `status`, `host`, `port`, `last_sync_at` and
`last_sync_summary`.

### Pair With Peer
```http
POST /api/v1/lan/peers/:peer_id/pair
Content-Type: application/json
```

Body: `{ "pin"?: "…", "hostname"?: "Studio laptop", "device_type"?: "desktop",
"host"?: "192.168.1.42", "port"?: 8269 }`. The address is validated as a
private or loopback address and stored, so later syncs do not need it.

### Add Peer By Address
```http
POST /api/v1/lan/peers
Content-Type: application/json
```

Body: `{ "host": "192.168.1.42", "port"?: 8269, "hostname"?: "Studio laptop" }`.
The server probes the peer, learns its peer id and stores the address. The
pairing PIN stays on the server: the browser never handles it. Returns
`{ success, peer_id, hostname, host, port, status }`.

### Forget Peer
```http
DELETE /api/v1/lan/peers/:peer_id
```

### Handle Pair Request
```http
POST /api/v1/lan/pair/request
```

Two desktop/server peers on the same LAN sync media bidirectionally. Set the
same `lan_sync_pin` in `settings` on both machines and send it in
`x-prism-lan-pin` on `/api/v1/lan/*` requests (the PIN grants access to LAN
endpoints only). Target `peer_ip` values must be private or loopback addresses.
Files are deduplicated by `content_sha256` and downloaded/uploads are verified.

### Pairing PIN
```http
GET /api/v1/settings/lan-pin
POST /api/v1/settings/lan-pin
```

`GET` returns `{ pin_set, pin_masked }`. `POST` takes `{ "pin": "…" }`; an
empty string clears the PIN, and a PIN shorter than 6 characters is rejected.
The PIN grants access to `/api/v1/lan/*` only.

### Initiate Sync
```http
POST /api/v1/lan/peers/:peer_id/sync
Content-Type: application/json
```
Body: `{ "peer_ip": "192.168.1.42", "peer_port": 8269, "photo_ids"?: [1, 2] }`
(`photo_ids` limits the pull; omitted means all missing photos). When
`peer_ip` is omitted the address stored at pairing time is used. Returns
`{ success, peer_id, status, imported, pushed, skipped, errors }`.

### Sync Status
```http
GET /api/v1/lan/sync/status
```

### Import From Peer
```http
POST /api/v1/lan/peers/:peer_id/import
Content-Type: application/json
```
Body: `{ "peer_ip": "192.168.1.42", "peer_port": 8269, "photo_ids"?: [1, 2] }`.
Returns `{ success, peer_id, status, imported, skipped, errors }`.

### Get Manifest
```http
GET /api/v1/lan/manifest
```
Returns `{ photos: [{ id, uuid, hash, content_sha256, filename, mime_type,
date_taken, updated_at, is_favorite, file_size }], total_count }`.

### Get Photo Metadata From Peer
```http
GET /api/v1/lan/photos/:photo_id/metadata
```

### Get Photo File From Peer
```http
GET /api/v1/lan/photos/:photo_id/file
```

### Receive Photo From Peer
```http
POST /api/v1/lan/receive
Content-Type: multipart/form-data
```
Multipart fields: `file` and optional `content_sha256` (verified against the
received bytes). Duplicate content hashes are skipped.

## Stories Endpoints

Story recaps are generated by the local LLM from an event's photos (dates, places, people, tags,
captions, OCR). The web UI shows a "Generate story" button in the header of event albums; the
summary is stored on the event (`events.summary`) and returned on subsequent reads.

### Generate Story
```http
POST /api/v1/stories/generate
Content-Type: application/json
```

Request body: `{ "event_id": 7 }` or `{ "photo_ids": [1, 2, 3] }` (one is required; `title` is
optional).

**Response:**
```json
{
  "story": "Four days of trams and pastries with Maya and Tom.",
  "source": "event",
  "event_id": 7,
  "photo_count": 42
}
```

**Errors:** `400` when neither `event_id` nor `photo_ids` is supplied, or the event has no
visible photos; `503` when the local LLM model is not installed (`Story needs a local LLM model.
Download the Agent model in Settings → Models.`); `500` for any other LLM failure.

### Get Event Story
```http
GET /api/v1/stories/event/:event_id
```

Returns the stored story (`{ "story", "source": "event", "event_id" }`) or `404` when none has
been generated for that event.

## Vault (Encrypted Locked Folder) Endpoints

### Get Vault Status
```http
GET /api/v1/vault/status
```

**Response:**
```json
{
  "is_initialized": true,
  "is_unlocked": true,
  "escrow_enabled": false,
  "locked_photos_count": 3
}
```

### Setup Vault
```http
POST /api/v1/vault/setup
Content-Type: application/json
```

**Body:**
```json
{
  "password": "min-6-chars",
  "enable_os_escrow": false
}
```

**Response:** returns the armored recovery token, the downloadable Emergency
Recovery Kit document (`prism-vault-recovery.txt`), and the wrapped key records.

### Unlock Vault
```http
POST /api/v1/vault/unlock
```

### Recover Vault (Emergency Kit)
```http
POST /api/v1/vault/recover
```

Accepts the armored recovery token (or pasted kit contents), unwraps the master
key, and sets a new password.

### Unlock via OS Keyring Escrow
```http
POST /api/v1/vault/unlock-escrow
```

### Lock Vault Session
```http
POST /api/v1/vault/lock
```

> Locking individual photos via `POST /api/v1/photos/:id/lock` encrypts the
> original to `<path>.prism_enc` (AES-256-GCM) and shreds plaintext once the
> vault is initialized; `POST /api/v1/photos/:id/unlock` reverses it. Locked
> media is decrypted in memory when served — never written back to disk.

## Library Health Endpoints

### Get Health Status
```http
GET /api/v1/library/health/status
```

Returns storage breakdown, SQLite integrity (`PRAGMA integrity_check`), missing
originals, and last backup info from the `library_backups` table.

### Scan Missing Media
```http
POST /api/v1/library/health/scan-missing
```

Verifies every active photo path on disk, setting `missing_since`/
`last_verified` columns accordingly.

### Relink Folder
```http
POST /api/v1/library/health/relink
```

Batch-maps an old base path prefix to a new mount point.

### Verify Checksums
```http
POST /api/v1/library/health/verify-checksums
```

Recomputes file hashes to detect silent bit-rot.

## Video Subtitle Endpoints

Video rendering lives under the NLE service (`POST /api/v1/nle/export`,
`GET /api/v1/nle/export/:job_id`, `GET /api/v1/nle/export/:job_id/download`).
The legacy `/api/v1/video/export` stubs were removed.

### Generate Subtitles
```http
POST /api/v1/video/subtitles/generate
Content-Type: application/json
```

## Shares Endpoints

### Create Share
```http
POST /api/v1/shares
Content-Type: application/json
```

**Body:**
```json
{
  "resource_type": "photo",
  "resource_id": "1",
  "expires_in_secs": 86400,
  "max_downloads": null,
  "hide_exif": true,
  "hide_gps": true,
  "download_original": true,
  "password": "optional-passcode"
}
```

**Response:**
```json
{
  "share_token": "a1b2c3d4e5f67890abcdef1234567890",
  "share_url": "http://192.168.1.10:8269/share/a1b2c3d4e5f67890abcdef1234567890",
  "share": {
    "token": "a1b2c3d4e5f67890abcdef1234567890",
    "resource_type": "photo",
    "resource_id": "1",
    "expires_at": "2026-09-12T12:00:00Z",
    "password_hash": "...",
    "hide_exif": 1,
    "hide_gps": 1
  }
}
```

In per-user libraries the target must be in the caller's scope: sharing
another account's photo or an album containing one answers `404`
(`Photo not found` / `Album not found`).

### List Shares
```http
GET /api/v1/shares
```

Lists the share links the caller may manage, newest first. In shared mode,
for admins and for the loopback owner this is every link; in per-user
libraries a regular account sees only the links it created. Each entry is the
share row plus `share_url`, `resource_name` and `resource_thumbnail_url`
(`password_hash` is omitted).

```json
[
  {
    "id": 1,
    "share_token": "a1b2c3d4e5f67890abcdef1234567890",
    "resource_type": "photo",
    "resource_id": "1",
    "expires_at": null,
    "max_downloads": null,
    "download_count": 0,
    "hide_exif": false,
    "hide_gps": false,
    "download_original": true,
    "created_at": "2026-12-22T10:00:00Z",
    "created_by": 1,
    "share_url": "/api/v1/shares/a1b2c3d4e5f67890abcdef1234567890",
    "resource_name": "IMG_001.jpg",
    "resource_thumbnail_url": "/api/v1/photos/<uuid>/thumbnail"
  }
]
```

### Get Shared Resource
```http
GET /api/v1/shares/:token?password=optional-passcode
```

**Response:**
```json
{
  "share": { ... },
  "resource_type": "photo",
  "photo": {
    "id": 1,
    "filename": "IMG_001.jpg",
    "caption": "Sunset",
    "camera_make": null,
    "latitude": null
  },
  "album": null,
  "album_photos": null
}
```

### Revoke Share
```http
DELETE /api/v1/shares/:token
```

In per-user libraries a regular account can only revoke links it created;
anything else answers `404` (`Share token not found`).

**Response:**
```json
{
  "success": true
}
```

### Download Shared File
```http
GET /api/v1/shares/:token/download?password=optional-passcode&photo_id=optional-photo-id
```

Returns binary photo file with `Content-Disposition: attachment; filename="..."`.

## LAN & EasyShare Endpoints

Direct device-to-device media push and local network peer discovery powered by continuous UDP beacon broadcasting on port `8272`.

### Get Network Info
Returns the server's detected LAN IP address and HTTP port for constructing mobile/cross-device URLs.

```http
GET /api/v1/lan/network-info
```

**Response:**
```json
{
  "local_ip": "192.168.1.10",
  "port": 8269
}
```

### Discover Nearby Peers
Returns active Prism instances discovered via UDP beacon (port 8272) and mDNS
browsing (`_prism._tcp.local.`), deduplicated by peer id and `ip:port`.
The desktop also advertises itself over mDNS with TXT records `peer_id`,
`version`, `path=/api/v1` and `tls=0|1`; if multicast is unavailable the UDP
beacon remains active.

```http
GET /api/v1/lan/nearby
```

**Response:**
```json
{
  "peers": [
    {
      "peer_id": "c1f7b3a2-9a8b-4c5d-ae01-7b9c1d3e5f7a",
      "hostname": "MacBook-Pro",
      "device_type": "desktop",
      "ip": "192.168.1.42",
      "port": 8269,
      "last_seen": "2026-12-22T12:00:00Z"
    }
  ],
  "local_peer_id": "a1b2c3d4-...",
  "local_ip": "192.168.1.20",
  "port": 8269
}
```

### Push Photos to Peer (EasyShare)
Pushes selected media files directly to a discovered peer's `/api/v1/lan/receive` endpoint over the local network, with SHA-256 verification and deduplication. Requires a LAN address and the shared `lan_sync_pin` if one is configured.

```http
POST /api/v1/lan/push-to-peer
Content-Type: application/json
```

**Body:**
```json
{
  "peer_ip": "192.168.1.42",
  "peer_port": 8269,
  "photo_ids": [101, 102, 103]
}
```

**Response:**
```json
{
  "success": true,
  "transferred_count": 3,
  "total": 3,
  "errors": []
}
```


## Top-Level Routes

These sit outside `/api/v1` and are gated by prefix (see Authentication above):

```http
GET    /                      # service banner { name, version, status } (public; SPA shell when frontend/dist exists)
GET    /health                # health check (public)
GET    /local?path=...        # serves a local media file (optional thumbnail=true&size=...)
GET    /transcode?path=...    # same streaming handler as /nle/stream
GET    /hls/playlist?path=... # same streaming handler as /nle/stream
GET    /thumbnails/*          # static thumbnail files (gated prefix)
GET    /admin                 # admin dashboard HTML
GET    /admin/health          # admin JSON health summary (photos, users, albums)
GET    /swagger-ui            # Swagger UI (public)
GET    /api-docs/openapi.json # OpenAPI document (public)
```

## Error Responses

### 400 Bad Request
```json
{
  "error": "Invalid request parameters"
}
```

### 401 Unauthorized
```json
{
  "error": "Invalid or missing API key"
}
```

### 404 Not Found
```json
{
  "error": "Resource not found"
}
```

### 429 Too Many Requests
```json
{
  "error": "Rate limit exceeded"
}
```

### 500 Internal Server Error
```json
{
  "error": "Internal server error"
}
```

## Rate Limits

| Endpoint | Limit | Window |
|----------|-------|--------|
| `/api/v1/video/*` | 20 requests | 1 minute |
| `/api/v1/photos/inpaint/process` | 20 requests | 1 minute |
| Other endpoints | No limit | — |

## Content Types

| Content Type | Usage |
|--------------|-------|
| `application/json` | JSON request/response |
| `multipart/form-data` | File uploads |
| `application/octet-stream` | Binary data |
| `text/event-stream` | SSE streams |
| `image/*` | Image responses |
| `video/*` | Video responses |
