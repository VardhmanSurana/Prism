pub mod listing;
pub mod metadata;
pub mod purge;
pub mod upload;
pub mod upload_session;

pub use listing::*;
pub use metadata::*;
pub use purge::*;
pub use upload::*;
pub use upload_session::*;

use crate::models::Photo;
use axum::http::StatusCode;

/// find_photo_by_id_or_uuid - Performs find photo by id or uuid.
pub async fn find_photo_by_id_or_uuid(
    db: &sqlx::SqlitePool,
    identifier: &str,
) -> Result<Photo, (StatusCode, String)> {
    let photo_opt = if let Ok(id_num) = identifier.parse::<i64>() {
        sqlx::query_as::<_, Photo>("SELECT * FROM photos WHERE id = ? OR uuid = ?")
            .bind(id_num)
            .bind(identifier)
            .fetch_optional(db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    } else {
        sqlx::query_as::<_, Photo>("SELECT * FROM photos WHERE uuid = ?")
            .bind(identifier)
            .fetch_optional(db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    };

    let mut photo = photo_opt.ok_or((StatusCode::NOT_FOUND, "Photo not found".to_string()))?;
    photo.normalize_display_fields();

    if photo.file_size.is_none() || photo.file_size == Some(0) {
        if let Some(real_path) = resolve_photo_path(&photo.path) {
            if let Ok(meta) = std::fs::metadata(&real_path) {
                let size = meta.len() as i64;
                photo.file_size = Some(size);
                let pid = photo.id;
                let db_clone = db.clone();
                tokio::spawn(async move {
                    let _ = sqlx::query("UPDATE photos SET file_size = ? WHERE id = ?")
                        .bind(size)
                        .bind(pid)
                        .execute(&db_clone)
                        .await;
                });
            }
        }
    }

    Ok(photo)
}

/// Refuses a locked photo while the vault is locked, exactly like GET
/// /photos/:id. Mutating or reading a locked photo's data must never be a way
/// around the vault, so every handler that touches one calls this.
pub async fn ensure_photo_access_allowed(
    db: &sqlx::SqlitePool,
    photo: &Photo,
) -> Result<(), (StatusCode, String)> {
    if photo.is_locked {
        let vault_initialized: Option<String> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'vault_initialized'")
                .fetch_optional(db)
                .await
                .ok()
                .flatten();

        if vault_initialized.as_deref() == Some("true")
            && !crate::services::vault_crypto::get_vault().is_unlocked()
        {
            return Err((
                StatusCode::LOCKED,
                "Vault is locked. Unlock the vault to view this photo.".to_string(),
            ));
        }
    }
    Ok(())
}
