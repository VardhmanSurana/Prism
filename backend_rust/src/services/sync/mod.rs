pub mod version_vector;

use sqlx::SqlitePool;
use std::sync::Arc;

use version_vector::{VectorOrder, VersionVector};

/// Fixed namespace so every device derives the same entity id for the same
/// photo / album / person from its UUID. Kept as bytes and hashed with SHA-256
/// (the uuid crate is built without its v5 feature).
const ENTITY_NAMESPACE: &[u8] = b"prism-sync-entity-v1";

/// Kind of thing a field belongs to (stored in `field_versions.entity_kind`).
pub const ENTITY_PHOTO: &str = "photo";
pub const ENTITY_ALBUM: &str = "album";
pub const ENTITY_PERSON: &str = "person";

/// Entity id derived from a stable UUID, so peers agree without sharing ids.
pub fn entity_id_for(uuid: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(ENTITY_NAMESPACE);
    hasher.update(uuid.as_bytes());
    let digest = hasher.finalize();
    // Format the first 16 bytes as a UUID-shaped id so logs and UI read well.
    format!(
        "{}-{}-{}-{}-{}",
        hex(&digest[0..4]),
        hex(&digest[4..6]),
        hex(&digest[6..8]),
        hex(&digest[8..10]),
        hex(&digest[10..16])
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// One replicated field with its current value and version.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldRecord {
    pub entity_kind: String,
    pub entity_id: String,
    pub field: String,
    /// JSON-encoded value (`null` for a deletion).
    pub value: String,
    pub clock: VersionVector,
    /// True when this record is a tombstone.
    pub deleted: bool,
    /// Device that wrote the surviving value.
    pub origin: String,
    /// Monotonic local sequence used as the change-feed cursor.
    pub seq: i64,
}

/// What applying an incoming record did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// Stored: it was newer than anything local.
    Applied,
    /// Ignored: the local record already dominates it.
    Ignored,
    /// Both sides changed independently: the tie was broken deterministically
    /// and the losing value was kept as a conflict.
    Conflict,
}

/// Deterministic tie-break for concurrent versions: compare (vector JSON,
/// value, origin device). Every device computes the same winner from the same
/// records, and the result never depends on arrival order.
fn incoming_wins(incoming: &FieldRecord, local: &FieldRecord) -> bool {
    let incoming_key = (
        incoming.clock.to_json(),
        incoming.value.clone(),
        incoming.origin.clone(),
    );
    let local_key = (
        local.clock.to_json(),
        local.value.clone(),
        local.origin.clone(),
    );
    incoming_key > local_key
}

/// Read the local record for one field, if any.
pub async fn read_field(
    db: &SqlitePool,
    entity_kind: &str,
    entity_id: &str,
    field: &str,
) -> Result<Option<FieldRecord>, sqlx::Error> {
    let row: Option<(String, String, String, i64, String, i64)> = sqlx::query_as(
        "SELECT value, clock, origin, deleted, entity_kind, seq FROM field_versions \
         WHERE entity_kind = ? AND entity_id = ? AND field = ?",
    )
    .bind(entity_kind)
    .bind(entity_id)
    .bind(field)
    .fetch_optional(db)
    .await?;
    Ok(row.map(
        |(value, clock, origin, deleted, entity_kind, seq)| FieldRecord {
            entity_kind,
            entity_id: entity_id.to_string(),
            field: field.to_string(),
            value,
            clock: VersionVector::parse(&clock),
            deleted: deleted != 0,
            origin,
            seq,
        },
    ))
}

/// Record a local edit: value + this device's vector, which has seen everything
/// the field had seen so far plus this change.
pub async fn record_local(
    db: &SqlitePool,
    device_id: &str,
    entity_kind: &str,
    entity_id: &str,
    field: &str,
    value: &str,
    deleted: bool,
) -> Result<FieldRecord, sqlx::Error> {
    let existing = read_field(db, entity_kind, entity_id, field).await?;
    let mut clock = existing.map(|r| r.clock).unwrap_or_default();
    clock.bump(device_id);
    let clock_json = clock.to_json();
    // A local edit supersedes any open conflict for this field.
    let _ = sqlx::query(
        "DELETE FROM sync_conflicts WHERE entity_kind = ? AND entity_id = ? AND field = ?",
    )
    .bind(entity_kind)
    .bind(entity_id)
    .bind(field)
    .execute(db)
    .await;
    // The insert below bumps `seq`; every other column is overwritten so a
    // newer local edit always wins over the stored row.
    // `seq` is the change-feed cursor: max + 1 at write time. Writes serialize
    // through SQLite's writer lock, so two writers never read the same max.
    sqlx::query(
        "INSERT INTO field_versions (entity_kind, entity_id, field, value, clock, deleted, origin, seq) \
         VALUES (?, ?, ?, ?, ?, ?, ?, (SELECT COALESCE(MAX(seq), 0) + 1 FROM field_versions)) \
         ON CONFLICT(entity_kind, entity_id, field) DO UPDATE SET \
            value = excluded.value, clock = excluded.clock, \
            deleted = excluded.deleted, origin = excluded.origin, \
            updated_at = CURRENT_TIMESTAMP, seq = excluded.seq",
    )
    .bind(entity_kind)
    .bind(entity_id)
    .bind(field)
    .bind(value)
    .bind(&clock_json)
    .bind(i64::from(deleted))
    .bind(device_id)
    .execute(db)
    .await?;
    read_field(db, entity_kind, entity_id, field)
        .await?
        .ok_or(sqlx::Error::RowNotFound)
}

/// Apply a record received from a peer.
///
/// - Local dominates or equal → ignored.
/// - Incoming dominates → stored, and its vector is merged so this device has
///   seen everything the writer had seen.
/// - Concurrent → deterministic winner stored, loser saved in
///   `sync_conflicts` so nothing is silently lost.
///
/// `origin` is kept as the device that wrote the surviving value.
pub async fn apply_remote(
    db: &SqlitePool,
    incoming: &FieldRecord,
) -> Result<ApplyOutcome, sqlx::Error> {
    let existing = read_field(
        db,
        &incoming.entity_kind,
        &incoming.entity_id,
        &incoming.field,
    )
    .await?;

    let (outcome, stored) = match &existing {
        None => (ApplyOutcome::Applied, incoming.clone()),
        Some(local) => match incoming.clock.compare(&local.clock) {
            VectorOrder::Equal | VectorOrder::Dominated => (ApplyOutcome::Ignored, local.clone()),
            VectorOrder::Dominates => {
                let mut merged = incoming.clock.clone();
                merged.merge(&local.clock);
                (
                    ApplyOutcome::Applied,
                    FieldRecord {
                        clock: merged,
                        ..incoming.clone()
                    },
                )
            }
            VectorOrder::Concurrent => {
                let mut merged = incoming.clock.clone();
                merged.merge(&local.clock);
                let (winner, loser) = if incoming_wins(incoming, local) {
                    (incoming.clone(), local.clone())
                } else {
                    (local.clone(), incoming.clone())
                };
                // Keep the losing value; the winner's device decides later
                // whether to surface or discard it.
                sqlx::query(
                    "INSERT INTO sync_conflicts \
                     (entity_kind, entity_id, field, losing_value, losing_clock, losing_origin, winning_origin) \
                     VALUES (?, ?, ?, ?, ?, ?, ?) \
                     ON CONFLICT(entity_kind, entity_id, field) DO UPDATE SET \
                        losing_value = excluded.losing_value, \
                        losing_clock = excluded.losing_clock, \
                        losing_origin = excluded.losing_origin, \
                        winning_origin = excluded.winning_origin, \
                        detected_at = CURRENT_TIMESTAMP",
                )
                .bind(&incoming.entity_kind)
                .bind(&incoming.entity_id)
                .bind(&incoming.field)
                .bind(&loser.value)
                .bind(loser.clock.to_json())
                .bind(&loser.origin)
                .bind(&winner.origin)
                .execute(db)
                .await?;
                (
                    ApplyOutcome::Conflict,
                    FieldRecord {
                        clock: merged,
                        ..winner
                    },
                )
            }
        },
    };

    if outcome != ApplyOutcome::Ignored {
        sqlx::query(
            "INSERT INTO field_versions (entity_kind, entity_id, field, value, clock, deleted, origin, seq) \
             VALUES (?, ?, ?, ?, ?, ?, ?, (SELECT COALESCE(MAX(seq), 0) + 1 FROM field_versions)) \
             ON CONFLICT(entity_kind, entity_id, field) DO UPDATE SET \
                value = excluded.value, clock = excluded.clock, \
                deleted = excluded.deleted, origin = excluded.origin, \
                updated_at = CURRENT_TIMESTAMP, seq = excluded.seq",
        )
        .bind(&stored.entity_kind)
        .bind(&stored.entity_id)
        .bind(&stored.field)
        .bind(&stored.value)
        .bind(stored.clock.to_json())
        .bind(i64::from(stored.deleted))
        .bind(&stored.origin)
        .execute(db)
        .await?;
    }
    Ok(outcome)
}

/// Records changed after `cursor`, oldest first, for the change feed.
pub async fn changes_since(
    db: &SqlitePool,
    cursor: i64,
    limit: i64,
) -> Result<Vec<FieldRecord>, sqlx::Error> {
    // (entity_kind, entity_id, field, value, clock, deleted, origin, seq)
    type Row = (String, String, String, String, String, i64, String, i64);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT entity_kind, entity_id, field, value, clock, deleted, origin, seq \
             FROM field_versions WHERE seq > ? ORDER BY seq ASC LIMIT ?",
    )
    .bind(cursor)
    .bind(limit)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(entity_kind, entity_id, field, value, clock, deleted, origin, seq)| FieldRecord {
                entity_kind,
                entity_id,
                field,
                value,
                clock: VersionVector::parse(&clock),
                deleted: deleted != 0,
                origin,
                seq,
            },
        )
        .collect())
}

/// Open conflicts (newest first), for the Settings "Sync conflicts" list.
pub async fn list_conflicts(
    db: &SqlitePool,
    limit: i64,
) -> Result<Vec<(String, String, String, String, String, String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT entity_kind, entity_id, field, losing_value, losing_clock, losing_origin, \
                winning_origin FROM sync_conflicts ORDER BY detected_at DESC, id DESC LIMIT ?",
    )
    .bind(limit)
    .fetch_all(db)
    .await
}

/// Keep one side of an open conflict: `keep_remote` stores the losing value as
/// the field's value (merged vector), otherwise the winning value stays. Either
/// way the conflict row is removed.
pub async fn resolve_conflict(
    db: &SqlitePool,
    device_id: &str,
    entity_kind: &str,
    entity_id: &str,
    field: &str,
    keep_losing: bool,
) -> Result<bool, sqlx::Error> {
    let conflict: Option<(String, String, String)> = sqlx::query_as(
        "SELECT losing_value, losing_clock, losing_origin FROM sync_conflicts \
         WHERE entity_kind = ? AND entity_id = ? AND field = ?",
    )
    .bind(entity_kind)
    .bind(entity_id)
    .bind(field)
    .fetch_optional(db)
    .await?;
    let Some((losing_value, losing_clock, _losing_origin)) = conflict else {
        return Ok(false);
    };
    if keep_losing {
        let mut clock = VersionVector::parse(&losing_clock);
        if let Some(local) = read_field(db, entity_kind, entity_id, field).await? {
            clock.merge(&local.clock);
        }
        // A resolution is itself an edit on this device.
        clock.bump(device_id);
        sqlx::query(
            "UPDATE field_versions SET value = ?, clock = ?, deleted = 0, origin = ?, \
             updated_at = CURRENT_TIMESTAMP, \
             seq = (SELECT MAX(seq) + 1 FROM field_versions) \
             WHERE entity_kind = ? AND entity_id = ? AND field = ?",
        )
        .bind(&losing_value)
        .bind(clock.to_json())
        .bind(device_id)
        .bind(entity_kind)
        .bind(entity_id)
        .bind(field)
        .execute(db)
        .await?;
    }
    sqlx::query("DELETE FROM sync_conflicts WHERE entity_kind = ? AND entity_id = ? AND field = ?")
        .bind(entity_kind)
        .bind(entity_id)
        .bind(field)
        .execute(db)
        .await?;
    Ok(true)
}

/// Shared handle for callers that only need the device id.
pub struct SyncDevice(pub Arc<str>);

impl SyncDevice {
    pub fn id(&self) -> &str {
        &self.0
    }
}

/// Value columns that replicate for each entity kind. Only user-meaningful
/// fields: technical state (paths, embeddings, scan flags) stays device-local.
const PHOTO_FIELDS: &[&str] = &[
    "is_favorite",
    "caption",
    "date_taken",
    "city",
    "state",
    "country",
];
const ALBUM_FIELDS: &[&str] = &["name"];
const PERSON_FIELDS: &[&str] = &["name"];

/// JSON form of a SQL value: text stays text, NULL becomes `null`, numbers and
/// booleans keep their type.
fn json_value(value: sqlx::sqlite::SqliteValueRef<'_>) -> String {
    use sqlx::ValueRef;
    if value.is_null() {
        return "null".to_string();
    }
    let text = <&str as sqlx::Decode<sqlx::Sqlite>>::decode(value).map(|s| s.to_string());
    match text {
        Ok(raw) => {
            // SQLite has no column types at runtime: a flag can arrive as 1,
            // an integer as "12", a caption as "12". Keep numbers numeric and
            // everything else as a JSON string.
            let trimmed = raw.trim();
            if trimmed.parse::<i64>().is_ok() || trimmed.parse::<f64>().is_ok() {
                trimmed.to_string()
            } else {
                serde_json::to_string(&raw).unwrap_or_else(|_| "\"\"".to_string())
            }
        }
        Err(_) => "null".to_string(),
    }
}

/// Capture one row's replicable fields that have no version record yet.
///
/// Idempotent: fields already tracked (locally edited or received) are never
/// re-captured, so a later capture cannot overwrite a merged value with a
/// stale column read.
async fn capture_row(
    db: &SqlitePool,
    device_id: &str,
    entity_kind: &str,
    entity_id: &str,
    table: &str,
    row_id: i64,
    fields: &[&str],
) -> Result<u32, sqlx::Error> {
    let select = fields.join(", ");
    let row: Option<sqlx::sqlite::SqliteRow> =
        sqlx::query(&format!("SELECT {select} FROM {table} WHERE id = ?"))
            .bind(row_id)
            .fetch_optional(db)
            .await?;
    let Some(row) = row else { return Ok(0) };
    let mut captured = 0;
    for (index, field) in fields.iter().enumerate() {
        let tracked: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM field_versions WHERE entity_kind = ? AND entity_id = ? AND field = ?",
        )
        .bind(entity_kind)
        .bind(entity_id)
        .bind(field)
        .fetch_optional(db)
        .await?;
        if tracked.is_some() {
            continue;
        }
        use sqlx::Row;
        let value = json_value(row.try_get_raw(index)?);
        record_local(
            db,
            device_id,
            entity_kind,
            entity_id,
            field,
            &value,
            value == "null",
        )
        .await?;
        captured += 1;
    }
    Ok(captured)
}

/// Capture the whole library (photos, albums, people) into versioned records.
/// Called once at startup; cheap after the first run because every field is
/// already tracked.
pub async fn capture_library(db: &SqlitePool, device_id: &str) {
    let photo_rows: Vec<(i64, Option<String>)> =
        match sqlx::query_as("SELECT id, uuid FROM photos WHERE is_trash = 0")
            .fetch_all(db)
            .await
        {
            Ok(rows) => rows,
            Err(_) => return,
        };
    for (id, uuid) in photo_rows {
        let entity_id = entity_id_for(uuid.as_deref().unwrap_or(&id.to_string()));
        let _ = capture_row(
            db,
            device_id,
            ENTITY_PHOTO,
            &entity_id,
            "photos",
            id,
            PHOTO_FIELDS,
        )
        .await;
    }
    let album_rows: Vec<(i64, Option<String>)> = match sqlx::query_as("SELECT id, uuid FROM albums")
        .fetch_all(db)
        .await
    {
        Ok(rows) => rows,
        Err(_) => return,
    };
    for (id, uuid) in album_rows {
        let entity_id = entity_id_for(uuid.as_deref().unwrap_or(&id.to_string()));
        let _ = capture_row(
            db,
            device_id,
            ENTITY_ALBUM,
            &entity_id,
            "albums",
            id,
            ALBUM_FIELDS,
        )
        .await;
    }
    let person_rows: Vec<(i64, Option<String>)> =
        match sqlx::query_as("SELECT id, uuid FROM people")
            .fetch_all(db)
            .await
        {
            Ok(rows) => rows,
            Err(_) => return,
        };
    for (id, uuid) in person_rows {
        let entity_id = entity_id_for(uuid.as_deref().unwrap_or(&id.to_string()));
        let _ = capture_row(
            db,
            device_id,
            ENTITY_PERSON,
            &entity_id,
            "people",
            id,
            PERSON_FIELDS,
        )
        .await;
    }
}
