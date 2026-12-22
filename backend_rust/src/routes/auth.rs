//! `/api/v1/auth/*` — accounts, sessions, and the media credential.
//!
//! `routes::auth_gate_layer` decides whether a request may proceed; this module
//! issues and revokes what it checks. The legacy handlers (`/register`, `/me`,
//! `/users`, and the stateless `sha256(key‖payload‖key)` token) are gone:
//! nothing in the app ever called them, and a signed token cannot be revoked
//! before its expiry, which a logout has to be able to do.

use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};

use axum::{
    extract::{ConnectInfo, FromRequestParts, Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::routes::{
    clear_login_failures, effective_peer_from, invalidate_loopback_trust_cache, login_retry_after,
    record_login_failure, record_setup_attempt, resolve_api_key_gate, setup_retry_after,
    PrincipalKind, RequestPrincipal,
};
use crate::services::auth;
use crate::AppState;

/// Shortest password the app will accept. Prism holds personal photo
/// libraries, so a four-character key is not a defensible default.
const MIN_PASSWORD_LEN: usize = 8;
const MAX_NAME_LEN: usize = 64;

/// axum 0.7 dropped `OptionalExtension`, and both of the parts these handlers
/// read are legitimately absent some of the time: the peer address is missing
/// when a test builds a request by hand, and the gate's principal is missing
/// for an anonymous caller on `/auth/login`. Requiring either would answer a
/// valid request with a 500, so they are unwrapped locally.
pub struct OptConnect(Option<SocketAddr>);

#[async_trait::async_trait]
impl<S: Send + Sync> FromRequestParts<S> for OptConnect {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        Ok(OptConnect(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|ConnectInfo(addr)| *addr),
        ))
    }
}

pub struct OptPrincipal(pub Option<RequestPrincipal>);

#[async_trait::async_trait]
impl<S: Send + Sync> FromRequestParts<S> for OptPrincipal {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        Ok(OptPrincipal(
            parts.extensions.get::<RequestPrincipal>().cloned(),
        ))
    }
}

#[derive(Debug, Serialize)]
pub struct SessionInfo {
    pub id: i64,
    pub user_id: i64,
    pub username: String,
    pub role: String,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub expires_at: i64,
    pub label: Option<String>,
    pub client_ip: Option<String>,
    /// True for the session that made this request, so the UI can disable
    /// "revoke" on the device you are signing in from.
    pub current: bool,
}

impl SessionInfo {
    fn from(record: auth::SessionRecord, current_id: Option<i64>) -> Self {
        SessionInfo {
            current: Some(record.id) == current_id,
            id: record.id,
            user_id: record.user_id,
            username: record.username,
            role: record.role,
            created_at: record.created_at,
            last_seen_at: record.last_seen_at,
            expires_at: record.expires_at,
            label: record.label,
            client_ip: record.client_ip,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AuthResponse {
    pub token: String,
    pub media_token: String,
    /// Absolute expiry of `media_token`, so the client never has to guess the
    /// server's TTL and re-mint a 7-day credential on every reload.
    pub media_expires_at: i64,
    pub user: auth::UserRecord,
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct SetupRequest {
    pub username: String,
    pub email: Option<String>,
    pub password: String,
    /// Required only when the administrator set `auth_setup_token`.
    #[serde(default)]
    pub setup_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RecoverAdminRequest {
    pub username: Option<String>,
    pub new_password: String,
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub email: Option<String>,
    pub password: String,
    pub role: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AuthSettingsRequest {
    pub trust_loopback: bool,
    /// Optional: set or clear (empty string) the setup token.
    #[serde(default)]
    pub setup_token: Option<String>,
}

fn error(status: StatusCode, error: &str, reason: &str) -> Response {
    (status, Json(json!({ "error": error, "reason": reason }))).into_response()
}

fn unauthorized(reason: &str) -> Response {
    error(StatusCode::UNAUTHORIZED, "unauthorized", reason)
}

fn forbidden(reason: &str) -> Response {
    error(StatusCode::FORBIDDEN, "forbidden", reason)
}

fn server_error(context: &str, detail: &str) -> Response {
    error(StatusCode::INTERNAL_SERVER_ERROR, context, detail)
}

/// A valid-looking Argon2 string, burned on an unknown username so a missing
/// account answers no faster than a wrong password on a real one. Computed once
/// per process; the ~60 ms is paid by the first miss, not by every request.
fn dummy_hash() -> &'static str {
    static DUMMY: OnceLock<String> = OnceLock::new();
    DUMMY.get_or_init(|| auth::hash_password("prism-timing-equalizer").unwrap_or_default())
}

fn effective_ip(connect: OptConnect, headers: &HeaderMap) -> std::net::IpAddr {
    effective_peer_from(connect.0, headers)
}

fn kind_str(kind: PrincipalKind) -> &'static str {
    match kind {
        PrincipalKind::Loopback => "loopback",
        PrincipalKind::Session => "session",
        PrincipalKind::Media => "media",
        PrincipalKind::ApiKey => "api_key",
    }
}

/// Media credentials are read-only by construction, so they must not be able to
/// manage accounts, sessions, or settings.
fn is_write_capable(principal: &RequestPrincipal) -> bool {
    principal.kind != PrincipalKind::Media
}

fn email_for(username: &str, provided: Option<String>) -> String {
    provided
        .map(|email| email.trim().to_string())
        .filter(|email| !email.is_empty())
        .unwrap_or_else(|| format!("{}@prism.local", username.trim().to_lowercase()))
}

fn password_rejected(password: &str) -> Option<Response> {
    (password.chars().count() < MIN_PASSWORD_LEN).then(|| {
        error(
            StatusCode::BAD_REQUEST,
            "weak_password",
            "password_too_short",
        )
    })
}

fn name_rejected(name: &str) -> Option<Response> {
    let trimmed = name.trim();
    let valid = !trimmed.is_empty()
        && trimmed.len() <= MAX_NAME_LEN
        && !trimmed.chars().any(|c| c.is_control() || c == '@');
    (!valid).then(|| {
        error(
            StatusCode::BAD_REQUEST,
            "invalid_username",
            "username_invalid",
        )
    })
}

fn too_many_requests(retry_after_secs: u64) -> Response {
    let mut headers = HeaderMap::new();
    if let Ok(value) = header::HeaderValue::from_str(&retry_after_secs.to_string()) {
        headers.insert(header::RETRY_AFTER, value);
    }
    (
        StatusCode::TOO_MANY_REQUESTS,
        headers,
        Json(json!({
            "error": "unauthorized",
            "reason": "too_many_attempts",
            "retry_after_secs": retry_after_secs,
        })),
    )
        .into_response()
}

/// GET /api/v1/auth/status — the SPA's branch point: does this instance have an
/// owner yet, does *this* caller already have access, and who are they?
pub async fn status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    connect: OptConnect,
    principal: OptPrincipal,
) -> Response {
    let peer = effective_ip(connect, &headers);
    let has_users = auth::has_users(&state.db).await;
    let trust_loopback = auth::trust_loopback_enabled(&state.db).await;
    let principal = principal.0;

    let session = match &principal {
        Some(p) => {
            let identity = match p.session_id {
                Some(id) => auth::session_by_id(&state.db, id).await,
                None => None,
            };
            Some(json!({
                "kind": kind_str(p.kind),
                "id": identity.as_ref().map(|s| s.id),
                "username": identity.as_ref().map(|s| s.username.clone()).unwrap_or_else(|| p.username.clone()),
                "role": p.role,
                "expires_at": identity.as_ref().map(|s| s.expires_at),
                "label": identity.as_ref().and_then(|s| s.label.clone()),
            }))
        }
        None => None,
    };

    let trusted = principal.is_some();
    let setup_token_required = !has_users
        && auth::setup_token_is_set(&state.db).await
        && !(peer.is_loopback() && trust_loopback);
    Json(json!({
        "has_users": has_users,
        "needs_setup": !has_users,
        // What this caller needs, not what the server demands: a loopback client
        // is trusted by default, so the desktop app sees `false` here.
        "auth_required": !trusted,
        "is_loopback": peer.is_loopback(),
        "trust_loopback": trust_loopback,
        "trusted": trusted,
        // True when this caller must present the first-run setup code to claim.
        "setup_token_required": setup_token_required,
        "session": session,
    }))
    .into_response()
}

/// `auth_setup_token` closes the setup window to clients that know a secret.
///
/// A code is generated at first boot (see `bootstrap_admin`) so remote callers
/// cannot claim the library by being first on the LAN. Clients on the server
/// machine are exempt while loopback trust is on — the desktop app claims with
/// no extra step. Compare normalised (case-insensitive, dashes/spaces ignored)
/// so `abcd-efgh` and `ABCDEFGH` both work.
async fn setup_token_matches(state: &AppState, peer: std::net::IpAddr, provided: Option<&str>) -> bool {
    let Some(expected) = auth::setup_token(&state.db).await else {
        return true;
    };
    if peer.is_loopback() && auth::trust_loopback_enabled(&state.db).await {
        return true;
    }
    let Some(provided) = provided else {
        return false;
    };
    let a = normalize_setup_code(&expected);
    let b = normalize_setup_code(provided);
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

fn normalize_setup_code(value: &str) -> Vec<u8> {
    value
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase() as u8)
        .collect()
}

/// POST /api/v1/auth/setup — first-run account claim.
///
/// With `users` empty, the first client to reach this becomes admin. The window
/// closes on the first success, and the insert runs in a transaction that
/// re-checks emptiness, so two racing clients cannot both win: the loser gets
/// 409. A first-run code is generated at boot and stored as `auth_setup_token`:
/// remote claimers must carry it in the `setup_token` field, while loopback
/// clients with loopback trust on are exempt. The code is cleared on success.
pub async fn setup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    connect: OptConnect,
    Json(request): Json<SetupRequest>,
) -> Response {
    let peer = effective_ip(connect, &headers);
    let ip = peer.to_string();
    if !peer.is_loopback() {
        if let Some(wait) = setup_retry_after(&state, &ip) {
            return too_many_requests(wait);
        }
        record_setup_attempt(&state, &ip);
    }

    if !setup_token_matches(&state, peer, request.setup_token.as_deref()).await {
        return error(
            StatusCode::FORBIDDEN,
            "setup_token_required",
            "setup_token_required",
        );
    }

    if let Some(response) = name_rejected(&request.username) {
        return response;
    }
    if let Some(response) = password_rejected(&request.password) {
        return response;
    }

    let password_hash = match auth::hash_password_blocking(request.password).await {
        Ok(hash) => hash,
        Err(e) => return server_error("setup_failed", &e),
    };
    let username = request.username.trim().to_string();
    let email = email_for(&username, request.email);

    let mut tx = match crate::db::begin_write(&state.db).await {
        Ok(tx) => tx,
        Err(e) => return server_error("setup_failed", &e.to_string()),
    };
    let already_claimed = match sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users)")
        .fetch_one(&mut *tx)
        .await
    {
        Ok(exists) => exists,
        Err(e) => return server_error("setup_failed", &e.to_string()),
    };
    if already_claimed {
        // Someone got here first: the caller must sign in, not register.
        return error(StatusCode::CONFLICT, "already_initialized", "setup_taken");
    }
    let user_id =
        match auth::insert_user(&mut *tx, &username, &email, &password_hash, "admin").await {
            Ok(id) => id,
            Err(e) => {
                tracing::debug!("setup insert rejected: {e}");
                return error(
                    StatusCode::CONFLICT,
                    "already_initialized",
                    "username_taken",
                );
            }
        };
    if let Err(e) = tx.commit().await {
        return server_error("setup_failed", &e.to_string());
    }

    let _ = auth::set_setting(
        &state.db,
        "auth_setup_closed_at",
        &auth::now_secs().to_string(),
    )
    .await;
    auth::clear_setup_token(&state.db).await;
    auth::remove_setup_code_file(&state.config.database_url);
    tracing::warn!("Prism administration claimed by '{username}' from {ip}");

    match issue_tokens(&state, user_id, &headers, peer).await {
        Ok(body) => (StatusCode::CREATED, Json(body)).into_response(),
        Err(e) => server_error("session_failed", &e),
    }
}

/// POST /api/v1/auth/login
pub async fn login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    connect: OptConnect,
    Json(request): Json<LoginRequest>,
) -> Response {
    let peer = effective_ip(connect, &headers);
    let ip = peer.to_string();
    // The machine owner is already trusted; throttling their typos only gets in
    // the way of someone using a keyboard on the server host.
    let throttled = !peer.is_loopback();

    if throttled {
        if let Some(wait) = login_retry_after(&state, &ip, &request.username) {
            return too_many_requests(wait);
        }
    }

    let found = auth::find_user_by_username(&state.db, &request.username)
        .await
        .unwrap_or(None);

    let user_id = match found {
        Some((id, stored_username, hash, _role)) => {
            if !auth::verify_password_blocking(request.password.clone(), hash).await {
                if throttled {
                    record_login_failure(&state, &ip, &stored_username);
                }
                return unauthorized("invalid_credentials");
            }
            id
        }
        None => {
            let _ =
                auth::verify_password_blocking(request.password.clone(), dummy_hash().to_string())
                    .await;
            if throttled {
                record_login_failure(&state, &ip, &request.username);
            }
            return unauthorized("invalid_credentials");
        }
    };

    if throttled {
        clear_login_failures(&state, &ip, &request.username);
    }

    match issue_tokens(&state, user_id, &headers, peer).await {
        Ok(body) => (StatusCode::OK, Json(body)).into_response(),
        Err(e) => server_error("session_failed", &e),
    }
}

/// Create a session and its paired media credential.
async fn issue_tokens(
    state: &Arc<AppState>,
    user_id: i64,
    headers: &HeaderMap,
    peer: std::net::IpAddr,
) -> Result<AuthResponse, String> {
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let label = auth::session_label_from_user_agent(user_agent.as_deref());

    let (token, record) = auth::create_session(
        &state.db,
        user_id,
        label,
        Some(peer.to_string()),
        user_agent,
    )
    .await?;

    let master_key = *state.vault_key.read();
    let media_expires_at = auth::now_secs() + auth::MEDIA_TOKEN_TTL_SECS;
    let media_token =
        auth::sign_media_token(&master_key, user_id, record.id, auth::MEDIA_TOKEN_TTL_SECS);
    let user = auth::user_record(&state.db, user_id)
        .await
        .ok_or_else(|| "account disappeared mid-sign-in".to_string())?;

    tracing::info!(
        "Prism signed in '{}' (session {}, from {peer})",
        user.username,
        record.id
    );
    Ok(AuthResponse {
        token,
        media_token,
        media_expires_at,
        user,
    })
}

/// POST /api/v1/auth/logout — revoke the session behind this request and always
/// answer 204. Signing out with an already-expired token must not look like a
/// failure, so the revocation goes through the token itself rather than the
/// principal the gate managed (or failed) to resolve.
pub async fn logout(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Some(token) = crate::routes::bearer_token(&headers) {
        let _ = auth::revoke_session_by_token(&state.db, token).await;
    }
    StatusCode::NO_CONTENT.into_response()
}

/// POST /api/v1/auth/media-token — mint the `?auth_token=` value for `<img>`,
/// `<video>` and `EventSource`, none of which can send headers.
///
/// Session credentials only: a Media principal may not mint one (that would
/// launder a read-only token into a renewable one), and loopback or API-key
/// clients are already fully trusted by the gate, so they need none.
pub async fn media_token(State(state): State<Arc<AppState>>, principal: OptPrincipal) -> Response {
    let Some(principal) = principal.0 else {
        return unauthorized("session_missing");
    };
    if principal.kind != PrincipalKind::Session {
        return forbidden("session_required");
    }
    let (Some(user_id), Some(session_id)) = (principal.user_id, principal.session_id) else {
        return forbidden("session_required");
    };

    let master_key = *state.vault_key.read();
    let expires_at = auth::now_secs() + auth::MEDIA_TOKEN_TTL_SECS;
    Json(json!({
        "media_token": auth::sign_media_token(
            &master_key,
            user_id,
            session_id,
            auth::MEDIA_TOKEN_TTL_SECS
        ),
        "media_expires_at": expires_at,
    }))
    .into_response()
}

/// GET /api/v1/auth/session — who am I, according to the credential you used?
pub async fn current_session(
    State(state): State<Arc<AppState>>,
    principal: OptPrincipal,
) -> Response {
    let Some(principal) = principal.0 else {
        return unauthorized("session_missing");
    };
    let session = match principal.session_id {
        Some(id) => auth::session_by_id(&state.db, id)
            .await
            .map(|record| SessionInfo::from(record, principal.session_id)),
        None => None,
    };
    Json(json!({
        "kind": kind_str(principal.kind),
        "user_id": principal.user_id,
        "username": principal.username,
        "role": principal.role,
        "is_admin": principal.is_admin(),
        "session": session,
        "user": auth::user_record(&state.db, principal.user_id.unwrap_or_default()).await,
    }))
    .into_response()
}

/// GET /api/v1/auth/sessions — this account's live sessions, or everyone's for
/// an admin.
pub async fn list_sessions(
    State(state): State<Arc<AppState>>,
    principal: OptPrincipal,
) -> Response {
    let Some(principal) = principal.0 else {
        return unauthorized("session_missing");
    };
    let rows = auth::list_sessions(
        &state.db,
        principal.user_id.unwrap_or(i64::MIN),
        principal.is_admin(),
    )
    .await
    .into_iter()
    .map(|record| SessionInfo::from(record, principal.session_id))
    .collect::<Vec<_>>();
    Json(rows).into_response()
}

/// DELETE /api/v1/auth/sessions/:session_id — revoke one. Your own, or anyone's
/// for an admin (a loopback caller is the machine owner).
pub async fn revoke_session(
    State(state): State<Arc<AppState>>,
    principal: OptPrincipal,
    Path(session_id): Path<i64>,
) -> Response {
    let Some(principal) = principal.0 else {
        return unauthorized("session_missing");
    };
    if !is_write_capable(&principal) {
        return forbidden("read_only_credential");
    }

    match auth::session_owner(&state.db, session_id).await {
        None => error(StatusCode::NOT_FOUND, "not_found", "unknown_session"),
        Some(owner) if Some(owner) != principal.user_id && !principal.is_admin() => {
            forbidden("not_yours")
        }
        Some(_) => match auth::revoke_session(&state.db, session_id).await {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(e) => server_error("revoke_failed", &e),
        },
    }
}

/// POST /api/v1/auth/sessions/revoke-all — "sign out everywhere", keeping this
/// session alive so the caller is not cut off mid-click.
pub async fn revoke_all(State(state): State<Arc<AppState>>, principal: OptPrincipal) -> Response {
    let Some(principal) = principal.0 else {
        return unauthorized("session_missing");
    };
    let Some(user_id) = principal.user_id else {
        return forbidden("session_required");
    };
    if !is_write_capable(&principal) {
        return forbidden("read_only_credential");
    }

    match auth::revoke_all_for_user(&state.db, user_id, principal.session_id).await {
        Ok(revoked) => {
            Json(json!({ "status": "success", "sessions_revoked": revoked })).into_response()
        }
        Err(e) => server_error("revoke_failed", &e),
    }
}

/// POST /api/v1/auth/password — change your own password.
///
/// Every *other* session for the account is revoked, which is the point after a
/// device is lost. The caller's own session survives, so they stay signed in
/// where they are and need no new token.
pub async fn change_password(
    State(state): State<Arc<AppState>>,
    principal: OptPrincipal,
    Json(request): Json<ChangePasswordRequest>,
) -> Response {
    let Some(principal) = principal.0 else {
        return unauthorized("session_missing");
    };
    // A loopback or API-key caller has no password to change: there is no
    // account behind that credential.
    let Some(user_id) = principal.user_id else {
        return forbidden("loopback_has_no_password");
    };
    if !is_write_capable(&principal) {
        return forbidden("read_only_credential");
    }
    if let Some(response) = password_rejected(&request.new_password) {
        return response;
    }

    let hash = sqlx::query_scalar::<_, String>("SELECT password_hash FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(&state.db)
        .await;
    let hash = match hash {
        Ok(Some(hash)) => hash,
        Ok(None) => return error(StatusCode::NOT_FOUND, "not_found", "unknown_user"),
        Err(e) => return server_error("lookup_failed", &e.to_string()),
    };
    if !auth::verify_password_blocking(request.current_password, hash).await {
        return unauthorized("invalid_credentials");
    }

    if let Err(e) = auth::set_password(&state.db, user_id, &request.new_password).await {
        return server_error("update_failed", &e);
    }
    let revoked = auth::revoke_all_for_user(&state.db, user_id, principal.session_id)
        .await
        .unwrap_or(0);

    Json(json!({ "status": "success", "sessions_revoked": revoked })).into_response()
}

/// POST /api/v1/auth/recover-admin — reset the administrator password from the
/// machine the server runs on.
///
/// This exists because earlier builds created an `admin` account with a CSPRNG
/// password nobody was ever shown, leaving that account unusable and every
/// remote client with no way in. Loopback-only: the same trust that already
/// grants a local process full read access to the library.
pub async fn recover_admin(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    connect: OptConnect,
    Json(request): Json<RecoverAdminRequest>,
) -> Response {
    if !effective_ip(connect, &headers).is_loopback() {
        return forbidden("loopback_only");
    }
    if !auth::has_users(&state.db).await {
        return error(
            StatusCode::CONFLICT,
            "already_initialized",
            "no_users_use_setup",
        );
    }
    if let Some(response) = password_rejected(&request.new_password) {
        return response;
    }

    let target = auth::recovery_target_user(&state.db, request.username.as_deref())
        .await
        .unwrap_or(None);
    let Some((user_id, username)) = target else {
        return error(StatusCode::NOT_FOUND, "not_found", "unknown_user");
    };

    if let Err(e) = auth::set_password(&state.db, user_id, &request.new_password).await {
        return server_error("update_failed", &e);
    }
    let revoked = auth::revoke_all_for_user(&state.db, user_id, None)
        .await
        .unwrap_or(0);

    tracing::warn!("Recovered Prism password for '{username}'; {revoked} session(s) revoked");
    Json(json!({ "status": "success", "username": username, "sessions_revoked": revoked }))
        .into_response()
}

/// GET /api/v1/auth/users — admin-only account list.
pub async fn list_users(State(state): State<Arc<AppState>>, principal: OptPrincipal) -> Response {
    if let Err(response) = require_admin(principal.0.as_ref()) {
        return *response;
    }
    Json(auth::all_users(&state.db).await).into_response()
}

/// POST /api/v1/auth/users — an admin creates an account. Replaces the old open
/// `/register`, which anyone could call and which hard-coded the `user` role.
pub async fn create_user(
    State(state): State<Arc<AppState>>,
    principal: OptPrincipal,
    Json(request): Json<CreateUserRequest>,
) -> Response {
    if let Err(response) = require_admin(principal.0.as_ref()) {
        return *response;
    }
    if let Some(response) = name_rejected(&request.username) {
        return response;
    }
    if let Some(response) = password_rejected(&request.password) {
        return response;
    }
    let role = if request.role.as_deref() == Some("admin") {
        "admin"
    } else {
        "user"
    };
    let username = request.username.trim().to_string();
    let email = email_for(&username, request.email);

    match auth::create_user(&state.db, &username, &email, &request.password, role).await {
        Ok(id) => Json(json!({ "id": id, "username": username, "role": role })).into_response(),
        Err(e) if e.contains("UNIQUE") => {
            error(StatusCode::CONFLICT, "conflict", "username_or_email_taken")
        }
        Err(e) => error(StatusCode::BAD_REQUEST, "create_failed", &e),
    }
}

/// DELETE /api/v1/auth/users/:user_id — sessions go with the account
/// (`auth_sessions … ON DELETE CASCADE`).
pub async fn delete_user(
    State(state): State<Arc<AppState>>,
    principal: OptPrincipal,
    Path(user_id): Path<i64>,
) -> Response {
    let caller = match require_admin(principal.0.as_ref()) {
        Ok(caller) => caller,
        Err(response) => return *response,
    };
    if caller.user_id == Some(user_id) {
        return error(StatusCode::BAD_REQUEST, "conflict", "cannot_delete_self");
    }

    match sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(user_id)
        .execute(&state.db)
        .await
    {
        Ok(rows) if rows.rows_affected() == 0 => {
            error(StatusCode::NOT_FOUND, "not_found", "unknown_user")
        }
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => server_error("delete_failed", &e.to_string()),
    }
}

/// GET /api/v1/auth/settings — how the gate is currently configured.
pub async fn auth_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    connect: OptConnect,
    principal: OptPrincipal,
) -> Response {
    let peer = effective_ip(connect, &headers);
    let (key_enabled, key_value) = resolve_api_key_gate(&state).await;
    let setup_token_set: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM settings WHERE key = 'auth_setup_token'
                       AND TRIM(value) <> '')",
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(false);
    Json(json!({
        "trust_loopback": auth::trust_loopback_enabled(&state.db).await,
        "setup_token_set": setup_token_set,
        "caller_is_loopback": peer.is_loopback(),
        "caller_kind": principal.0.as_ref().map(|p| kind_str(p.kind)),
        "api_key_protection": key_enabled && key_value.is_some(),
    }))
    .into_response()
}

/// POST /api/v1/auth/settings — flip loopback trust.
///
/// Loopback-only on purpose: this is the control that decides who needs a
/// credential at all, so it must not be reachable with a token an attacker might
/// hold remotely. Turning trust *off* is safe from anywhere; turning it on is
/// not, and the two should not have different reach.
pub async fn update_auth_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    connect: OptConnect,
    Json(request): Json<AuthSettingsRequest>,
) -> Response {
    if !effective_ip(connect, &headers).is_loopback() {
        return forbidden("loopback_only");
    }

    if let Err(e) =
        auth::set_bool_setting(&state.db, "auth_trust_loopback", request.trust_loopback).await
    {
        return server_error("update_failed", &e);
    }
    invalidate_loopback_trust_cache();

    // An empty token clears the gate; anything else must be long enough to be
    // worth typing on a setup screen. A manual token supersedes the generated
    // one, so drop the on-disk copy to avoid handing out a stale code.
    if let Some(token) = request.setup_token.as_deref() {
        let token = token.trim();
        if !token.is_empty() && token.len() < 8 {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "setup_token_too_short",
            );
        }
        if let Err(e) = auth::set_setting(&state.db, "auth_setup_token", token).await {
            return server_error("update_failed", &e);
        }
        auth::remove_setup_code_file(&state.config.database_url);
    }

    // A remote client that was relying on trust being on must see the change
    // now, not within the two-second cache window.
    Json(json!({ "status": "success", "trust_loopback": request.trust_loopback })).into_response()
}

fn require_admin(principal: Option<&RequestPrincipal>) -> Result<&RequestPrincipal, Box<Response>> {
    let Some(principal) = principal else {
        return Err(unauthorized("session_missing").into());
    };
    if !is_write_capable(principal) {
        return Err(forbidden("read_only_credential").into());
    }
    if !principal.is_admin() {
        return Err(forbidden("admin_required").into());
    }
    Ok(principal)
}

/// create_auth_routes - Mounts `/api/v1/auth/*`. The five public entry points
/// are exempted by name in `routes::is_public`; everything else here sits behind
/// the credential gate.
pub fn create_auth_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/auth/status", get(status))
        .route("/auth/setup", post(setup))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/auth/recover-admin", post(recover_admin))
        .route("/auth/media-token", post(media_token))
        .route("/auth/session", get(current_session))
        .route("/auth/sessions", get(list_sessions))
        .route("/auth/sessions/revoke-all", post(revoke_all))
        .route("/auth/sessions/:session_id", delete(revoke_session))
        .route("/auth/password", post(change_password))
        .route("/auth/users", get(list_users).post(create_user))
        .route("/auth/users/:user_id", delete(delete_user))
        .route(
            "/auth/settings",
            get(auth_settings).post(update_auth_settings),
        )
}
