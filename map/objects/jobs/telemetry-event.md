---
type: object
cluster: jobs
universe: live
status: verified
entity: backend_rust/src/db.rs (`telemetry_events`); `services/telemetry.rs` `TelemetryService`; `routes/telemetry_api.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:248, backend_rust/src/services/telemetry.rs, backend_rust/src/routes/telemetry_api.rs, backend_rust/src/main.rs]
---

# Telemetry Event

Product telemetry; table `telemetry_events`,`TelemetryService`. **not `Event`,`events`,`background_jobs`,`webhook`.** `routes/telemetry_api`. 

## Why this shape

Telemetry events; `telemetry_events`,`idx_created_at`,`idx_status`. `TelemetryService`,`AppState.telemetry`. `telemetry`. `routes/telemetry_api`. 

## Shape

- `telemetry_events`. `db.rs:248`,`idx`. `TelemetryService`,`AppState.telemetry`,`routes/telemetry_api`. `CURRENT_SCHEMA_VERSION`. Not claim fields not read. 

## Connected to

- **owns:** `telemetry_events`.
- **owned-by:** `services/telemetry`,`AppState`.
- **joins:** `background-job`,`settings`,`frontend`,`webhook` no.
- **looks-like-but-is-not:** `Event`,`events`,`background_jobs`,`webhooks`,`logs`.

## If you change this

- **Hits:** `telemetry_events`,`TelemetryService`,`routes/telemetry_api`,`AppState`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `Event`,`events`,`background_jobs`,`webhooks`,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`services/telemetry`,`routes/telemetry_api`,`AppState` |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/services/telemetry.rs`, `backend_rust/src/routes/telemetry_api.rs`.
