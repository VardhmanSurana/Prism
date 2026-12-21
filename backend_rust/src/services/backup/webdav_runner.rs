//! Background runner for the WebDAV backup queue.
//!
//! Same shape as the Telegram runner: one upload at a time, woken by a timer,
//! by an explicit "Back up now", and scanning the library at most every five
//! minutes. It never runs unless the user enabled the destination.
//!
//! Unlike Telegram there is no caption index to encode a manifest into: the
//! remote file name *is* the index (`sha256_pN` under `prism-parts/<2 chars>/`),
//! so a restore can rebuild a file by listing that folder and fetching its
//! parts in order.

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tracing::{info, warn};

use super::{
    enqueue_candidates, is_webdav_enabled, load_webdav_config, mark_failed,
    mark_failed_permanently, next_pending, part_span, read_part, skip_orphans,
    webdav_part_path, WebdavBackupConfig, WebdavClient, WebdavError, WEBDAV,
};
use crate::db::DbPool;
use crate::AppState;

/// Wakes the runner without threading a handle through `AppState`.
static WEBDAV_WAKE: Notify = Notify::const_new();

const SCAN_INTERVAL: Duration = Duration::from_secs(300);
const IDLE_TICK: Duration = Duration::from_secs(30);
/// Minimum spacing between two uploads to the same server.
const UPLOAD_SPACING: Duration = Duration::from_secs(1);
/// Stop a run after this many consecutive non-retryable errors (bad
/// credentials, wrong URL) instead of burning through the queue.
const MAX_CONSECUTIVE_PERMANENT: u32 = 3;

pub fn wake_webdav_runner() {
    WEBDAV_WAKE.notify_one();
}

pub fn spawn_webdav_runner(state: Arc<AppState>) {
    tokio::spawn(async move {
        run_loop(state).await;
    });
}

async fn run_loop(state: Arc<AppState>) {
    let mut scan = tokio::time::interval(SCAN_INTERVAL);
    scan.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut scan_due = true;
    let mut folders_ready = false;

    loop {
        tokio::select! {
            _ = WEBDAV_WAKE.notified() => { scan_due = true; }
            _ = scan.tick() => { scan_due = true; }
            _ = tokio::time::sleep(IDLE_TICK) => {}
        }

        let master_key = *state.vault_key.read();
        let config = load_webdav_config(&state.db, &master_key).await;
        if !config.is_ready() {
            // Keep the scan pending so enabling later starts immediately.
            scan_due = true;
            folders_ready = false;
            continue;
        }

        let client = WebdavClient::new(
            &config.url,
            &config.username,
            config.password.as_deref().unwrap_or_default(),
        );

        // One MKCOL per run: 405 means "already there", so a retry is cheap
        // and a server that lost the folder heals on the next run.
        if !folders_ready {
            if let Err(error) = client.mkcol("prism-parts").await {
                if error.is_transient() {
                    warn!("WebDAV backup could not create its folder: {error}");
                    continue;
                }
                warn!("WebDAV backup folder was rejected: {error}");
            }
            folders_ready = true;
        }

        if scan_due {
            match enqueue_candidates(&state.db, &telegram_shaped(&config), WEBDAV, 100).await {
                Ok(summary) if summary.queued > 0 => info!(
                    "WebDAV backup queued {} part(s) from {} item(s)",
                    summary.queued, summary.scanned
                ),
                Ok(_) => {}
                Err(error) => warn!("WebDAV backup scan failed: {error}"),
            }
            scan_due = false;
        }

        if let Err(error) = process_pending(&state.db, &client, &config).await {
            warn!("WebDAV backup run failed: {error}");
        }
    }
}

/// The enqueue query only reads `include_videos` and the part size, so the
/// WebDAV config is adapted instead of duplicating the candidate query.
fn telegram_shaped(config: &WebdavBackupConfig) -> super::TelegramBackupConfig {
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
    client: &WebdavClient,
    config: &WebdavBackupConfig,
) -> Result<(), String> {
    skip_orphans(db, WEBDAV).await;

    let mut consecutive_permanent = 0u32;
    loop {
        // A user who turns the feature off mid-run expects it to stop now.
        if !is_webdav_enabled(db).await {
            break;
        }
        let Some(item) = next_pending(db, WEBDAV).await else {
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
                    warn!("WebDAV backup stopped on part {}: {message}", item.id);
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
    client: &WebdavClient,
    config: &WebdavBackupConfig,
    item: &super::QueuedItem,
) -> Result<(), WebdavError> {
    let path = crate::routes::photos::resolve_photo_path(&item.path)
        .ok_or_else(|| WebdavError::Io("source file is missing".to_string()))?;
    let size = item.file_size.max(0) as u64;
    let (offset, length) = part_span(size, item.part_total, item.part_index);

    let read_path = path.clone();
    let bytes = tokio::task::spawn_blocking(move || read_part(&read_path, offset, length))
        .await
        .map_err(|e| WebdavError::Io(format!("read task failed: {e}")))?
        .map_err(|e| WebdavError::Io(e.to_string()))?;
    if bytes.len() as u64 != length {
        return Err(WebdavError::Io(format!(
            "expected {length} bytes but read {}",
            bytes.len()
        )));
    }

    let remote = webdav_part_path(item);
    client.put(&remote, bytes).await?;
    mark_uploaded_webdav(db, item.id, &remote).await;
    // `config` is read for symmetry with the Telegram runner; the part size is
    // already baked into the queue rows, so a later change cannot corrupt an
    // in-flight part.
    let _ = config;
    Ok(())
}

/// Records the remote path in the same columns the Telegram runner fills, so
/// status summaries and the retry UI work for both destinations unchanged.
async fn mark_uploaded_webdav(db: &DbPool, id: i64, remote_path: &str) {
    let _ = sqlx::query(&format!(
        "UPDATE backup_items
         SET status = 'uploaded', remote_file_id = ?, uploaded_at = {}, last_error = NULL
         WHERE id = ?",
        crate::db::now()
    ))
    .bind(remote_path)
    .bind(id)
    .execute(db)
    .await;
}
