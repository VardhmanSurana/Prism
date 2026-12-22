//! Credentials engine for Prism: password hashing, revocable sessions, and
//! the signed media token used by `<img>`/`<video>`/`EventSource` URLs.
//!
//! Three credential kinds are validated by `routes::auth_gate_layer`; this
//! module owns the two that need state:
//!
//! - **Session tokens** are opaque 256-bit random values stored only as their
//!   SHA-256 hex digest in `auth_sessions`. The database is the sole authority,
//!   so logout, sign-out-everywhere and a password change take effect on the
//!   next request — something a stateless signed token cannot offer. A dump of
//!   `auth_sessions` yields nothing usable because there is no keyed secret to
//!   combine with the digest.
//! - **Media tokens** are stateless (`payload.mac`, HMAC-SHA256 over
//!   `vault_key`) because they must survive in a URL that the browser caches
//!   and cannot attach headers to. They embed the issuing `session_id` and are
//!   cross-checked against a short-lived session-liveness cache, which keeps
//!   revocation at "within a minute" instead of "when it expires".

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argon2::password_hash::{
    rand_core::{OsRng, RngCore},
    PasswordHash, PasswordHasher, PasswordVerifier, SaltString,
};
use argon2::Argon2;
use base64::Engine;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use sqlx::{Row, SqlitePool};
use tracing::{info, warn};
use uuid::Uuid;

/// Nominal session lifetime, refreshed on use.
pub const SESSION_TTL_SECS: i64 = 30 * 86_400;
/// Sliding is written to disk at most once per day per session; refreshing on
/// every request would turn reads into writes across the whole gallery.
pub const SESSION_SLIDE_THRESHOLD_SECS: i64 = 86_400;
/// A session can never be extended past this, however active it is.
pub const SESSION_ABSOLUTE_MAX_SECS: i64 = 90 * 86_400;
/// Media token lifetime. Long on purpose: thumbnails are cached with
/// `max-age=86400` keyed by the full URL, so a short TTL would bust the
/// entire gallery cache on every rotation.
pub const MEDIA_TOKEN_TTL_SECS: i64 = 7 * 86_400;
/// How long a media token's session-liveness answer is trusted.
const LIVENESS_CACHE_TTL: Duration = Duration::from_secs(60);

type HmacSha256 = Hmac<Sha256>;

/// Reason a bearer token was refused, mapped straight onto the 401 body so the
/// SPA can tell "expired, sign in again" from "no credential sent".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    Missing,
    Revoked,
    Expired,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionRecord {
    pub id: i64,
    pub user_id: i64,
    pub username: String,
    pub role: String,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub expires_at: i64,
    pub label: Option<String>,
    pub client_ip: Option<String>,
}

/// A resolved session: either the live row or why it was refused.
#[derive(Debug, Clone)]
pub enum SessionStatus {
    Active(SessionRecord),
    Refused(Rejection),
}

pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

/// Generate a session token: 32 OS-random bytes as lowercase hex.
pub fn generate_session_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    crate::services::vault_crypto::to_hex(&bytes)
}

/// Lookup key for a session token. Lowercased so a copy-paste in mixed case
/// from a config file still resolves.
pub fn hash_token(token: &str) -> String {
    crate::services::vault_crypto::to_hex(&Sha256::digest(token.as_bytes()))
}

/// Hash a password with Argon2id using crate defaults.
///
/// The defaults (`m=19456,t=2,p=1`) are what every existing row was written
/// with; changing them would silently lock those accounts out.
pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|e| e.to_string())
}

/// Constant-time-ish Argon2 verify. Errors in the stored hash count as "wrong
/// password" so a malformed row can never become a bypass.
pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

/// Verify on the blocking pool. Argon2id at ~19 MiB per attempt would otherwise
/// stall an async worker for tens of milliseconds and let a slow brute-forcer
/// starve the whole runtime.
pub async fn verify_password_blocking(password: String, hash: String) -> bool {
    tokio::task::spawn_blocking(move || verify_password(&password, &hash))
        .await
        .unwrap_or(false)
}

/// Hash off the async executor, for the same reason as [`verify_password_blocking`].
pub async fn hash_password_blocking(password: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .unwrap_or_else(|e| Err(format!("hash task join failed: {e}")))
}

/// Insert a user with an already-computed hash on any SQLite executor, so the
/// setup handler can re-check emptiness and insert inside one transaction.
pub async fn insert_user<'e, E>(
    executor: E,
    username: &str,
    email: &str,
    password_hash: &str,
    role: &str,
) -> Result<i64, String>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let row = sqlx::query(
        "INSERT INTO users (uuid, username, email, password_hash, role) VALUES (?, ?, ?, ?, ?)
         RETURNING id",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(username)
    .bind(email)
    .bind(password_hash)
    .bind(role)
    .fetch_optional(executor)
    .await
    .map_err(|e| e.to_string())?;
    row.map(|r| r.get::<i64, _>("id"))
        .ok_or_else(|| "user insert returned no id".to_string())
}

/// Insert a user and return the new row id. Caller checks uniqueness first or
/// maps the SQLite constraint error.
pub async fn create_user(
    pool: &SqlitePool,
    username: &str,
    email: &str,
    password: &str,
    role: &str,
) -> Result<i64, String> {
    let password_hash = hash_password(password)?;
    insert_user(pool, username, email, &password_hash, role).await
}

/// `(id, username, password_hash, role)` for a username, case-insensitively:
/// people type `Admin` and the library should not care.
pub async fn find_user_by_username(
    pool: &SqlitePool,
    username: &str,
) -> Result<Option<(i64, String, String, String)>, String> {
    let row = sqlx::query(
        "SELECT id, username, password_hash, role FROM users WHERE username = ? COLLATE NOCASE",
    )
    .bind(username)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(row.map(|r| {
        (
            r.get("id"),
            r.get("username"),
            r.get("password_hash"),
            r.get("role"),
        )
    }))
}

pub async fn has_users(pool: &SqlitePool) -> bool {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users)")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

/// The account a password recovery acts on: `username` when given, otherwise
/// the lowest-id admin, otherwise the lowest-id user of any role (installs that
/// were edited by hand have no `admin` row). Returns `(id, username)`.
pub async fn recovery_target_user(
    pool: &SqlitePool,
    username: Option<&str>,
) -> Result<Option<(i64, String)>, String> {
    let (sql, bind): (&str, Option<&str>) = match username {
        Some(name) => (
            "SELECT id, username FROM users WHERE username = ? COLLATE NOCASE",
            Some(name),
        ),
        None => (
            "SELECT id, username FROM users WHERE role = 'admin' ORDER BY id LIMIT 1",
            None,
        ),
    };
    let mut query = sqlx::query(sql);
    if let Some(name) = bind {
        query = query.bind(name);
    }
    if let Some(row) = query
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
    {
        return Ok(Some((row.get("id"), row.get("username"))));
    }
    if username.is_some() {
        return Ok(None);
    }
    sqlx::query("SELECT id, username FROM users ORDER BY id LIMIT 1")
        .fetch_optional(pool)
        .await
        .map(|row| row.map(|r| (r.get("id"), r.get("username"))))
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct UserRecord {
    pub id: i64,
    pub uuid: String,
    pub username: String,
    pub email: String,
    pub role: String,
    pub created_at: String,
}

fn row_to_user(row: sqlx::sqlite::SqliteRow) -> UserRecord {
    UserRecord {
        id: row.get("id"),
        uuid: row.get("uuid"),
        username: row.get("username"),
        email: row.get("email"),
        role: row.get("role"),
        created_at: row.get("created_at"),
    }
}

pub async fn user_record(pool: &SqlitePool, user_id: i64) -> Option<UserRecord> {
    sqlx::query("SELECT id, uuid, username, email, role, created_at FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map(row_to_user)
}

pub async fn all_users(pool: &SqlitePool) -> Vec<UserRecord> {
    let Ok(rows) =
        sqlx::query("SELECT id, uuid, username, email, role, created_at FROM users ORDER BY id")
            .fetch_all(pool)
            .await
    else {
        return Vec::new();
    };
    rows.into_iter().map(row_to_user).collect()
}

pub async fn set_password(pool: &SqlitePool, user_id: i64, password: &str) -> Result<(), String> {
    let hash = hash_password(password)?;
    sqlx::query(&format!(
        "UPDATE users SET password_hash = ?, updated_at = {} WHERE id = ?",
        crate::db::now()
    ))
    .bind(&hash)
    .bind(user_id)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Create a session row and return the raw token (the only time it exists in
/// cleartext on the server).
pub async fn create_session(
    pool: &SqlitePool,
    user_id: i64,
    label: Option<String>,
    client_ip: Option<String>,
    user_agent: Option<String>,
) -> Result<(String, SessionRecord), String> {
    let raw = generate_session_token();
    let token_hash = hash_token(&raw);
    let now = now_secs();
    let expires_at = now + SESSION_TTL_SECS;
    let absolute_max = now + SESSION_ABSOLUTE_MAX_SECS;

    let row = sqlx::query(
        "INSERT INTO auth_sessions
            (user_id, token_hash, created_at, last_seen_at, expires_at, absolute_max, label, client_ip, user_agent)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         RETURNING id, user_id, created_at, last_seen_at, expires_at, label, client_ip",
    )
    .bind(user_id)
    .bind(&token_hash)
    .bind(now)
    .bind(now)
    .bind(expires_at)
    .bind(absolute_max)
    .bind(label)
    .bind(client_ip)
    .bind(user_agent)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;

    let row = row.ok_or_else(|| "session insert returned no row".to_string())?;
    let record = SessionRecord {
        id: row.get("id"),
        user_id: row.get::<i64, _>("user_id"),
        username: username_of(pool, user_id).await,
        role: role_of(pool, user_id).await,
        created_at: row.get("created_at"),
        last_seen_at: row.get("last_seen_at"),
        expires_at: row.get("expires_at"),
        label: row.get("label"),
        client_ip: row.get("client_ip"),
    };
    Ok((raw, record))
}

pub async fn username_of(pool: &SqlitePool, user_id: i64) -> String {
    sqlx::query_scalar("SELECT username FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

pub async fn role_of(pool: &SqlitePool, user_id: i64) -> String {
    sqlx::query_scalar("SELECT role FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// Resolve a bearer token to a live session, sliding the expiry when it has
/// been idle past the threshold.
pub async fn verify_session(pool: &SqlitePool, raw_token: &str) -> SessionStatus {
    let token_hash = hash_token(raw_token);
    let row = match sqlx::query(
        "SELECT s.id, s.user_id, s.created_at, s.last_seen_at, s.expires_at, s.absolute_max,
                s.revoked_at, s.label, s.client_ip, u.username, u.role
         FROM auth_sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = ?",
    )
    .bind(&token_hash)
    .fetch_optional(pool)
    .await
    {
        Ok(row) => row,
        Err(e) => {
            warn!("session lookup failed: {e}");
            return SessionStatus::Refused(Rejection::Missing);
        }
    };

    let Some(row) = row else {
        return SessionStatus::Refused(Rejection::Missing);
    };

    let revoked_at: Option<i64> = row.get("revoked_at");
    if revoked_at.is_some() {
        return SessionStatus::Refused(Rejection::Revoked);
    }

    let expires_at: i64 = row.get("expires_at");
    let now = now_secs();
    if expires_at < now {
        return SessionStatus::Refused(Rejection::Expired);
    }

    let id: i64 = row.get("id");
    let user_id: i64 = row.get("user_id");
    let last_seen_at: i64 = row.get("last_seen_at");
    let absolute_max: i64 = row.get("absolute_max");

    if now - last_seen_at >= SESSION_SLIDE_THRESHOLD_SECS {
        // Never slide past the absolute cap, so an active session still has to
        // sign in again after 90 days.
        let new_expiry = (now + SESSION_TTL_SECS).min(absolute_max);
        let slide =
            sqlx::query("UPDATE auth_sessions SET last_seen_at = ?, expires_at = ? WHERE id = ?")
                .bind(now)
                .bind(new_expiry)
                .bind(id)
                .execute(pool)
                .await;
        if let Err(e) = slide {
            warn!("session slide failed for {id}: {e}");
        }
        return SessionStatus::Active(SessionRecord {
            id,
            user_id,
            username: row.get("username"),
            role: row.get("role"),
            created_at: row.get("created_at"),
            last_seen_at: now,
            expires_at: new_expiry,
            label: row.get("label"),
            client_ip: row.get("client_ip"),
        });
    }

    SessionStatus::Active(SessionRecord {
        id,
        user_id,
        username: row.get("username"),
        role: row.get("role"),
        created_at: row.get("created_at"),
        last_seen_at,
        expires_at,
        label: row.get("label"),
        client_ip: row.get("client_ip"),
    })
}

/// Mark a single session revoked. Idempotent.
pub async fn revoke_session(pool: &SqlitePool, session_id: i64) -> Result<(), String> {
    sqlx::query("UPDATE auth_sessions SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL")
        .bind(now_secs())
        .bind(session_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    invalidate_media_session_cache(session_id);
    Ok(())
}

/// Revoke from the raw bearer token, so `/auth/logout` can sign out a token the
/// gate has already refused (expired or revoked) instead of answering 401.
pub async fn revoke_session_by_token(pool: &SqlitePool, raw_token: &str) -> Result<(), String> {
    let row: Option<i64> = sqlx::query_scalar("SELECT id FROM auth_sessions WHERE token_hash = ?")
        .bind(hash_token(raw_token))
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    match row {
        Some(id) => revoke_session(pool, id).await,
        None => Ok(()),
    }
}

/// Which account a session belongs to.
pub async fn session_owner(pool: &SqlitePool, session_id: i64) -> Option<i64> {
    sqlx::query_scalar("SELECT user_id FROM auth_sessions WHERE id = ?")
        .bind(session_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

/// One non-revoked, unexpired session by id.
pub async fn session_by_id(pool: &SqlitePool, session_id: i64) -> Option<SessionRecord> {
    let row = sqlx::query(
        "SELECT s.id, s.user_id, s.created_at, s.last_seen_at, s.expires_at, s.label, s.client_ip,
                u.username, u.role
         FROM auth_sessions s JOIN users u ON u.id = s.user_id
         WHERE s.id = ? AND s.revoked_at IS NULL AND s.expires_at > ?",
    )
    .bind(session_id)
    .bind(now_secs())
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()?;
    Some(SessionRecord {
        id: row.get("id"),
        user_id: row.get("user_id"),
        username: row.get("username"),
        role: row.get("role"),
        created_at: row.get("created_at"),
        last_seen_at: row.get("last_seen_at"),
        expires_at: row.get("expires_at"),
        label: row.get("label"),
        client_ip: row.get("client_ip"),
    })
}

/// Revoke every session belonging to a user, optionally keeping one alive (the
/// "change password" flow keeps the caller's own session so they are not
/// bounced mid-request).
pub async fn revoke_all_for_user(
    pool: &SqlitePool,
    user_id: i64,
    except: Option<i64>,
) -> Result<u64, String> {
    let rows = sqlx::query("SELECT id FROM auth_sessions WHERE user_id = ? AND revoked_at IS NULL")
        .bind(user_id)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;

    let mut revoked = 0u64;
    for row in rows {
        let id: i64 = row.get("id");
        if Some(id) == except {
            continue;
        }
        sqlx::query("UPDATE auth_sessions SET revoked_at = ? WHERE id = ?")
            .bind(now_secs())
            .bind(id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        invalidate_media_session_cache(id);
        revoked += 1;
    }
    Ok(revoked)
}

/// Sessions visible to a user: their own, plus everyone's for an admin.
pub async fn list_sessions(pool: &SqlitePool, user_id: i64, is_admin: bool) -> Vec<SessionRecord> {
    let sql = if is_admin {
        "SELECT s.id, s.user_id, s.created_at, s.last_seen_at, s.expires_at, s.label, s.client_ip,
                u.username, u.role
         FROM auth_sessions s JOIN users u ON u.id = s.user_id
         WHERE s.revoked_at IS NULL AND s.expires_at > ? ORDER BY s.last_seen_at DESC"
    } else {
        "SELECT s.id, s.user_id, s.created_at, s.last_seen_at, s.expires_at, s.label, s.client_ip,
                u.username, u.role
         FROM auth_sessions s JOIN users u ON u.id = s.user_id
         WHERE s.revoked_at IS NULL AND s.expires_at > ? AND s.user_id = ? ORDER BY s.last_seen_at DESC"
    };
    let mut query = sqlx::query(sql).bind(now_secs());
    if !is_admin {
        query = query.bind(user_id);
    }
    let Ok(rows) = query.fetch_all(pool).await else {
        return Vec::new();
    };
    rows.into_iter()
        .map(|row| SessionRecord {
            id: row.get("id"),
            user_id: row.get("user_id"),
            username: row.get("username"),
            role: row.get("role"),
            created_at: row.get("created_at"),
            last_seen_at: row.get("last_seen_at"),
            expires_at: row.get("expires_at"),
            label: row.get("label"),
            client_ip: row.get("client_ip"),
        })
        .collect()
}

/// Delete sessions that expired or were revoked more than a day ago.
pub async fn purge_dead_sessions(pool: &SqlitePool) -> Result<u64, String> {
    let cutoff = now_secs() - 86_400;
    let result = sqlx::query("DELETE FROM auth_sessions WHERE expires_at < ? OR revoked_at < ?")
        .bind(cutoff)
        .bind(cutoff)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(result.rows_affected())
}

/// Trim the session table every 6 hours. Housekeeping lives here rather than in
/// the request path so a hot gallery never pays for a `DELETE`.
pub fn spawn_session_sweeper(pool: SqlitePool) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(6 * 3600));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            match purge_dead_sessions(&pool).await {
                Ok(0) => {}
                Ok(n) => info!("Purged {n} dead auth session(s)"),
                Err(e) => warn!("Auth session sweep failed: {e}"),
            }
            clear_expired_liveness_cache();
        }
    });
}

// ---------------------------------------------------------------------------
// Media tokens
// ---------------------------------------------------------------------------

/// Identity recovered from a valid `?auth_token=` value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaPrincipal {
    pub user_id: i64,
    pub session_id: i64,
    pub expires_at: i64,
}

fn b64url() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
}

/// Sign a media token bound to `session_id`. The payload is
/// `{user_id}:{session_id}:{expires_at}` so a forged or edited claim fails the
/// MAC, and a token minted by a dead session fails the liveness check below.
pub fn sign_media_token(
    master_key: &[u8; 32],
    user_id: i64,
    session_id: i64,
    ttl_secs: i64,
) -> String {
    let payload = format!("{user_id}:{session_id}:{}", now_secs() + ttl_secs);
    let encoded = b64url().encode(payload.as_bytes());
    match media_mac(master_key, encoded.as_bytes()) {
        Ok(mac) => format!("{encoded}.{}", b64url().encode(mac)),
        Err(_) => String::new(),
    }
}

fn media_mac(master_key: &[u8; 32], payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut mac = HmacSha256::new_from_slice(master_key).map_err(|e| e.to_string())?;
    mac.update(payload);
    Ok(mac.finalize().into_bytes().to_vec())
}

/// Verify signature and expiry only. Session liveness is checked separately by
/// [`media_session_alive`] so the gate can cache it.
pub fn verify_media_token(master_key: &[u8; 32], token: &str) -> Option<MediaPrincipal> {
    let (encoded_payload, encoded_mac) = token.split_once('.')?;
    let payload_bytes = b64url().decode(encoded_payload).ok()?;
    let presented_mac = b64url().decode(encoded_mac).ok()?;

    let mut mac = HmacSha256::new_from_slice(master_key).ok()?;
    mac.update(encoded_payload.as_bytes());
    // `verify_slice` is constant-time; do not replace it with a `==`.
    mac.verify_slice(&presented_mac).ok()?;

    let payload = String::from_utf8(payload_bytes).ok()?;
    let mut parts = payload.splitn(3, ':');
    let user_id = parts.next()?.parse().ok()?;
    let session_id = parts.next()?.parse().ok()?;
    let expires_at = parts.next()?.parse().ok()?;
    if expires_at < now_secs() {
        return None;
    }
    Some(MediaPrincipal {
        user_id,
        session_id,
        expires_at,
    })
}

fn liveness_cache() -> &'static Mutex<HashMap<i64, (bool, std::time::Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<i64, (bool, std::time::Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Drop cached liveness so a revocation is felt by in-flight media requests
/// immediately rather than up to a minute later.
pub fn invalidate_media_session_cache(session_id: i64) {
    if let Ok(mut cache) = liveness_cache().lock() {
        cache.remove(&session_id);
    }
}

fn clear_expired_liveness_cache() {
    if let Ok(mut cache) = liveness_cache().lock() {
        cache.retain(|_, (_, cached_at)| cached_at.elapsed() < LIVENESS_CACHE_TTL);
    }
}

/// Is the session behind this media token still alive? Answer is cached for
/// [`LIVENESS_CACHE_TTL`] because image grids issue dozens of these per second.
pub async fn media_session_alive(pool: &SqlitePool, session_id: i64) -> bool {
    if let Ok(cache) = liveness_cache().lock() {
        if let Some((alive, cached_at)) = cache.get(&session_id) {
            if cached_at.elapsed() < LIVENESS_CACHE_TTL {
                return *alive;
            }
        }
    }

    let alive = sqlx::query(
        "SELECT 1 FROM auth_sessions WHERE id = ? AND revoked_at IS NULL AND expires_at > ?",
    )
    .bind(session_id)
    .bind(now_secs())
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .is_some();

    if let Ok(mut cache) = liveness_cache().lock() {
        cache.insert(session_id, (alive, std::time::Instant::now()));
    }
    alive
}

// ---------------------------------------------------------------------------
// Settings + bootstrap
// ---------------------------------------------------------------------------

/// `auth_trust_loopback` — the desktop escape hatch. Defaults to true; a shared
/// machine should set it false so `127.0.0.1` has to sign in too.
pub async fn trust_loopback_enabled(pool: &SqlitePool) -> bool {
    let value: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind("auth_trust_loopback")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    match value {
        Some(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "false" | "0" | "off"
        ),
        None => true,
    }
}

pub async fn set_bool_setting(pool: &SqlitePool, key: &str, value: bool) -> Result<(), String> {
    set_setting(pool, key, if value { "true" } else { "false" }).await
}

pub async fn set_setting(pool: &SqlitePool, key: &str, value: &str) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(value)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Env-driven account handling, run once at boot after the schema exists.
///
/// Three behaviours, in priority order:
/// 1. `PRISM_RESET_ADMIN_PASSWORD` — set that password on the first admin and
///    revoke its sessions. Works whether or not users exist (creates one if
///    not), which makes it the unattended / Docker escape hatch.
/// 2. `PRISM_ADMIN_USERNAME` + `PRISM_ADMIN_PASSWORD` with an empty table —
///    headless bootstrap of that account.
/// 3. Nothing, and `PRISM_ADMIN_PASSWORD` was set anyway — loud warning. The
///    old code ignored it silently, which is the trap this replaces.
///
/// No user is ever created with a generated password nobody can see. With no
/// env and no users, `/api/v1/auth/setup` opens for the first client.
pub async fn bootstrap_admin_from_env(pool: &SqlitePool, db_dir: Option<&Path>) {
    // An explicit setup code from the environment wins over the generated one.
    // Only meaningful while the library is unclaimed: once an account exists the
    // setup route is closed anyway.
    apply_setup_token_override(pool, env_value("PRISM_SETUP_TOKEN")).await;
    bootstrap_admin(
        pool,
        env_value("PRISM_RESET_ADMIN_PASSWORD"),
        env_value("PRISM_ADMIN_USERNAME"),
        env_value("PRISM_ADMIN_PASSWORD"),
        db_dir,
    )
    .await;
}

/// Store an explicit `PRISM_SETUP_TOKEN` while the library is unclaimed. Too-short
/// values are ignored (the generator supplies a code instead).
pub async fn apply_setup_token_override(pool: &SqlitePool, token: Option<String>) {
    let Some(token) = token else { return };
    if has_users(pool).await {
        return;
    }
    let token = token.trim();
    if token.len() < 8 {
        warn!("PRISM_SETUP_TOKEN ignored: it must be at least 8 characters.");
        return;
    }
    if let Err(e) = set_setting(pool, "auth_setup_token", token).await {
        warn!("PRISM_SETUP_TOKEN could not be stored: {e}");
    }
}

/// Unambiguous alphabet for the first-run setup code: no I/O/0/1, and exactly
/// 32 characters so `byte % 32` has no modulo bias.
const SETUP_CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const SETUP_CODE_LEN: usize = 8;

/// Generate a first-run setup code in `XXXX-XXXX` form from OS randomness.
pub fn generate_setup_code() -> String {
    let mut raw = [0u8; SETUP_CODE_LEN];
    OsRng.fill_bytes(&mut raw);
    let mut code = String::with_capacity(SETUP_CODE_LEN + 1);
    for (index, byte) in raw.iter().enumerate() {
        if index == 4 {
            code.push('-');
        }
        code.push(SETUP_CODE_ALPHABET[(*byte as usize) % SETUP_CODE_ALPHABET.len()] as char);
    }
    code
}

/// Where the setup code file lives for a given `DATABASE_URL` (`None` for an
/// in-memory database, which has no directory to put it in).
pub fn setup_code_path(database_url: &str) -> Option<PathBuf> {
    let file = database_url.trim_start_matches("sqlite://");
    if file.is_empty() || file == ":memory:" {
        return None;
    }
    let parent = Path::new(file).parent()?;
    if parent.as_os_str().is_empty() {
        Some(PathBuf::from("setup-code.txt"))
    } else {
        Some(parent.join("setup-code.txt"))
    }
}

/// Persist the code next to the database with owner-only permissions, so a
/// Docker user can read it with `cat /data/db/setup-code.txt`.
pub fn write_setup_code_file(db_dir: &Path, code: &str) -> std::io::Result<PathBuf> {
    use std::io::Write;
    std::fs::create_dir_all(db_dir)?;
    let path = db_dir.join("setup-code.txt");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // The file may have existed with broader permissions from an older run.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    writeln!(file, "{code}")?;
    Ok(path)
}

/// Remove the code file once the library has been claimed.
pub fn remove_setup_code_file(database_url: &str) {
    if let Some(path) = setup_code_path(database_url) {
        let _ = std::fs::remove_file(path);
    }
}

/// The stored setup token, trimmed; `None` when unset or blank.
pub async fn setup_token(pool: &SqlitePool) -> Option<String> {
    sqlx::query_scalar("SELECT value FROM settings WHERE key = 'auth_setup_token'")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map(|value: String| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub async fn setup_token_is_set(pool: &SqlitePool) -> bool {
    setup_token(pool).await.is_some()
}

/// Close the setup window after the first successful claim.
pub async fn clear_setup_token(pool: &SqlitePool) {
    let _ = sqlx::query("DELETE FROM settings WHERE key = 'auth_setup_token'")
        .execute(pool)
        .await;
}

/// The env-driven logic with the values passed in. Tests drive this directly
/// instead of mutating the process environment, which every other test's
/// `init_db` call would then read.
pub async fn bootstrap_admin(
    pool: &SqlitePool,
    reset_password: Option<String>,
    admin_username: Option<String>,
    admin_password: Option<String>,
    db_dir: Option<&Path>,
) {
    let username = admin_username
        .clone()
        .unwrap_or_else(|| "admin".to_string());

    if let Some(new_password) = reset_password {
        let existing: Option<i64> =
            sqlx::query_scalar("SELECT id FROM users WHERE role = 'admin' ORDER BY id LIMIT 1")
                .fetch_optional(pool)
                .await
                .ok()
                .flatten();

        match existing {
            Some(user_id) => match set_password(pool, user_id, &new_password).await {
                Ok(()) => {
                    let revoked = revoke_all_for_user(pool, user_id, None).await.unwrap_or(0);
                    let name = username_of(pool, user_id).await;
                    info!("PRISM_RESET_ADMIN_PASSWORD applied to '{name}' ({revoked} session(s) revoked)");
                }
                Err(e) => warn!("PRISM_RESET_ADMIN_PASSWORD could not be applied: {e}"),
            },
            None => {
                match create_user(
                    pool,
                    &username,
                    &format!("{username}@prism.local"),
                    &new_password,
                    "admin",
                )
                .await
                {
                    Ok(user_id) => {
                        info!("Created admin '{username}' from PRISM_RESET_ADMIN_PASSWORD (id {user_id})")
                    }
                    Err(e) => warn!("PRISM_RESET_ADMIN_PASSWORD rejected: {e}"),
                }
            }
        }
        return;
    }

    match admin_password {
        Some(password) => {
            if has_users(pool).await {
                warn!("PRISM_ADMIN_PASSWORD ignored: accounts already exist. Use PRISM_RESET_ADMIN_PASSWORD or POST /api/v1/auth/recover-admin from loopback.");
            } else {
                match create_user(
                    pool,
                    &username,
                    &format!("{username}@prism.local"),
                    &password,
                    "admin",
                )
                .await
                {
                    Ok(_) => {
                        info!("Created admin '{username}' from PRISM_ADMIN_PASSWORD at startup")
                    }
                    Err(e) => warn!("PRISM_ADMIN_USERNAME/PASSWORD bootstrap failed: {e}"),
                }
            }
        }
        None => {
            if admin_username.is_some() {
                warn!("PRISM_ADMIN_USERNAME set without PRISM_ADMIN_PASSWORD; no account created.");
            }
        }
    }

    if !has_users(pool).await {
        // Close the remote first-run window by default: remote claimers must
        // present this code, while loopback clients (with loopback trust on)
        // still claim with no extra step. Persisted so restarts show the same
        // code until the library is claimed.
        let code = match setup_token(pool).await {
            Some(existing) => existing,
            None => {
                let generated = generate_setup_code();
                if let Err(e) = set_setting(pool, "auth_setup_token", &generated).await {
                    warn!("Could not persist the first-run setup code: {e}");
                }
                generated
            }
        };
        if let Some(dir) = db_dir {
            if let Err(e) = write_setup_code_file(dir, &code) {
                warn!("Could not write setup-code.txt: {e}");
            }
        }
        warn!(
            "Prism first-run setup code: {code} (needed for remote claim; localhost does not need it)"
        );
    }
}

fn env_value(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

/// A coarse "Chrome on Android"-style label from the User-Agent, stored so the
/// sessions list is recognisable without dumping raw UA strings at the user.
pub fn session_label_from_user_agent(user_agent: Option<&str>) -> Option<String> {
    let ua = user_agent?.trim();
    if ua.is_empty() {
        return None;
    }
    let browser = if ua.contains("Edg/") {
        "Edge"
    } else if ua.contains("OPR/") || ua.contains("Opera") {
        "Opera"
    } else if ua.contains("Firefox/") {
        "Firefox"
    } else if ua.contains("MicroMessenger") {
        "WeChat"
    } else if ua.contains("CriOS") || ua.contains("Chrome/") {
        "Chrome"
    } else if ua.contains("Safari/") {
        "Safari"
    } else if ua.contains("curl/") {
        "curl"
    } else if ua.contains("prism-cli") {
        "prism-cli"
    } else {
        "Unknown browser"
    };
    let platform = if ua.contains("iPhone") {
        "iPhone"
    } else if ua.contains("iPad") {
        "iPad"
    } else if ua.contains("Android") {
        "Android"
    } else if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("Mac OS X") || ua.contains("Macintosh") {
        "macOS"
    } else if ua.contains("Linux") || ua.contains("X11") {
        "Linux"
    } else {
        "Unknown device"
    };
    // Headless clients send no platform token, and "curl on Unknown device" is
    // noise in a list someone reads to pick the device to sign out.
    if platform == "Unknown device" {
        Some(browser.to_string())
    } else {
        Some(format!("{browser} on {platform}"))
    }
}
