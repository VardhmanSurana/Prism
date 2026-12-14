---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/auth/user.md, ../objects/auth/auth-session.md, ../objects/auth/api-key.md, ../objects/auth/loopback-trust.md, ../objects/auth/session-token.md, ../objects/auth/media-token.md, ../objects/auth/admin.md]
produces: [../objects/auth/auth-session.md, ../objects/auth/session-token.md, ../objects/auth/media-token.md]
---

# auth

Movement: authenticate a caller → issue/verify session/media token → authorize `/api/v1`. **Not vault** (`../objects/vault/locked-vault.md` separate). `routes/auth.rs`, `services/auth.rs`, `frontend/services/authTokens.ts`, `frontend/services/apiFetch.ts`. 

## Input → Movement → Output

**Input** request to `/api/v1/auth/*`, credentials (`username`/`password`; first-run `setup`; admin recover; `PRISM_ADMIN_*`; `API_KEY` `X-API-Key`; **loopback trust**; `PRISM_RESET_ADMIN_PASSWORD`; `Trust this machine`). **Movement** `status`→`setup`(first admin when `users` empty)→`login`→session `auth_sessions`→`current_session`/`media_token`; `logout`,`revoke_session`,`revoke_all`,`change_password`,`recover_admin`,`list_users`,`create_user`,`delete_user`,`auth_settings`,`update_auth_settings`. **Output** `auth_sessions` + session token + media token + authorized `Principal`/`OptPrincipal`; 30-day sliding cap 90; revocable. 

## Why this shape

Local-first; no default password; first admin; loopback trusted by default (can disable); `UserRecord` **not `User`**; session separate from `users`; `API_KEY` optional; `media_token` for own-server media only; `frontend apiFetch` `AUTH_PATHS` 401 not sign-out; `X-API-Key`. Not claiming exact hashing/session internals not read; `services/auth.rs`. 

## Steps

1. `routes/auth.rs` `auth_router()` `routes/auth.rs:833` `/auth/status`,`/setup`,`/login`,`/logout`,`/recover-admin`,`/media-token`,`/session`,`/sessions`,`/sessions/revoke-all`,`/sessions/:session_id`,`/password`,`/users`,`/users/:user_id`. 
2. `status` `routes/auth.rs:249`; `setup` `:299`; `login` `:374`; `logout` `:474`; `media_token` `:487`; `current_session` `:513`; `list_sessions` `:540`; `revoke_session` `:561`; `revoke_all` `:587`; `change_password` `:611`; `recover_admin` `:661`; `list_users` `:701`; `create_user` `:710`; `delete_user` `:743`; `auth_settings` `:770`; `update_auth_settings` `:793`. 
3. `UserRecord` `services/auth.rs:251`; table `users` `db.rs:310`; `auth_sessions` `db.rs:329`. `PRISM_ADMIN_USERNAME`,`PRISM_ADMIN_PASSWORD`,`PRISM_RESET_ADMIN_PASSWORD`,`API_KEY`. 
4. Nested `/api/v1` `routes/mod.rs`. Frontend `authTokens.ts`,`apiFetch.ts`,`frontend/services/authTokens`. `AUTH_PATHS` `/auth/login`,`/auth/setup`,`/auth/status`,`/auth/recover-admin`. 
5. `auth`→`Principal`/`OptPrincipal`. **Not `vault`.** Citations `routes/auth.rs`,`services/auth.rs`,`db.rs`,`frontend`. 

## If you change this

- **Hits:** `routes/auth.rs`,`services/auth.rs`,`users`,`auth_sessions`,`UserRecord`,`admin`,`API_KEY`,`session/media token`,`loopback`,`apiFetch`,`frontend authStore`,`Principal`,`CURRENT_SCHEMA_VERSION` if `users`/`auth_sessions`. 
- **Does not hit:** `vault`(Argon2id+AES `is_locked` separate), `Photo`,`Album`,`Person`,`background_jobs`,`settings`,`map/`,`prism-server`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/auth`,`services/auth`,`Principal`,`OptPrincipal`,`UserRecord` |
| `frontend` | `authStore`,`authTokens`,`apiFetch`,`LockedViewAuth`(vault separate) |
| `prism-server` | `PRISM_ADMIN_*`, `Trust this machine`, `API_KEY` |

## See

- Objects: `../objects/auth/`, `../objects/auth/user.md`, `../objects/auth/auth-session.md`, `../objects/vault/locked-vault.md`.
- Source: `backend_rust/src/routes/auth.rs`, `backend_rust/src/services/auth.rs`, `backend_rust/src/db.rs`, `frontend/services/authTokens.ts`, `frontend/services/apiFetch.ts`.
