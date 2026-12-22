//! Background runner for the S3-compatible backup queue.
//!
//! Same shape as the Telegram and WebDAV runners: one upload at a time, woken
//! by a timer, by an explicit "Back up now", and scanning the library at most
//! every five minutes. It never runs unless the user enabled the destination.
//!
//! There is no folder to create: object keys are
//! `<prefix>/<sha prefix>/<sha256>_pN`, so a restore can rebuild a file from
//! the key alone.

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tracing::{info, warn};

use super::{
    enqueue_candidates, is_s3_enabled, load_s3_config, mark_failed, mark_failed_permanently,
    next_pending, part_span, read_part, s3_part_path, skip_orphans, S3BackupConfig, S3Client,
    S3Error, S3,
};
use crate::db::DbPool;
use crate::AppState;

/// Wakes the runner without threading a handle through `AppState`.
static S3_WAKE: Notify = Notify::const_new();

const SCAN_INTERVAL: Duration = Duration::from_secs(300);
const IDLE_TICK: Duration = Duration::from_secs(30);
/// Minimum spacing between two uploads to the same bucket.
const UPLOAD_SPACING: Duration = Duration::from_secs(1);
/// Stop a run after this many consecutive non-retryable errors (bad
/// credentials, wrong bucket) instead of burning through the queue.
const MAX_CONSECUTIVE_PERMANENT: u32 = 3;

pub fn wake_s3_runner() {
    S3_WAKE.notify_one();
}

pub fn spawn_s3_runner(state: Arc<AppState>) {
    tokio::spawn(async move {
        run_loop(state).await;
    });
}

async fn run_loop(state: Arc<AppState>) {
    let mut scan = tokio::time::interval(SCAN_INTERVAL);
    scan.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut scan_due = true;

    loop {
        tokio::select! {
            _ = S3_WAKE.notified() => { scan_due = true; }
            _ = scan.tick() => { scan_due = true; }
            _ = tokio::time::sleep(IDLE_TICK) => {}
        }

        let master_key = *state.vault_key.read();
        let config = load_s3_config(&state.db, &master_key).await;
        if !config.is_ready() {
            // Keep the scan pending so enabling later starts immediately.
            scan_due = true;
            continue;
        }

        let Some(client) = config.client() else {
            scan_due = true;
            continue;
        };

        if scan_due {
            match enqueue_candidates(&state.db, &telegram_shaped(&config), S3, 100).await {
                Ok(summary) if summary.queued > 0 => info!(
                    "S3 backup queued {} part(s) from {} item(s)",
                    summary.queued, summary.scanned
                ),
                Ok(_) => {}
                Err(error) => warn!("S3 backup scan failed: {error}"),
            }
            scan_due = false;
        }

        if let Err(error) = process_pending(&state.db, &client, &config).await {
            warn!("S3 backup run failed: {error}");
        }
    }
}

/// The enqueue query only reads `include_videos` and the part size, so the S3
/// config is adapted instead of duplicating the candidate query.
fn telegram_shaped(config: &S3BackupConfig) -> super::TelegramBackupConfig {
    super::TelegramBackupConfig {
        enabled: config.enabled,
        chat_id: String::new(),
        bot_token: None,
        max_upload_mb: config.max_upload_mb,
        include_videos: config.include_videos,
    }
}

async fn process_pending(
    db: &DbPool,
    client: &S3Client,
    config: &S3BackupConfig,
) -> Result<(), String> {
    skip_orphans(db, S3).await;

    let mut consecutive_permanent = 0u32;
    loop {
        // A user who turns the feature off mid-run expects it to stop now.
        if !is_s3_enabled(db).await {
            break;
        }
        let Some(item) = next_pending(db, S3).await else {
            break;
        };

        match upload_item(db, client, config, &item).await {
            Ok(()) => {
                consecutive_permanent = 0;
            }
            Err(error) => {
                let message = error.to_string();
                if error.is_transient() {
                    mark_failed(db, item.id, &message).await;
                    tokio::time::sleep(Duration::from_secs(3)).await;
                } else {
                    warn!("S3 backup stopped on part {}: {message}", item.id);
                    mark_failed_permanently(db, item.id, &message).await;
                    consecutive_permanent += 1;
                    if consecutive_permanent >= MAX_CONSECUTIVE_PERMANENT {
                        break;
                    }
                }
            }
        }
        tokio::time::sleep(UPLOAD_SPACING).await;
    }
    Ok(())
}

async fn upload_item(
    db: &DbPool,
    client: &S3Client,
    config: &S3BackupConfig,
    item: &super::QueuedItem,
) -> Result<(), S3Error> {
    let path = crate::routes::photos::resolve_photo_path(&item.path)
        .ok_or_else(|| S3Error::Io("source file is missing".to_string()))?;
    let size = item.file_size.max(0) as u64;
    let (offset, length) = part_span(size, item.part_total, item.part_index);

    let read_path = path.clone();
    let bytes = tokio::task::spawn_blocking(move || read_part(&read_path, offset, length))
        .await
        .map_err(|e| S3Error::Io(format!("read task failed: {e}")))?
        .map_err(|e| S3Error::Io(e.to_string()))?;
    if bytes.len() as u64 != length {
        return Err(S3Error::Io(format!(
            "expected {length} bytes but read {}",
            bytes.len()
        )));
    }

    let remote = s3_part_path(item, &config.prefix);
    client.put(&remote, bytes).await?;
    mark_uploaded_s3(db, item.id, &remote).await;
    Ok(())
}

/// Records the object key in the same columns the other runners fill, so status
/// summaries and the retry UI work for every destination unchanged.
async fn mark_uploaded_s3(db: &DbPool, id: i64, remote_key: &str) {
    let _ = sqlx::query(&format!(
        "UPDATE backup_items
         SET status = 'uploaded', remote_file_id = ?, uploaded_at = {}, last_error = NULL
         WHERE id = ?",
        crate::db::now()
    ))
    .bind(remote_key)
    .bind(id)
    .execute(db)
    .await;
}
