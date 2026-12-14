---
type: object
cluster: sharing
universe: live
status: verified
entity: backend_rust/src/routes/lan_sync.rs
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/routes/lan_sync.rs, backend_rust/src/services/lan_beacon.rs, backend_rust/src/models.rs:204, backend_rust/src/db.rs:278]
---

# LAN Sync

Product LAN sync; `routes/lan_sync`. `sync-peer`. **not `resource-share`,`webhook`,`prism-server`.** 

## Why this shape

Local network sync; `discover_peers`,`pair`,`initiate_sync`,`import_from_peer`,`manifest`,`push_to_peer`,`photo metadata/file`. `sync_peers`. 

## Shape

- `routes/lan_sync.rs`. `SyncPeer`,`sync_peers`. `lan_beacon`. `Photo`. 

## Connected to

- **owns:** nothing.
- **owned-by:** `routes/lan_sync`,`sync-peer`,`lan-beacon`.
- **joins:** `sync-peer`,`lan-beacon`,`Photo`,`resource-share` no.
- **looks-like-but-is-not:** `resource-share`,`webhook`,`prism-server`,`auth`,`vault`.

## If you change this

- **Hits:** `routes/lan_sync`,`sync_peers`,`lan_beacon`,`Photo`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `shares`,`webhooks`,`background_jobs`,`auth`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/lan_sync`,`lan_beacon`,`sync_peers`,`Photo` |

## See

- Source: `backend_rust/src/routes/lan_sync.rs`, `backend_rust/src/services/lan_beacon.rs`.
