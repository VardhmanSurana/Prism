---
type: object
cluster: sharing
universe: live
status: verified
entity: backend_rust/src/models.rs:204 (SyncPeer); table `sync_peers`; `routes/lan_sync.rs`; `services/lan_beacon.rs`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs:204, backend_rust/src/db.rs:278, backend_rust/src/routes/lan_sync.rs, backend_rust/src/services/lan_beacon.rs, backend_rust/src/routes/lan_sync.rs:17]
---

# Sync Peer

Product sync peer; `SyncPeer`,table `sync_peers`. LAN sync. **not `resource-share`,`lan-beacon`.** `get_or_create_local_peer_id`. 

## Why this shape

Paired peer; `peer_id`,`hostname`,`device_type`,`paired_at`,`status`. `sync_peers`. `routes/lan_sync`,`lan_beacon`. 

## Shape

- `SyncPeer` `models.rs:204`,`sync_peers`,`peer_id`,`hostname?`,`device_type?`,`paired_at?`,`status?`. `db.rs:278`. `routes/lan_sync` `get_or_create_local_peer_id`,`discover_peers`,`pair_with_peer`,`handle_pair_request`,`initiate_sync`,`sync_status`,`import_from_peer`,`get_manifest`,`get_photo_metadata`,`get_photo_file`,`get_nearby_peers`,`get_network_info`,`push_to_peer`. `CURRENT_SCHEMA_VERSION`. 

## Connected to

- **owns:** `sync_peers`.
- **owned-by:** `routes/lan_sync`,`lan_beacon`.
- **joins:** `Photo`,`resource-share`,`lan-beacon`,`network`,`frontend`,`local_peer_id`.
- **looks-like-but-is-not:** `resource-share`,`lan-beacon`,`auth`,`prism-server`,`P2P` ghost docs until source.

## If you change this

- **Hits:** `SyncPeer`,`sync_peers`,`routes/lan_sync`,`lan_beacon`,`Photo`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `shares`,`webhooks`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `models`,`db`,`routes/lan_sync`,`lan_beacon` |

## See

- Source: `backend_rust/src/models.rs`, `backend_rust/src/db.rs`, `backend_rust/src/routes/lan_sync.rs`.
