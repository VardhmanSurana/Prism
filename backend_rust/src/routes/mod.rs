// Request handlers must not panic on user input: poisoned locks are
// recovered and fallible response construction becomes a 500. Test code is
// exempt via clippy.toml (`allow-unwrap-in-tests`).
#![warn(clippy::unwrap_used)]

pub mod admin;
pub mod albums;
pub mod auth;
pub mod backups;
pub mod capabilities;
pub mod explore;
pub mod google_import;
pub mod jobs;
pub mod lan_sync;
pub mod library_export;
pub mod library_health;
pub mod maps;
pub mod memories;
pub mod models;
pub mod nle;
pub mod packs;
pub mod people;
pub mod photos;
pub mod photos_ai;
pub mod privacy;
pub mod quicklook;
pub mod settings;
pub mod shares;
pub mod stories;
pub mod sync;
pub mod system;
pub mod telemetry_api;
pub mod utilities;
pub mod vault;
pub mod video;

use axum::{
    extract::{Request, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use bytes::Bytes;
use http_body_util::BodyExt;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tower_http::trace::TraceLayer;
use tower_http::catch_panic::CatchPanicLayer;

use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

use crate::AppState;

/// Sample 1 in every N API requests for telemetry logging.
/// Configurable at runtime via settings API. Requests with errors (4xx/5xx) are ALWAYS logged.
/// A value of 1 means log every request; 0 means log nothing (errors still logged).
static TELEM_SAMPLE_RATE: AtomicU64 = AtomicU64::new(10);
static TELEM_COUNTER: AtomicU64 = AtomicU64::new(0);
static TELEM_ENABLED: AtomicBool = AtomicBool::new(true);
static TELEM_RESPONSE_LOGGING: AtomicBool = AtomicBool::new(false);

/// Whether telemetry collection is enabled globally.
/// When disabled, non-error events are suppressed and API request sampling
/// is paused (errors 4xx/5xx are still recorded).
pub fn get_telemetry_enabled() -> bool {
    TELEM_ENABLED.load(Ordering::Relaxed)
}

/// Enable or disable telemetry collection at runtime.
pub fn set_telemetry_enabled(enabled: bool) {
    TELEM_ENABLED.store(enabled, Ordering::Relaxed);
    // Reset counter so re-enabling starts sampling fresh
    TELEM_COUNTER.store(0, Ordering::Relaxed);
}

/// Whether to capture response body summaries in telemetry metadata.
pub fn get_telemetry_response_logging() -> bool {
    TELEM_RESPONSE_LOGGING.load(Ordering::Relaxed)
}

/// set_telemetry_response_logging - Updates set telemetry response logging.
pub fn set_telemetry_response_logging(enabled: bool) {
    TELEM_RESPONSE_LOGGING.store(enabled, Ordering::Relaxed);
}

/// Get the current telemetry sample rate (1-in-N requests logged).
pub fn get_telemetry_sample_rate() -> u64 {
    TELEM_SAMPLE_RATE.load(Ordering::Relaxed)
}

/// Set the telemetry sample rate. A value of 1 logs every request;
/// 0 disables non-error logging entirely.
pub fn set_telemetry_sample_rate(rate: u64) {
    TELEM_SAMPLE_RATE.store(rate, Ordering::Relaxed);
    // Reset counter so the next request starts fresh sampling
    TELEM_COUNTER.store(0, Ordering::Relaxed);
}

/// Extract a safe response summary from the body bytes without logging full payloads.
/// For JSON responses: extracts item count for arrays, status/error for objects.
fn extract_response_summary(body_bytes: &[u8], content_type: &str) -> Option<String> {
    if !content_type.contains("application/json") {
        return None;
    }
    // Cap at 4KB to avoid parsing huge payloads
    if body_bytes.len() > 4096 {
        return Some(format!(
            "{{\"truncated\":true,\"size_bytes\":{}}}",
            body_bytes.len()
        ));
    }
    let parsed: serde_json::Value = serde_json::from_slice(body_bytes).ok()?;
    match &parsed {
        serde_json::Value::Array(arr) => Some(format!("{{\"count\":{}}}", arr.len())),
        serde_json::Value::Object(obj) => {
            // Extract useful fields without logging the full object
            let mut summary = serde_json::Map::new();
            if let Some(v) = obj.get("status") {
                summary.insert("status".into(), v.clone());
            }
            if let Some(v) = obj.get("message") {
                summary.insert("message".into(), v.clone());
            }
            if let Some(v) = obj.get("error") {
                summary.insert("error".into(), v.clone());
            }
            if let Some(v) = obj.get("count") {
                summary.insert("count".into(), v.clone());
            }
            if let Some(v) = obj.get("total_events") {
                summary.insert("total_events".into(), v.clone());
            }
            if let Some(v) = obj.get("id") {
                summary.insert("id".into(), v.clone());
            }
            if let Some(v) = obj.get("enabled") {
                summary.insert("enabled".into(), v.clone());
            }
            if summary.is_empty() {
                Some("{}".to_string())
            } else {
                Some(serde_json::Value::Object(summary).to_string())
            }
        }
        _ => None,
    }
}

/// telemetry_tracking_layer - Performs telemetry tracking layer.
async fn telemetry_tracking_layer(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let start = std::time::Instant::now();
    let method = req.method().clone();
    let uri = req.uri().clone();
    let path = uri.path().to_string();
    let response_logging = TELEM_RESPONSE_LOGGING.load(Ordering::Relaxed);

    // Skip self-referential and high-frequency polling routes to avoid log noise
    let is_internal_poll = path.starts_with("/api/v1/telemetry/")
        || path == "/api/v1/utilities/background-jobs/status"
        || path == "/api/v1/settings/events";
    if is_internal_poll {
        return next.run(req).await;
    }

    let response = next.run(req).await;

    let duration_ms = start.elapsed().as_secs_f64() * 1000.0;
    let status_code = response.status().as_u16();
    let is_error = status_code >= 400;
    let status_str = if is_error { "error" } else { "ok" };

    // Sampling: always log errors, otherwise log 1 in TELEM_SAMPLE_RATE requests.
    // When telemetry is globally disabled, only errors are logged.
    let sample_rate = TELEM_SAMPLE_RATE.load(Ordering::Relaxed);
    let telemetry_enabled = TELEM_ENABLED.load(Ordering::Relaxed);
    let should_log = is_error
        || (telemetry_enabled && sample_rate > 0 && {
            let count = TELEM_COUNTER.fetch_add(1, Ordering::Relaxed);
            count % sample_rate == 0
        });

    if !should_log {
        return response;
    }

    // Optionally capture response body summary (only for non-GET requests)
    // Important: telemetry is best-effort and must never break the actual response.
    let (response, summary) = if response_logging && method != "GET" {
        // Check content-type BEFORE consuming the body to avoid unnecessary consumption
        let ct = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();

        if !ct.contains("json") {
            // Not JSON — skip body capture, return original response unchanged
            (response, None)
        } else {
            // JSON detected — consume body for summary extraction
            let (parts, body) = response.into_parts();
            match body.collect().await {
                Ok(collected) => {
                    let bytes: Bytes = collected.to_bytes();
                    let summary = extract_response_summary(&bytes, &ct);
                    let rebuilt = axum::body::Body::from(bytes);
                    (Response::from_parts(parts, rebuilt), summary)
                }
                Err(_) => {
                    // Body read failed — return response with empty body.
                    // This is a rare edge case in local apps; telemetry is best-effort
                    // and must never break the actual API response for the client.
                    (
                        Response::from_parts(parts, axum::body::Body::from("")),
                        None,
                    )
                }
            }
        }
    } else {
        (response, None)
    };

    // Build metadata
    let mut meta = serde_json::json!({
        "method": method.to_string(),
        "path": path,
        "status": status_code
    });
    if let Some(ref s) = summary {
        if let Ok(obj) = serde_json::from_str::<serde_json::Value>(s) {
            meta["response_summary"] = obj;
        } else {
            meta["response_summary"] = serde_json::Value::String(s.clone());
        }
    }

    // Fire-and-forget telemetry write (non-blocking via tokio::spawn)
    tokio::spawn(async move {
        let _ = state
            .telemetry
            .log_event(
                "backend",
                None,
                "api_request",
                Some(&path),
                Some(&method.to_string()),
                Some(&meta.to_string()),
                Some(status_str),
                Some(duration_ms),
            )
            .await;
    });

    response
}

type ApiKeyCacheMap = HashMap<usize, (Instant, bool, Option<String>)>;
static API_KEY_AUTH_CACHE: OnceLock<Mutex<ApiKeyCacheMap>> = OnceLock::new();

/// Invalidate the cached API key auth state (called when security settings change).
pub fn invalidate_api_key_cache() {
    if let Some(cache) = API_KEY_AUTH_CACHE.get() {
        if let Ok(mut map) = cache.lock() {
            map.clear();
        }
    }
}

/// Resolve whether API-key protection is on and which key to expect.
///
/// Cached for two seconds per `AppState` because it reads the settings table on
/// every request; keyed by the state id so separate pools never share an answer.
pub async fn resolve_api_key_gate(state: &Arc<AppState>) -> (bool, Option<String>) {
    let state_key = state.state_id as usize;
    let cache = API_KEY_AUTH_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let cached = cache.lock().ok().and_then(|mut map| {
        if map.len() > 64 {
            map.retain(|_, (ts, _, _)| ts.elapsed() < Duration::from_secs(5));
        }
        map.get(&state_key).and_then(|(ts, enabled, key)| {
            if ts.elapsed() < Duration::from_secs(2) {
                Some((*enabled, key.clone()))
            } else {
                None
            }
        })
    });

    if let Some(pair) = cached {
        return pair;
    }

    // Check dynamic DB settings first
    let db_enabled: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'api_key_enabled'")
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let master_key = *state.vault_key.read();
    let vault_key_val =
        crate::services::secrets::get_secret(&state.db, &master_key, "api_key").await;

    let pair = match db_enabled.as_deref() {
        Some("true") => (true, vault_key_val.or_else(|| state.config.api_key.clone())),
        Some("false") => (false, None),
        _ => {
            // Only enforce if an explicit API_KEY was supplied via environment or CLI flag.
            // When running purely local/desktop with an auto-generated key, protection is off until explicitly enabled.
            let is_explicit_env = std::env::var("API_KEY").is_ok();
            if is_explicit_env {
                (true, state.config.api_key.clone())
            } else {
                (false, None)
            }
        }
    };

    if let Ok(mut map) = cache.lock() {
        map.insert(state_key, (Instant::now(), pair.0, pair.1.clone()));
    }
    pair
}

/// Compare two secret strings in constant time using `subtle::ConstantTimeEq`
/// over SHA-256 digests to prevent timing attacks and string-length timing leakage.
pub fn constant_time_eq_str(a: &str, b: &str) -> bool {
    use sha2::{Digest, Sha256};
    use subtle::ConstantTimeEq;
    let hash_a = Sha256::digest(a.as_bytes());
    let hash_b = Sha256::digest(b.as_bytes());
    hash_a.ct_eq(&hash_b).into()
}

/// Compare two secret byte slices in constant time using `subtle::ConstantTimeEq`
/// over SHA-256 digests to prevent timing attacks.
#[allow(dead_code)]
pub fn constant_time_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    use subtle::ConstantTimeEq;
    let hash_a = Sha256::digest(a);
    let hash_b = Sha256::digest(b);
    hash_a.ct_eq(&hash_b).into()
}

// ponytail: per-IP sliding-window rate limiter keyed by path. In-memory,
// resets on restart — sufficient for a local-first app. If multi-process
// or distributed blocking matters, move to a shared store.
struct RateLimiter {
    buckets: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl RateLimiter {
    /// check - Performs sliding-window check with bounded bucket eviction.
    fn check(&self, key: &str, max_requests: usize, window: Duration) -> bool {
        let mut buckets = self.buckets.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        if buckets.len() > 512 {
            buckets.retain(|_, deque| {
                while deque
                    .front()
                    .is_some_and(|t| now.duration_since(*t) > window)
                {
                    deque.pop_front();
                }
                !deque.is_empty()
            });
        }
        let entry = buckets.entry(key.to_string()).or_default();
        while entry
            .front()
            .is_some_and(|t| now.duration_since(*t) > window)
        {
            entry.pop_front();
        }
        if entry.len() >= max_requests {
            return false;
        }
        entry.push_back(now);
        true
    }

    /// Would the next attempt be refused, and how long until the window frees?
    /// Deliberately does not insert: a login that succeeds must not consume a
    /// failure slot.
    fn would_block(&self, key: &str, max_requests: usize, window: Duration) -> Option<Duration> {
        let buckets = self.buckets.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        let deque = buckets.get(key)?;
        let live: usize = deque
            .iter()
            .filter(|t| now.duration_since(**t) <= window)
            .count();
        if live < max_requests {
            return None;
        }
        let oldest = *deque.iter().find(|t| now.duration_since(**t) <= window)?;
        Some(window.saturating_sub(now.duration_since(oldest)))
    }

    /// Note one failure/attempt, evicting stale buckets past 512 keys.
    fn record(&self, key: &str, window: Duration) {
        let mut buckets = self.buckets.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        if buckets.len() > 512 {
            buckets.retain(|_, deque| {
                while deque
                    .front()
                    .is_some_and(|t| now.duration_since(*t) > window)
                {
                    deque.pop_front();
                }
                !deque.is_empty()
            });
        }
        buckets.entry(key.to_string()).or_default().push_back(now);
    }

    fn clear(&self, key: &str) {
        if let Ok(mut buckets) = self.buckets.lock() {
            buckets.remove(key);
        }
    }
}

static RATE_LIMITER: OnceLock<RateLimiter> = OnceLock::new();

// --- login / setup throttling -------------------------------------------

/// Failed sign-in attempts allowed per IP+username before cooldown.
const LOGIN_MAX_FAILURES: usize = 5;
/// ...and per IP across all usernames, to blunt spraying against one host.
const LOGIN_IP_MAX_FAILURES: usize = 20;
/// Both windows, and the setup limit, share this duration.
const AUTH_WINDOW: Duration = Duration::from_secs(15 * 60);
const SETUP_MAX_ATTEMPTS: usize = 5;

static LOGIN_LIMITER: OnceLock<RateLimiter> = OnceLock::new();

fn login_limiter() -> &'static RateLimiter {
    LOGIN_LIMITER.get_or_init(|| RateLimiter {
        buckets: Mutex::new(HashMap::new()),
    })
}

/// Buckets are keyed by the `AppState` id so a test's failed logins can never
/// block a running server's, and vice versa.
fn auth_bucket(state: &Arc<AppState>, kind: &str, identity: &str) -> String {
    format!("{kind}:{}:{identity}", state.state_id)
}

/// Seconds until `username` may try again from `ip`, checking both buckets.
pub fn login_retry_after(state: &Arc<AppState>, ip: &str, username: &str) -> Option<u64> {
    let per_user = login_limiter().would_block(
        &auth_bucket(state, "login", &format!("{ip}:{username}")),
        LOGIN_MAX_FAILURES,
        AUTH_WINDOW,
    );
    let per_ip = login_limiter().would_block(
        &auth_bucket(state, "loginip", ip),
        LOGIN_IP_MAX_FAILURES,
        AUTH_WINDOW,
    );
    per_user.or(per_ip).map(|wait| wait.as_secs().max(1))
}

pub fn record_login_failure(state: &Arc<AppState>, ip: &str, username: &str) {
    login_limiter().record(
        &auth_bucket(state, "login", &format!("{ip}:{username}")),
        AUTH_WINDOW,
    );
    login_limiter().record(&auth_bucket(state, "loginip", ip), AUTH_WINDOW);
}

/// A success resets the pair's bucket so a shared NAT or kiosk doesn't inherit
/// the previous user's typos.
pub fn clear_login_failures(state: &Arc<AppState>, ip: &str, username: &str) {
    login_limiter().clear(&auth_bucket(state, "login", &format!("{ip}:{username}")));
}

pub fn setup_retry_after(state: &Arc<AppState>, ip: &str) -> Option<u64> {
    login_limiter()
        .would_block(
            &auth_bucket(state, "setup", ip),
            SETUP_MAX_ATTEMPTS,
            AUTH_WINDOW,
        )
        .map(|wait| wait.as_secs().max(1))
}

pub fn record_setup_attempt(state: &Arc<AppState>, ip: &str) {
    login_limiter().record(&auth_bucket(state, "setup", ip), AUTH_WINDOW);
}

/// Sliding-window rate limit (20 req/min) per client IP + path for expensive
/// endpoints. Mirrors Python's `rate_limit` on video/subtitle routes.
async fn rate_limit_layer(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let is_limited = path.starts_with("/api/v1/video/")
        || path.starts_with("/api/v1/photos/inpaint/process")
        || path.starts_with("/api/v1/photos/magic-eraser/process");
    if is_limited {
        let ip = req
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "unknown".to_string());
        let key = format!("{}:{}", ip, path);
        let limiter = RATE_LIMITER.get_or_init(|| RateLimiter {
            buckets: Mutex::new(HashMap::new()),
        });
        if !limiter.check(&key, 20, Duration::from_secs(60)) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({"error": "Rate limit exceeded"})),
            )
                .into_response();
        }
    }
    next.run(req).await
}

#[derive(OpenApi)]
#[openapi(
    components(schemas(
        crate::models::HealthStatus,
        crate::models::PhotoStatsResponse,
        crate::models::Photo,
        crate::models::Album,
        crate::models::Person,
        crate::models::ResourceShare,
        crate::routes::shares::CreateShareRequest,
        crate::routes::shares::CreateShareResponse,
        crate::routes::shares::SharedResourceResponse,
    )),
    tags(
        (name = "system", description = "System & Health endpoints"),
        (name = "photos", description = "Photo management endpoints"),
        (name = "albums", description = "Album management endpoints"),
        (name = "people", description = "People & Face recognition endpoints"),
        (name = "shares", description = "Resource-based sharing endpoints")
    )
)]
pub struct ApiDoc;

/// Prism binds both the dev server and the API to `0.0.0.0`, so the UI is
/// routinely opened from another device on the LAN (e.g. `http://192.168.1.20:3005`).
/// Those origins are not in a static allow-list, so the default policy accepts
/// loopback, Tauri, and private-network hosts while still rejecting public ones.
fn is_private_network_origin(origin: &header::HeaderValue) -> bool {
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    if origin == "tauri://localhost" || origin == "http://tauri.localhost" {
        return true;
    }
    let Some((_, authority)) = origin.split_once("://") else {
        return false;
    };
    let authority = authority.split('/').next().unwrap_or(authority);
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host == "localhost" || host == "127.0.0.1" || host == "::1" {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Credential gate
// ---------------------------------------------------------------------------

/// Which credential authenticated the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrincipalKind {
    /// The machine the server runs on, trusted while `auth_trust_loopback` is on.
    Loopback,
    /// A `Authorization: Bearer` session token.
    Session,
    /// A `?auth_token=` media credential, GET/HEAD only.
    Media,
    /// The optional API key, when protection is enabled.
    ApiKey,
}

/// Identity attached to a request by [`auth_gate_layer`]. Handlers read it with
/// `routes::auth::OptPrincipal`; on public paths it may be absent.
#[derive(Debug, Clone)]
pub struct RequestPrincipal {
    pub kind: PrincipalKind,
    pub user_id: Option<i64>,
    /// Display name of the owning account; empty for loopback and API-key
    /// callers, which have no user row behind them.
    pub username: String,
    pub role: String,
    pub session_id: Option<i64>,
}

impl RequestPrincipal {
    /// Loopback is the machine owner, so it carries admin rights without being
    /// a row in `users`.
    pub fn is_admin(&self) -> bool {
        self.kind == PrincipalKind::Loopback || self.role == "admin"
    }
}

/// Roots that require a credential. Everything else — the SPA shell and its
/// assets, `/health`, the docs — is open by construction, so a newly added
/// top-level file route is public until listed here. That is the one failure
/// mode this design has, which is why `test_gate_covers_all_registered_routes`
/// asserts a representative list.
const GATED_PREFIXES: &[&str] = &[
    "/api/v1",
    "/admin",
    "/local",
    "/transcode",
    "/hls/playlist",
    "/thumbnails",
];

/// Sign-in entry points. These have to be reachable with no credential — the
/// reason API-key protection used to lock everyone out, `/login` included.
const PUBLIC_AUTH_PATHS: &[&str] = &[
    "/api/v1/auth/status",
    "/api/v1/auth/setup",
    "/api/v1/auth/login",
    "/api/v1/auth/logout",
    "/api/v1/auth/recover-admin",
];

/// Device discovery runs before anyone has an account to sign in with.
const PUBLIC_LAN_PATHS: &[&str] = &["/api/v1/lan/nearby", "/api/v1/lan/network-info"];

pub(crate) fn is_public(path: &str, method: &axum::http::Method) -> bool {
    use axum::http::Method;

    if path == "/"
        || path == "/health"
        || path.starts_with("/swagger-ui")
        || path.starts_with("/api-docs")
    {
        return true;
    }
    // Exact matches only: `/auth/status` must not exempt `/auth/sessions`.
    if PUBLIC_AUTH_PATHS.contains(&path) || path == "/api/v1/lan/pair/request" {
        return true;
    }
    if method != Method::GET && method != Method::HEAD {
        return false;
    }
    path.starts_with("/api/v1/sample-images/")
        || PUBLIC_LAN_PATHS.contains(&path)
        || is_share_view(path)
}

/// The anonymous share portal: `GET /shares/{token}` and its `download`.
/// `DELETE /shares/{token}` (revoking the share) stays gated.
fn is_share_view(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/api/v1/shares/") else {
        return false;
    };
    match rest.split_once('/') {
        None => !rest.is_empty(),
        Some((token, "download")) => !token.is_empty(),
        Some(_) => false,
    }
}

pub(crate) fn gated_prefix(path: &str) -> bool {
    GATED_PREFIXES.iter().any(|prefix| path.starts_with(prefix))
}

static CONNECT_INFO_WARNED: AtomicBool = AtomicBool::new(false);

/// The address this request is judged on.
///
/// `X-Forwarded-For` can only *remove* trust, never grant it. A loopback peer
/// that claims a different client is demoted to that claim (so a reverse proxy
/// in front of Prism does not hand every LAN client machine-owner rights), and
/// a non-loopback peer's header is ignored entirely (it is already untrusted).
fn effective_peer(req: &Request) -> std::net::IpAddr {
    let connect = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|axum::extract::ConnectInfo(addr)| *addr);
    effective_peer_from(connect, req.headers())
}

/// [`effective_peer`] over the pieces a handler can extract. Missing
/// `ConnectInfo` is treated as loopback, so tests using `oneshot` keep behaving
/// like a local client; production always supplies it.
pub fn effective_peer_from(
    connect: Option<std::net::SocketAddr>,
    headers: &header::HeaderMap,
) -> std::net::IpAddr {
    use std::net::{IpAddr, Ipv4Addr};

    let Some(direct) = connect.map(|addr| addr.ip()) else {
        if !CONNECT_INFO_WARNED.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                "No ConnectInfo on the request; treating clients as loopback. \
                 axum::serve must use into_make_service_with_connect_info."
            );
        }
        return IpAddr::V4(Ipv4Addr::LOCALHOST);
    };
    if !direct.is_loopback() {
        return direct;
    }
    forwarded_client_ip(headers).unwrap_or(direct)
}

fn forwarded_client_ip(headers: &header::HeaderMap) -> Option<std::net::IpAddr> {
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        return xff.split(',').next().and_then(parse_addr_token);
    }
    let forward = headers.get("forward").and_then(|v| v.to_str().ok())?;
    for part in forward.split(';') {
        let part = part.trim();
        if let Some(rest) = part
            .strip_prefix("for=")
            .or_else(|| part.strip_prefix("For="))
        {
            if let Some(addr) = parse_addr_token(rest) {
                return Some(addr);
            }
        }
    }
    None
}

/// One address token, tolerating `:port` suffixes and bracketed IPv6.
fn parse_addr_token(token: &str) -> Option<std::net::IpAddr> {
    let token = token.trim().trim_matches('"');
    if let Ok(ip) = token.parse() {
        return Some(ip);
    }
    // RFC 7239 brackets an IPv6 address so its own colons are not mistaken for a
    // port separator: `for="[2001:db8::1]:8080"`.
    if let Some(bracketed) = token.strip_prefix('[') {
        return bracketed.split(']').next()?.parse().ok();
    }
    // Only strip a single `:port`; a bare IPv6 has several colons and would have
    // parsed above.
    token
        .split_once(':')
        .and_then(|(host, _)| host.parse().ok())
}

/// Bearer token from the `Authorization` header, scheme optional.
pub fn bearer_token(headers: &header::HeaderMap) -> Option<&str> {
    let value = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)?;
    let token = value
        .strip_prefix("Bearer ")
        .or_else(|| value.strip_prefix("bearer "))
        .unwrap_or(value) // older clients omit the scheme
        .trim();
    (!token.is_empty()).then_some(token)
}

/// Media tokens are `URL_SAFE_NO_PAD` base64, so nothing needs percent-decoding
/// and the query can be scanned without an allocation or a serde round-trip.
pub(crate) fn query_param<'a>(query: Option<&'a str>, name: &str) -> Option<&'a str> {
    query?.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then_some(value)
    })
}

static LOOPBACK_TRUST_CACHE: OnceLock<Mutex<HashMap<usize, (Instant, bool)>>> = OnceLock::new();

/// Drop the cached `auth_trust_loopback` answer (called when the setting changes).
pub fn invalidate_loopback_trust_cache() {
    if let Some(cache) = LOOPBACK_TRUST_CACHE.get() {
        if let Ok(mut map) = cache.lock() {
            map.clear();
        }
    }
}

async fn loopback_trust_enabled(state: &Arc<AppState>) -> bool {
    let cache = LOOPBACK_TRUST_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = state.state_id as usize;
    if let Ok(map) = cache.lock() {
        if let Some((ts, value)) = map.get(&key) {
            if ts.elapsed() < Duration::from_secs(2) {
                return *value;
            }
        }
    }
    let value = crate::services::auth::trust_loopback_enabled(&state.db).await;
    if let Ok(mut map) = cache.lock() {
        if map.len() > 64 {
            map.retain(|_, (ts, _)| ts.elapsed() < Duration::from_secs(5));
        }
        map.insert(key, (Instant::now(), value));
    }
    value
}

enum Credential {
    /// Nothing presented.
    Anonymous,
    Principal(RequestPrincipal),
    /// Something was presented and is dead; the reason is what the SPA keys its
    /// "session expired, sign in again" flow on.
    Rejected(&'static str),
}

/// Try every credential in trust order. A dead session does not stop the API
/// key from being considered, so a configured key still works after a session
/// expires.
///
/// Takes the pieces it needs rather than `&Request`: `Request`'s body is not
/// `Sync`, so borrowing a request across an `await` would make the middleware's
/// future non-`Send` and the layer would not attach.
async fn resolve_credential(
    state: &Arc<AppState>,
    headers: &header::HeaderMap,
    media_token: Option<&str>,
    peer: std::net::IpAddr,
    path: &str,
) -> Credential {
    use crate::services::auth::{self, SessionStatus};

    let mut rejection: Option<&'static str> = None;

    // A relayed request arrives from 127.0.0.1, but it did not originate on
    // this machine. `relay_client` injects this header *after* decrypting the
    // frame, so a remote client cannot strip it to inherit loopback's
    // machine-owner rights. It must authenticate with a real session or key.
    let relayed = headers.get("x-prism-relay-bridge").is_some();

    if peer.is_loopback() && !relayed && loopback_trust_enabled(state).await {
        return Credential::Principal(RequestPrincipal {
            kind: PrincipalKind::Loopback,
            user_id: None,
            username: String::new(),
            role: "admin".to_string(),
            session_id: None,
        });
    }

    if let Some(token) = bearer_token(headers) {
        match auth::verify_session(&state.db, token).await {
            SessionStatus::Active(record) => {
                return Credential::Principal(RequestPrincipal {
                    kind: PrincipalKind::Session,
                    user_id: Some(record.user_id),
                    username: record.username,
                    role: record.role,
                    session_id: Some(record.id),
                });
            }
            SessionStatus::Refused(reason) => {
                rejection = Some(match reason {
                    auth::Rejection::Missing => "session_missing",
                    auth::Rejection::Revoked => "session_revoked",
                    auth::Rejection::Expired => "session_expired",
                });
            }
        }
    }

    if let Some(token) = media_token {
        let master_key = *state.vault_key.read();
        if let Some(principal) = auth::verify_media_token(&master_key, token) {
            if auth::media_session_alive(&state.db, principal.session_id).await {
                return Credential::Principal(RequestPrincipal {
                    kind: PrincipalKind::Media,
                    user_id: Some(principal.user_id),
                    username: auth::username_of(&state.db, principal.user_id).await,
                    role: auth::role_of(&state.db, principal.user_id).await,
                    session_id: Some(principal.session_id),
                });
            }
            rejection = Some("session_revoked");
        } else {
            rejection = Some("unauthorized");
        }
    }

    if headers.get("x-api-key").is_some() {
        let (enabled, expected) = resolve_api_key_gate(state).await;
        if let (true, Some(expected)) = (enabled, expected) {
            let supplied = headers
                .get("x-api-key")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if constant_time_eq_str(supplied, &expected) {
                return Credential::Principal(RequestPrincipal {
                    kind: PrincipalKind::ApiKey,
                    user_id: None,
                    username: String::new(),
                    role: "admin".to_string(),
                    session_id: None,
                });
            }
            rejection = Some("invalid_api_key");
        }
    }

    // Two desktop peers on a LAN share a pairing PIN (the same secret
    // `pair_with_peer` checks). It grants access to `/api/v1/lan/*` only, so
    // media sync works between two machines without opening the whole API.
    if path.starts_with("/api/v1/lan/") {
        if let Some(pin) = headers
            .get("x-prism-lan-pin")
            .and_then(|v| v.to_str().ok())
            .filter(|p| !p.is_empty())
        {
            let expected: Option<String> =
                sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = 'lan_sync_pin'")
                    .fetch_optional(&state.db)
                    .await
                    .ok()
                    .flatten()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty());
            if let Some(expected) = expected {
                if constant_time_eq_str(pin, &expected) {
                    return Credential::Principal(RequestPrincipal {
                        kind: PrincipalKind::ApiKey,
                        user_id: None,
                        username: String::new(),
                        role: "admin".to_string(),
                        session_id: None,
                    });
                }
                rejection = Some("invalid_lan_pin");
            }
        }
    }

    match rejection {
        Some(reason) => Credential::Rejected(reason),
        None => Credential::Anonymous,
    }
}

/// A media credential travels in the URL, so a shared cache in front of Prism
/// could store bytes under a token-bearing key. `private` rules that out and
/// still lets the browser reuse the response, which is the whole point of the
/// 7-day token TTL: `max-age` directives survive this rewrite.
fn downgrade_to_private(headers: &mut header::HeaderMap) {
    let value = match headers
        .get(header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
    {
        Some(existing) if existing.contains("private") => return,
        Some(existing) if existing.contains("public") => existing.replace("public", "private"),
        Some(existing) => format!("private, {existing}"),
        None => "private".to_string(),
    };
    if let Ok(v) = header::HeaderValue::from_str(&value) {
        headers.insert(header::CACHE_CONTROL, v);
    }
}

fn unauthorized_response(reason: &str) -> Response {
    let mut headers = header::HeaderMap::new();
    // `X-Prism-Auth-Reason` lets the frontend branch without parsing a body —
    // useful for `<img>` and `EventSource`, where the JSON is unreachable.
    if let Ok(value) = header::HeaderValue::from_str(reason) {
        headers.insert("x-prism-auth-reason", value);
    }
    if let Ok(value) = header::HeaderValue::from_str(&format!(
        "Bearer error=\"invalid_token\", error_description=\"{reason}\""
    )) {
        headers.insert(header::WWW_AUTHENTICATE, value);
    }
    (
        StatusCode::UNAUTHORIZED,
        headers,
        Json(serde_json::json!({ "error": "unauthorized", "reason": reason })),
    )
        .into_response()
}

/// The single credential decision point for the whole server.
///
/// Attached to the **outer** router, so it sees full paths — a layer inside
/// `nest("/api/v1", …)` would only ever see `/login`, which cannot be told
/// apart from `/api/v1/login`. It sits just under CORS, so preflight OPTIONS is
/// answered without a credential, and above the rate limiter and telemetry,
/// which therefore still run first and record the 401.
async fn auth_gate_layer(
    State(state): State<Arc<AppState>>,
    mut req: Request,
    next: Next,
) -> Response {
    use axum::http::Method;

    let path = req.uri().path().to_string();
    let method = req.method().clone();
    let peer = effective_peer(&req);
    // A media credential is a `<img>`/`<video>` affordance: never accepted on a
    // method that can change state, so a token leaked in a URL cannot delete or
    // upload anything even if someone replays it.
    let media_token = if method == Method::GET || method == Method::HEAD {
        query_param(req.uri().query(), "auth_token").map(str::to_string)
    } else {
        None
    };

    let credential =
        resolve_credential(&state, req.headers(), media_token.as_deref(), peer, &path).await;

    if let Credential::Principal(principal) = &credential {
        if let Err(response) = enforce_photo_scope(&state, principal, &path).await {
            return response;
        }
        req.extensions_mut().insert(principal.clone());
        let mut response = next.run(req).await;
        if principal.kind == PrincipalKind::Media {
            downgrade_to_private(response.headers_mut());
        }
        return response;
    }

    if is_public(&path, &method) || !gated_prefix(&path) {
        return next.run(req).await;
    }

    let reason = match credential {
        Credential::Rejected(reason) => reason,
        // Nothing presented, or a key that is off: the SPA's "go sign in" case.
        _ => "session_missing",
    };
    unauthorized_response(reason)
}

/// Per-user library enforcement for the one path shape that addresses a single
/// photo.
///
/// Listing and search filter their own queries; this covers every
/// `/api/v1/photos/:id…` request (metadata, file, thumbnail, edit history and
/// every mutation) in one place. A non-owner gets the same 404 a missing photo
/// gets, so the id space does not leak. Action words such as
/// `bulk-adjustments` match no row and are left to their handlers.
async fn enforce_photo_scope(
    state: &Arc<AppState>,
    principal: &RequestPrincipal,
    path: &str,
) -> Result<(), Response> {
    use crate::services::library_scope;

    // Admins and the machine owner see the whole library, and shared mode has
    // nothing to enforce.
    if principal.is_admin() || principal.kind == PrincipalKind::Loopback {
        return Ok(());
    }
    let Some(rest) = path.strip_prefix("/api/v1/photos/") else {
        return Ok(());
    };
    let identifier = rest.split('/').next().unwrap_or("");
    if identifier.is_empty() {
        return Ok(());
    }
    let scope = library_scope::PhotoScope::for_principal(&state.db, Some(principal)).await;
    if scope.owner_filter.is_none() {
        return Ok(());
    }

    match library_scope::owner_of(&state.db, identifier).await {
        Ok(Some(owner)) if !scope.allows(owner) => Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "not_found" })),
        )
            .into_response()),
        Ok(_) => Ok(()),
        Err(error) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": error.to_string() })),
        )
            .into_response()),
    }
}

/// Converts a panic anywhere in a handler (including an `.unwrap()`/`.expect()`
/// on unexpected input) into a normal JSON 500 response instead of dropping
/// the connection with no response at all. This is a backstop, not a license
/// to leave `.unwrap()` in request-handling code: it only contains the blast
/// radius of a panic to the one request that triggered it, so the rest of
/// the server (and any `std::sync::Mutex` such a handler is NOT currently
/// holding when it panics) keeps working.
fn handle_panic(err: Box<dyn std::any::Any + Send + 'static>) -> Response {
    let detail = if let Some(s) = err.downcast_ref::<String>() {
        s.clone()
    } else if let Some(s) = err.downcast_ref::<&str>() {
        s.to_string()
    } else {
        "unknown panic payload".to_string()
    };
    tracing::error!(panic.message = %detail, "request handler panicked");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        axum::Json(serde_json::json!({ "error": "internal_error", "detail": detail })),
    )
        .into_response()
}

/// create_router - Handles create router.
pub fn create_router(state: Arc<AppState>) -> Router {
    // CORS: DB-backed allowed_origins (already merged with ALLOWED_ORIGINS by
    // Config::from_env + app_config::apply_overrides). Empty means the default
    // private-network origins predicate.
    let cors = if state.config.allowed_origins.iter().any(|o| o.trim() == "*") {
        CorsLayer::very_permissive()
    } else if !state.config.allowed_origins.is_empty() {
        let origins: Vec<header::HeaderValue> = state
            .config
            .allowed_origins
            .iter()
            .filter_map(|s| s.trim().parse().ok())
            .collect();
        CorsLayer::new()
            .allow_origin(origins)
            .allow_methods(Any)
            .allow_headers(Any)
    } else {
        CorsLayer::new()
            .allow_origin(AllowOrigin::predicate(|origin, _| {
                is_private_network_origin(origin)
            }))
            .allow_methods(Any)
            .allow_headers(Any)
    };
    let api_routes = Router::new()
        .route("/photos/stats", get(system::get_photo_stats))
        .route("/system/hardware", get(system::get_hardware_profile))
        .route("/system/update-check", get(system::check_for_updates))
        .route("/photos/upload", post(photos::upload_photo))
        .route("/photos/upload/", post(photos::upload_photo))
        // Resumable uploads: init → chunks → complete (see upload_session.rs).
        // Registered before /photos/:id… is irrelevant for the router, but
        // keep them grouped with the one-shot upload they extend.
        .route("/photos/upload/init", post(photos::init_upload))
        .route("/photos/upload/:session/chunk", put(photos::upload_chunk))
        .route(
            "/photos/upload/:session/complete",
            post(photos::complete_upload),
        )
        .route("/photos/upload/:session", delete(photos::cancel_upload))
        .route("/photos/upload-blob", post(photos::upload_blob))
        .route("/photos/import-url", post(photos::import_from_url))
        .route("/photos/inpaint/unload", post(photos::unload_inpaint))
        .route("/photos/magic-eraser/unload", post(photos::unload_inpaint))
        .route("/photos/expand-directory", post(photos::expand_directory))
        .route("/photos/import-batch", post(photos::import_batch))
        .route("/sample-images/:filename", get(photos::serve_sample_image))
        .route(
            "/photos/bulk-adjustments",
            post(photos::bulk_update_adjustments),
        )
        .route("/photos", get(photos::list_photos))
        .route("/photos/", get(photos::list_photos))
        .route("/photos/:id", get(photos::get_photo))
        .route("/photos/:id/metadata", get(photos::get_photo_metadata))
        .route("/photos/:id/file", get(photos::get_photo_file))
        .route("/photos/:id/thumbnail", get(photos::get_photo_thumbnail))
        .route("/photos/:id/face-crop", get(photos::get_photo_face_crop))
        .route("/photos/:id/animated", get(photos::get_photo_animated))
        .route("/photos/:id/motion", get(photos::get_photo_motion))
        .route("/photos/:id/faces", get(people::get_photo_faces))
        .route("/photos/:id/favorite", post(photos::toggle_favorite))
        .route("/photos/:id/trash", post(photos::toggle_trash))
        .route("/photos/:id/restore", post(photos::restore_photo))
        .route(
            "/photos/:uuid/purge",
            axum::routing::delete(photos::purge_photo),
        )
        .route(
            "/photos/:id/location",
            axum::routing::put(photos::update_photo_location),
        )
        .route(
            "/photos/:id/adjustments",
            axum::routing::put(photos::update_photo_adjustments),
        )
        .route(
            "/photos/:id/history",
            get(photos::get_photo_edit_history).put(photos::update_photo_edit_history),
        )
        .route("/photos/:id/tag-face", post(photos::tag_photo_face))
        .route(
            "/photos/:id/tags",
            axum::routing::put(photos::update_photo_tags),
        )
        .route(
            "/photos/:id/people",
            axum::routing::put(photos::update_photo_people),
        )
        .route(
            "/photos/:id/ocr-bboxes",
            post(photos_ai::trigger_ocr_bboxes),
        )
        .route("/photos/inpaint/process", post(photos_ai::process_inpaint))
        .route(
            "/photos/magic-eraser/process",
            post(photos_ai::process_inpaint),
        )
        .route("/photos/depth/process", post(photos_ai::process_depth))
        .route("/photos/enhance/upscale", post(photos_ai::upscale_photo))
        .route(
            "/photos/enhance/face-restore",
            post(photos_ai::face_restore_photo),
        )
        .route("/photos/denoise", post(photos_ai::denoise_photo))
        .route("/photos/caption", post(photos_ai::caption_photo))
        .route("/photos/detect", post(photos_ai::detect_photo))
        .route("/photos/sam/select", post(photos_ai::sam_select))
        .route("/photos/:id/summary", get(photos_ai::get_summary))
        .route("/photos/:id/embedding", get(photos_ai::get_embedding))
        .route(
            "/photos/:id/summary/generate",
            post(photos_ai::generate_summary),
        )
        .route("/photos/:id/xmp", post(photos_ai::xmp_operation))
        .route("/photos/:id/lock", post(photos_ai::toggle_lock))
        .route("/photos/:id/unlock", post(photos_ai::unlock_photo))
        .route(
            "/photos/:id/metadata",
            put(photos_ai::update_photo_metadata),
        )
        .route("/photos/:id/rename", put(photos::rename_photo))
        .route(
            "/photos/semantic-masks/:photo_id",
            get(photos_ai::get_semantic_masks),
        )
        .route(
            "/photos/background-mask/:photo_id",
            get(photos_ai::get_background_mask),
        )
        .route(
            "/photos/portrait-masks/:photo_id",
            get(photos_ai::get_portrait_masks),
        )
        .route(
            "/photos/auto-enhance/:photo_id",
            post(photos_ai::get_auto_enhance),
        )
        .route("/photos/xmp/export", post(photos_ai::xmp_export))
        .route("/photos/xmp/import", post(photos_ai::xmp_import))
        .route(
            "/photos/xmp/upload-import",
            post(photos_ai::xmp_upload_import),
        )
        .route("/photos/xmp/check/:photo_id", get(photos_ai::xmp_check))
        .route("/photos/export", post(photos_ai::export_photos))
        .route("/photos/directory", post(photos_ai::list_directory))
        .route(
            "/albums/memories/highlights",
            get(albums::get_memories_highlights),
        )
        .route("/albums/smart", get(albums::list_smart_albums))
        .route(
            "/albums/smart/photos",
            get(albums::get_smart_album_photos_by_id),
        )
        .route("/albums/smart/refresh", post(albums::refresh_auto_albums))
        .route(
            "/albums/smart/reclassify",
            post(albums::reclassify_all_photos),
        )
        .route(
            "/albums/smart/:smart_type/photos",
            get(albums::get_smart_album_photos),
        )
        .route(
            "/albums",
            get(albums::list_albums).post(albums::create_album),
        )
        .route(
            "/albums/",
            get(albums::list_albums).post(albums::create_album),
        )
        .route("/albums/:id", delete(albums::delete_album))
        .route("/albums/:id/photos", get(albums::get_album_photos))
        .route("/albums/:id/rename", post(albums::rename_album))
        .route("/albums/:id/add-photos", post(albums::add_photos_to_album))
        .route(
            "/albums/:id/remove-photos",
            post(albums::remove_photos_from_album),
        )
        .route("/albums/:id/set-cover", post(albums::set_album_cover))
        .route("/people", get(people::list_people))
        .route("/people/", get(people::list_people))
        .route("/people/cluster", post(people::trigger_clustering))
        .route("/people/rescan-all", post(people::rescan_all_faces))
        .route("/people/merge", post(people::merge_people))
        .route("/people/pending-faces", get(people::list_pending_faces))
        .route("/people/:id/photos", get(people::get_person_photos))
        .route("/people/:id", delete(people::delete_person))
        .route(
            "/people/:id/name",
            put(people::rename_person).post(people::rename_person),
        )
        .route("/people/:id/pending-faces", get(people::get_pending_faces))
        .route(
            "/people/pending-faces/:pending_id/feedback",
            post(people::submit_pending_face_feedback),
        )
        .route("/people/scan/:photo_id", post(people::scan_photo_faces))
        .route(
            "/people/settings",
            get(people::get_people_settings).put(people::save_people_settings),
        )
        .route("/explore", get(explore::explore_photos))
        .route("/explore/", get(explore::explore_photos))
        .route("/explore/insights", get(explore::explore_insights))
        .route("/explore/themes", get(explore::explore_themes))
        .route("/explore/on-this-day", get(explore::explore_on_this_day))
        .route("/memories/today", get(memories::today))
        .route("/memories/hide", post(memories::hide))
        .route("/memories/hidden", get(memories::hidden))
        .route("/memories/restore", post(memories::restore))
        .route(
            "/explore/capture-activity",
            get(explore::explore_capture_activity),
        )
        .route(
            "/explore/rediscover-prompts",
            get(explore::explore_rediscover_prompts),
        )
        .route("/explore/timeline", get(explore::explore_timeline))
        .route("/explore/seasons", get(explore::explore_seasons))
        .route("/explore/activity", get(explore::explore_activity))
        .route(
            "/nle/projects",
            get(nle::list_projects).post(nle::create_project),
        )
        .route(
            "/nle/projects/",
            get(nle::list_projects).post(nle::create_project),
        )
        .route(
            "/nle/projects/:id",
            get(nle::get_project)
                .put(nle::update_project)
                .delete(nle::delete_project),
        )
        .route("/nle/projects/:id/relink", post(nle::relink_project))
        .route("/nle/projects/:id/package", post(nle::package_project))
        .route("/nle/clips/proxy", post(nle::generate_proxy_video))
        .route("/nle/clips/proxy/:job_id", get(nle::get_proxy_status))
        .route("/nle/keyer/runtime", get(nle::keyer_runtime))
        .route("/nle/keyer/install", post(nle::keyer_install))
        .route("/nle/keyer/jobs/:job_id", get(nle::keyer_job))
        .route("/nle/clips/key", post(nle::key_clip))
        .route("/nle/clips/key/:job_id", delete(nle::cancel_key_job))
        .route("/nle/clips/probe", post(nle::probe_video))
        .route("/nle/clips/analyze", post(nle::analyze_video_clip))
        .route("/nle/clips/thumbnail-strip", post(nle::thumbnail_strip))
        .route("/nle/timeline/thumbnail-strip", post(nle::thumbnail_strip))
        .route(
            "/nle/clips/timeline-thumbnails",
            post(nle::get_timeline_thumbnails),
        )
        .route("/nle/clips/waveform", post(nle::get_waveform))
        .route("/nle/preview/render", post(nle::render_preview))
        .route("/nle/preview/frame", post(nle::preview_frame))
        .route("/nle/preview/segment", post(nle::preview_segment))
        .route("/nle/export", post(nle::export_project))
        .route(
            "/nle/export/:job_id",
            get(nle::get_export_status).delete(nle::cancel_export),
        )
        .route("/nle/export/:job_id/download", get(nle::download_export))
        .route("/nle/stream", get(nle::stream_video))
        .route("/nle/stream-transcode", get(nle::stream_transcode_video))
        .route("/transcode", get(nle::stream_video))
        .route("/hls/playlist", get(nle::stream_video))
        .route("/privacy/status", get(privacy::get_privacy_status))
        .route(
            "/privacy/feature/:feature_id",
            get(privacy::get_privacy_feature_detail),
        )
        .route("/settings", get(settings::get_settings))
        .route("/settings/", get(settings::get_settings))
        .route(
            "/library/mode",
            get(settings::get_library_mode).put(settings::set_library_mode),
        )
        .route(
            "/settings/general",
            get(settings::get_general_settings).post(settings::save_general_settings),
        )
        .route(
            "/settings/advanced",
            get(settings::get_advanced_settings).post(settings::save_advanced_settings),
        )
        .route(
            "/settings/relay/test",
            post(settings::test_relay_connection),
        )
        .route(
            "/settings/relay/pairing-link",
            get(settings::get_relay_pairing_link),
        )
        .route(
            "/settings/lan-pin",
            get(settings::get_lan_pin).post(settings::save_lan_pin),
        )
        .route(
            "/settings/profile",
            get(settings::get_settings_profile).post(settings::import_settings_profile),
        )
        .route(
            "/settings/map-style",
            get(settings::get_map_style).post(settings::save_map_style),
        )
        .route("/maps/tiles/:provider/:z/:x/:y", get(maps::get_tile))
        .route("/maps/cache/stats", get(maps::get_cache_stats))
        .route("/maps/cache/progress", get(maps::get_cache_progress))
        .route("/maps/cache/clear", post(maps::clear_cache))
        .route("/maps/cache/photos", post(maps::cache_photos))
        .route("/maps/cache/area", post(maps::cache_area))
        .route("/settings/events", get(settings::sse_events))
        .route(
            "/settings/folders",
            get(settings::get_folders_settings).post(settings::save_folders_settings),
        )
        .route("/settings/reset-library", post(settings::reset_library))
        .route("/settings/clear-cache", post(settings::clear_cache))
        .route("/settings/vacuum", post(settings::vacuum_db))
        .route("/settings/purge-folder", post(settings::purge_folder))
        .route(
            "/settings/locked-folder/status",
            get(settings::get_locked_folder_status),
        )
        .route(
            "/settings/locked-folder/setup",
            post(settings::setup_locked_folder),
        )
        .route(
            "/settings/locked-folder/verify",
            post(settings::verify_locked_folder),
        )
        .route(
            "/settings/locked-folder/lock-session",
            post(settings::lock_session),
        )
        .route(
            "/settings/sync",
            get(settings::get_sync_settings).post(settings::save_sync_settings),
        )
        .route(
            "/settings/watcher-status",
            get(settings::get_watcher_status),
        )
        .route(
            "/settings/watcher/rescan",
            post(settings::request_watcher_rescan),
        )
        .route(
            "/settings/trigger-face-sync",
            post(settings::trigger_face_sync),
        )
        .route(
            "/settings/telemetry",
            get(settings::get_telemetry_settings).post(settings::save_telemetry_settings),
        )
        .route(
            "/settings/onboarding",
            get(settings::get_onboarding_settings).post(settings::save_onboarding_settings),
        )
        .route(
            "/settings/security",
            get(settings::get_security_settings).post(settings::save_security_settings),
        )
        .route(
            "/settings/security/generate",
            post(settings::generate_api_key),
        )
        .route("/settings/security/reveal", get(settings::reveal_api_key))
        .route("/settings/embedding", get(settings::get_embedding_engine))
        .route(
            "/settings/embedding/reindex",
            post(settings::reembed_library),
        )
        .route(
            "/settings/webhooks",
            get(settings::list_webhooks).post(settings::create_webhook),
        )
        .route("/settings/webhooks/:id", delete(settings::delete_webhook))
        .route("/settings/webhooks/test", post(settings::test_webhooks))
        .route(
            "/backups/telegram",
            get(backups::get_telegram_backup).put(backups::save_telegram_backup),
        )
        .route(
            "/backups/telegram/test",
            post(backups::test_telegram_backup),
        )
        .route("/backups/telegram/run", post(backups::run_telegram_backup))
        .route(
            "/backups/webdav",
            get(backups::get_webdav_backup).put(backups::save_webdav_backup),
        )
        .route("/backups/webdav/test", post(backups::test_webdav_backup))
        .route("/backups/webdav/run", post(backups::run_webdav_backup))
        .route("/backups/webdav/retry", post(backups::retry_webdav_backup))
        .route(
            "/backups/webdav/restore/plan",
            get(backups::webdav_restore_plan),
        )
        .route("/backups/webdav/restore", post(backups::webdav_restore))
        .route("/backups/webdav/restore/:job_id", get(backups::webdav_restore_job))
        .route(
            "/backups/webdav/restore/:job_id/cancel",
            post(backups::webdav_cancel_restore),
        )
        .route(
            "/backups/s3",
            get(backups::get_s3_backup).put(backups::save_s3_backup),
        )
        .route("/backups/s3/test", post(backups::test_s3_backup))
        .route("/backups/s3/run", post(backups::run_s3_backup))
        .route("/backups/s3/retry", post(backups::retry_s3_backup))
        .route("/backups/s3/restore/plan", get(backups::s3_restore_plan))
        .route("/backups/s3/restore", post(backups::s3_restore))
        .route("/backups/s3/restore/:job_id", get(backups::s3_restore_job))
        .route(
            "/backups/s3/restore/:job_id/cancel",
            post(backups::s3_cancel_restore),
        )
        .route(
            "/backups/telegram/retry",
            post(backups::retry_telegram_backup),
        )
        .route("/backups/telegram/status", get(backups::get_backup_status))
        .route("/utilities/duplicates", get(utilities::get_duplicates))
        .route("/utilities/blurry", get(utilities::get_blurry_photos))
        .route("/utilities/documents", get(utilities::get_document_photos))
        .route("/utilities/diagnostics", get(utilities::get_diagnostics))
        .route("/utilities/logs", get(utilities::get_logs))
        .route(
            "/utilities/browser-locations",
            get(utilities::get_browser_locations),
        )
        .route(
            "/utilities/removable-devices",
            get(utilities::get_removable_devices),
        )
        .route(
            "/utilities/list-dir",
            post(utilities::list_directory_contents),
        )
        .route(
            "/utilities/external-locations",
            get(utilities::list_external_locations_api).post(utilities::create_external_location),
        )
        .route(
            "/utilities/external-locations/:loc_id",
            patch(utilities::update_external_location).delete(utilities::delete_external_location),
        )
        .route(
            "/utilities/visual-duplicates",
            get(utilities::get_visual_duplicates),
        )
        .route("/utilities/backup/list", get(utilities::list_backups))
        .route("/utilities/backup/export", post(utilities::export_backup))
        .route("/utilities/backup/restore", post(utilities::restore_backup))
        .route(
            "/library/health/status",
            get(library_health::get_health_status),
        )
        .route(
            "/library/health/scan-missing",
            post(library_health::scan_missing),
        )
        .route("/library/health/relink", post(library_health::relink_paths))
        .route(
            "/library/health/verify-checksums",
            post(library_health::verify_checksums),
        )
        .route(
            "/utilities/google-import",
            post(google_import::google_takeout_import),
        )
        .route(
            "/utilities/batch-rename",
            post(utilities::batch_rename_files),
        )
        .route(
            "/utilities/open-in-os-explorer",
            post(utilities::open_in_os_explorer),
        )
        .route("/utilities/purge-trash", post(utilities::purge_trash))
        .route("/utilities/search/fused", get(utilities::fused_search))
        .route(
            "/utilities/search/multimodal",
            post(utilities::multimodal_search),
        )
        .route(
            "/utilities/video-transcode-settings",
            get(utilities::get_video_transcode_settings)
                .put(utilities::update_video_transcode_settings),
        )
        .route(
            "/utilities/video-transcode-settings/cache",
            delete(utilities::clear_video_proxy_cache),
        )
        .route(
            "/utilities/export-metadata",
            post(library_export::export_metadata),
        )
        .route("/vault/status", get(vault::get_vault_status))
        .route("/vault/setup", post(vault::setup_vault))
        .route("/vault/unlock", post(vault::unlock_vault))
        .route("/vault/recover", post(vault::recover_vault))
        .route("/vault/unlock-escrow", post(vault::unlock_vault_escrow))
        .route("/vault/lock", post(vault::lock_vault))
        .route(
            "/utilities/background-jobs/status",
            get(utilities::get_background_jobs_status),
        )
        .route(
            "/utilities/background-jobs/start",
            post(utilities::start_background_jobs),
        )
        .route(
            "/utilities/background-jobs/stop",
            post(utilities::stop_background_jobs),
        )
        .route(
            "/utilities/background-jobs/pause",
            post(utilities::pause_background_jobs),
        )
        .route(
            "/utilities/background-jobs/resume",
            post(utilities::resume_background_jobs),
        )
        .route(
            "/utilities/background-jobs/pause-stage",
            post(utilities::pause_stage),
        )
        .route(
            "/utilities/background-jobs/resume-stage",
            post(utilities::resume_stage),
        )
        .route(
            "/utilities/background-jobs/prioritize-album/:album_id",
            post(utilities::prioritize_album),
        )
        .route(
            "/utilities/ai-captions",
            post(utilities::enqueue_ai_captions),
        )
        .route("/utilities/system-state", get(utilities::get_system_state))
        .route(
            "/telemetry/summary",
            get(telemetry_api::get_telemetry_summary),
        )
        .route(
            "/telemetry/timeseries",
            get(telemetry_api::get_telemetry_timeseries),
        )
        .route(
            "/telemetry/events",
            get(telemetry_api::get_telemetry_events).delete(telemetry_api::clear_telemetry_events),
        )
        .route(
            "/telemetry/stream",
            get(telemetry_api::telemetry_sse_stream),
        )
        .route("/telemetry/log", post(telemetry_api::log_frontend_event))
        .route(
            "/telemetry/log-batch",
            post(telemetry_api::log_frontend_event_batch),
        )
        .route("/quicklook/info", get(quicklook::quicklook_info))
        .route("/quicklook/stream", get(quicklook::quicklook_stream))
        .route("/quicklook/open-in-prism", post(quicklook::open_in_prism))
        .route("/lan/discover", get(lan_sync::discover_peers))
        .route("/lan/peers", get(lan_sync::list_peers).post(lan_sync::add_peer))
        .route("/lan/peers/:peer_id/pair", post(lan_sync::pair_with_peer))
        .route("/lan/peers/:peer_id", delete(lan_sync::remove_peer))
        .route("/lan/pair/request", post(lan_sync::handle_pair_request))
        .route("/lan/peers/:peer_id/sync", post(lan_sync::initiate_sync))
        .route("/lan/sync/status", get(lan_sync::sync_status))
        .route(
            "/lan/peers/:peer_id/import",
            post(lan_sync::import_from_peer),
        )
        .route("/lan/manifest", get(lan_sync::get_manifest))
        .route(
            "/lan/photos/:photo_id/metadata",
            get(lan_sync::get_photo_metadata),
        )
        .route("/lan/photos/:photo_id/file", get(lan_sync::get_photo_file))
        .route("/lan/nearby", get(lan_sync::get_nearby_peers))
        .route("/lan/network-info", get(lan_sync::get_network_info))
        .route("/lan/push-to-peer", post(lan_sync::push_to_peer))
        .route(
            "/lan/receive",
            post(crate::services::lan_media_sync::receive_from_peer),
        )
        .route(
            "/sync/changes",
            get(sync::get_changes).post(sync::push_changes),
        )
        .route("/sync/conflicts", get(sync::get_conflicts))
        .route("/sync/conflicts/resolve", post(sync::resolve_conflict))
        .route("/stories/generate", post(stories::generate_story))
        .route("/stories/event/:event_id", get(stories::get_event_story))
        .route("/video/subtitles/generate", post(video::generate_subtitles))
        .route(
            "/shares",
            post(shares::create_share).get(shares::list_shares),
        )
        .route(
            "/shares/",
            post(shares::create_share).get(shares::list_shares),
        )
        .route(
            "/shares/:token",
            get(shares::get_shared_resource).delete(shares::revoke_share),
        )
        .route("/shares/:token/download", get(shares::download_shared_file))
        .nest("/models", models::routes())
        .nest("/packs", packs::routes())
        .nest("/capabilities", capabilities::routes())
        .nest("/jobs", jobs::routes())
        // Credential checks happen once, in `auth_gate_layer` on the outer
        // router: a layer attached here would see paths stripped of
        // `/api/v1`, so `/login` and `/api/v1/login` could not be told apart.
        .merge(auth::create_auth_routes());

    let mut router = Router::new()
        .merge(SwaggerUi::new("/swagger-ui").url("/api-docs/openapi.json", ApiDoc::openapi()))
        .route("/health", get(system::health_check))
        // Raw filesystem reads and media streaming: gated by prefix, listed in
        // GATED_PREFIXES.
        .route("/local", get(photos::serve_local_file))
        .route("/transcode", get(nle::stream_video))
        .route("/hls/playlist", get(nle::stream_video))
        .nest_service(
            "/thumbnails",
            tower_http::services::ServeDir::new(&state.config.thumbnails_dir),
        )
        .nest("/api/v1", api_routes)
        .nest("/admin", admin::create_admin_routes());

    let static_dir = std::env::var("WEB_STATIC_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("./frontend/dist"));

    if static_dir.exists() && static_dir.is_dir() {
        let index_file = static_dir.join("index.html");
        let serve_dir = tower_http::services::ServeDir::new(&static_dir)
            .not_found_service(tower_http::services::ServeFile::new(index_file));
        router = router.fallback_service(serve_dir);
    } else {
        router = router.route("/", get(system::root));
    }

    router
        .layer(axum::extract::DefaultBodyLimit::max(1024 * 1024 * 1024))
        // axum stacks `.layer` calls inside-out, so this sits just under CORS:
        // a preflight OPTIONS carries no credential and must not be challenged,
        // while the rate limiter and telemetry (added later, hence more outer)
        // still run first and record the 401.
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth_gate_layer,
        ))
        .layer(cors)
        // Path only, never the query string: media credentials travel in
        // `?auth_token=` and `DefaultMakeSpan` would write them into backend.log.
        .layer(
            TraceLayer::new_for_http().make_span_with(|request: &Request| {
                tracing::info_span!(
                    "request",
                    method = %request.method(),
                    path = %request.uri().path(),
                )
            }),
        )
        .layer(axum::Extension(state.clone()))
        .layer(middleware::from_fn(rate_limit_layer))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            telemetry_tracking_layer,
        ))
        // Outermost: wraps every layer and handler above, so a panic
        // anywhere below becomes a 500 response instead of a dropped connection.
        .layer(CatchPanicLayer::custom(handle_panic))
        .with_state(state)
}
