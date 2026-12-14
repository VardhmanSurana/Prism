---
type: object
cluster: auth
universe: live
status: verified
entity: backend_rust/src/services/auth.rs:251 (UserRecord); table `users` (backend_rust/src/db.rs:310); `routes/auth.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/auth.rs:251, backend_rust/src/db.rs:310, backend_rust/src/routes/auth.rs, backend_rust/src/routes/admin.rs, backend_rust/src/models.rs:177]
---

# User

Product "user"/"admin"; **`UserRecord`, not `User`.** table `users`. **not `Person`,`User` in `models.rs`.** `role`. `routes/auth`,`routes/admin`. 

## Why this shape

Local account; `username`,`email`,`password_hash`,`role`,`uuid`; first admin when `users` empty; `PRISM_ADMIN_*`; `PRISM_RESET_ADMIN_PASSWORD`; `recover_admin`; sessions `auth_sessions`. `UserRecord`. `Person` separate. **not vault.**

## Shape

- `users` `db.rs:310`: `id`,`uuid`,`username`,`email`,`password_hash`,`role` default `'user'`,`created_at`,`updated_at`,`idx_users_username`,`idx_users_email`. 
- `UserRecord` `services/auth.rs:251`: `id`,`uuid`,`username`,`email`,`role`,`created_at`. no `password_hash`. `row_to_user`. 
- `routes/auth.rs` `setup`,`login`,`list_users`,`create_user`,`delete_user`,`change_password`,`recover_admin`,`auth_settings`,`update_auth_settings`. `routes/admin`. `PRISM_ADMIN_USERNAME`,`PRISM_ADMIN_PASSWORD`,`PRISM_RESET_ADMIN_PASSWORD`,`API_KEY`. `CURRENT_SCHEMA_VERSION`. **`models.rs Person` separate.** 

## Connected to

- **owns:** `users`.
- **owned-by:** `services/auth`,`routes/auth`,`routes/admin`.
- **joins:** `auth-session`,`admin`,`api-key`,`session-token`,`media-token`,`loopback-trust`,`processes/auth`.
- **looks-like-but-is-not:** `Person`,`User`(no struct),`admin`,`is_locked`,`vault`,`API key`,`loopback`.

## If you change this

- **Hits:** `UserRecord`,`users`,`routes/auth`,`routes/admin`,`auth_sessions`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `Person`,`photos`,`vault`,`background_jobs`,`settings`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/auth`,`routes/auth`,`routes/admin`,`db` |
| `frontend` | `authStore`,`auth` UI |
| `prism-server` | `PRISM_ADMIN_*` |

## See

- Source: `backend_rust/src/services/auth.rs`, `backend_rust/src/db.rs`, `backend_rust/src/routes/auth.rs`.
