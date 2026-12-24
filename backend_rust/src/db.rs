use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{Error, Pool, Sqlite};
use tracing::info;
use uuid::Uuid;

mod backend;
mod dialect;
pub use backend::Db;
#[allow(unused_imports)]
pub use dialect::DialectConstruct;
pub use dialect::{seconds_modifier, Dialect};

/// Current UTC timestamp as SQL text (dialect-aware, no braces).
pub fn now() -> &'static str {
    Dialect::current().now()
}

/// Case-insensitive LIKE for the current dialect.
pub fn like() -> &'static str {
    Dialect::current().like()
}

/// Id of the row the last insert created (dialect-aware).
pub fn last_insert_id(result: &sqlx::sqlite::SqliteQueryResult) -> i64 {
    Dialect::current().last_insert_id(result)
}

/// Rewrite `INSERT OR IGNORE INTO ...` for the current dialect.
pub fn insert_ignore(sql: &str) -> String {
    Dialect::current().insert_prefix(sql, DialectConstruct::InsertOrIgnore)
}

/// Rewrite `INSERT OR REPLACE INTO ...` for the current dialect.
pub fn insert_replace(sql: &str) -> String {
    Dialect::current().insert_prefix(sql, DialectConstruct::InsertOrReplace)
}
// Portable query adapters for the future Postgres backend. Modules adopt them
// incrementally, so not every one is used yet.
#[allow(unused_imports)]
pub use backend::{Bind, Row, Stmt};

pub type DbPool = Pool<Sqlite>;

/// Begin a write transaction with `BEGIN IMMEDIATE`.
///
/// sqlx's default `begin()` issues a deferred `BEGIN`: the transaction takes no
/// lock until its first read or write. A transaction that reads and then writes
/// must *upgrade* its lock, and if another connection committed in between,
/// SQLite fails immediately with `SQLITE_BUSY` (a snapshot conflict) instead of
/// waiting on the busy timeout. Taking the writer slot up front makes concurrent
/// writers queue on `busy_timeout` instead of failing mid-transaction.
pub async fn begin_write(pool: &DbPool) -> Result<sqlx::Transaction<'static, Sqlite>, Error> {
    pool.begin_with("BEGIN IMMEDIATE").await
}

/// Highest schema version this build understands. Bump it only by appending
/// an entry to `MIGRATIONS`.
const CURRENT_SCHEMA_VERSION: i32 = 12;

/// Version that `create_tables` produces from scratch. Everything up to and
/// including this number is the historical baseline; every later change must
/// be an explicit, named step in `MIGRATIONS`.
const BASELINE_VERSION: i32 = 3;

/// One named step of a migration. Statements run inside a transaction that
/// also records the step in `schema_migrations`; steps must therefore be
/// idempotent (guarded creates, conditional backfills) because a crash
/// between committing the step and writing `PRAGMA user_version` replays it.
enum MigrationStep {
    Sql(&'static str),
    /// `ALTER TABLE ... DROP COLUMN`, skipped when the column is already gone
    /// (a replayed step after a crash must not fail).
    DropColumn {
        table: &'static str,
        column: &'static str,
    },
    /// `ALTER TABLE ... ADD COLUMN`, skipped when the column already exists
    /// (same replay guarantee as `DropColumn`).
    AddColumn {
        table: &'static str,
        column: &'static str,
        definition: &'static str,
    },
    /// Copies the legacy JSON `embedding` TEXT payload into the packed f32
    /// `embedding_blob` column for rows that only have the JSON form.
    BackfillEmbeddingBlob,
}

struct Migration {
    version: i32,
    name: &'static str,
    steps: &'static [MigrationStep],
}

/// Per-field version records for multi-master sync (schema v6).
///
/// One row per replicated field of an entity. `value` is the JSON-encoded
/// current value, `clock` a JSON version vector (device id → counter),
/// `deleted` marks a tombstone, `origin` the device that wrote the surviving
/// value, and `seq` a monotonic cursor for the change feed.
const SYNC_FIELD_VERSIONS_SQL: &str = "CREATE TABLE IF NOT EXISTS field_versions (\
    entity_kind TEXT NOT NULL, \
    entity_id TEXT NOT NULL, \
    field TEXT NOT NULL, \
    value TEXT NOT NULL, \
    clock TEXT NOT NULL DEFAULT '{}', \
    deleted INTEGER NOT NULL DEFAULT 0, \
    origin TEXT NOT NULL DEFAULT '', \
    seq INTEGER NOT NULL DEFAULT 0, \
    updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP, \
    PRIMARY KEY (entity_kind, entity_id, field)\
)";

/// Losing values of concurrent edits, kept until a person picks a side.
const SYNC_CONFLICTS_SQL: &str = "CREATE TABLE IF NOT EXISTS sync_conflicts (\
    id INTEGER PRIMARY KEY AUTOINCREMENT, \
    entity_kind TEXT NOT NULL, \
    entity_id TEXT NOT NULL, \
    field TEXT NOT NULL, \
    losing_value TEXT NOT NULL, \
    losing_clock TEXT NOT NULL DEFAULT '{}', \
    losing_origin TEXT NOT NULL DEFAULT '', \
    winning_origin TEXT NOT NULL DEFAULT '', \
    detected_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP, \
    UNIQUE(entity_kind, entity_id, field)\
)";

/// Bounded undo/redo stack for one photo (schema v7).
///
/// The editor keeps at most 30 entries in memory; this table persists the same
/// list so reopening a photo restores the timeline and the current position.
/// `history` is a JSON array with every entry's `imageSrc` stripped: blob URLs
/// die with the session, so the client re-attaches the live source on load.
const PHOTO_EDIT_HISTORY_SQL: &str = "CREATE TABLE IF NOT EXISTS photo_edit_history (\
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE, \
    history TEXT NOT NULL, \
    current_index INTEGER NOT NULL DEFAULT 0, \
    updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP\
)";

/// Append-only list of schema changes. Never edit, reorder or reuse an entry
/// that has shipped: databases in the field have already recorded it in
/// `schema_migrations` and will skip it forever.
const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 4,
        name: "photos.embedding_text_to_blob",
        // The JSON column duplicated the packed blob, was written on every SigLIP
        // run and read by exactly one COUNT query. Backfill, then retire it.
        steps: &[
            MigrationStep::BackfillEmbeddingBlob,
            MigrationStep::DropColumn {
                table: "photos",
                column: "embedding",
            },
        ],
    },
    Migration {
        version: 5,
        name: "telegram_backup_queue",
        // Durable upload queue for the opt-in Telegram backup. One row per
        // uploaded part; parts of one file share `content_sha256` and are
        // reassembled in `part_index` order on restore.
        steps: &[
            MigrationStep::Sql(
                "CREATE TABLE IF NOT EXISTS backup_items (\
                    id INTEGER PRIMARY KEY AUTOINCREMENT, \
                    destination TEXT NOT NULL DEFAULT 'telegram', \
                    photo_id INTEGER REFERENCES photos(id) ON DELETE SET NULL, \
                    content_sha256 TEXT NOT NULL, \
                    file_name TEXT NOT NULL, \
                    mime_type TEXT, \
                    file_size INTEGER NOT NULL, \
                    part_index INTEGER NOT NULL DEFAULT 0, \
                    part_total INTEGER NOT NULL DEFAULT 1, \
                    remote_message_id INTEGER, \
                    remote_file_id TEXT, \
                    remote_unique_id TEXT, \
                    status TEXT NOT NULL DEFAULT 'pending', \
                    attempts INTEGER NOT NULL DEFAULT 0, \
                    last_error TEXT, \
                    uploaded_at DATETIME, \
                    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP, \
                    UNIQUE(destination, content_sha256, part_index)\
                )",
            ),
            MigrationStep::Sql(
                "CREATE INDEX IF NOT EXISTS idx_backup_items_status \
                 ON backup_items(destination, status, id)",
            ),
            MigrationStep::Sql(
                "CREATE INDEX IF NOT EXISTS idx_backup_items_photo \
                 ON backup_items(photo_id)",
            ),
        ],
    },
    Migration {
        version: 6,
        name: "multi_master_sync",
        // Per-field version vectors for multi-master metadata sync, plus the
        // conflict log that keeps the losing value of a concurrent edit.
        steps: &[
            MigrationStep::Sql(SYNC_FIELD_VERSIONS_SQL),
            MigrationStep::Sql(SYNC_CONFLICTS_SQL),
            MigrationStep::Sql(
                "CREATE INDEX IF NOT EXISTS idx_field_versions_seq ON field_versions(seq)",
            ),
        ],
    },
    Migration {
        version: 7,
        name: "photo_edit_history",
        // Persisted undo/redo timeline so a reopened photo keeps its history
        // instead of collapsing back to the original image.
        steps: &[MigrationStep::Sql(PHOTO_EDIT_HISTORY_SQL)],
    },
    Migration {
        version: 8,
        name: "per_user_libraries",
        // Ownership for the opt-in per-user library mode. NULL means a shared
        // photo (visible to everyone); a user id means that account's photo.
        // The mode itself lives in `settings.library_mode` and defaults to
        // "shared", so existing libraries keep today's behaviour.
        steps: &[
            MigrationStep::AddColumn {
                table: "photos",
                column: "owner_id",
                definition: "INTEGER REFERENCES users(id) ON DELETE SET NULL",
            },
            MigrationStep::Sql(
                "CREATE INDEX IF NOT EXISTS idx_photos_owner ON photos(owner_id, is_trash, date_taken)",
            ),
        ],
    },
    Migration {
        version: 9,
        name: "shares_created_by",
        // Which account created a share link, so `GET /api/v1/shares` can list
        // the caller's own links in per-user libraries and admins can see all.
        // Existing shares keep NULL (visible to admins only in per-user mode).
        steps: &[
            MigrationStep::AddColumn {
                table: "shares",
                column: "created_by",
                definition: "INTEGER REFERENCES users(id) ON DELETE SET NULL",
            },
            MigrationStep::Sql(
                "CREATE INDEX IF NOT EXISTS idx_shares_created_by ON shares(created_by, created_at)",
            ),
        ],
    },
    Migration {
        version: 10,
        name: "backup_restore",
        // `content_sha256` dedupes restored files against the library; restore
        // jobs carry progress so the UI can poll a long, resumable import.
        steps: &[
            MigrationStep::AddColumn {
                table: "photos",
                column: "content_sha256",
                definition: "TEXT",
            },
            MigrationStep::Sql(
                "CREATE INDEX IF NOT EXISTS idx_photos_content_sha256 ON photos(content_sha256)",
            ),
            MigrationStep::Sql(
                "CREATE TABLE IF NOT EXISTS backup_restore_jobs (\
                    id INTEGER PRIMARY KEY AUTOINCREMENT, \
                    destination TEXT NOT NULL, \
                    status TEXT NOT NULL DEFAULT 'running', \
                    total INTEGER NOT NULL DEFAULT 0, \
                    done INTEGER NOT NULL DEFAULT 0, \
                    skipped INTEGER NOT NULL DEFAULT 0, \
                    failed INTEGER NOT NULL DEFAULT 0, \
                    bytes_restored INTEGER NOT NULL DEFAULT 0, \
                    current_file TEXT, \
                    last_error TEXT, \
                    cancel_requested INTEGER NOT NULL DEFAULT 0, \
                    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP, \
                    updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP\
                 )",
            ),
        ],
    },
    Migration {
        version: 11,
        name: "sync_peer_address",
        // A paired peer needs an address, otherwise "Sync now" would ask
        // the user to retype the peer's IP every time. The address is a
        // LAN address by construction: `is_lan_address` rejects anything
        // else when a peer is paired.
        steps: &[
            MigrationStep::AddColumn {
                table: "sync_peers",
                column: "host",
                definition: "TEXT",
            },
            MigrationStep::AddColumn {
                table: "sync_peers",
                column: "port",
                definition: "INTEGER",
            },
            MigrationStep::AddColumn {
                table: "sync_peers",
                column: "last_sync_at",
                definition: "DATETIME",
            },
            MigrationStep::AddColumn {
                table: "sync_peers",
                column: "last_sync_summary",
                definition: "TEXT",
            },
        ],
    },
    Migration {
        version: 12,
        name: "photos_updated_at",
        // Databases already at >= BASELINE_VERSION skipped `create_tables`,
        // where `photos.updated_at` was originally added. Ensure the column,
        // backfill, and index exist on upgraded DBs as well.
        steps: &[
            MigrationStep::AddColumn {
                table: "photos",
                column: "updated_at",
                definition: "DATETIME",
            },
            MigrationStep::Sql(
                "UPDATE photos SET updated_at = COALESCE(date_taken, date, upload_date) \
                 WHERE updated_at IS NULL AND COALESCE(date_taken, date, upload_date) IS NOT NULL",
            ),
            MigrationStep::Sql(
                "CREATE INDEX IF NOT EXISTS idx_photos_updated_at ON photos(updated_at)",
            ),
        ],
    },
];

/// run_migrations - Brings the database up to `CURRENT_SCHEMA_VERSION`.
///
/// Databases below the baseline are created/repaired by `create_tables` once,
/// then adopted at `BASELINE_VERSION`. Each later step runs in its own
/// transaction and is recorded in `schema_migrations`. A database newer than
/// this build is refused instead of being silently written by older code.
async fn run_migrations(pool: &DbPool) -> Result<(), Error> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS schema_migrations (\
            version INTEGER PRIMARY KEY, \
            name TEXT NOT NULL, \
            applied_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP\
         )",
    )
    .execute(pool)
    .await?;

    let user_version: i32 = sqlx::query_scalar(&Dialect::current().user_version_stmt(None))
        .fetch_one(pool)
        .await
        .unwrap_or(0);

    if user_version > CURRENT_SCHEMA_VERSION {
        return Err(Error::Protocol(format!(
            "database schema version {user_version} is newer than this build supports ({CURRENT_SCHEMA_VERSION}); upgrade Prism instead of downgrading it"
        )));
    }

    let mut version = user_version;
    if version < BASELINE_VERSION {
        create_tables(pool).await?;
        version = BASELINE_VERSION;
        set_user_version(pool, version).await?;
    } else {
        // Returning boot: restore FTS triggers/index if a restore path dropped
        // them. Cheap: every statement is `IF NOT EXISTS`.
        create_search_index(pool).await;
    }
    sqlx::query(&insert_ignore(
        "INSERT OR IGNORE INTO schema_migrations (version, name) VALUES (?, 'baseline')",
    ))
    .bind(version)
    .execute(pool)
    .await?;

    for migration in MIGRATIONS {
        if migration.version <= version {
            continue;
        }
        debug_assert!(migration.version <= CURRENT_SCHEMA_VERSION);
        apply_migration(pool, migration).await?;
        // Written after the step commits, so a crash replays the (idempotent)
        // step rather than skipping it.
        set_user_version(pool, migration.version).await?;
        version = migration.version;
        info!(
            "Applied schema migration {} ({})",
            migration.version, migration.name
        );
    }

    Ok(())
}

async fn set_user_version(pool: &DbPool, version: i32) -> Result<(), Error> {
    sqlx::query(&Dialect::current().user_version_stmt(Some(version)))
        .execute(pool)
        .await?;
    Ok(())
}

async fn apply_migration(pool: &DbPool, migration: &Migration) -> Result<(), Error> {
    let mut tx = begin_write(pool).await?;
    for step in migration.steps {
        match step {
            MigrationStep::Sql(statement) => {
                sqlx::query(statement).execute(&mut *tx).await?;
            }
            MigrationStep::DropColumn { table, column } => {
                if column_exists(&mut tx, table, column).await? {
                    sqlx::query(&format!("ALTER TABLE {table} DROP COLUMN {column}"))
                        .execute(&mut *tx)
                        .await?;
                }
            }
            MigrationStep::AddColumn {
                table,
                column,
                definition,
            } => {
                if !column_exists(&mut tx, table, column).await? {
                    sqlx::query(&format!(
                        "ALTER TABLE {table} ADD COLUMN {column} {definition}"
                    ))
                    .execute(&mut *tx)
                    .await?;
                }
            }
            MigrationStep::BackfillEmbeddingBlob => {
                backfill_embedding_blob(&mut tx).await?;
            }
        }
    }
    sqlx::query(&insert_ignore(
        "INSERT OR IGNORE INTO schema_migrations (version, name) VALUES (?, ?)",
    ))
    .bind(migration.version)
    .bind(migration.name)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// column_exists - Whether `table` has `column`, read inside the migration
/// transaction so a replayed step sees the committed schema.
async fn column_exists(
    tx: &mut sqlx::Transaction<'_, Sqlite>,
    table: &str,
    column: &str,
) -> Result<bool, Error> {
    // PRAGMA table_info does not accept bound parameters.
    let rows: Vec<(i64, String)> = sqlx::query_as(&format!("PRAGMA table_info({table})"))
        .fetch_all(&mut **tx)
        .await?;
    Ok(rows.iter().any(|(_, name)| name == column))
}

/// backfill_embedding_blob - Packs legacy JSON embeddings into `embedding_blob`.
///
/// Runs in batches so a large library does not hold every 768-float payload in
/// memory at once. Unparsable legacy rows are logged and cleared so the batch
/// query makes progress; the column is dropped right after this step anyway.
async fn backfill_embedding_blob(tx: &mut sqlx::Transaction<'_, Sqlite>) -> Result<(), Error> {
    // A replayed step (or a database where the column was retired already)
    // has nothing to copy.
    if !column_exists(tx, "photos", "embedding").await? {
        return Ok(());
    }
    const BATCH: i64 = 500;
    loop {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, embedding FROM photos \
             WHERE embedding_blob IS NULL AND embedding IS NOT NULL AND embedding != '' \
             LIMIT ?",
        )
        .bind(BATCH)
        .fetch_all(&mut **tx)
        .await?;
        if rows.is_empty() {
            return Ok(());
        }

        for (id, json) in rows {
            match serde_json::from_str::<Vec<f32>>(&json) {
                Ok(values) if !values.is_empty() => {
                    let blob: Vec<u8> = values.iter().flat_map(|f| f.to_le_bytes()).collect();
                    sqlx::query("UPDATE photos SET embedding_blob = ? WHERE id = ?")
                        .bind(blob)
                        .bind(id)
                        .execute(&mut **tx)
                        .await?;
                }
                _ => {
                    tracing::warn!(
                        "Dropping unreadable legacy embedding for photo {id} during migration"
                    );
                    sqlx::query("UPDATE photos SET embedding = NULL WHERE id = ?")
                        .bind(id)
                        .execute(&mut **tx)
                        .await?;
                }
            }
        }
    }
}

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

    // Shared with `db::backend` so every pool (app, tests, tooling) gets the
    // same pragmas. They must live on the connect options, not in a one-off
    // `PRAGMA` query: executing a pragma through the pool only configures
    // whichever single connection happens to serve that query. Every other
    // pooled connection would silently keep SQLite's defaults (notably
    // `synchronous = FULL`, which fsyncs on every commit).
    let options = backend::sqlite_connect_options(database_url)?;

    let pool = SqlitePoolOptions::new()
        .max_connections(10)
        .connect_with(options)
        .await?;

    // WAL is persisted in the database header, so setting it once is enough.
    sqlx::query("PRAGMA journal_mode = WAL;")
        .execute(&pool)
        .await?;

    // Upgrade in ordered, recorded steps; fast-path returning boots that are
    // already current.
    run_migrations(&pool).await?;

    // Repair a drifted search index before anything can write. Done in the
    // foreground because a drifted index makes every `DELETE FROM photos`
    // fail with SQLITE_CORRUPT, and a background repair loses that race to
    // the first purge. Index-only check: ~12 ms on 600 photos, ~0.6 s on 50k.
    heal_search_index(&pool).await;

    // The whole-database quick_check is slower and only informative, so it
    // stays off the startup path.
    let bg_pool = pool.clone();
    tokio::spawn(async move {
        if let Ok(health_status) =
            sqlx::query_scalar::<_, String>(Dialect::current().quick_check_stmt())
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
    let db_dir = std::path::Path::new(db_file_path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    crate::services::auth::bootstrap_admin_from_env(&pool, db_dir).await;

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
            status TEXT DEFAULT 'paired',
            host TEXT,
            port INTEGER,
            last_sync_at DATETIME,
            last_sync_summary TEXT
        );

        -- Multi-master sync state (same shape as migration v6). Fresh installs
        -- get them here; existing databases get them through MIGRATIONS.
        CREATE TABLE IF NOT EXISTS field_versions (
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

        CREATE INDEX IF NOT EXISTS idx_field_versions_seq ON field_versions(seq);

        CREATE TABLE IF NOT EXISTS sync_conflicts (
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

        -- Persisted undo/redo timeline (same shape as migration v7).
        CREATE TABLE IF NOT EXISTS photo_edit_history (
            photo_id INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
            history TEXT NOT NULL,
            current_index INTEGER NOT NULL DEFAULT 0,
            updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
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
    // Per-photo change stamp for two-way sync with the phone. Existing rows
    // start from their newest known timestamp (capture/upload date) so a
    // phone's older stamp loses to the server rather than manufacturing a
    // conflict on first sync; every mutation from now on stamps Utc::now().
    sqlx::query("ALTER TABLE photos ADD COLUMN updated_at DATETIME")
        .execute(pool)
        .await
        .ok();
    sqlx::query(
        "UPDATE photos SET updated_at = COALESCE(date_taken, date, upload_date) \
         WHERE updated_at IS NULL AND COALESCE(date_taken, date, upload_date) IS NOT NULL",
    )
    .execute(pool)
    .await
    .ok();
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_photos_updated_at ON photos(updated_at)")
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

    let mut tx = begin_write(pool).await?;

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

    let mut tx = begin_write(pool).await?;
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
        let mut tx = begin_write(pool).await?;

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

#[cfg(test)]
mod migration_tests {
    use super::*;

    /// A v3 database that only has the legacy JSON `embedding` column is
    /// upgraded: the payload is packed into `embedding_blob` and the duplicate
    /// column is retired.
    #[tokio::test]
    async fn legacy_embedding_text_is_packed_and_dropped() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        // Recreate the pre-v4 shape.
        sqlx::query("ALTER TABLE photos ADD COLUMN embedding TEXT")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO photos (filename, path, width, height, aspect_ratio, embedding) \
             VALUES ('a.jpg', '/tmp/a.jpg', 1, 1, 1.0, '[1.0,2.0]')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("PRAGMA user_version = 3")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM schema_migrations WHERE version = 4")
            .execute(&pool)
            .await
            .unwrap();

        run_migrations(&pool).await.unwrap();

        let blob: Option<Vec<u8>> = sqlx::query_scalar("SELECT embedding_blob FROM photos")
            .fetch_one(&pool)
            .await
            .unwrap();
        let blob = blob.unwrap();
        let floats: Vec<f32> = blob
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32::from_le_bytes(*chunk))
            .collect();
        assert_eq!(floats, vec![1.0, 2.0]);

        let still_present: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM pragma_table_info('photos') WHERE name = 'embedding'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(still_present, 0, "legacy embedding column must be dropped");
        let version: i32 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(version, CURRENT_SCHEMA_VERSION);
    }

    /// Re-running an already-applied migration (crash between commit and the
    /// `user_version` write) must not fail on the dropped column.
    #[tokio::test]
    async fn migration_replay_is_idempotent() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        sqlx::query("PRAGMA user_version = 3")
            .execute(&pool)
            .await
            .unwrap();
        run_migrations(&pool).await.unwrap();
        run_migrations(&pool).await.unwrap();
    }

    #[tokio::test]
    async fn backup_queue_table_exists_after_init() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        let tables: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master \
             WHERE type = 'table' AND name IN ('backup_items', 'schema_migrations')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(tables, 2);
    }

    #[tokio::test]
    async fn refuses_a_database_from_a_newer_build() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        sqlx::query("PRAGMA user_version = 999")
            .execute(&pool)
            .await
            .unwrap();
        assert!(run_migrations(&pool).await.is_err());
    }
}

#[cfg(test)]
mod begin_write_tests {
    use super::{begin_write, init_db};

    /// A file-backed DB shared by two connections: `BEGIN IMMEDIATE` must make
    /// the second writer wait for the first instead of failing on a lock
    /// upgrade. With a deferred `BEGIN` the second `UPDATE` would fail
    /// immediately with SQLITE_BUSY after reading.
    #[tokio::test]
    async fn begin_write_serializes_concurrent_writers() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("test.db").display());
        let pool = init_db(&url).await.unwrap();

        let mut first = begin_write(&pool).await.unwrap();
        sqlx::query("CREATE TABLE t (id INTEGER PRIMARY KEY, v INTEGER)")
            .execute(&mut *first)
            .await
            .unwrap();
        sqlx::query("INSERT INTO t (v) VALUES (1)")
            .execute(&mut *first)
            .await
            .unwrap();

        // Second writer blocks on the busy timeout until the first commits.
        let pool2 = pool.clone();
        let second = tokio::spawn(async move {
            let mut tx = begin_write(&pool2).await.map_err(|e| e.to_string())?;
            sqlx::query("INSERT INTO t (v) VALUES (2)")
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            tx.commit().await.map_err(|e| e.to_string())?;
            Ok::<(), String>(())
        });

        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        first.commit().await.unwrap();

        second
            .await
            .unwrap()
            .expect("second writer should succeed after the first commits");
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM t")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 2);
    }
}
