# Database Schema

Prism uses SQLite with WAL mode and FTS5 for full-text search. This document describes the database schema, tables, and relationships.

## Overview

- **Engine**: SQLite 3.x
- **Mode**: Write-Ahead Logging (WAL) for concurrent read/write
- **Search**: FTS5 with the `trigram` tokenizer for full-text search
- **Location**: `prism.db` in the backend's working directory (normally `backend_rust/prism.db` when started by the run scripts), overridable with `DATABASE_URL`
- **Schema version**: `PRAGMA user_version = 12` (`CURRENT_SCHEMA_VERSION` in `backend_rust/src/db.rs`)
- **Connection pragmas** (`backend_rust/src/db/backend.rs::sqlite_connect_options`, applied in `backend_rust/src/db.rs::init_db`): `journal_mode = WAL`, `synchronous = NORMAL`, `busy_timeout = 10s`, `cache_size = -131072` (128 MiB), `mmap_size = 268435456` (256 MiB), `temp_store = MEMORY`, pool of 10 connections
- **Write transactions**: use `backend_rust/src/db/backend.rs::Db::begin_write` (`BEGIN IMMEDIATE`), not `pool.begin()`. A deferred `BEGIN` that reads and then writes must upgrade its lock mid-transaction and fails immediately with `SQLITE_BUSY` if another writer committed in between; `BEGIN IMMEDIATE` takes the writer slot up front so concurrent writers (parallel worker jobs, API handlers) queue on the busy timeout instead.
- **Backend seam**: `AppState.db` is `backend_rust/src/db/backend.rs::Db`, a newtype over the SQLite pool that derefs to it and implements `sqlx::Executor` for `&Db`, so existing `sqlx::query(..).fetch_all(&state.db)` call sites are unchanged. `Stmt`/`Bind`/`Row` are the portable statement and row adapters, and `backend_rust/src/db/dialect.rs::Dialect` names every SQLite-specific SQL construct (the audit list for a future Postgres backend) so they can be translated in one place. SQLite remains the only supported backend.

## Tables

### photos
Main table storing photo and video metadata.

```sql
CREATE TABLE photos (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT UNIQUE,
    filename TEXT NOT NULL,
    path TEXT NOT NULL,
    url TEXT,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    aspect_ratio REAL NOT NULL,
    hash TEXT,
    phash TEXT,
    caption TEXT,
    city TEXT,
    state TEXT,
    country TEXT,
    latitude REAL,
    longitude REAL,
    location TEXT,
    date DATETIME,
    date_taken DATETIME,
    upload_date DATETIME,
    is_favorite BOOLEAN DEFAULT 0,
    is_locked BOOLEAN DEFAULT 0,
    is_trash BOOLEAN DEFAULT 0,
    mime_type TEXT DEFAULT 'image/jpeg',
    file_type TEXT DEFAULT 'image',  -- 'image' or 'video'
    device_id TEXT,
    is_external BOOLEAN DEFAULT 0,
    ai_summary TEXT,
    auto_tags TEXT,  -- JSON array
    embedding_blob BLOB,  -- packed f32 array (SigLIP2)
    ocr_text TEXT,
    adjustments_json TEXT,  -- non-destructive edit adjustments
    blur_score REAL,
    file_size INTEGER,
    content_type TEXT DEFAULT 'photo',  -- 'photo', 'screenshot', 'document'
    exif_make TEXT,
    exif_model TEXT,
    exif_focal_length REAL,
    exif_iso INTEGER,
    duration REAL,   -- video duration in seconds
    fps REAL,        -- video fps
    codec TEXT,      -- video codec
    audio_codec TEXT,-- audio codec
    rotation INTEGER DEFAULT 0,
    video_faces_scanned BOOLEAN DEFAULT 0,
    animated_url TEXT,
    event_id INTEGER
);
```

`create_tables` then adds further columns to existing databases with
`ALTER TABLE photos ADD COLUMN`: `ocr_bboxes`, `ocr_attempted_at`, `cull_status`
(`DEFAULT 'unflagged'`), `rating` (`DEFAULT 0`), `burst_group_id`, `missing_since`,
`last_verified`, `is_motion_photo`, `motion_video_path`, and `is_live_video`.

`embedding_blob` replaced the legacy JSON `embedding TEXT` column: migration 4
packs the old JSON payload into the blob and then drops `embedding`.

### albums
Album definitions.

```sql
CREATE TABLE albums (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT UNIQUE,
    name TEXT NOT NULL,
    type TEXT NOT NULL,  -- 'places', 'memories', 'people', 'custom', 'smart'
    is_smart BOOLEAN DEFAULT 0,
    smart_type TEXT,  -- 'screenshots', 'documents', 'places'
    cover_url TEXT,
    photo_count INTEGER DEFAULT 0,
    metadata_json TEXT
);
```

### photo_albums
Many-to-many relationship between photos and albums.

```sql
CREATE TABLE photo_albums (
    photo_id INTEGER NOT NULL,
    album_id INTEGER NOT NULL,
    PRIMARY KEY (photo_id, album_id)
);
```

### people
Identified people in photos.

```sql
CREATE TABLE people (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT UNIQUE,
    name TEXT NOT NULL,
    cover_face_thumbnail TEXT,
    face_embedding TEXT  -- JSON float array
);
```

### photo_people
Many-to-many relationship between photos and people.

```sql
CREATE TABLE photo_people (
    photo_id INTEGER NOT NULL,
    person_id INTEGER NOT NULL,
    confidence REAL DEFAULT 1.0,
    face_box_json TEXT,  -- JSON bounding box
    PRIMARY KEY (photo_id, person_id)
);
```

### faces
Detected face data.

```sql
CREATE TABLE faces (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    photo_id INTEGER NOT NULL,
    person_id INTEGER,
    confidence REAL DEFAULT 1.0,
    box_json TEXT,  -- JSON bounding box [x, y, w, h]
    embedding_json TEXT,  -- JSON embedding array (512-d)
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    rejected INTEGER NOT NULL DEFAULT 0,  -- false-positive tombstone
    FOREIGN KEY (photo_id) REFERENCES photos(id) ON DELETE CASCADE
);
```

`person_id` and `rejected` are added by `ALTER TABLE` migrations. A rejected
face keeps its row so the photo is not re-scanned, but clustering skips it.
```

### background_jobs
Background processing jobs.

```sql
CREATE TABLE background_jobs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    photo_id INTEGER,  -- nullable: jobs can be library-wide
    job_type TEXT NOT NULL DEFAULT 'sequential_analysis',
    title TEXT,
    status TEXT NOT NULL DEFAULT 'pending',  -- 'pending', 'processing', 'completed', 'failed'
    priority INTEGER DEFAULT 0,
    current_stage TEXT,
    stage_progress TEXT,     -- JSON progress data
    progress_pct REAL DEFAULT 0.0,
    total_items INTEGER DEFAULT 1,
    processed_items INTEGER DEFAULT 0,
    metadata_json TEXT,
    attempt_count INTEGER DEFAULT 0,
    last_error TEXT,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    next_attempt_at TEXT,  -- retry backoff; NULL means immediately runnable
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (photo_id) REFERENCES photos(id) ON DELETE CASCADE
);
```

### events
Event groupings. Rows with `is_auto = 1` are trips & events found automatically by
`services/auto_albums.rs` (members in `photos.event_id`); rebuilds keep their ids and never
touch `is_auto = 0` rows. `event_type` is `'trip'` (several days) or `'day'`.

```sql
CREATE TABLE events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    event_type TEXT DEFAULT 'trip',  -- 'trip' or 'day'
    start_date DATETIME,
    end_date DATETIME,
    location TEXT,
    cover_photo_id INTEGER,
    summary TEXT,
    is_auto BOOLEAN DEFAULT 0  -- schema v2
);
```

### photo_categories / photo_category_scan (schema v2)
Content albums (pets, food, selfies, nature, documents) scored from `photos.embedding_blob`
against short text prompts. A photo is in at most one category; `photo_category_scan` records
which embedding engine scored it, so each photo is scored once per engine.

```sql
CREATE TABLE photo_categories (
    photo_id INTEGER NOT NULL,
    category TEXT NOT NULL,
    score REAL,
    PRIMARY KEY (photo_id, category)
);
CREATE TABLE photo_category_scan (
    photo_id INTEGER PRIMARY KEY,
    engine TEXT NOT NULL,
    scanned_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
```

### memory_hidden (schema v3)
Daily memories the user chose never to see again (`otd-YYYY-MM-DD` or `event-<id>`).

```sql
CREATE TABLE memory_hidden (
    key TEXT PRIMARY KEY,
    hidden_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
```

### video_projects
Video editor project state.

```sql
CREATE TABLE video_projects (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT UNIQUE,
    name TEXT NOT NULL DEFAULT 'Untitled Edit',
    cover_photo_id INTEGER,
    width INTEGER DEFAULT 1920,
    height INTEGER DEFAULT 1080,
    fps INTEGER DEFAULT 30,
    status TEXT DEFAULT 'draft',
    project_json TEXT,  -- JSON blob containing full timeline state
    created_at DATETIME,
    updated_at DATETIME
);
```

### pending_faces
Detected faces waiting to be matched to a person. `match_score` is the best
candidate similarity; a worker resolves the row into `faces`/`photo_people`.

```sql
CREATE TABLE pending_faces (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    photo_id INTEGER NOT NULL,
    person_id INTEGER,
    face_embedding TEXT,  -- JSON float array
    match_score REAL,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
```

### external_locations
Locations outside the managed library (mounted drives, network shares) that the
importer can scan. `provider` is `'local_path'` for a plain filesystem mount.

```sql
CREATE TABLE external_locations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    provider TEXT NOT NULL DEFAULT 'local_path',
    mount_path TEXT,
    enabled BOOLEAN DEFAULT 1,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
```

### sync_peers
Devices paired for multi-device sync. `peer_id` is the primary key (no numeric id).

```sql
CREATE TABLE sync_peers (
    peer_id TEXT PRIMARY KEY,
    hostname TEXT,
    device_type TEXT,
    paired_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    status TEXT DEFAULT 'paired'
);
```

`host` and `port` are added by schema v11 and hold the peer's LAN address, so
a sync does not need the address typed in again. `last_sync_at` and
`last_sync_summary` record what the last sync moved.

### shares
Public share links for a photo, album or other resource. `share_token` is the
unguessable URL segment; `password_hash`, `expires_at` and `max_downloads` gate
access, and the `hide_*` flags strip metadata from what the link serves.

```sql
CREATE TABLE shares (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    share_token TEXT UNIQUE NOT NULL,
    resource_type TEXT NOT NULL,
    resource_id TEXT NOT NULL,
    password_hash TEXT,
    expires_at DATETIME,
    max_downloads INTEGER,
    download_count INTEGER DEFAULT 0,
    hide_exif BOOLEAN DEFAULT 0,
    hide_gps BOOLEAN DEFAULT 0,
    download_original BOOLEAN DEFAULT 1,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
```

### webhooks
Outgoing webhook endpoints. `events` is a comma-separated event filter (default
`'*'`), `secret` signs the payload, and `enabled` toggles delivery.

```sql
CREATE TABLE webhooks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    url TEXT NOT NULL,
    events TEXT NOT NULL DEFAULT '*',
    secret TEXT,
    enabled BOOLEAN DEFAULT 1,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
```

### library_backups
Backups produced by the backup/restore utilities, with the result of the
integrity check run on each.

```sql
CREATE TABLE library_backups (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    filename TEXT NOT NULL,
    path TEXT NOT NULL,
    size_bytes INTEGER DEFAULT 0,
    integrity_status TEXT DEFAULT 'ok',
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
```

### backup_items (schema v5)
Durable upload queue for the opt-in Telegram backup (`Migration version 5,
telegram_backup_queue`). One row per uploaded part; parts of one file share
`content_sha256` and are reassembled in `part_index` order on restore. The
unique key is `(destination, content_sha256, part_index)`.

```sql
CREATE TABLE backup_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    destination TEXT NOT NULL DEFAULT 'telegram',
    photo_id INTEGER REFERENCES photos(id) ON DELETE SET NULL,
    content_sha256 TEXT NOT NULL,
    file_name TEXT NOT NULL,
    mime_type TEXT,
    file_size INTEGER NOT NULL,
    part_index INTEGER NOT NULL DEFAULT 0,
    part_total INTEGER NOT NULL DEFAULT 1,
    remote_message_id INTEGER,
    remote_file_id TEXT,
    remote_unique_id TEXT,
    status TEXT NOT NULL DEFAULT 'pending',
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    uploaded_at DATETIME,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(destination, content_sha256, part_index)
);
```

### field_versions (schema v6)
Per-field version vectors for the multi-master metadata sync plane
(`Migration version 6, multi_master_sync`). One row per
`(entity_kind, entity_id, field)`; `clock` is a JSON version vector,
`deleted` is a tombstone, and `seq` orders changes for `changes_since`.
Vaulted photos are excluded from sync and never get rows here.

```sql
CREATE TABLE field_versions (
    entity_kind TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    field TEXT NOT NULL,
    value TEXT NOT NULL,
    clock TEXT NOT NULL DEFAULT '{}',
    deleted INTEGER NOT NULL DEFAULT 0,
    origin TEXT NOT NULL DEFAULT '',
    seq INTEGER NOT NULL DEFAULT 0,
    updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (entity_kind, entity_id, field)
);
CREATE INDEX idx_field_versions_seq ON field_versions(seq);
```

### sync_conflicts (schema v6)
Losing values of concurrent edits, kept until a person picks a side
(`Migration version 6, multi_master_sync`).

```sql
CREATE TABLE sync_conflicts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    entity_kind TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    field TEXT NOT NULL,
    losing_value TEXT NOT NULL,
    losing_clock TEXT NOT NULL DEFAULT '{}',
    losing_origin TEXT NOT NULL DEFAULT '',
    winning_origin TEXT NOT NULL DEFAULT '',
    detected_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(entity_kind, entity_id, field)
);
```

### photo_edit_history (schema v7)
Persisted undo/redo timeline for the image editor (`Migration version 7,
photo_edit_history`). `history` is a JSON array with each entry's `imageSrc`
stripped (blob URLs die with the session); at most 30 entries, newest wins as
one synced field.

```sql
CREATE TABLE photo_edit_history (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    history TEXT NOT NULL,
    current_index INTEGER NOT NULL DEFAULT 0,
    updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
);
```

### photos.owner_id (schema v8)
Opt-in per-user libraries (`Migration version 8, per_user_libraries`).
`owner_id` is `NULL` for a shared photo (visible to everyone) or the account
id that imported it; the mode lives in `settings.library_mode` and defaults to
`shared`. Indexed by `idx_photos_owner(owner_id, is_trash, date_taken)`.

Scoping is applied on every read path through
`services/library_scope.rs::PhotoScope`: photo listing and search, single-photo
routes via the credential gate, albums (list counts, album photos, smart and
event albums, highlights), people (list counts, person photos, pending faces),
explore (search, insights, themes, on-this-day, rediscover, timeline, seasons,
activity, capture heatmap), memories, maps (offline tile points), system photo
stats, exact and visual duplicates, blurry/document lists, and share creation
(a user cannot share a photo or album they cannot see). Imports stamp
`owner_id` in per-user mode (upload, chunked upload, Google Takeout import);
watched-folder imports stay shared (`owner_id = NULL`). Admins and the loopback
machine owner always see the whole library.

```sql
ALTER TABLE photos ADD COLUMN owner_id INTEGER REFERENCES users(id) ON DELETE SET NULL;
CREATE INDEX idx_photos_owner ON photos(owner_id, is_trash, date_taken);
```

### shares.created_by (schema v9)
Which account created a share link (`Migration version 9, shares_created_by`).
`NULL` for links created before the column existed or by a credential without
a user row (loopback, API key). `GET /api/v1/shares` uses it to list the
caller's own links in per-user libraries; admins and loopback see every link.
Indexed by `idx_shares_created_by(created_by, created_at)`.

```sql
ALTER TABLE shares ADD COLUMN created_by INTEGER REFERENCES users(id) ON DELETE SET NULL;
CREATE INDEX idx_shares_created_by ON shares(created_by, created_at);
```

### photos.content_sha256 and backup_restore_jobs (schema v10)
`Migration version 10, backup_restore`. `photos.content_sha256` records the
SHA-256 of a restored original so the one-click S3 / WebDAV restore can skip
files already in the library. `backup_restore_jobs` tracks progress for a
long-running, resumable restore that the UI polls and can ask to cancel.

```sql
ALTER TABLE photos ADD COLUMN content_sha256 TEXT;
CREATE INDEX idx_photos_content_sha256 ON photos(content_sha256);

CREATE TABLE backup_restore_jobs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    destination TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'running',
    total INTEGER NOT NULL DEFAULT 0,
    done INTEGER NOT NULL DEFAULT 0,
    skipped INTEGER NOT NULL DEFAULT 0,
    failed INTEGER NOT NULL DEFAULT 0,
    bytes_restored INTEGER NOT NULL DEFAULT 0,
    current_file TEXT,
    last_error TEXT,
    cancel_requested INTEGER NOT NULL DEFAULT 0,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
);
```

### sync_peers address columns (schema v11)
`Migration version 11, sync_peer_address`. A paired peer keeps its LAN address
and the result of the last sync, so "Sync now" needs no input and the devices
panel can show when it last ran.

```sql
ALTER TABLE sync_peers ADD COLUMN host TEXT;
ALTER TABLE sync_peers ADD COLUMN port INTEGER;
ALTER TABLE sync_peers ADD COLUMN last_sync_at DATETIME;
ALTER TABLE sync_peers ADD COLUMN last_sync_summary TEXT;
```

### photos.updated_at column and index (schema v12)
`Migration version 12, photos_updated_at`. Databases created before the
baseline carried `create_tables` did not get `photos.updated_at`, so the
migration re-adds it, backfills it from `date_taken` / `date` / `upload_date`,
and indexes it. Incremental sync and LAN pairing use it to decide what changed
since a peer last synced.

```sql
ALTER TABLE photos ADD COLUMN updated_at DATETIME;
UPDATE photos SET updated_at = COALESCE(date_taken, date, upload_date)
  WHERE updated_at IS NULL AND COALESCE(date_taken, date, upload_date) IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_photos_updated_at ON photos(updated_at);
```

### schema_migrations
Ledger of applied migration steps. The `baseline` row records the version
produced by `create_tables`; each later entry is one named step from
`MIGRATIONS`. `PRAGMA user_version` mirrors the highest applied version.

```sql
CREATE TABLE schema_migrations (
    version INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    applied_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
);
```

### users
Sign-in accounts. `role` is `admin` or `user`; `password_hash` is Argon2id.

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT UNIQUE NOT NULL,
    username TEXT UNIQUE NOT NULL,
    email TEXT UNIQUE NOT NULL,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'user',
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
```

Created empty. The first client to `POST /api/v1/auth/setup` claims the administrator account;
remote claimers must present the first-run setup code stored as `auth_setup_token` (cleared after
the claim), while loopback clients with loopback trust on claim without one.
`PRISM_ADMIN_USERNAME`/`PRISM_ADMIN_PASSWORD` create the account at boot instead. There is no
default password.

### auth_sessions
One row per signed-in device. The token itself is never stored — `token_hash` is
`lower(hex(sha256(raw_token)))`, and the raw 32-byte value exists only in the client.

```sql
CREATE TABLE auth_sessions (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash   TEXT    UNIQUE NOT NULL,
    created_at   INTEGER NOT NULL,      -- unix seconds
    last_seen_at INTEGER NOT NULL,
    expires_at   INTEGER NOT NULL,      -- sliding: +30 days, written at most once a day
    absolute_max INTEGER NOT NULL,      -- created_at + 90 days, never extended past this
    revoked_at   INTEGER,               -- set by logout / revoke / password change
    label        TEXT,                  -- "Chrome on Android", from User-Agent
    client_ip    TEXT,
    user_agent   TEXT
);
```

Timestamps are unix seconds rather than `DATETIME`, unlike every other table here: sliding an
expiry is then integer arithmetic, and comparing it in SQL cannot be confused by timezone. The
deviation is deliberate.

Revocation is a write to `revoked_at` and takes effect on the next request — sessions are looked
up in the database rather than self-describing, which is what makes immediate logout,
sign-out-everywhere, and password-change-revokes-everything-else possible. A sweeper task
(`services::auth::spawn_session_sweeper`, started from `main.rs`) deletes rows that
expired or were revoked more than a day ago.

Deleting a user cascades to their sessions.

### settings
Key-value settings store.

```sql
CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
```

Auth-relevant keys: `auth_trust_loopback` (defaults to on when absent — the server's own
machine needs no credential), `api_key_enabled`, and the vault-encrypted `api_key_value`
(stored encrypted by the key vault, never plaintext).

### telemetry_events
Usage analytics events (opt-in).

```sql
CREATE TABLE telemetry_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    session_id TEXT,
    event_type TEXT NOT NULL,
    component TEXT,
    action TEXT,
    metadata_json TEXT,
    status TEXT DEFAULT 'ok',
    duration_ms REAL,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
```

## Full-Text Search (FTS5)

### photos_fts
Full-text search index for photos. It is an external-content table (only the
index is stored) and uses the `trigram` tokenizer, so substring matching works.
Creation is best-effort: if SQLite is built without FTS5 the table is absent and
the search route falls back to `LIKE` scans.

```sql
CREATE VIRTUAL TABLE photos_fts USING fts5(
    filename,
    caption,
    ai_summary,
    auto_tags,
    ocr_text,
    city,
    state,
    country,
    content='photos',
    content_rowid='id',
    tokenize='trigram'
);
```

### Triggers

```sql
-- Keep FTS index in sync
CREATE TRIGGER photos_fts_ai AFTER INSERT ON photos BEGIN
    INSERT INTO photos_fts(rowid, filename, caption, ai_summary, auto_tags, ocr_text, city, state, country)
    VALUES (new.id, new.filename, new.caption, new.ai_summary, new.auto_tags, new.ocr_text, new.city, new.state, new.country);
END;

CREATE TRIGGER photos_fts_ad AFTER DELETE ON photos BEGIN
    INSERT INTO photos_fts(photos_fts, rowid, filename, caption, ai_summary, auto_tags, ocr_text, city, state, country)
    VALUES ('delete', old.id, old.filename, old.caption, old.ai_summary, old.auto_tags, old.ocr_text, old.city, old.state, old.country);
END;

-- Scoped to the searchable columns: favourite/flag updates must not rewrite OCR text in the index.
CREATE TRIGGER photos_fts_au AFTER UPDATE OF
    filename, caption, ai_summary, auto_tags, ocr_text, city, state, country ON photos BEGIN
    INSERT INTO photos_fts(photos_fts, rowid, filename, caption, ai_summary, auto_tags, ocr_text, city, state, country)
    VALUES ('delete', old.id, old.filename, old.caption, old.ai_summary, old.auto_tags, old.ocr_text, old.city, old.state, old.country);
    INSERT INTO photos_fts(rowid, filename, caption, ai_summary, auto_tags, ocr_text, city, state, country)
    VALUES (new.id, new.filename, new.caption, new.ai_summary, new.auto_tags, new.ocr_text, new.city, new.state, new.country);
END;
```

The index is rebuilt from `photos` on first use if it is empty, and
`services::db::heal_search_index` (run at boot) detects drift against the
content table and rebuilds it, because a drifted index makes `DELETE FROM
photos` fail with `SQLITE_CORRUPT`.

## Entity Relationships

<p align="center">
  <img src="diagrams/database-schema.svg" alt="Prism Database Schema ERD" width="100%" />
</p>

`users 1—N auth_sessions`, with `ON DELETE CASCADE`, is not in the diagram above — the ERD
predates it. No other table references `users`.

## Indexes

All explicit indexes created in `backend_rust/src/db.rs`:

```sql
-- Photo indexes
CREATE INDEX idx_photos_listing ON photos(is_trash, is_locked, date_taken DESC, id DESC);
CREATE INDEX idx_photos_path ON photos(path);
CREATE INDEX idx_photos_phash ON photos(phash);
CREATE INDEX idx_photos_hash ON photos(hash);
CREATE INDEX idx_photos_event ON photos(event_id);
CREATE INDEX idx_photos_cull_status ON photos(cull_status);
CREATE INDEX idx_photos_burst_group ON photos(burst_group_id);

-- Relationship indexes
CREATE INDEX idx_photo_albums_album ON photo_albums(album_id, photo_id);
CREATE INDEX idx_photo_people_person ON photo_people(person_id, photo_id);
CREATE INDEX idx_photo_categories_category ON photo_categories(category, photo_id);

-- Face indexes
CREATE INDEX idx_faces_photo ON faces(photo_id);
CREATE INDEX idx_faces_person ON faces(person_id);
CREATE INDEX idx_pending_faces_person ON pending_faces(person_id);

-- Background job indexes
CREATE INDEX idx_background_jobs_status ON background_jobs(status);
CREATE INDEX idx_background_jobs_photo ON background_jobs(photo_id);
CREATE INDEX idx_background_jobs_queue ON background_jobs(status, job_type, priority DESC, created_at ASC);

-- Telegram backup queue indexes
CREATE INDEX idx_backup_items_status ON backup_items(destination, status, id);
CREATE INDEX idx_backup_items_photo ON backup_items(photo_id);

-- Telemetry indexes
CREATE INDEX idx_telemetry_created_at ON telemetry_events(created_at);
CREATE INDEX idx_telemetry_status ON telemetry_events(status);
CREATE INDEX idx_telemetry_session ON telemetry_events(session_id);

-- User indexes
CREATE INDEX idx_users_username ON users(username);
CREATE INDEX idx_users_email ON users(email);

-- Auth indexes
-- token_hash is UNIQUE from the table definition: verifying a bearer token is one probe.
CREATE INDEX idx_auth_sessions_user ON auth_sessions(user_id, revoked_at);
CREATE INDEX idx_auth_sessions_expiry ON auth_sessions(expires_at);
```

`UNIQUE` column constraints also create implicit indexes: `photos.uuid`,
`albums.uuid`, `people.uuid`, `video_projects.uuid`, `users.uuid`,
`users.username`, `users.email`, `auth_sessions.token_hash` and
`shares.share_token`.

## Common Queries

### Search Photos
```sql
SELECT p.* FROM photos p
JOIN photos_fts fts ON p.id = fts.rowid
WHERE photos_fts MATCH 'sunset beach'
ORDER BY rank;
```

### Get Album Photos
```sql
SELECT p.* FROM photos p
JOIN photo_albums pa ON p.id = pa.photo_id
WHERE pa.album_id = ?
ORDER BY p.date_taken DESC;
```

### Get Person Photos
```sql
SELECT p.* FROM photos p
JOIN photo_people pp ON p.id = pp.photo_id
WHERE pp.person_id = ?
ORDER BY p.date_taken DESC;
```

### Get Photo Faces
```sql
SELECT f.*, p.name as person_name
FROM faces f
LEFT JOIN photo_people pp ON f.photo_id = pp.photo_id
LEFT JOIN people p ON pp.person_id = p.id
WHERE f.photo_id = ?;
```

### Get Similar Photos (by embedding)
Embeddings are stored as packed `f32` blobs in `photos.embedding_blob`; SQLite
has no vector operator for them. Semantic search is served in-process by
`services/vector_index.rs`, an HNSW index (cosine distance) over the
non-trashed rows, so SQL is only used to select candidates:

```sql
SELECT id, uuid, filename
FROM photos
WHERE is_trash = 0 AND embedding_blob IS NOT NULL;
```

## Migrations

There is no `backend_rust/migrations/` directory and no SQLx migration files.
The schema lives inline in `backend_rust/src/db.rs`, which is the source of
truth:

- `create_tables` creates the baseline schema from scratch (`BASELINE_VERSION = 3`).
- `CURRENT_SCHEMA_VERSION = 12` is the highest version this build understands.
- `MIGRATIONS` (an append-only array of named steps) plus `run_migrations` apply
  every later change, one transaction per step.
- `schema_migrations` records each applied step (`version`, `name`, `applied_at`);
  `PRAGMA user_version` mirrors the highest applied version.
- A database newer than the build is refused rather than written by older code.

Steps must be idempotent (guarded creates, conditional backfills): a crash
between committing the step and writing `user_version` replays it. Existing
columns are also added with `ALTER TABLE ... ADD COLUMN` statements in
`create_tables`, which are safe to re-run.

### Adding a Migration

1. Append a `Migration { version: CURRENT_SCHEMA_VERSION + 1, name, steps }`
   entry to `MIGRATIONS` in `backend_rust/src/db.rs` (never edit or reorder a
   shipped entry).
2. Bump `CURRENT_SCHEMA_VERSION`.
3. Add a test under `migration_tests` in the same file.

### Running Migrations

Migrations run automatically on server startup (`init_db` → `run_migrations`).

## Backup & Restore

### Backup
```bash
# Via the REST API (SQLite VACUUM INTO, written to ./backups/)
curl -X POST http://127.0.0.1:8269/api/v1/utilities/backup/export

# Manual
cp backend_rust/prism.db backup/prism_$(date +%Y%m%d).db
```

### Restore
```bash
# Via the REST API (refuses while background jobs are processing)
curl -X POST http://127.0.0.1:8269/api/v1/utilities/backup/restore \
  -H 'Content-Type: application/json' -d '{"filename":"prism_backup_YYYYMMDD_HHMMSS.db"}'

# Manual
cp backup/prism_20240115.db backend_rust/prism.db
```

The API backup/restore endpoints are `POST /api/v1/utilities/backup/export`,
`POST /api/v1/utilities/backup/restore` and `GET /api/v1/utilities/backup/list`.

### Offsite S3 / WebDAV restore
```bash
# Inspect what is restorable (grouped by content_sha256)
curl http://127.0.0.1:8269/api/v1/backups/s3/restore/plan
curl http://127.0.0.1:8269/api/v1/backups/webdav/restore/plan

# Start a background, hash-verified restore into the current library
curl -X POST http://127.0.0.1:8269/api/v1/backups/s3/restore \
  -H 'Content-Type: application/json' -d '{}'

# Poll progress (replace 1 with the returned job_id), optionally cancel
curl http://127.0.0.1:8269/api/v1/backups/s3/restore/1
curl -X POST http://127.0.0.1:8269/api/v1/backups/s3/restore/1/cancel
```

Parts are concatenated in `part_index` order into `uploads/.restore/<sha>.part`
and hashed before the file is renamed into the library; a hash mismatch is
discarded and never imported. Files with `photos.content_sha256` already
present are skipped.

## Performance Tips

1. **WAL Mode** — Enabled by default for better concurrency
2. **FTS5** — Use for text searches, not LIKE queries
3. **Indexes** — Add indexes for frequently queried columns
4. **Vacuum** — Periodically vacuum to reclaim space
5. **Analyze** — Run ANALYZE for query optimizer statistics
