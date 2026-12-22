//! One-click restore from the S3 / WebDAV backup queues.
//!
//! Parts are fetched in `part_index` order, concatenated into
//! `uploads/.restore/<sha>.part`, and hashed **before** the file is renamed
//! into the library. A bad hash never becomes a photo. Restores are resumable:
//! a failed part leaves its bytes on disk for the next run, and already
//! restored files are skipped by their `content_sha256`.

use serde::Serialize;
use sqlx::FromRow;
use std::path::Path;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use super::{load_s3_config, load_webdav_config, S3Client, WebdavClient, S3, WEBDAV};
use crate::db::DbPool;
use crate::AppState;

#[derive(Debug, Serialize, FromRow)]
pub struct RestorePlanItem {
    pub content_sha256: String,
    pub file_name: String,
    pub mime_type: Option<String>,
    pub file_size: i64,
    pub part_total: i64,
    pub parts_uploaded: i64,
    pub already_present: bool,
}

#[derive(Debug, Serialize, FromRow)]
pub struct RestoreJob {
    pub id: i64,
    pub destination: String,
    pub status: String,
    pub total: i64,
    pub done: i64,
    pub skipped: i64,
    pub failed: i64,
    pub bytes_restored: i64,
    pub current_file: Option<String>,
    pub last_error: Option<String>,
    pub cancel_requested: bool,
}

#[derive(Debug, Serialize)]
pub struct RestoreOutcome {
    pub sha256: String,
    pub photo_id: Option<i64>,
    pub skipped: bool,
    pub bytes: i64,
    pub error: Option<String>,
}

/// Files backed up to one destination, grouped by content hash.
pub async fn plan(db: &DbPool, destination: &str) -> Result<Vec<RestorePlanItem>, String> {
    let rows: Vec<(String, String, Option<String>, i64, i64, i64)> = sqlx::query_as(
        "SELECT content_sha256, MIN(file_name), MIN(mime_type), MAX(file_size), \
                MAX(part_total), SUM(CASE WHEN status = 'uploaded' THEN 1 ELSE 0 END) \
         FROM backup_items WHERE destination = ? \
         GROUP BY content_sha256 ORDER BY MIN(id)",
    )
    .bind(destination)
    .fetch_all(db)
    .await
    .map_err(|e| e.to_string())?;

    let mut out = Vec::with_capacity(rows.len());
    for (sha, file_name, mime_type, file_size, part_total, parts_uploaded) in rows {
        let present: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM photos WHERE content_sha256 = ?",
        )
        .bind(&sha)
        .fetch_one(db)
        .await
        .unwrap_or(0);
        out.push(RestorePlanItem {
            content_sha256: sha,
            file_name,
            mime_type,
            file_size,
            part_total,
            parts_uploaded,
            already_present: present > 0,
        });
    }
    Ok(out)
}

/// Testable handle to either backup destination.
pub enum Client {
    S3(S3Client),
    Webdav(WebdavClient),
}

impl Client {
    async fn get(&self, remote: &str) -> Result<Vec<u8>, String> {
        match self {
            Self::S3(client) => client.get(remote).await.map_err(|e| e.to_string()),
            Self::Webdav(client) => client.get(remote).await.map_err(|e| e.to_string()),
        }
    }
}

async fn client_for(state: &AppState, destination: &str) -> Result<Client, String> {
    let master_key = *state.vault_key.read();
    match destination {
        S3 => {
            let config = load_s3_config(&state.db, &master_key).await;
            config
                .client()
                .map(Client::S3)
                .ok_or_else(|| "S3 backup is not configured.".to_string())
        }
        WEBDAV => {
            let config = load_webdav_config(&state.db, &master_key).await;
            config
                .client()
                .map(Client::Webdav)
                .ok_or_else(|| "WebDAV backup is not configured.".to_string())
        }
        other => Err(format!("Unsupported backup destination: {other}")),
    }
}

/// Starts a restore job in the background and returns its id for polling.
pub async fn start(
    state: Arc<AppState>,
    destination: String,
    only_sha: Option<String>,
) -> Result<i64, String> {
    if destination != S3 && destination != WEBDAV {
        return Err(format!("Unsupported backup destination: {destination}"));
    }
    let client = client_for(&state, &destination).await?;
    let plan = plan(&state.db, &destination).await?;
    let selected: Vec<String> = plan
        .into_iter()
        .filter(|item| !item.already_present)
        .filter(|item| item.part_total > 0 && item.parts_uploaded >= item.part_total)
        .filter(|item| only_sha.as_deref().is_none_or(|sha| sha == item.content_sha256))
        .map(|item| item.content_sha256)
        .collect();
    if selected.is_empty() {
        return Err("Nothing to restore: every backed-up file is already in the library.".into());
    }

    let result = sqlx::query(
        "INSERT INTO backup_restore_jobs (destination, total) VALUES (?, ?)",
    )
    .bind(&destination)
    .bind(selected.len() as i64)
    .execute(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    let job_id = crate::db::last_insert_id(&result);
    tokio::spawn(run_job(state, job_id, destination, client, selected));
    Ok(job_id)
}

pub async fn job(db: &DbPool, id: i64) -> Result<RestoreJob, String> {
    sqlx::query_as::<_, RestoreJob>("SELECT * FROM backup_restore_jobs WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Restore job not found".to_string())
}

/// Asks a running job to stop after the current file.
pub async fn cancel(db: &DbPool, id: i64) -> Result<RestoreJob, String> {
    sqlx::query(&format!(
        "UPDATE backup_restore_jobs SET cancel_requested = 1, updated_at = {} WHERE id = ?",
        crate::db::now()
    ))
    .bind(id)
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    job(db, id).await
}

async fn run_job(
    state: Arc<AppState>,
    job_id: i64,
    destination: String,
    client: Client,
    selected: Vec<String>,
) {
    let upload_dir = state.config.upload_dir.clone();
    let thumbs_dir = state.config.thumbnails_dir.clone();
    let thumb_quality = state.config.thumb_quality.clone();
    let mut failed = 0i64;
    let last_error = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));

    for sha in &selected {
        let current = job(&state.db, job_id).await;
        if current.as_ref().is_ok_and(|j| j.cancel_requested) {
            break;
        }
        let _ = sqlx::query(&format!(
            "UPDATE backup_restore_jobs SET current_file = ?, updated_at = {} WHERE id = ?",
            crate::db::now()
        ))
        .bind(sha)
        .bind(job_id)
        .execute(&state.db)
        .await;

        match restore_one(
            &state.db,
            &client,
            &destination,
            &upload_dir,
            &thumbs_dir,
            &thumb_quality,
            sha,
        )
        .await
        {
            Ok(outcome) => {
                if let Some(error) = outcome.error {
                    failed += 1;
                    *last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
                } else if !outcome.skipped {
                    let _ = sqlx::query(&format!(
                        "UPDATE backup_restore_jobs \
                         SET done = done + 1, bytes_restored = bytes_restored + ?, updated_at = {} \
                         WHERE id = ?",
                        crate::db::now()
                    ))
                    .bind(outcome.bytes)
                    .bind(job_id)
                    .execute(&state.db)
                    .await;
                } else {
                    let _ = sqlx::query(&format!(
                        "UPDATE backup_restore_jobs SET skipped = skipped + 1, updated_at = {} WHERE id = ?",
                        crate::db::now()
                    ))
                    .bind(job_id)
                    .execute(&state.db)
                    .await;
                }
            }
            Err(error) => {
                failed += 1;
                *last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
            }
        }
    }

    let cancelled = job(&state.db, job_id)
        .await
        .is_ok_and(|j| j.cancel_requested);
    let status = if cancelled {
        "cancelled"
    } else if failed > 0 {
        "failed"
    } else {
        "completed"
    };
    let error = last_error.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let _ = sqlx::query(&format!(
        "UPDATE backup_restore_jobs SET status = ?, failed = ?, last_error = ?, updated_at = {} WHERE id = ?",
        crate::db::now()
    ))
    .bind(status)
    .bind(failed)
    .bind(error)
    .bind(job_id)
    .execute(&state.db)
    .await;
}

/// Restores one content hash. Pure enough to be driven by a test server.
pub async fn restore_one(
    db: &DbPool,
    client: &Client,
    destination: &str,
    upload_dir: &Path,
    thumbs_dir: &Path,
    thumb_quality: &str,
    sha: &str,
) -> Result<RestoreOutcome, String> {
    let present: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM photos WHERE content_sha256 = ?")
        .bind(sha)
        .fetch_one(db)
        .await
        .unwrap_or(0);
    if present > 0 {
        return Ok(RestoreOutcome {
            sha256: sha.to_string(),
            photo_id: None,
            skipped: true,
            bytes: 0,
            error: None,
        });
    }

    let parts: Vec<(i64, String, String, Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT part_index, remote_file_id, file_name, mime_type, file_size, part_total \
         FROM backup_items \
         WHERE destination = ? AND content_sha256 = ? AND status = 'uploaded' \
         ORDER BY part_index ASC",
    )
    .bind(destination)
    .bind(sha)
    .fetch_all(db)
    .await
    .map_err(|e| e.to_string())?;
    if parts.is_empty() {
        return Ok(RestoreOutcome {
            sha256: sha.to_string(),
            photo_id: None,
            skipped: false,
            bytes: 0,
            error: Some("No uploaded parts found for this file.".to_string()),
        });
    }

    let (first_index, file_name, mime_type, file_size, part_total) = (
        parts[0].0,
        parts[0].2.clone(),
        parts[0].3.clone(),
        parts[0].4,
        parts[0].5,
    );
    let expected: Vec<i64> = (0..part_total).collect();
    let actual: Vec<i64> = parts.iter().map(|p| p.0).collect();
    if first_index != 0 || actual != expected {
        return Ok(RestoreOutcome {
            sha256: sha.to_string(),
            photo_id: None,
            skipped: false,
            bytes: 0,
            error: Some(format!("Missing parts: expected {part_total}, got {}.", parts.len())),
        });
    }

    let restore_dir = upload_dir.join(".restore");
    tokio::fs::create_dir_all(&restore_dir)
        .await
        .map_err(|e| e.to_string())?;
    let partial = restore_dir.join(format!("{sha}.part"));
    // A previous failed run may have left a partial; always rebuild from zero
    // so a stale tail cannot be mistaken for fresh bytes.
    let mut file = tokio::fs::File::create(&partial)
        .await
        .map_err(|e| e.to_string())?;
    let mut written = 0i64;
    for (_, remote, _, _, _, _) in &parts {
        let bytes = client.get(remote).await?;
        file.write_all(&bytes).await.map_err(|e| e.to_string())?;
        written += bytes.len() as i64;
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);

    let (digest, size) = match super::hash_file(&partial) {
        Ok(pair) => pair,
        Err(e) => return Err(format!("Could not hash restored file: {e}")),
    };
    if digest != sha || (file_size > 0 && size as i64 != file_size) {
        let _ = tokio::fs::remove_file(&partial).await;
        return Ok(RestoreOutcome {
            sha256: sha.to_string(),
            photo_id: None,
            skipped: false,
            bytes: 0,
            error: Some(format!(
                "Hash mismatch: backup says {sha}, restored bytes hashed to {digest}."
            )),
        });
    }

    // Never overwrite an existing library file.
    let final_name = unique_name(upload_dir, &file_name);
    let final_path = upload_dir.join(&final_name);
    tokio::fs::rename(&partial, &final_path)
        .await
        .map_err(|e| e.to_string())?;

    let photo_id = match insert_restored_photo(
        db,
        thumbs_dir,
        thumb_quality,
        &final_path,
        &final_name,
        mime_type.as_deref(),
        size,
        sha,
    )
    .await
    {
        Ok(id) => Some(id),
        Err(error) => {
            // Keep the file on disk; the row can be inserted again.
            return Ok(RestoreOutcome {
                sha256: sha.to_string(),
                photo_id: None,
                skipped: false,
                bytes: 0,
                error: Some(error),
            });
        }
    };

    let _ = sqlx::query(
        "UPDATE backup_items SET status = 'restored', last_error = NULL \
         WHERE destination = ? AND content_sha256 = ?",
    )
    .bind(destination)
    .bind(sha)
    .execute(db)
    .await;

    Ok(RestoreOutcome {
        sha256: sha.to_string(),
        photo_id,
        skipped: false,
        bytes: written,
        error: None,
    })
}

/// Adds a numeric suffix until the target name is free.
pub fn unique_name(dir: &Path, name: &str) -> String {
    let clean = Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("restored.bin");
    if !dir.join(clean).exists() {
        return clean.to_string();
    }
    let stem = Path::new(clean)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("restored");
    let ext = Path::new(clean)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    for n in 1..10_000 {
        let candidate = format!("{stem}_{n}{ext}");
        if !dir.join(&candidate).exists() {
            return candidate;
        }
    }
    format!("{stem}_{}{ext}", Uuid::new_v4().simple())
}

async fn insert_restored_photo(
    db: &DbPool,
    thumbs_dir: &Path,
    thumb_quality: &str,
    path: &Path,
    filename: &str,
    mime_type: Option<&str>,
    size: u64,
    sha: &str,
) -> Result<i64, String> {
    let is_video = mime_type.is_some_and(|m| m.starts_with("video/"));
    let path_str = path.to_string_lossy().to_string();
    let mime = mime_type
        .map(str::to_string)
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let now = chrono::Utc::now().to_rfc3339();
    let uuid = Uuid::new_v4().to_string();

    let result = sqlx::query(
        "INSERT INTO photos \
         (uuid, filename, path, width, height, aspect_ratio, date_taken, date, upload_date, \
          file_type, mime_type, file_size, hash, content_sha256) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&uuid)
    .bind(filename)
    .bind(&path_str)
    .bind(1i32)
    .bind(1i32)
    .bind(1.0f64)
    .bind(&now)
    .bind(&now)
    .bind(&now)
    .bind(if is_video { "video" } else { "image" })
    .bind(&mime)
    .bind(size as i64)
    .bind(sha)
    .bind(sha)
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    let id = crate::db::last_insert_id(&result);

    let src = path.to_path_buf();
    let thumb_dir = thumbs_dir.to_path_buf();
    let quality = thumb_quality.to_string();
    let video = is_video;
    tokio::task::spawn_blocking(move || {
        let result = if video {
            crate::services::video_thumb::generate_video_thumbnail_with_duration(
                &src, &thumb_dir, id, 400, Some(&quality), None,
            )
        } else {
            crate::services::thumbnail::generate_thumbnail(&src, &thumb_dir, id, 400, Some(&quality))
        };
        if let Err(error) = result {
            tracing::warn!("Restore thumbnail failed for photo {id}: {error}");
        }
    });
    crate::services::worker::enqueue_photo(db, id).await;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_name_never_overwrites_an_existing_file() {
        let dir = std::env::temp_dir().join(format!("prism-restore-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("photo.jpg"), b"x").unwrap();
        assert_eq!(unique_name(&dir, "photo.jpg"), "photo_1.jpg");
        std::fs::write(dir.join("photo_1.jpg"), b"x").unwrap();
        assert_eq!(unique_name(&dir, "photo.jpg"), "photo_2.jpg");
        // Path traversal in a backup filename cannot escape the upload dir.
        assert_eq!(unique_name(&dir, "../../etc/passwd"), "passwd");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
