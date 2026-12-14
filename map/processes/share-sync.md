---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/sharing/resource-share.md, ../objects/sharing/sync-peer.md, ../objects/sharing/lan-sync.md, ../objects/sharing/lan-beacon.md, ../objects/sharing/webhook.md, ../objects/media/photo.md, ../objects/library/external-location.md]
produces: [../objects/sharing/resource-share.md, ../objects/sharing/sync-peer.md, ../objects/media/photo.md, ../objects/sharing/webhook.md]
---

# share-sync

Movement: share links + LAN sync + webhooks. `routes/shares`,`routes/lan_sync`,`lan_beacon`,`services/webhooks`. **not `auth`,not `backup`,not `prism-server`.** 

## Input → Movement → Output

**Input** `resource`,`share_token`,`password`,`hide_exif/gps`,`peer`,`event`,`webhook`,`Photo`. **Movement** `shares`,`discover_peers`,`pair`,`handle_pair_request`,`initiate_sync`,`sync_status`,`import_from_peer`,`get_manifest`,`get_photo_metadata`,`get_photo_file`,`push_to_peer`,`lan_beacon`,`dispatch_event`,`webhooks`. **Output** `shares`,`sync_peers`,`Photo`,`webhook`. 

## Why this shape

Local sharing + P2P + callbacks; `hide_exif`,`hide_gps`,`max_downloads`,`expires`,`download_original`. `sync_peers`. `webhooks`. not claim `prism-server`. 

## Steps

1. `routes/shares`,`ResourceShare`,`shares`. 
2. `routes/lan_sync`,`SyncPeer`,`sync_peers`,`lan_beacon`. 
3. `services/webhooks`,`webhooks`,`dispatch_event`. 
4. `Photo`. `processes/auth` separate. `processes/serve`. Citations `routes`,`models`,`db`,`services`. 

## If you change this

- **Hits:** `shares`,`sync_peers`,`routes/shares`,`routes/lan_sync`,`lan_beacon`,`webhooks`,`Photo`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `auth`,`vault`,`background_jobs`,`photos_fts`,`prism-server`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/shares`,`routes/lan_sync`,`lan_beacon`,`webhooks`,`db`,`Photo` |

## See

- Objects `../objects/sharing/`. Source `backend_rust/src/routes/shares.rs`,`backend_rust/src/routes/lan_sync.rs`,`backend_rust/src/services/lan_beacon.rs`,`backend_rust/src/services/webhooks.rs`.
