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
    // A vaulted photo stays local: its fields are never versioned, so they can
    // never appear in the change feed a peer pulls.
    if is_vaulted_entity(db, entity_kind, entity_id).await? {
        return Err(sqlx::Error::RowNotFound);
    }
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
    // A vaulted photo is invisible to sync: no merge, no conflict, no write.
    if is_vaulted_entity(db, &incoming.entity_kind, &incoming.entity_id).await? {
        return Ok(ApplyOutcome::Ignored);
    }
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

/// Hashed entity id -> local row id, for the rows on this device. Built once
/// per batch: the feed carries hashed ids, and reversing the hash means
/// checking every row.
#[derive(Default)]
pub struct EntityMap {
    photos: std::collections::HashMap<String, i64>,
    albums: std::collections::HashMap<String, i64>,
}

impl EntityMap {
    pub fn photo(&self, entity_id: &str) -> Option<i64> {
        self.photos.get(entity_id).copied()
    }

    pub fn album(&self, entity_id: &str) -> Option<i64> {
        self.albums.get(entity_id).copied()
    }
}

/// Index the library's photos and albums by their sync entity id.
pub async fn entity_map(db: &SqlitePool) -> Result<EntityMap, sqlx::Error> {
    let mut map = EntityMap::default();
    let photos: Vec<(i64, Option<String>)> = sqlx::query_as("SELECT id, uuid FROM photos")
        .fetch_all(db)
        .await?;
    for (id, uuid) in photos {
        map.photos.insert(
            entity_id_for(uuid.as_deref().unwrap_or(&id.to_string())),
            id,
        );
    }
    let albums: Vec<(i64, Option<String>)> = sqlx::query_as("SELECT id, uuid FROM albums")
        .fetch_all(db)
        .await?;
    for (id, uuid) in albums {
        map.albums.insert(
            entity_id_for(uuid.as_deref().unwrap_or(&id.to_string())),
            id,
        );
    }
    Ok(map)
}

/// Write a merged field into the library column it mirrors, so a value another
/// device won actually shows up here. Only replicated fields with a column are
/// handled; anything else is a no-op.
///
/// Runs after a merge decided which value survives (push or conflict
/// resolution): the versioned record is the source of truth and the column
/// follows it, never the other way around.
pub async fn apply_to_library(
    db: &SqlitePool,
    map: &EntityMap,
    record: &FieldRecord,
) -> Result<(), sqlx::Error> {
    if record.deleted {
        return Ok(());
    }
    if record.entity_kind == ENTITY_PHOTO {
        let Some(photo_id) = map.photo(&record.entity_id) else {
            return Ok(());
        };
        // A vaulted photo never takes a peer's value.
        if is_vaulted_entity(db, &record.entity_kind, &record.entity_id).await? {
            return Ok(());
        }
        match record.field.as_str() {
            "is_favorite" => {
                let favorite = matches!(record.value.as_str(), "1" | "true" | "\"true\"");
                sqlx::query("UPDATE photos SET is_favorite = ? WHERE id = ?")
                    .bind(favorite)
                    .bind(photo_id)
                    .execute(db)
                    .await?;
            }
            "caption" => {
                let text: Option<String> = serde_json::from_str(&record.value).ok().flatten();
                sqlx::query("UPDATE photos SET caption = ? WHERE id = ?")
                    .bind(text)
                    .bind(photo_id)
                    .execute(db)
                    .await?;
            }
            // The edit recipe (adjustments_json) is a JSON object; a merged
            // value from a peer replaces the local one so the same crop, tone
            // and mask stack shows up on every device.
            "adjustments" => {
                sqlx::query("UPDATE photos SET adjustments_json = ? WHERE id = ?")
                    .bind(&record.value)
                    .bind(photo_id)
                    .execute(db)
                    .await?;
            }
            // The whole bounded undo/redo stack travels as one field: the value
            // is `{ history: [...], current_index: n }` with `imageSrc` already
            // stripped by the writer.
            "edit_history" => {
                #[derive(serde::Deserialize)]
                struct HistoryValue {
                    history: serde_json::Value,
                    #[serde(default)]
                    current_index: i64,
                }
                if let Ok(parsed) = serde_json::from_str::<HistoryValue>(&record.value) {
                    if parsed.history.is_array() {
                        crate::services::edit_history::upsert(
                            db,
                            photo_id,
                            &parsed.history.to_string(),
                            parsed.current_index,
                        )
                        .await?;
                    }
                }
            }
            // Tags share the vision analyzer's column; the value is the JSON
            // array string the tags endpoint stores.
            "tags" => {
                let tags: Vec<String> = serde_json::from_str(&record.value).unwrap_or_default();
                sqlx::query("UPDATE photos SET auto_tags = ? WHERE id = ?")
                    .bind(serde_json::to_string(&tags).unwrap_or_else(|_| "[]".to_string()))
                    .bind(photo_id)
                    .execute(db)
                    .await?;
            }
            // People are links, not a column: replace the photo's rows with
            // the listed names, keeping an existing face box per person.
            "people" => {
                let names: Vec<String> = serde_json::from_str(&record.value).unwrap_or_default();
                let mut tx = crate::db::begin_write(db).await?;
                let mut person_ids = Vec::new();
                for name in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
                    let existing: Option<i64> =
                        sqlx::query_scalar("SELECT id FROM people WHERE name = ?")
                            .bind(name)
                            .fetch_optional(&mut *tx)
                            .await?;
                    let pid = match existing {
                        Some(pid) => pid,
                        None => {
                            let uuid = uuid::Uuid::new_v4().to_string();
                            let res = sqlx::query("INSERT INTO people (uuid, name) VALUES (?, ?)")
                                .bind(uuid)
                                .bind(name)
                                .execute(&mut *tx)
                                .await?;
                            crate::db::last_insert_id(&res)
                        }
                    };
                    person_ids.push(pid);
                }
                if person_ids.is_empty() {
                    sqlx::query("DELETE FROM photo_people WHERE photo_id = ?")
                        .bind(photo_id)
                        .execute(&mut *tx)
                        .await?;
                } else {
                    let placeholders = std::iter::repeat_n("?", person_ids.len())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let sql = format!(
                        "DELETE FROM photo_people WHERE photo_id = ? AND person_id NOT IN ({placeholders})"
                    );
                    let mut q = sqlx::query(&sql).bind(photo_id);
                    for pid in &person_ids {
                        q = q.bind(pid);
                    }
                    q.execute(&mut *tx).await?;
                    for pid in &person_ids {
                        sqlx::query(&crate::db::insert_ignore(
                            "INSERT OR IGNORE INTO photo_people (photo_id, person_id, confidence) VALUES (?, ?, 1.0)",
                        ))
                        .bind(photo_id)
                        .bind(pid)
                        .execute(&mut *tx)
                        .await?;
                    }
                }
                tx.commit().await?;
            }
            _ => {}
        }
    } else if record.entity_kind == ENTITY_ALBUM && record.field == "name" {
        if let Some(album_id) = map.album(&record.entity_id) {
            let name: Option<String> = serde_json::from_str(&record.value).ok().flatten();
            if let Some(name) = name {
                sqlx::query("UPDATE albums SET name = ? WHERE id = ?")
                    .bind(name)
                    .bind(album_id)
                    .execute(db)
                    .await?;
            }
        }
    }
    Ok(())
}

/// Drop every versioned record and conflict for one entity. Used when a photo
/// enters the vault: a locked item is invisible to sync, so its fields must
/// not remain in the change feed a peer pulls.
pub async fn purge_entity(
    db: &SqlitePool,
    entity_kind: &str,
    entity_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM field_versions WHERE entity_kind = ? AND entity_id = ?")
        .bind(entity_kind)
        .bind(entity_id)
        .execute(db)
        .await?;
    sqlx::query("DELETE FROM sync_conflicts WHERE entity_kind = ? AND entity_id = ?")
        .bind(entity_kind)
        .bind(entity_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Entity ids of photos that live in the vault (locked). Their fields never
/// leave this device and never accept a peer's value: a locked item is
/// invisible to sync on both sides, exactly as the phone treats it.
pub async fn vaulted_entity_ids(
    db: &SqlitePool,
) -> Result<std::collections::HashSet<String>, sqlx::Error> {
    let locked: Vec<(i64, Option<String>)> =
        sqlx::query_as("SELECT id, uuid FROM photos WHERE is_locked = 1")
            .fetch_all(db)
            .await?;
    Ok(locked
        .into_iter()
        .map(|(id, uuid)| entity_id_for(uuid.as_deref().unwrap_or(&id.to_string())))
        .collect())
}

/// True when this entity is a vaulted photo, so a caller can skip it.
pub async fn is_vaulted_entity(
    db: &SqlitePool,
    entity_kind: &str,
    entity_id: &str,
) -> Result<bool, sqlx::Error> {
    if entity_kind != ENTITY_PHOTO {
        return Ok(false);
    }
    Ok(vaulted_entity_ids(db).await?.contains(entity_id))
}

/// Records changed after `cursor`, oldest first, for the change feed.
///
/// Vaulted photos are excluded: their fields never leave this device.
pub async fn changes_since(
    db: &SqlitePool,
    cursor: i64,
    limit: i64,
) -> Result<Vec<FieldRecord>, sqlx::Error> {
    // (entity_kind, entity_id, field, value, clock, deleted, origin, seq)
    type Row = (String, String, String, String, String, i64, String, i64);
    let vaulted = vaulted_entity_ids(db).await?;
    // The exclusion is in SQL so LIMIT and the cursor stay exact: filtering
    // after the fetch would silently shorten a page at a vaulted boundary.
    let mut sql = String::from(
        "SELECT entity_kind, entity_id, field, value, clock, deleted, origin, seq \
         FROM field_versions WHERE seq > ?",
    );
    if !vaulted.is_empty() {
        sql.push_str(" AND entity_id NOT IN (");
        sql.push_str(&vec!["?"; vaulted.len()].join(", "));
        sql.push(')');
    }
    sql.push_str(" ORDER BY seq ASC LIMIT ?");
    let mut query = sqlx::query_as::<_, Row>(&sql).bind(cursor);
    for id in &vaulted {
        query = query.bind(id);
    }
    let rows = query.bind(limit).fetch_all(db).await?;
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
