---
type: object
cluster: sharing
universe: live
status: verified
entity: backend_rust/src/services/lan_beacon.rs `LanBeaconService`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/lan_beacon.rs, backend_rust/src/routes/lan_sync.rs, backend_rust/src/main.rs]
---

# LAN Beacon

Product LAN discovery; `LanBeaconService`. `get_nearby_peers`,`start`. **not `sync-peer`,`lan-sync`.** `AppState.lan_beacon`. 

## Why this shape

Discover nearby peers; `local_peer_id`,`service_port`,`get_local_ip`,`get_nearby_peers`,`start`. `routes/lan_sync`. 

## Shape

- `LanBeaconService::new(local_peer_id,service_port)`,`get_local_ip`,`get_nearby_peers`,`start`,`DiscoveredPeer`. `AppState.lan_beacon`,`routes/lan_sync`,`lan_sync`. 

## Connected to

- **owns:** discovery.
- **owned-by:** `AppState`,`routes/lan_sync`.
- **joins:** `sync-peer`,`lan-sync`,`network`,`frontend`.
- **looks-like-but-is-not:** `sync-peer`,`lan-sync`,`resource-share`,`lan_beacon` not P2P guarantee.

## If you change this

- **Hits:** `lan_beacon`,`routes/lan_sync`,`sync_peers`,`AppState`,`frontend`. 
- **Does not hit:** `shares`,`webhooks`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/lan_beacon`,`routes/lan_sync`,`AppState` |

## See

- Source: `backend_rust/src/services/lan_beacon.rs`, `backend_rust/src/routes/lan_sync.rs`.
