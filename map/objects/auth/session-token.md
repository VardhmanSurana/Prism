---
type: object
cluster: auth
universe: live
status: verified
entity: `auth_sessions.token_hash` SHA-256(raw); `frontend/services/authTokens.ts` `getSessionToken`; `apiFetch.ts`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:329, backend_rust/src/db.rs:324, backend_rust/src/routes/auth.rs, frontend/services/authTokens.ts, frontend/services/apiFetch.ts]
---

# Session Token

Product session token; raw token client; **`token_hash` SHA-256 stored.** `getSessionToken`,`shouldAttachCredentials`,`apiFetch`. **not `media-token`,`api-key`.** 

## Why this shape

Revocable session; raw token issued once; DB stores SHA-256; `Authorization`; `apiFetch` attaches own-server; `AUTH_PATHS` no signout; `401`. `auth_sessions`. **never put auth tokens in URLs** (LifeOS but matches `media` separate). 

## Shape

- `auth_sessions.token_hash`, `getSessionToken`,`shouldAttachCredentials`,`apiFetch`. `AUTH_PATHS`,`isOwnServer`,`UNAUTHORIZED`. `routes/auth`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `auth-session`,`frontend`.
- **joins:** `auth-session`,`user`,`api-key`,`media-token`,`apiFetch`,`cli`.
- **looks-like-but-is-not:** `token_hash`,`media-token`,`api-key`,`vault-key`.

## If you change this

- **Hits:** `auth_sessions`,`services/auth`,`routes/auth`,`apiFetch`,`authTokens`,`auth-session`,`AUTH_PATHS`. 
- **Does not hit:** `media-token`,`api-key`,`Person`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`routes/auth`,`services/auth` |
| `frontend` | `authTokens`,`apiFetch` |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/routes/auth.rs`, `frontend/services/authTokens.ts`, `frontend/services/apiFetch.ts`.
