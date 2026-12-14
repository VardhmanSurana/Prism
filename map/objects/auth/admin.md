---
type: object
cluster: auth
universe: live
status: verified
entity: `routes/admin.rs`; `routes/auth.rs` `recover_admin`,`create_user`,`delete_user`,`list_users`,`auth_settings`; `PRISM_ADMIN_*`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/routes/admin.rs, backend_rust/src/routes/auth.rs:299, backend_rust/src/routes/auth.rs:661, backend_rust/src/routes/auth.rs:701, backend_rust/src/routes/auth.rs:710, backend_rust/src/routes/auth.rs:743, backend_rust/src/routes/auth.rs:770, backend_rust/src/routes/auth.rs:793, backend_rust/src/db.rs:310]
---

# Admin

Product "administrator"; role on `User`; first admin; `routes/admin`. `PRISM_ADMIN_*`. **not `role` user,not `Person`.** 

## Why this shape

Admin role `users.role`; first admin when `users` empty; `PRISM_ADMIN_USERNAME`+`PRISM_ADMIN_PASSWORD`,`PRISM_RESET_ADMIN_PASSWORD`,`PRISM_RESET_ADMIN_PASSWORD`; `recover_admin`,`list_users`,`create_user`,`delete_user`,`auth_settings`,`update_auth_settings`; `routes/admin`. 

## Shape

- `role` default `'user'`; admin. `setup` first admin. `routes/auth`,`routes/admin`. `PRISM_ADMIN_USERNAME`,`PRISM_ADMIN_PASSWORD`,`PRISM_RESET_ADMIN_PASSWORD`. `recover-admin`. 

## Connected to

- **owns:** nothing separate; `users.role`,`routes/admin`.
- **owned-by:** `user`,`routes/admin`,`routes/auth`.
- **joins:** `user`,`auth-session`,`loopback`,`processes/auth`,`processes/serve`,`prism-server`.
- **looks-like-but-is-not:** `user`,`Person`,`vault`,`is_locked`,`role` user vs admin.

## If you change this

- **Hits:** `routes/admin`,`routes/auth`,`users.role`,`PRISM_ADMIN_*`,`recover_admin`,`auth_settings`,`frontend`,`prism-server`. 
- **Does not hit:** `Person`,`vault`,`photos`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/admin`,`routes/auth`,`users` |
| `prism-server` | `PRISM_ADMIN_*` |

## See

- Source: `backend_rust/src/routes/admin.rs`, `backend_rust/src/routes/auth.rs`, `backend_rust/src/db.rs`.
