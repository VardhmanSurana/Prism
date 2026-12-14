---
type: object
cluster: jobs
universe: leftover
status: verified
entity: historical `background_jobs` v1; `background_jobs_v2` transient; final `background_jobs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:188, backend_rust/src/db.rs:786, backend_rust/src/db.rs:827, backend_rust/src/db.rs:829]
---

# Background Job v1

**Leftover/historical, not live.** v1 `background_jobs` `db.rs:188`, migrated to `background_jobs_v2`, dropped, renamed `background_jobs`. **No `background_jobs_v1`, no live `background_jobs_v2`.** `background-job`.

## Why this shape

Migration artifact; source `db.rs`. `CURRENT_SCHEMA_VERSION`. 

## Shape

- `db.rs:188` `CREATE background_jobs`, `:786` `_v2`,`:827` drop,`:829` rename. No `background_jobs_v1`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `db.rs`.
- **joins:** `background-job`,`schema migration`.
- **looks-like-but-is-not:** live `background_jobs`,`background_jobs_v2` no.

## If you change this

- **Hits:** schema migration,`db.rs`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** live jobs,`worker`,`scheduler`,`Photo`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db.rs` migration only |

## See

- Source: `backend_rust/src/db.rs`.
