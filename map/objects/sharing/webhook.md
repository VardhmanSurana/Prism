---
type: object
cluster: sharing
universe: live
status: verified
entity: backend_rust/src/db.rs (`webhooks`); `services/webhooks.rs` `Webhook`,`WebhookPayload`,`WebhookService`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/db.rs:301, backend_rust/src/services/webhooks.rs, backend_rust/src/tests.rs]
---

# Webhook

Product webhook; `Webhook`,`WebhookPayload`,`WebhookService`,table `webhooks`. `url`,`events`,`secret`,`enabled`. `dispatch_event`. **not `lan`,`share`.** 

## Why this shape

Outbound HTTP callbacks; `events` `*`; `secret`; `dispatch_event`. `webhooks`. `routes`. 

## Shape

- `webhooks` `id`,`url`,`events` default `*`,`secret?`,`enabled`,`created_at`. `Webhook`,`WebhookPayload`,`WebhookService::dispatch_event`. `tests.rs`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** `webhooks`.
- **owned-by:** `services/webhooks`,`routes`.
- **joins:** `events`,`Photo`,`secret`,`frontend`.
- **looks-like-but-is-not:** `Event`,`telemetry`,`lan`,`resource-share`,`api-key`.

## If you change this

- **Hits:** `webhooks`,`Webhook`,`WebhookService`,`events`,`secret`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `shares`,`sync_peers`,`lan_beacon`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `db`,`services/webhooks`,`routes`,`tests` |

## See

- Source: `backend_rust/src/db.rs`, `backend_rust/src/services/webhooks.rs`.
