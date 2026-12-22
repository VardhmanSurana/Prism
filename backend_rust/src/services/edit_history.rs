//! Persisted undo/redo timeline for the image editor.
//!
//! The editor keeps a bounded stack of `HistoryEntry` values in memory (see
//! `frontend/components/Editor/ImageEditor/history.ts`). This module stores the
//! same list per photo so reopening a photo restores its timeline, and exposes
//! it to multi-master sync as one versioned field (`edit_history`).
//!
//! Entries are stored with `imageSrc` stripped: blob URLs die with the browser
//! session, so the client re-attaches the live source when it loads the stack.

use crate::db::DbPool;

/// One stored timeline row.
pub struct StoredHistory {
    /// JSON array of history entries, without `imageSrc`.
    pub history_json: String,
    pub current_index: i64,
}

/// Loads a photo's timeline, if it has one.
pub async fn load(db: &DbPool, photo_id: i64) -> Result<Option<StoredHistory>, sqlx::Error> {
    let row: Option<(String, i64)> =
        sqlx::query_as("SELECT history, current_index FROM photo_edit_history WHERE photo_id = ?")
            .bind(photo_id)
            .fetch_optional(db)
            .await?;
    Ok(row.map(|(history_json, current_index)| StoredHistory {
        history_json,
        current_index,
    }))
}

/// Replaces a photo's timeline. Last writer wins; peers exchange the stack as
/// one field, so two divergent undo stacks are never interleaved.
pub async fn upsert(
    db: &DbPool,
    photo_id: i64,
    history_json: &str,
    current_index: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO photo_edit_history (photo_id, history, current_index, updated_at) \
         VALUES (?, ?, ?, ?) \
         ON CONFLICT(photo_id) DO UPDATE SET \
            history = excluded.history, \
            current_index = excluded.current_index, \
            updated_at = excluded.updated_at",
    )
    .bind(photo_id)
    .bind(history_json)
    .bind(current_index)
    .bind(crate::db::now())
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{load, upsert};
    use crate::db::init_db;

    async fn photo_id(db: &crate::db::DbPool) -> i64 {
        let res = sqlx::query(
            "INSERT INTO photos (path, filename, uuid, file_size, width, height, aspect_ratio) \
             VALUES ('/tmp/a.jpg', 'a.jpg', 'u1', 1, 4, 3, 1.333)",
        )
        .execute(db)
        .await
        .unwrap();
        crate::db::last_insert_id(&res)
    }

    #[tokio::test]
    async fn timeline_round_trips_and_replaces() {
        let db = init_db("sqlite::memory:").await.unwrap();
        let id = photo_id(&db).await;

        assert!(load(&db, id).await.unwrap().is_none());

        upsert(&db, id, r#"[{"type":"initial"}]"#, 0).await.unwrap();
        let stored = load(&db, id).await.unwrap().unwrap();
        assert_eq!(stored.history_json, r#"[{"type":"initial"}]"#);
        assert_eq!(stored.current_index, 0);

        upsert(&db, id, r#"[{"type":"initial"},{"type":"adjust"}]"#, 1)
            .await
            .unwrap();
        let stored = load(&db, id).await.unwrap().unwrap();
        assert_eq!(stored.current_index, 1);
        assert!(stored.history_json.contains("adjust"));

        let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photo_edit_history")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(rows, 1, "upsert must not duplicate the row");
    }
}
