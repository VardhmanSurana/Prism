use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Error, Pool, Sqlite};
use std::str::FromStr;
use tracing::info;
use uuid::Uuid;

pub type DbPool = Pool<Sqlite>;

/// Bump whenever schema tables, columns, or indexes change so existing
/// databases run `create_tables` once and fast-path subsequent boots.
const CURRENT_SCHEMA_VERSION: i32 = 3;

/// init_db - Initializes SQLite pool and runs migrations.
pub async fn init_db(database_url: &str) -> Result<DbPool, Error> {
    // Extract the filesystem path from the connection URL and ensure its parent
    // directory exists. SQLite's `create_if_missing` will create the *file* when
    // absent, but it will NOT create missing parent directories — which causes
    // `SQLITE_CANTOPEN` (code 14, "unable to open database file") on a fresh
    // checkout. Creating the directory first lets the backend auto-create the
    // database file from scratch.
    let db_file_path = database_url.trim_start_matches("sqlite://");
    if let Some(parent) = std::path::Path::new(db_file_path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).ok();
        }
    }

    let options = SqliteConnectOptions::from_str(database_url)?
        .create_if_missing(true)
        // These must live on the connect options, not in a one-off `PRAGMA`
        // query: executing a pragma through the pool only configures whichever
        // single connection happens to serve that query. Every other pooled
        // connection would silently keep SQLite's defaults (notably
        // `synchronous = FULL`, which fsyncs on every commit).
        .synchronous(sqlx::sqlite::SqliteSynchronous::Normal)
        .busy_timeout(std::time::Duration::from_secs(10))
        // 128 MiB page cache and a 256 MiB memory map for read-heavy listing.
        .pragma("cache_size", "-131072")
        .pragma("mmap_size", "268435456")
        .pragma("temp_store", "MEMORY");

    let pool = SqlitePoolOptions::new()
        .max_connections(10)
        .connect_with(options)
        .await?;

    // WAL is persisted in the database header, so setting it once is enough.
    sqlx::query("PRAGMA journal_mode = WAL;")
        .execute(&pool)
        .await?;

    // Fast-path returning boots: only run full DDL/migration checks when
    // `PRAGMA user_version` is behind `CURRENT_SCHEMA_VERSION`.
    let user_version: i32 = sqlx::query_scalar("PRAGMA user_version;")
        .fetch_one(&pool)
        .await
        .unwrap_or(0);
    if user_version < CURRENT_SCHEMA_VERSION {
        create_tables(&pool).await?;
        sqlx::query(&format!(
            "PRAGMA user_version = {};",
            CURRENT_SCHEMA_VERSION
        ))
        .execute(&pool)
        .await?;
    } else {
        // Returning boot: still restore any missing FTS sync triggers. Cheap —
        // every statement is `IF NOT EXISTS` and the backfill is an `EXISTS`.
        create_search_index(&pool).await;
    }

    // Repair a drifted search index before anything can write. Done in the
    // foreground because a drifted index makes every `DELETE FROM photos`
    // fail with SQLITE_CORRUPT, and a background repair loses that race to
    // the first purge. Index-only check: ~12 ms on 600 photos, ~0.6 s on 50k.
    heal_search_index(&pool).await;

    // The whole-database quick_check is slower and only informative, so it
    // stays off the startup path.
    let bg_pool = pool.clone();
    tokio::spawn(async move {
        if let Ok(health_status) = sqlx::query_scalar::<_, String>("PRAGMA quick_check;")
            .fetch_one(&bg_pool)
            .await
        {
            info!(
                "Database health status (PRAGMA quick_check): {}",
                health_status
            );
        }
    });

    // Accounts are never auto-created with an unsurfaced password any more —
    // the old bootstrap minted a CSPRNG secret nobody could read, so the
    // `admin` row it produced was unusable. Only `PRISM_*` env vars can create
    // or repair an account here; otherwise `/api/v1/auth/setup` waits for a
    // human.
    crate::services::auth::bootstrap_admin_from_env(&pool).await;

    info!("Database pool initialized successfully.");
    Ok(pool)
}

/// create_tables - Creates tables.
async fn create_tables(pool: &DbPool) -> Result<(), Error> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS photos (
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
            file_type TEXT DEFAULT 'image',
            device_id TEXT,
            is_external BOOLEAN DEFAULT 0,
            ai_summary TEXT,
            auto_tags TEXT,
            embedding TEXT,
            embedding_blob BLOB,
            ocr_text TEXT,
            adjustments_json TEXT,
            blur_score REAL,
            file_size INTEGER,
            content_type TEXT DEFAULT 'photo',
            exif_make TEXT,
            exif_model TEXT,
            exif_focal_length REAL,
            exif_iso INTEGER,
            duration REAL,
            fps REAL,
            codec TEXT,
            audio_codec TEXT,
            rotation INTEGER DEFAULT 0,
            video_faces_scanned BOOLEAN DEFAULT 0,
            animated_url TEXT,
            event_id INTEGER
        );

        CREATE TABLE IF NOT EXISTS albums (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            uuid TEXT UNIQUE,
            name TEXT NOT NULL,
            type TEXT NOT NULL,
            is_smart BOOLEAN DEFAULT 0,
            smart_type TEXT,
            cover_url TEXT,
            photo_count INTEGER DEFAULT 0,
            metadata_json TEXT
        );

        CREATE TABLE IF NOT EXISTS photo_albums (
            photo_id INTEGER NOT NULL,
            album_id INTEGER NOT NULL,
            PRIMARY KEY (photo_id, album_id)
        );

        CREATE TABLE IF NOT EXISTS people (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            uuid TEXT UNIQUE,
            name TEXT NOT NULL,
            cover_face_thumbnail TEXT,
            face_embedding TEXT
        );

        CREATE TABLE IF NOT EXISTS photo_people (
            photo_id INTEGER NOT NULL,
            person_id INTEGER NOT NULL,
            confidence REAL DEFAULT 1.0,
            face_box_json TEXT,
            PRIMARY KEY (photo_id, person_id)
        );

        CREATE TABLE IF NOT EXISTS faces (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            photo_id INTEGER NOT NULL,
            person_id INTEGER,
            confidence REAL DEFAULT 1.0,
            box_json TEXT,
            embedding_json TEXT,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (photo_id) REFERENCES photos(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS background_jobs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            photo_id INTEGER,
            job_type TEXT NOT NULL DEFAULT 'sequential_analysis',
            title TEXT,
            status TEXT NOT NULL DEFAULT 'pending',
            priority INTEGER DEFAULT 0,
            current_stage TEXT,
            stage_progress TEXT,
            progress_pct REAL DEFAULT 0.0,
            total_items INTEGER DEFAULT 1,
            processed_items INTEGER DEFAULT 0,
            metadata_json TEXT,
            attempt_count INTEGER DEFAULT 0,
            last_error TEXT,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
            next_attempt_at TEXT,
            updated_at DATETIME DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (photo_id) REFERENCES photos(id) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_background_jobs_status ON background_jobs(status);
        CREATE INDEX IF NOT EXISTS idx_background_jobs_photo ON background_jobs(photo_id);
        -- idx_background_jobs_queue is created after the priority column migration below

        CREATE TABLE IF NOT EXISTS events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            event_type TEXT DEFAULT 'trip',
            start_date DATETIME,
            end_date DATETIME,
            location TEXT,
            cover_photo_id INTEGER,
            summary TEXT
        );

        CREATE TABLE IF NOT EXISTS video_projects (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            uuid TEXT UNIQUE,
            name TEXT NOT NULL DEFAULT 'Untitled Edit',
            cover_photo_id INTEGER,
            width INTEGER DEFAULT 1920,
            height INTEGER DEFAULT 1080,
            fps INTEGER DEFAULT 30,
            status TEXT DEFAULT 'draft',
            project_json TEXT,
            created_at DATETIME,
            updated_at DATETIME
        );

        CREATE TABLE IF NOT EXISTS pending_faces (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            photo_id INTEGER NOT NULL,
            person_id INTEGER,
            face_embedding TEXT,
            match_score REAL,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        );


        CREATE TABLE IF NOT EXISTS telemetry_events (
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

        CREATE INDEX IF NOT EXISTS idx_telemetry_created_at ON telemetry_events(created_at);
        CREATE INDEX IF NOT EXISTS idx_telemetry_status ON telemetry_events(status);

        CREATE TABLE IF NOT EXISTS settings (
            key   TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS external_locations (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            provider TEXT NOT NULL DEFAULT 'local_path',
            mount_path TEXT,
            enabled BOOLEAN DEFAULT 1,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        );

        CREATE TABLE IF NOT EXISTS sync_peers (
            peer_id TEXT PRIMARY KEY,
            hostname TEXT,
            device_type TEXT,
            paired_at DATETIME DEFAULT CURRENT_TIMESTAMP,
            status TEXT DEFAULT 'paired'
        );

        CREATE TABLE IF NOT EXISTS shares (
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

        CREATE TABLE IF NOT EXISTS webhooks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            url TEXT NOT NULL,
            events TEXT NOT NULL DEFAULT '*',
            secret TEXT,
            enabled BOOLEAN DEFAULT 1,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        );

        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            uuid TEXT UNIQUE NOT NULL,
            username TEXT UNIQUE NOT NULL,
            email TEXT UNIQUE NOT NULL,
            password_hash TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'user',
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
            updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
        );

        CREATE INDEX IF NOT EXISTS idx_users_username ON users(username);
        CREATE INDEX IF NOT EXISTS idx_users_email ON users(email);

        -- Revocable login sessions. Timestamps are INTEGER unix seconds rather
        -- than DATETIME (as most tables here use) because every session
        -- comparison is epoch arithmetic: `expires_at < now`, `now + TTL`.
        -- token_hash stores SHA-256(raw token) so the table alone is worthless
        -- to an attacker, and lets lookup be a single unique-index probe.
        CREATE TABLE IF NOT EXISTS auth_sessions (
            id           INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            token_hash   TEXT    UNIQUE NOT NULL,
            created_at   INTEGER NOT NULL,
            last_seen_at INTEGER NOT NULL,
            expires_at   INTEGER NOT NULL,
            absolute_max INTEGER NOT NULL,
            revoked_at   INTEGER,
            label        TEXT,
            client_ip    TEXT,
            user_agent   TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_auth_sessions_user ON auth_sessions(user_id, revoked_at);
        CREATE INDEX IF NOT EXISTS idx_auth_sessions_expiry ON auth_sessions(expires_at);

        CREATE TABLE IF NOT EXISTS library_backups (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            filename TEXT NOT NULL,
            path TEXT NOT NULL,
            size_bytes INTEGER DEFAULT 0,
            integrity_status TEXT DEFAULT 'ok',
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        );
        "#,
    )
    .execute(pool)
    .await?;

    // Perform migrations for existing schemas (adds columns if missing)
    sqlx::query("ALTER TABLE photos ADD COLUMN uuid TEXT")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE albums ADD COLUMN uuid TEXT")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE video_projects ADD COLUMN uuid TEXT")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE video_projects ADD COLUMN status TEXT DEFAULT 'draft'")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE people ADD COLUMN uuid TEXT")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE telemetry_events ADD COLUMN session_id TEXT")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE photos ADD COLUMN ocr_bboxes TEXT")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE photos ADD COLUMN ocr_attempted_at TEXT")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE photos ADD COLUMN embedding_blob BLOB")
        .execute(pool)
        .await
        .ok();
    // Face false-positive tombstones. A rejected face keeps its row so
    // `has_faces` stays true and the worker never re-scans the photo —
    // re-scanning would re-detect the same junk (e.g. a fruit bunch) and
    // re-mint the identity. Clustering skips rejected rows.
    sqlx::query("ALTER TABLE faces ADD COLUMN rejected INTEGER NOT NULL DEFAULT 0")
        .execute(pool)
        .await
        .ok();
    // Reliability & culling schema (Library Health, Culling Workspace, search scoring)
    sqlx::query("ALTER TABLE photos ADD COLUMN cull_status TEXT DEFAULT 'unflagged'")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE photos ADD COLUMN rating INTEGER DEFAULT 0")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE photos ADD COLUMN burst_group_id TEXT")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE photos ADD COLUMN missing_since DATETIME")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE photos ADD COLUMN last_verified DATETIME")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE photos ADD COLUMN is_motion_photo BOOLEAN DEFAULT 0")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE photos ADD COLUMN motion_video_path TEXT")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE photos ADD COLUMN is_live_video BOOLEAN DEFAULT 0")
        .execute(pool)
        .await
        .ok();
    // Culling indexes — created after the columns exist (fresh DBs and legacy alike)
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_photos_cull_status ON photos(cull_status)")
        .execute(pool)
        .await
        .ok();
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_photos_burst_group ON photos(burst_group_id)")
        .execute(pool)
        .await
        .ok();

    // Auto albums (schema v2): automatic trips/events and content categories.
    sqlx::query("ALTER TABLE events ADD COLUMN is_auto BOOLEAN DEFAULT 0")
        .execute(pool)
        .await
        .ok();
    for statement in [
        "CREATE TABLE IF NOT EXISTS photo_categories (
            photo_id INTEGER NOT NULL,
            category TEXT NOT NULL,
            score REAL,
            PRIMARY KEY (photo_id, category)
        )",
        "CREATE INDEX IF NOT EXISTS idx_photo_categories_category ON photo_categories(category, photo_id)",
        "CREATE TABLE IF NOT EXISTS photo_category_scan (
            photo_id INTEGER PRIMARY KEY,
            engine TEXT NOT NULL,
            scanned_at DATETIME DEFAULT CURRENT_TIMESTAMP
        )",
        "CREATE INDEX IF NOT EXISTS idx_photos_event ON photos(event_id)",
        // Daily memories (schema v3): memories the user asked never to see again.
        "CREATE TABLE IF NOT EXISTS memory_hidden (
            key TEXT PRIMARY KEY,
            hidden_at DATETIME DEFAULT CURRENT_TIMESTAMP
        )",
    ] {
        sqlx::query(statement).execute(pool).await.ok();
    }

    // Core query performance indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_photos_listing ON photos(is_trash, is_locked, date_taken DESC, id DESC)").execute(pool).await.ok();
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_photos_path ON photos(path)")
        .execute(pool)
        .await
        .ok();
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_photos_phash ON photos(phash)")
        .execute(pool)
        .await
        .ok();
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_photos_hash ON photos(hash)")
        .execute(pool)
        .await
        .ok();
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_photo_albums_album ON photo_albums(album_id, photo_id)",
    )
    .execute(pool)
    .await
    .ok();
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_photo_people_person ON photo_people(person_id, photo_id)",
    )
    .execute(pool)
    .await
    .ok();
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_pending_faces_person ON pending_faces(person_id)")
        .execute(pool)
        .await
        .ok();
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_faces_photo ON faces(photo_id)")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE faces ADD COLUMN person_id INTEGER")
        .execute(pool)
        .await
        .ok();
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_faces_person ON faces(person_id)")
        .execute(pool)
        .await
        .ok();

    // Create session indexes after column migrations
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_telemetry_session ON telemetry_events(session_id)")
        .execute(pool)
        .await
        .ok();
    ensure_uuids(pool).await?;
    ensure_file_sizes(pool).await.ok();
    migrate_background_jobs_if_needed(pool).await?;
    sqlx::query("ALTER TABLE background_jobs ADD COLUMN priority INTEGER DEFAULT 0")
        .execute(pool)
        .await
        .ok();
    // Retry backoff is parked here instead of overwriting `created_at`, which is
    // immutable job metadata. The fetch query gates/orders on
    // COALESCE(next_attempt_at, created_at).
    sqlx::query("ALTER TABLE background_jobs ADD COLUMN next_attempt_at TEXT")
        .execute(pool)
        .await
        .ok();
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_background_jobs_queue ON background_jobs(status, job_type, priority DESC, created_at ASC)").execute(pool).await.ok();
    // Manual retry (`routes/jobs.rs::retry_job`) resets attempt_count to 0 but
    // knows nothing about `next_attempt_at`; clear any parked backoff so the
    // job is immediately runnable again.
    sqlx::query(
        "CREATE TRIGGER IF NOT EXISTS trg_background_jobs_manual_retry \
         AFTER UPDATE OF status ON background_jobs \
         WHEN NEW.status = 'pending' AND NEW.attempt_count = 0 AND OLD.status <> 'pending' \
         BEGIN UPDATE background_jobs SET next_attempt_at = NULL WHERE id = NEW.id; END",
    )
    .execute(pool)
    .await
    .ok();

    // Create the FTS5 substring index last: it depends on every searchable
    // column existing, and its triggers must not fire during migrations.
    create_search_index(pool).await;

    Ok(())
}

/// Creates the FTS5 trigram index backing lexical search.
///
/// Uses an external-content table so only the index is stored; triggers keep
/// it in sync. Failure is non-fatal — the search route falls back to `LIKE`
/// scans when the table is absent (e.g. SQLite built without FTS5).
async fn create_search_index(pool: &DbPool) {
    let create = "CREATE VIRTUAL TABLE IF NOT EXISTS photos_fts USING fts5(\
            filename, caption, ai_summary, auto_tags, ocr_text, city, state, country, \
            content='photos', content_rowid='id', tokenize='trigram')";
    if let Err(e) = sqlx::query(create).execute(pool).await {
        tracing::warn!("FTS5 trigram index unavailable; lexical search will scan: {e}");
        return;
    }

    let triggers = [
        "CREATE TRIGGER IF NOT EXISTS photos_fts_ai AFTER INSERT ON photos BEGIN \
            INSERT INTO photos_fts(rowid, filename, caption, ai_summary, auto_tags, ocr_text, city, state, country) \
            VALUES (new.id, new.filename, new.caption, new.ai_summary, new.auto_tags, new.ocr_text, new.city, new.state, new.country); \
         END",
        "CREATE TRIGGER IF NOT EXISTS photos_fts_ad AFTER DELETE ON photos BEGIN \
            INSERT INTO photos_fts(photos_fts, rowid, filename, caption, ai_summary, auto_tags, ocr_text, city, state, country) \
            VALUES ('delete', old.id, old.filename, old.caption, old.ai_summary, old.auto_tags, old.ocr_text, old.city, old.state, old.country); \
         END",
        // Scoped to searchable columns: favourite/flag updates must not rewrite
        // a row's OCR text in the index.
        "CREATE TRIGGER IF NOT EXISTS photos_fts_au AFTER UPDATE OF \
            filename, caption, ai_summary, auto_tags, ocr_text, city, state, country ON photos BEGIN \
            INSERT INTO photos_fts(photos_fts, rowid, filename, caption, ai_summary, auto_tags, ocr_text, city, state, country) \
            VALUES ('delete', old.id, old.filename, old.caption, old.ai_summary, old.auto_tags, old.ocr_text, old.city, old.state, old.country); \
            INSERT INTO photos_fts(rowid, filename, caption, ai_summary, auto_tags, ocr_text, city, state, country) \
            VALUES (new.id, new.filename, new.caption, new.ai_summary, new.auto_tags, new.ocr_text, new.city, new.state, new.country); \
         END",
    ];
    for statement in triggers {
        if let Err(e) = sqlx::query(statement).execute(pool).await {
            tracing::warn!("Failed to create FTS sync trigger: {e}");
        }
    }

    // Populate the index for libraries that predate it. `EXISTS` short-circuits
    // on external-content tables, so this is cheap on every boot.
    let indexed: i64 = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM photos_fts)")
        .fetch_one(pool)
        .await
        .unwrap_or(0);
    if indexed == 0 {
        let has_photos: i64 = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM photos)")
            .fetch_one(pool)
            .await
            .unwrap_or(0);
        if has_photos == 1 {
            match sqlx::query("INSERT INTO photos_fts(photos_fts) VALUES('rebuild')")
                .execute(pool)
                .await
            {
                Ok(_) => info!("FTS5 trigram index rebuilt from existing photos"),
                Err(e) => tracing::warn!("FTS5 index rebuild failed: {e}"),
            }
        }
    }

    // FTS5 drift repair runs in `init_db` right after this, on every boot.
}

/// heal_search_index - Rebuilds `photos_fts` when it has drifted out of sync
/// with its content table, and does nothing when the two agree.
///
/// The trigram index is maintained by triggers, so any write to a searchable
/// column that did not go through them — an older build, a restore path, the
/// AI worker writing before the triggers existed — leaves term data that no
/// longer matches the content row. FTS5 then fails the next `DELETE FROM
/// photos` with SQLITE_CORRUPT ("database disk image is malformed"), because
/// the delete trigger cannot remove terms the index does not hold. That takes
/// photo purge and the library reset down with it, so divergence is repaired
/// at boot (and again before a reset) rather than discovered by a 500.
///
/// Plain `integrity-check` passes on such an index: it only validates the
/// index's own structure. The `1` argument additionally compares the index
/// against the external content table, which is what detects the drift.
pub(crate) async fn heal_search_index(pool: &DbPool) {
    let present: i64 = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'photos_fts')",
    )
    .fetch_one(pool)
    .await
    .unwrap_or(0);
    if present == 0 {
        return;
    }

    let check =
        sqlx::query("INSERT INTO photos_fts(photos_fts, rank) VALUES('integrity-check', 1)")
            .execute(pool)
            .await;

    if let Err(e) = check {
        tracing::warn!("FTS5 index disagrees with the photos table ({e}); rebuilding it");
        match sqlx::query("INSERT INTO photos_fts(photos_fts) VALUES('rebuild')")
            .execute(pool)
            .await
        {
            Ok(_) => info!("FTS5 trigram index rebuilt and back in sync"),
            Err(e) => tracing::warn!(
                "FTS5 index rebuild failed; deletes may fail until it is rebuilt: {e}"
            ),
        }
    }
}

/// ensure_uuids - Ensures all core entities have a UUID using a single transaction.
async fn ensure_uuids(pool: &DbPool) -> Result<(), Error> {
    let unassigned_photos: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM photos WHERE uuid IS NULL OR uuid = ''")
            .fetch_all(pool)
            .await
            .unwrap_or_default();
    let unassigned_albums: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM albums WHERE uuid IS NULL OR uuid = ''")
            .fetch_all(pool)
            .await
            .unwrap_or_default();
    let unassigned_projects: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM video_projects WHERE uuid IS NULL OR uuid = ''")
            .fetch_all(pool)
            .await
            .unwrap_or_default();
    let unassigned_people: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM people WHERE uuid IS NULL OR uuid = ''")
            .fetch_all(pool)
            .await
            .unwrap_or_default();

    if unassigned_photos.is_empty()
        && unassigned_albums.is_empty()
        && unassigned_projects.is_empty()
        && unassigned_people.is_empty()
    {
        return Ok(());
    }

    let mut tx = pool.begin().await?;

    for photo_id in unassigned_photos {
        let u = Uuid::new_v4().to_string();
        sqlx::query("UPDATE photos SET uuid = ? WHERE id = ?")
            .bind(&u)
            .bind(photo_id)
            .execute(&mut *tx)
            .await
            .ok();
    }

    for album_id in unassigned_albums {
        let u = Uuid::new_v4().to_string();
        sqlx::query("UPDATE albums SET uuid = ? WHERE id = ?")
            .bind(&u)
            .bind(album_id)
            .execute(&mut *tx)
            .await
            .ok();
    }

    for project_id in unassigned_projects {
        let u = Uuid::new_v4().to_string();
        sqlx::query("UPDATE video_projects SET uuid = ? WHERE id = ?")
            .bind(&u)
            .bind(project_id)
            .execute(&mut *tx)
            .await
            .ok();
    }

    for person_id in unassigned_people {
        let u = Uuid::new_v4().to_string();
        sqlx::query("UPDATE people SET uuid = ? WHERE id = ?")
            .bind(&u)
            .bind(person_id)
            .execute(&mut *tx)
            .await
            .ok();
    }

    tx.commit().await?;
    Ok(())
}

/// ensure_file_sizes - Backfills file_size for existing photos if missing using spawn_blocking + single transaction.
async fn ensure_file_sizes(pool: &DbPool) -> Result<(), Error> {
    #[derive(sqlx::FromRow)]
    struct PhotoPath {
        id: i64,
        path: String,
    }

    let unmeasured: Vec<PhotoPath> = sqlx::query_as::<_, PhotoPath>(
        "SELECT id, path FROM photos WHERE file_size IS NULL OR file_size = 0",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    if unmeasured.is_empty() {
        return Ok(());
    }

    let measured: Vec<(i64, i64)> = tokio::task::spawn_blocking(move || {
        unmeasured
            .into_iter()
            .filter_map(|p| {
                let real_path = crate::routes::photos::resolve_photo_path(&p.path)?;
                let meta = std::fs::metadata(&real_path).ok()?;
                Some((p.id, meta.len() as i64))
            })
            .collect()
    })
    .await
    .unwrap_or_default();

    if measured.is_empty() {
        return Ok(());
    }

    let mut tx = pool.begin().await?;
    for (id, size) in measured {
        let _ = sqlx::query("UPDATE photos SET file_size = ? WHERE id = ?")
            .bind(size)
            .bind(id)
            .execute(&mut *tx)
            .await;
    }
    tx.commit().await?;

    Ok(())
}

/// migrate_background_jobs_if_needed - Ensures background_jobs supports nullable photo_id and generic metadata.
async fn migrate_background_jobs_if_needed(pool: &DbPool) -> Result<(), Error> {
    #[derive(sqlx::FromRow)]
    struct ColInfo {
        name: String,
        notnull: i64,
    }

    let cols: Vec<ColInfo> = sqlx::query_as::<_, ColInfo>("PRAGMA table_info(background_jobs)")
        .fetch_all(pool)
        .await
        .unwrap_or_default();

    let photo_id_not_null = cols.iter().any(|c| c.name == "photo_id" && c.notnull == 1);
    let missing_title = !cols.iter().any(|c| c.name == "title");

    if photo_id_not_null || missing_title {
        info!("Migrating background_jobs table to support generic job tracking...");
        let mut tx = pool.begin().await?;

        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS background_jobs_v2 (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                photo_id INTEGER,
                job_type TEXT NOT NULL DEFAULT 'sequential_analysis',
                title TEXT,
                status TEXT NOT NULL DEFAULT 'pending',
                priority INTEGER DEFAULT 0,
                current_stage TEXT,
                stage_progress TEXT,
                progress_pct REAL DEFAULT 0.0,
                total_items INTEGER DEFAULT 1,
                processed_items INTEGER DEFAULT 0,
                metadata_json TEXT,
                attempt_count INTEGER DEFAULT 0,
                last_error TEXT,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                updated_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                FOREIGN KEY (photo_id) REFERENCES photos(id) ON DELETE CASCADE
            );
            "#,
        )
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            r#"
            INSERT INTO background_jobs_v2 (id, photo_id, job_type, status, current_stage, stage_progress, attempt_count, last_error, created_at, updated_at)
            SELECT id, photo_id, job_type, status, current_stage, stage_progress, attempt_count, last_error, created_at, updated_at
            FROM background_jobs;
            "#
        )
        .execute(&mut *tx)
        .await?;

        sqlx::query("DROP TABLE background_jobs;")
            .execute(&mut *tx)
            .await?;
        sqlx::query("ALTER TABLE background_jobs_v2 RENAME TO background_jobs;")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_background_jobs_status ON background_jobs(status);",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_background_jobs_photo ON background_jobs(photo_id);",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query("CREATE INDEX IF NOT EXISTS idx_background_jobs_queue ON background_jobs(status, job_type, priority DESC, created_at ASC);").execute(&mut *tx).await?;

        tx.commit().await?;
        info!("Migrated background_jobs table successfully.");
    }

    Ok(())
}
