---
type: object
cluster: auth
universe: live
status: verified
entity: `API_KEY`,`X-API-Key`; `routes/auth.rs`; `services/auth.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/routes/auth.rs, backend_rust/src/services/auth.rs, backend_rust/src/main.rs, backend_rust/src/routes/mod.rs, frontend/services/apiFetch.ts, frontend/services/authTokens.ts]
---

# API Key

Product API key; `API_KEY`,`X-API-Key`. Optional seed. **not `session-token`,`media-token`,`vault-key`,`TAURI_SIGNING_PRIVATE_KEY`.** `PrincipalKind`. `cli PRISM_API_KEY`. 

## Why this shape

Optional `API_KEY`; `X-API-Key`; seeds credential; **not stored raw in DB**; `auth` `Principal`. `API_KEY` env; `.env` ignored. `frontend apiFetch` own-server; CLI `PRISM_API_KEY`. not claim `API_KEY` hashing. 

## Shape

- `API_KEY`,`X-API-Key`, `routes/auth`,`services/auth`,`main`,`routes/mod`. `PrincipalKind`. `frontend apiFetch` `shouldAttachCredentials`,`isOwnServer`. `PRISM_API_KEY` CLI `cli`. `*.key`. 

## Connected to

- **owns:** nothing; env.
- **owned-by:** config,`services/auth`.
- **joins:** `processes/auth`,`processes/serve`,`session-token`,`media-token`,`loopback`,`cli`,`prism-server`.
- **looks-like-but-is-not:** `session-token`,`media-token`,`vault-key`,`TAURI_SIGNING_PRIVATE_KEY`,`PRISM_API_URL`.

## If you change this

- **Hits:** `API_KEY`,`X-API-Key`,`services/auth`,`routes`,`apiFetch`,`cli`,`prism-server`,`processes/auth`,`processes/serve`. **secrets `.env`, never commit.** 
- **Does not hit:** `auth_sessions`,`vault-key`,`Person`,`photos`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/auth`,`routes`,`main` |
| `frontend` | `apiFetch` own-server |
| `cli` | `PRISM_API_KEY` |
| `prism-server` | `API_KEY` |

## See

- Source: `backend_rust/src/routes/auth.rs`, `backend_rust/src/services/auth.rs`, `frontend/services/apiFetch.ts`, `cli/src/main.rs`.
