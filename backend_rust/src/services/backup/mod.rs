//! Opt-in Telegram backup: settings, durable upload queue and file planning.
//!
//! Nothing here runs unless the user explicitly enables the destination in
//! Settings. Originals are uploaded as documents (byte-for-byte) into a
//! private channel; files larger than one Bot API download are split into
//! parts that share a sha256 and are reassembled in order.

pub mod restore;
pub mod runner;
pub mod s3;
pub mod s3_runner;
pub mod telegram;
pub mod webdav;
pub mod webdav_runner;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::FromRow;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use tracing::warn;

use crate::db::DbPool;
use crate::services::secrets;
use telegram::MAX_UPLOAD_MB;

pub use runner::spawn_backup_runner;
pub use s3::{S3Client, S3Error};
pub use s3_runner::{spawn_s3_runner, wake_s3_runner};
pub use telegram::{TelegramClient, TelegramError};
pub use webdav::{WebdavClient, WebdavError};
pub use webdav_runner::{spawn_webdav_runner, wake_webdav_runner};

/// Queue rows are keyed by destination; Telegram is the default one.
pub const TELEGRAM: &str = "telegram";
pub const WEBDAV: &str = "webdav";
pub const S3: &str = "s3";

/// Vault key for the bot token; the token is never stored in plain settings.
pub const TOKEN_SECRET: &str = "telegram_bot_token";

const SETTING_ENABLED: &str = "telegram_backup_enabled";
const SETTING_CHAT_ID: &str = "telegram_backup_chat_id";
const SETTING_MAX_MB: &str = "telegram_backup_max_upload_mb";
const SETTING_INCLUDE_VIDEOS: &str = "telegram_backup_include_videos";

/// WebDAV destination; the password is stored in the vault like the bot token.
pub const WEBDAV_PASSWORD_SECRET: &str = "webdav_backup_password";
const WEBDAV_SETTING_ENABLED: &str = "webdav_backup_enabled";
const WEBDAV_SETTING_URL: &str = "webdav_backup_url";
const WEBDAV_SETTING_USERNAME: &str = "webdav_backup_username";
const WEBDAV_SETTING_MAX_MB: &str = "webdav_backup_max_upload_mb";
const WEBDAV_SETTING_INCLUDE_VIDEOS: &str = "webdav_backup_include_videos";

/// Maximum upload attempts per part before it is parked as `failed`.
pub const MAX_ATTEMPTS: i64 = 5;

#[derive(Debug, Clone)]
pub struct TelegramBackupConfig {
    pub enabled: bool,
    pub chat_id: String,
    pub bot_token: Option<String>,
    pub max_upload_mb: u32,
    pub include_videos: bool,
}

impl TelegramBackupConfig {
    /// Enabled *and* configured: the only state in which uploads may run.
    pub fn is_ready(&self) -> bool {
        self.enabled
            && !self.chat_id.trim().is_empty()
            && self
                .bot_token
                .as_deref()
                .is_some_and(|token| !token.trim().is_empty())
    }

    pub fn part_size_bytes(&self) -> u64 {
        u64::from(self.max_upload_mb.clamp(1, MAX_UPLOAD_MB)) * 1024 * 1024
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TelegramBackupPatch {
    pub enabled: bool,
    #[serde(default)]
    pub chat_id: String,
    #[serde(default)]
    pub bot_token: Option<String>,
    #[serde(default = "default_max_upload_mb")]
    pub max_upload_mb: u32,
    #[serde(default = "default_include_videos")]
    pub include_videos: bool,
}

fn default_max_upload_mb() -> u32 {
    MAX_UPLOAD_MB
}

fn default_include_videos() -> bool {
    true
}

async fn get_setting(db: &DbPool, key: &str) -> Option<String> {
    sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
}

async fn put_setting(db: &DbPool, key: &str, value: &str) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(value)
    .execute(db)
    .await
    .map_err(|e| format!("failed to save {key}: {e}"))?;
    Ok(())
}

pub async fn load_config(db: &DbPool, master_key: &[u8; 32]) -> TelegramBackupConfig {
    TelegramBackupConfig {
        enabled: get_setting(db, SETTING_ENABLED).await.as_deref() == Some("true"),
        chat_id: get_setting(db, SETTING_CHAT_ID).await.unwrap_or_default(),
        bot_token: secrets::get_secret(db, master_key, TOKEN_SECRET)
            .await
            .filter(|token| !token.trim().is_empty()),
        max_upload_mb: get_setting(db, SETTING_MAX_MB)
            .await
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(MAX_UPLOAD_MB)
            .clamp(1, MAX_UPLOAD_MB),
        include_videos: get_setting(db, SETTING_INCLUDE_VIDEOS).await.as_deref() != Some("false"),
    }
}

pub async fn is_enabled(db: &DbPool) -> bool {
    get_setting(db, SETTING_ENABLED).await.as_deref() == Some("true")
}

pub async fn save_config(
    db: &DbPool,
    master_key: &[u8; 32],
    patch: &TelegramBackupPatch,
) -> Result<(), String> {
    put_setting(
        db,
        SETTING_ENABLED,
        if patch.enabled { "true" } else { "false" },
    )
    .await?;
    put_setting(db, SETTING_CHAT_ID, patch.chat_id.trim()).await?;
    put_setting(
        db,
        SETTING_MAX_MB,
        &patch.max_upload_mb.clamp(1, MAX_UPLOAD_MB).to_string(),
    )
    .await?;
    put_setting(
        db,
        SETTING_INCLUDE_VIDEOS,
        if patch.include_videos {
            "true"
        } else {
            "false"
        },
    )
    .await?;

    if let Some(token) = patch.bot_token.as_deref().map(str::trim) {
        if !token.is_empty() {
            secrets::set_secret(db, master_key, TOKEN_SECRET, token).await?;
        }
    }
    Ok(())
}

/// One manifest per uploaded part. It is the only way back: bots cannot list a
/// channel's history, so the caption is the index a restore reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartManifest {
    pub prism: u32,
    pub sha256: String,
    pub name: String,
    pub size: u64,
    pub part: i64,
    pub parts: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
}

impl PartManifest {
    pub fn for_item(item: &QueuedItem) -> Self {
        Self {
            prism: 1,
            sha256: item.content_sha256.clone(),
            name: item.file_name.clone(),
            size: item.file_size.max(0) as u64,
            part: item.part_index,
            parts: item.part_total.max(1),
            mime: item.mime_type.clone(),
        }
    }

    /// `prism-backup {json}`, kept under Telegram's 1024-character caption
    /// limit by capping the file name *before* serialising, so the JSON stays
    /// parseable.
    pub fn to_caption(&self) -> String {
        let mut fitted = self.clone();
        fitted.name = fitted.name.chars().take(120).collect();
        format!(
            "prism-backup {}",
            serde_json::to_string(&fitted).unwrap_or_default()
        )
    }
}

/// Splits `size` bytes into parts no larger than `max_part`, returning
/// `(offset, length)` per part. Always at least one part (zero-length files).
pub fn plan_parts(size: u64, max_part: u64) -> Vec<(u64, u64)> {
    let max_part = max_part.max(1);
    let total = if size == 0 {
        1
    } else {
        size.div_ceil(max_part)
    };
    let chunk = size.div_ceil(total);
    (0..total)
        .map(|index| {
            let offset = index * chunk;
            (offset, size.saturating_sub(offset).min(chunk))
        })
        .collect()
}

/// Span of part `index` for a file of `size` split into `total` parts. Derived
/// from the stored total instead of the current setting so changing the part
/// size later cannot corrupt an in-flight queue.
pub fn part_span(size: u64, total: i64, index: i64) -> (u64, u64) {
    let total = total.max(1) as u64;
    let chunk = size.div_ceil(total);
    let offset = (index.max(0) as u64) * chunk;
    (offset, size.saturating_sub(offset).min(chunk))
}

pub fn hex_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn hash_file(path: &Path) -> std::io::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut size = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
    }
    Ok((hex_digest(hasher.finalize().as_slice()), size))
}

pub fn read_part(path: &Path, offset: u64, length: u64) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut buffer = Vec::with_capacity(length as usize);
    file.take(length).read_to_end(&mut buffer)?;
    Ok(buffer)
}

#[derive(Debug, Clone)]
pub struct WebdavBackupConfig {
    pub enabled: bool,
    pub url: String,
    pub username: String,
    pub password: Option<String>,
    pub max_upload_mb: u32,
    pub include_videos: bool,
}

impl WebdavBackupConfig {
    /// Enabled *and* configured: the only state in which uploads may run.
    pub fn is_ready(&self) -> bool {
        self.enabled
            && !self.url.trim().is_empty()
            && self
                .password
                .as_deref()
                .is_some_and(|password| !password.is_empty())
    }

    pub fn part_size_bytes(&self) -> u64 {
        u64::from(self.max_upload_mb.clamp(1, 1024)) * 1024 * 1024
    }

    /// Credentials are optional for servers that allow anonymous writes, but a
    /// username without a password (or the reverse) is a configuration error
    /// the UI should show rather than a silent 401 later.
    pub fn has_partial_credentials(&self) -> bool {
        !self.username.trim().is_empty() && self.password.is_none()
    }

    /// A restore may run even when future uploads are disabled, as long as the
    /// endpoint is configured.
    pub fn has_credentials(&self) -> bool {
        !self.url.trim().is_empty()
    }

    pub fn client(&self) -> Option<WebdavClient> {
        if !self.has_credentials() {
            return None;
        }
        Some(WebdavClient::new(
            self.url.clone(),
            self.username.clone(),
            self.password.clone().unwrap_or_default(),
        ))
    }
}

#[derive(Debug, Default, Serialize)]
pub struct EnqueueSummary {
    pub scanned: usize,
    pub queued: usize,
    pub skipped: usize,
}

struct Candidate {
    id: i64,
    path: String,
    filename: String,
    mime_type: Option<String>,
}

/// Queues every library item that has no live backup row yet. Only called when
/// the destination is enabled (or from an explicit "Back up now"), so imports
/// never start uploading on their own.
pub async fn enqueue_candidates(
    db: &DbPool,
    config: &TelegramBackupConfig,
    destination: &str,
    limit: i64,
) -> Result<EnqueueSummary, String> {
    let rows: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT p.id, p.path, p.filename, p.mime_type
         FROM photos p
         WHERE p.is_trash = 0 AND p.is_locked = 0
           AND (? = 1 OR p.file_type != 'video')
           AND NOT EXISTS (
               SELECT 1 FROM backup_items b
               WHERE b.photo_id = p.id AND b.destination = ?
                 AND b.status IN ('pending', 'uploading', 'uploaded', 'verified')
           )
         ORDER BY p.id ASC
         LIMIT ?",
    )
    .bind(destination)
    .bind(i64::from(config.include_videos))
    .bind(limit)
    .fetch_all(db)
    .await
    .map_err(|e| format!("failed to list backup candidates: {e}"))?;

    let mut summary = EnqueueSummary::default();
    for (id, raw_path, filename, mime_type) in rows {
        summary.scanned += 1;
        let candidate = Candidate {
            id,
            path: raw_path,
            filename,
            mime_type,
        };
        match enqueue_one(db, config, destination, &candidate).await {
            Ok(queued) => summary.queued += queued,
            Err(error) => {
                warn!(
                    "Skipping photo {} for Telegram backup: {error}",
                    candidate.id
                );
                summary.skipped += 1;
            }
        }
    }
    Ok(summary)
}

async fn enqueue_one(
    db: &DbPool,
    config: &TelegramBackupConfig,
    destination: &str,
    candidate: &Candidate,
) -> Result<usize, String> {
    let Some(path) = crate::routes::photos::resolve_photo_path(&candidate.path) else {
        return Err("source file is missing".to_string());
    };
    let path_for_hash = path.clone();
    let (sha256, size) = tokio::task::spawn_blocking(move || hash_file(&path_for_hash))
        .await
        .map_err(|e| format!("hashing task failed: {e}"))?
        .map_err(|e| format!("could not hash source file: {e}"))?;
    if size == 0 {
        return Err("source file is empty".to_string());
    }

    let parts = plan_parts(size, config.part_size_bytes()).len() as i64;
    let mut tx = crate::db::begin_write(db)
        .await
        .map_err(|e| format!("failed to open queue transaction: {e}"))?;
    let mut inserted = 0usize;
    for index in 0..parts {
        let result = sqlx::query(&crate::db::insert_ignore(
            "INSERT OR IGNORE INTO backup_items
                (destination, photo_id, content_sha256, file_name, mime_type,
                 file_size, part_index, part_total, status)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'pending')",
        ))
        .bind(destination)
        .bind(candidate.id)
        .bind(&sha256)
        .bind(&candidate.filename)
        .bind(candidate.mime_type.as_deref())
        .bind(size as i64)
        .bind(index)
        .bind(parts)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("failed to queue backup part: {e}"))?;
        inserted += result.rows_affected() as usize;
    }
    tx.commit()
        .await
        .map_err(|e| format!("failed to commit backup queue: {e}"))?;
    Ok(inserted)
}

#[derive(Debug, Clone, FromRow)]
pub struct QueuedItem {
    pub id: i64,
    pub path: String,
    pub file_name: String,
    pub mime_type: Option<String>,
    pub file_size: i64,
    pub part_index: i64,
    pub part_total: i64,
    pub content_sha256: String,
}

pub async fn next_pending(db: &DbPool, destination: &str) -> Option<QueuedItem> {
    sqlx::query_as::<_, QueuedItem>(
        "SELECT b.id, p.path, b.file_name, b.mime_type, b.file_size,
                b.part_index, b.part_total, b.content_sha256
         FROM backup_items b
         JOIN photos p ON p.id = b.photo_id
         WHERE b.destination = ? AND b.status = 'pending'
         ORDER BY b.id ASC
         LIMIT 1",
    )
    .bind(destination)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
}

/// Rows whose source photo was purged can never upload; park them instead of
/// failing forever.
pub async fn skip_orphans(db: &DbPool, destination: &str) {
    let _ = sqlx::query(
        "UPDATE backup_items
         SET status = 'skipped', last_error = 'source photo no longer exists'
         WHERE destination = ? AND status = 'pending'
           AND (photo_id IS NULL OR NOT EXISTS (
               SELECT 1 FROM photos WHERE photos.id = backup_items.photo_id
           ))",
    )
    .bind(destination)
    .execute(db)
    .await;
}

pub async fn mark_uploaded(db: &DbPool, id: i64, sent: &telegram::SentDocument) {
    let _ = sqlx::query(&format!(
        "UPDATE backup_items
         SET status = 'uploaded', remote_message_id = ?, remote_file_id = ?,
             remote_unique_id = ?, uploaded_at = {}, last_error = NULL
         WHERE id = ?",
        crate::db::now()
    ))
    .bind(sent.message_id)
    .bind(&sent.file_id)
    .bind(&sent.file_unique_id)
    .bind(id)
    .execute(db)
    .await;
}

/// Records a failure and decides between retry and parking.
pub async fn mark_failed(db: &DbPool, id: i64, error: &str) {
    let _ = sqlx::query(
        "UPDATE backup_items
         SET attempts = attempts + 1, last_error = ?,
             status = CASE WHEN attempts + 1 >= ? THEN 'failed' ELSE 'pending' END
         WHERE id = ?",
    )
    .bind(error)
    .bind(MAX_ATTEMPTS)
    .bind(id)
    .execute(db)
    .await;
}

/// A non-retryable failure (bad token, wrong chat, rejected file): park it
/// immediately instead of retrying five times.
pub async fn mark_failed_permanently(db: &DbPool, id: i64, error: &str) {
    let _ = sqlx::query(
        "UPDATE backup_items SET attempts = attempts + 1, last_error = ?, status = 'failed' WHERE id = ?",
    )
    .bind(error)
    .bind(id)
    .execute(db)
    .await;
}

pub async fn retry_failed(db: &DbPool, destination: &str) -> u64 {
    sqlx::query(
        "UPDATE backup_items SET status = 'pending', attempts = 0, last_error = NULL
         WHERE destination = ? AND status = 'failed'",
    )
    .bind(destination)
    .execute(db)
    .await
    .map(|result| result.rows_affected())
    .unwrap_or(0)
}

#[derive(Debug, Default, Serialize)]
pub struct BackupStatus {
    pub pending: i64,
    pub uploaded: i64,
    pub failed: i64,
    pub skipped: i64,
    pub bytes_uploaded: i64,
    pub last_error: Option<String>,
}

pub async fn backup_status_for(db: &DbPool, destination: &str) -> BackupStatus {
    let mut status = BackupStatus::default();
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT status, COUNT(*), COALESCE(SUM(file_size), 0)
         FROM backup_items WHERE destination = ?
         GROUP BY status",
    )
    .bind(destination)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    for (state, count, bytes) in rows {
        match state.as_str() {
            "pending" | "uploading" => status.pending += count,
            "uploaded" | "verified" => {
                status.uploaded += count;
                status.bytes_uploaded += bytes;
            }
            "failed" => status.failed += count,
            "skipped" => status.skipped += count,
            _ => {}
        }
    }
    status.last_error = sqlx::query_scalar(
        "SELECT last_error FROM backup_items
         WHERE destination = ? AND last_error IS NOT NULL
         ORDER BY id DESC LIMIT 1",
    )
    .bind(destination)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    status
}

pub async fn backup_status(db: &DbPool) -> BackupStatus {
    backup_status_for(db, TELEGRAM).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_cover_the_file_exactly_once() {
        for size in [0u64, 1, 19, 20, 21, 40, 41, 25 * 1024 * 1024] {
            let parts = plan_parts(size, 20);
            let covered: u64 = parts.iter().map(|(_, length)| length).sum();
            assert_eq!(covered, size, "size {size} must be fully covered");
            assert!(parts.iter().all(|(_, length)| *length <= 20));
        }
        assert_eq!(plan_parts(41, 20), vec![(0, 14), (14, 14), (28, 13)]);
    }

    #[test]
    fn part_span_matches_the_plan() {
        let size = 25 * 1024 * 1024;
        let plan = plan_parts(size, 20 * 1024 * 1024);
        let total = plan.len() as i64;
        for (index, expected) in plan.into_iter().enumerate() {
            assert_eq!(part_span(size, total, index as i64), expected);
        }
    }

    #[test]
    fn zero_size_is_one_empty_part() {
        assert_eq!(plan_parts(0, 20), vec![(0, 0)]);
    }

    #[test]
    fn manifest_roundtrips_and_fits_a_caption() {
        let item = QueuedItem {
            id: 1,
            path: "/tmp/a.jpg".into(),
            file_name: "x".repeat(400),
            mime_type: Some("image/jpeg".into()),
            file_size: 1234,
            part_index: 0,
            part_total: 2,
            content_sha256: "a".repeat(64),
        };
        let caption = PartManifest::for_item(&item).to_caption();
        assert!(caption.chars().count() <= 1024);
        let json = caption.trim_start_matches("prism-backup ");
        let parsed: PartManifest = serde_json::from_str(json).expect("manifest stays valid JSON");
        assert_eq!(parsed.sha256, item.content_sha256);
        assert_eq!(parsed.parts, 2);
    }

    #[test]
    fn config_ready_requires_enable_token_and_chat() {
        let mut config = TelegramBackupConfig {
            enabled: true,
            chat_id: "-1001".into(),
            bot_token: Some("token".into()),
            max_upload_mb: 20,
            include_videos: true,
        };
        assert!(config.is_ready());
        config.enabled = false;
        assert!(!config.is_ready());
    }
}

// ---------------------------------------------------------------------------
// WebDAV destination
// ---------------------------------------------------------------------------

/// Loads the WebDAV destination settings; the password comes from the vault.
pub async fn load_webdav_config(db: &DbPool, master_key: &[u8; 32]) -> WebdavBackupConfig {
    WebdavBackupConfig {
        enabled: get_setting(db, WEBDAV_SETTING_ENABLED).await.as_deref() == Some("true"),
        url: get_setting(db, WEBDAV_SETTING_URL)
            .await
            .unwrap_or_default(),
        username: get_setting(db, WEBDAV_SETTING_USERNAME)
            .await
            .unwrap_or_default(),
        password: secrets::get_secret(db, master_key, WEBDAV_PASSWORD_SECRET)
            .await
            .filter(|password| !password.is_empty()),
        max_upload_mb: get_setting(db, WEBDAV_SETTING_MAX_MB)
            .await
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(100)
            .clamp(1, 1024),
        include_videos: get_setting(db, WEBDAV_SETTING_INCLUDE_VIDEOS)
            .await
            .as_deref()
            != Some("false"),
    }
}

/// The patch shape shared with Telegram, with an optional password that is
/// only written when supplied.
#[derive(Debug, Clone, Deserialize)]
pub struct WebdavBackupPatch {
    pub enabled: bool,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default = "default_webdav_max_mb")]
    pub max_upload_mb: u32,
    #[serde(default = "default_include_videos")]
    pub include_videos: bool,
}

fn default_webdav_max_mb() -> u32 {
    100
}

pub async fn save_webdav_config(
    db: &DbPool,
    master_key: &[u8; 32],
    patch: &WebdavBackupPatch,
) -> Result<(), String> {
    if patch.enabled && patch.url.trim().is_empty() {
        return Err("A server URL is required to enable WebDAV backup.".to_string());
    }
    put_setting(
        db,
        WEBDAV_SETTING_ENABLED,
        if patch.enabled { "true" } else { "false" },
    )
    .await?;
    put_setting(db, WEBDAV_SETTING_URL, patch.url.trim()).await?;
    put_setting(db, WEBDAV_SETTING_USERNAME, patch.username.trim()).await?;
    put_setting(
        db,
        WEBDAV_SETTING_MAX_MB,
        &patch.max_upload_mb.clamp(1, 1024).to_string(),
    )
    .await?;
    put_setting(
        db,
        WEBDAV_SETTING_INCLUDE_VIDEOS,
        if patch.include_videos {
            "true"
        } else {
            "false"
        },
    )
    .await?;

    if let Some(password) = patch.password.as_deref() {
        if !password.is_empty() {
            secrets::set_secret(db, master_key, WEBDAV_PASSWORD_SECRET, password).await?;
        }
    }
    Ok(())
}

pub async fn is_webdav_enabled(db: &DbPool) -> bool {
    get_setting(db, WEBDAV_SETTING_ENABLED).await.as_deref() == Some("true")
}

/// Relative path of one part in the remote folder, e.g.
/// `prism-parts/ab/abcdef0123456789.p0`.
pub fn webdav_part_path(item: &QueuedItem) -> String {
    let prefix: String = item.content_sha256.chars().take(2).collect();
    format!(
        "prism-parts/{}/{}_p{}",
        prefix, item.content_sha256, item.part_index
    )
}

// ---------------------------------------------------------------------------
// S3 / S3-compatible destination
// ---------------------------------------------------------------------------

/// Vault key for the S3 secret access key; the access key id is not a secret
/// and stays in plain settings so the UI can show which key is configured.
pub const S3_SECRET_SECRET: &str = "s3_backup_secret_key";
const S3_SETTING_ENABLED: &str = "s3_backup_enabled";
const S3_SETTING_ENDPOINT: &str = "s3_backup_endpoint";
const S3_SETTING_REGION: &str = "s3_backup_region";
const S3_SETTING_BUCKET: &str = "s3_backup_bucket";
const S3_SETTING_ACCESS_KEY_ID: &str = "s3_backup_access_key_id";
const S3_SETTING_PREFIX: &str = "s3_backup_prefix";
const S3_SETTING_PATH_STYLE: &str = "s3_backup_path_style";
const S3_SETTING_MAX_MB: &str = "s3_backup_max_upload_mb";
const S3_SETTING_INCLUDE_VIDEOS: &str = "s3_backup_include_videos";

#[derive(Debug, Clone)]
pub struct S3BackupConfig {
    pub enabled: bool,
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub access_key_id: String,
    pub secret_access_key: Option<String>,
    pub prefix: String,
    pub path_style: bool,
    pub max_upload_mb: u32,
    pub include_videos: bool,
}

impl S3BackupConfig {
    /// Enabled *and* configured: the only state in which uploads may run.
    pub fn is_ready(&self) -> bool {
        self.enabled
            && !self.endpoint.trim().is_empty()
            && !self.bucket.trim().is_empty()
            && !self.access_key_id.trim().is_empty()
            && self
                .secret_access_key
                .as_deref()
                .is_some_and(|secret| !secret.trim().is_empty())
    }

    pub fn part_size_bytes(&self) -> u64 {
        u64::from(self.max_upload_mb.clamp(1, 1024)) * 1024 * 1024
    }

    /// A restore may run even when future uploads are disabled, as long as the
    /// credentials are still stored.
    pub fn has_credentials(&self) -> bool {
        !self.endpoint.trim().is_empty()
            && !self.bucket.trim().is_empty()
            && !self.access_key_id.trim().is_empty()
            && self.secret_access_key.is_some()
    }

    pub fn client(&self) -> Option<S3Client> {
        if !self.has_credentials() {
            return None;
        }
        Some(S3Client::new(
            &self.endpoint,
            &self.region,
            &self.bucket,
            &self.access_key_id,
            self.secret_access_key.as_deref()?,
            self.path_style,
        ))
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct S3BackupPatch {
    pub enabled: bool,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default = "default_s3_region")]
    pub region: String,
    #[serde(default)]
    pub bucket: String,
    #[serde(default)]
    pub access_key_id: String,
    /// Only written when supplied; the stored secret is kept otherwise.
    #[serde(default)]
    pub secret_access_key: Option<String>,
    #[serde(default = "default_s3_prefix")]
    pub prefix: String,
    #[serde(default = "default_s3_path_style")]
    pub path_style: bool,
    #[serde(default = "default_s3_max_mb")]
    pub max_upload_mb: u32,
    #[serde(default = "default_include_videos")]
    pub include_videos: bool,
}

fn default_s3_region() -> String {
    "us-east-1".to_string()
}

fn default_s3_prefix() -> String {
    "prism-parts".to_string()
}

fn default_s3_path_style() -> bool {
    true
}

fn default_s3_max_mb() -> u32 {
    100
}

/// Loads the S3 destination settings; the secret comes from the vault.
pub async fn load_s3_config(db: &DbPool, master_key: &[u8; 32]) -> S3BackupConfig {
    S3BackupConfig {
        enabled: get_setting(db, S3_SETTING_ENABLED).await.as_deref() == Some("true"),
        endpoint: get_setting(db, S3_SETTING_ENDPOINT)
            .await
            .unwrap_or_default(),
        region: get_setting(db, S3_SETTING_REGION)
            .await
            .filter(|region| !region.trim().is_empty())
            .unwrap_or_else(default_s3_region),
        bucket: get_setting(db, S3_SETTING_BUCKET).await.unwrap_or_default(),
        access_key_id: get_setting(db, S3_SETTING_ACCESS_KEY_ID)
            .await
            .unwrap_or_default(),
        secret_access_key: secrets::get_secret(db, master_key, S3_SECRET_SECRET)
            .await
            .filter(|secret| !secret.trim().is_empty()),
        prefix: normalize_s3_prefix(
            &get_setting(db, S3_SETTING_PREFIX)
                .await
                .unwrap_or_else(default_s3_prefix),
        ),
        path_style: get_setting(db, S3_SETTING_PATH_STYLE).await.as_deref() != Some("false"),
        max_upload_mb: get_setting(db, S3_SETTING_MAX_MB)
            .await
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(100)
            .clamp(1, 1024),
        include_videos: get_setting(db, S3_SETTING_INCLUDE_VIDEOS).await.as_deref()
            != Some("false"),
    }
}

pub async fn save_s3_config(
    db: &DbPool,
    master_key: &[u8; 32],
    patch: &S3BackupPatch,
) -> Result<(), String> {
    if patch.enabled {
        if patch.endpoint.trim().is_empty() {
            return Err("An endpoint URL is required to enable S3 backup.".to_string());
        }
        if patch.bucket.trim().is_empty() {
            return Err("A bucket is required to enable S3 backup.".to_string());
        }
        if patch.access_key_id.trim().is_empty() {
            return Err("An access key ID is required to enable S3 backup.".to_string());
        }
        let supplied = patch
            .secret_access_key
            .as_deref()
            .map(str::trim)
            .unwrap_or("");
        if supplied.is_empty()
            && secrets::get_secret(db, master_key, S3_SECRET_SECRET)
                .await
                .is_none()
        {
            return Err("A secret access key is required to enable S3 backup.".to_string());
        }
    }

    put_setting(
        db,
        S3_SETTING_ENABLED,
        if patch.enabled { "true" } else { "false" },
    )
    .await?;
    put_setting(db, S3_SETTING_ENDPOINT, patch.endpoint.trim()).await?;
    let region = if patch.region.trim().is_empty() {
        default_s3_region()
    } else {
        patch.region.trim().to_string()
    };
    put_setting(db, S3_SETTING_REGION, &region).await?;
    put_setting(db, S3_SETTING_BUCKET, patch.bucket.trim()).await?;
    put_setting(db, S3_SETTING_ACCESS_KEY_ID, patch.access_key_id.trim()).await?;
    let prefix = normalize_s3_prefix(&patch.prefix);
    put_setting(db, S3_SETTING_PREFIX, &prefix).await?;
    put_setting(
        db,
        S3_SETTING_PATH_STYLE,
        if patch.path_style { "true" } else { "false" },
    )
    .await?;
    put_setting(
        db,
        S3_SETTING_MAX_MB,
        &patch.max_upload_mb.clamp(1, 1024).to_string(),
    )
    .await?;
    put_setting(
        db,
        S3_SETTING_INCLUDE_VIDEOS,
        if patch.include_videos {
            "true"
        } else {
            "false"
        },
    )
    .await?;

    if let Some(secret) = patch.secret_access_key.as_deref() {
        if !secret.trim().is_empty() {
            secrets::set_secret(db, master_key, S3_SECRET_SECRET, secret.trim()).await?;
        }
    }
    Ok(())
}

pub async fn is_s3_enabled(db: &DbPool) -> bool {
    get_setting(db, S3_SETTING_ENABLED).await.as_deref() == Some("true")
}

/// Trims surrounding slashes so keys never start with `//`.
fn normalize_s3_prefix(prefix: &str) -> String {
    let trimmed = prefix.trim().trim_matches('/');
    if trimmed.is_empty() {
        default_s3_prefix()
    } else {
        trimmed.to_string()
    }
}

/// Object key for one part, e.g. `prism-parts/ab/abcdef0123456789_p0`.
pub fn s3_part_path(item: &QueuedItem, prefix: &str) -> String {
    let prefix = normalize_s3_prefix(prefix);
    let shard: String = item.content_sha256.chars().take(2).collect();
    format!(
        "{}/{}/{}_p{}",
        prefix, shard, item.content_sha256, item.part_index
    )
}
