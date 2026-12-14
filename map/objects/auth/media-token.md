---
type: object
cluster: auth
universe: live
status: verified
entity: `/api/v1/auth/media-token`; `frontend/services/authTokens.ts` `withMediaToken`,`mediaTokenParam`; `routes/auth.rs` `media_token`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/routes/auth.rs:487, frontend/services/authTokens.ts, frontend/services/apiFetch.ts, frontend/constants.ts]
---

# Media Token

Product media token; `/auth/media-token`,`media_token`. `withMediaToken`,`mediaTokenParam`. **own-server only; not `session-token`,`api-key`.** `apiFetch` isOwnServer; no leak third-party; `getApiBase`. 

## Why this shape

Media URLs need auth; `media_token`; `withMediaToken`,`mediaTokenParam`; `apiFetch` attaches only own server; `localStorage prism_server_url`; no auth tokens in URLs? media token param used for own-server media. `AUTH_PATHS`. `withMediaToken`. `constants`. 

## Shape

- `routes/auth.rs:487` `media_token`,`/auth/media-token`,`OptPrincipal`. `frontend authTokens.ts` `withMediaToken`,`mediaTokenParam`,`getSessionToken`. `apiFetch.isOwnServer`, `getApiBase`. `thumbnail`/`animated`/`motion`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `routes/auth`,`frontend`.
- **joins:** `session-token`,`api-key`,`auth-session`,`thumbnail`,`animated`,`motion`,`isOwnServer`,`getApiBase`.
- **looks-like-but-is-not:** `session-token`,`api-key`,`vault-key`,`API_KEY`,`withMediaToken` vs `setApiBase`.

## If you change this

- **Hits:** `routes/auth`,`authTokens`,`apiFetch`,`thumbnail`,`animated`,`motion`,`getApiBase`,`isOwnServer`,`frontend`. 
- **Does not hit:** `api-key`,`vault`,`Person`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `/auth/media-token`,`OptPrincipal` |
| `frontend` | `withMediaToken`,`mediaTokenParam`,`apiFetch`,`getApiBase` |

## See

- Source: `backend_rust/src/routes/auth.rs`, `frontend/services/authTokens.ts`, `frontend/services/apiFetch.ts`, `frontend/constants.ts`.
