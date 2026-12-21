//! Background runner for the Telegram backup queue.
//!
//! One task, one upload at a time (the Bot API is rate limited per chat and the
//! work is network-bound). It wakes on a timer, on an explicit "Back up now",
//! and scans for new library items at most every five minutes. It never runs
//! unless the user enabled the destination.

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tracing::{info, warn};

use super::{
    enqueue_candidates, is_enabled, load_config, mark_failed, mark_failed_permanently,
    mark_uploaded, next_pending, part_span, read_part, skip_orphans, PartManifest,
    TelegramBackupConfig, TelegramClient, TelegramError, TELEGRAM,
};
use crate::db::DbPool;
use crate::AppState;

/// Wakes the runner without threading a handle through `AppState`.
static BACKUP_WAKE: Notify = Notify::const_new();

const SCAN_INTERVAL: Duration = Duration::from_secs(300);
const IDLE_TICK: Duration = Duration::from_secs(30);
/// Minimum spacing between two uploads to the same channel.
const UPLOAD_SPACING: Duration = Duration::from_secs(1);
/// Stop a run after this many consecutive non-retryable API errors (bad token,
/// wrong chat id) instead of burning through the queue.
const MAX_CONSECUTIVE_PERMANENT: u32 = 3;

pub fn wake_backup_runner() {
    BACKUP_WAKE.notify_one();
}

pub fn spawn_backup_runner(state: Arc<AppState>) {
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
            _ = BACKUP_WAKE.notified() => { scan_due = true; }
            _ = scan.tick() => { scan_due = true; }
            _ = tokio::time::sleep(IDLE_TICK) => {}
        }

        let master_key = *state.vault_key.read();
        let config = load_config(&state.db, &master_key).await;
        if !config.is_ready() {
            // Keep the scan pending so enabling later starts immediately.
            scan_due = true;
            continue;
        }

        if scan_due {
            match enqueue_candidates(&state.db, &config, TELEGRAM, 100).await {
                Ok(summary) if summary.queued > 0 => info!(
                    "Telegram backup queued {} part(s) from {} item(s)",
                    summary.queued, summary.scanned
                ),
                Ok(_) => {}
                Err(error) => warn!("Telegram backup scan failed: {error}"),
            }
            scan_due = false;
        }

        if let Err(error) = process_pending(&state.db, &config).await {
            warn!("Telegram backup run failed: {error}");
        }
    }
}

async fn process_pending(db: &DbPool, config: &TelegramBackupConfig) -> Result<(), String> {
    let token = config.bot_token.clone().unwrap_or_default();
    let client = TelegramClient::new(token);
    skip_orphans(db, TELEGRAM).await;

    let mut consecutive_permanent = 0u32;
    loop {
        // A user who turns the feature off mid-run expects it to stop now.
        if !is_enabled(db).await {
            break;
        }
        let Some(item) = next_pending(db, TELEGRAM).await else {
            break;
        };

        match upload_item(db, &client, config, &item).await {
            Ok(()) => {
                consecutive_permanent = 0;
            }
            Err(error) => {
                let message = error.to_string();
                if error.is_transient() {
                    mark_failed(db, item.id, &message).await;
                    let wait = error.retry_after().unwrap_or(3).min(600);
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                } else {
                    warn!("Telegram backup stopped on part {}: {message}", item.id);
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
    client: &TelegramClient,
    config: &TelegramBackupConfig,
    item: &super::QueuedItem,
) -> Result<(), TelegramError> {
    let path = crate::routes::photos::resolve_photo_path(&item.path)
        .ok_or_else(|| TelegramError::Io("source file is missing".to_string()))?;
    let size = item.file_size.max(0) as u64;
    let (offset, length) = part_span(size, item.part_total, item.part_index);

    let read_path = path.clone();
    let bytes = tokio::task::spawn_blocking(move || read_part(&read_path, offset, length))
        .await
        .map_err(|e| TelegramError::Io(format!("read task failed: {e}")))?
        .map_err(|e| TelegramError::Io(e.to_string()))?;
    if bytes.len() as u64 != length {
        return Err(TelegramError::Io(format!(
            "expected {length} bytes but read {}",
            bytes.len()
        )));
    }

    let file_name = if item.part_total > 1 {
        format!(
            "{}.part{:03}of{:03}",
            item.file_name,
            item.part_index + 1,
            item.part_total
        )
    } else {
        item.file_name.clone()
    };
    let caption = PartManifest::for_item(item).to_caption();
    let sent = client
        .send_document(
            &config.chat_id,
            &file_name,
            item.mime_type.as_deref(),
            bytes,
            &caption,
        )
        .await?;

    if let Some(remote_size) = sent.file_size {
        if remote_size as u64 != length {
            warn!(
                "Telegram stored {} bytes for part {} (expected {length})",
                remote_size, item.id
            );
        }
    }
    mark_uploaded(db, item.id, &sent).await;
    Ok(())
}
