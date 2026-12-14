---
type: object
cluster: auth
universe: live
status: verified
entity: backend_rust/src/db.rs:329 (`auth_sessions`); `routes/auth.rs` session endpoints
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:324, backend_rust/src/db.rs:329, backend_rust/src/routes/auth.rs:474, backend_rust/src/routes/auth.rs:513, backend_rust/src/routes/auth.rs:540, backend_rust/src/routes/auth.rs:561, backend_rust/src/routes/auth.rs:587, frontend/services/authTokens.ts]
---

# Auth Session

Product session; table `auth_sessions`. **`token_hash` SHA-256(raw token).** no `AuthSession` struct. `revocable`. 30-day sliding cap 90. 

## Why this shape

Revocable login; `token_hash` only; integer unix times; `last_seen_at`,`expires_at`,`absolute_max`,`revoked_at`; `label`,`client_ip`,`user_agent`,`user_id`. `ON DELETE CASCADE`. `list/revoke/revoke_all`. `frontend session token`. **not `media-token`,`api-key`,`is_locked`.**

## Shape

- `auth_sessions` `db.rs:329`: `id`,`user_id`,`token_hash`,`created_at`,`last_seen_at`,`expires_at`,`absolute_max`,`revoked_at?`,`label?`,`client_ip?`,`user_agent?`,`idx_auth_sessions_user`,`idx_auth_sessions_expiry`. integer unix. `db.rs:324` comment. 
- `logout`,`current_session`,`list_sessions`,`revoke_session`,`revoke_all`,`change_password`,`media_token`. `frontend/services/authTokens`. `getSessionToken`. `apiFetch`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** `auth_sessions`.
- **owned-by:** `user`,`services/auth`,`routes/auth`.
- **joins:** `user`,`session-token`,`media-token`,`api-key`,`frontend`,`apiFetch`.
- **looks-like-but-is-not:** `session-token` raw (only hash stored),`media-token`,`api-key`,`vault-key`.

## If you change this

- **Hits:** `auth_sessions`,`user`,`routes/auth`,`services/auth`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `Person`,`vault`,`photos`,`background_jobs`,`settings`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`routes/auth`,`services/auth` |
| `frontend` | `authTokens`,`apiFetch`,`authStore` |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/routes/auth.rs`, `frontend/services/authTokens.ts`.
