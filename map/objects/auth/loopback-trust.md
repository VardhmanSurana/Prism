---
type: object
cluster: auth
universe: live
status: verified
entity: `trust_loopback`,`PrincipalKind::Loopback`,`peer.is_loopback()`,`services/auth.rs` `trust_loopback_enabled`,`invalidate_loopback_trust_cache`; `routes/auth.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/routes/auth.rs:153, backend_rust/src/routes/auth.rs:186, backend_rust/src/routes/auth.rs:23, backend_rust/src/routes/auth.rs:257, backend_rust/src/routes/auth.rs:282, backend_rust/src/routes/auth.rs:285, backend_rust/src/routes/auth.rs:307, backend_rust/src/routes/auth.rs:384, backend_rust/src/services/auth.rs]
---

# Loopback Trust

Product "Trust this machine"; `trust_loopback`,`PrincipalKind::Loopback`,`peer.is_loopback()`. Local loopback trusted by default; can disable. **not `is_locked`,`is_external`.** 

## Why this shape

Own machine password-free; other devices login; `trust_loopback`; `is_loopback`; `effective_peer_from`; `invalidate_loopback_trust_cache`; `clear_login_failures`; `login_retry_after`,`throttled !peer.is_loopback`; `PrincipalKind::Loopback`. `auth_settings`. README "Trust this machine". `PRISM_ADMIN*`. Not claim `trust_loopback` default code beyond enabled read + docs. 

## Shape

- `trust_loopback`,`trust_loopback_enabled`,`invalidate_loopback_trust_cache`,`PrincipalKind::Loopback`,`peer.is_loopback`,`effective_peer_from`,`is_loopback`,`is_loopback` output,`auth_settings`. `routes/auth`. `processes/auth`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `services/auth`,`routes/auth`.
- **joins:** `user`,`auth-session`,`processes/auth`,`processes/serve`,`api-key`,`session`,`frontend`,`prism-server`.
- **looks-like-but-is-not:** `is_external`,`is_locked`,`vault`,`api-key`,`PRISM_ADMIN`,`trust` vault.

## If you change this

- **Hits:** `routes/auth`,`services/auth`,`Principal`,`OptPrincipal`,`auth_settings`,`frontend`,`prism-server`,`processes/auth`,`processes/serve`,`loopback trust`. 
- **Does not hit:** `Person`,`vault`,`photos`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/auth`,`services/auth`,`PrincipalKind::Loopback` |
| `frontend` | Trust this machine, `authStore` |
| `prism-server` | shared workstation,`Trust this machine` |

## See

- Source: `backend_rust/src/routes/auth.rs`, `backend_rust/src/services/auth.rs`, `README.md`.
