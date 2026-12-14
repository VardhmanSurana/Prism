---
type: object
cluster: media
universe: live
status: verified
entity: backend_rust/src/services/xmp.rs
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/xmp.rs, backend_rust/src/routes/library_export.rs, backend_rust/src/routes/photos/metadata.rs]
---

# XMP

Product "XMP"; no struct; `services/xmp.rs`. XMP sidecar/metadata read+write; non-destructive interoperability. **Not same as EXIF table; no separate XMP table.** Source `xmp.rs`.

## Why this shape

XMP metadata sidecar; `services/xmp.rs`; library export. No `Xmp` struct in `models.rs`. Not claiming all XMP namespaces; `xmp.rs`. EXIF vs XMP: EXIF `services/exif.rs`, XMP `services/xmp.rs`. 

## Shape

- `services/xmp.rs`; `routes/library_export.rs`,`routes/photos/metadata`. Operates on `Photo`/file; `quick-xml` frontend Tauri too. No `xmp` table. Citations `services/xmp.rs`. Not enumerating fields not read.

## Connected to

- **owns:** nothing separate.
- **owned-by:** `Photo`,`importer`,`library_export`.
- **joins:** `exif`,`library-backup`,`library_export`,`photos`,`metadata`.
- **looks-like-but-is-not:** EXIF, `adjustments_json`, `photos_fts`, `library_backup` (not metadata).

## If you change this

- **Hits:** `Photo`,`photos`,`services/exif`,`importer`,`routes/library_export`,`routes/photos/metadata`,`frontend`. 
- **Does not hit:** `video`,`nle`,`auth`,`vault`,`background_jobs`,`settings`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/xmp`,`routes/library_export`,`routes/photos/metadata` |
| `frontend` | metadata editing; Tauri `quick-xml` |

## See

- Source: `backend_rust/src/services/xmp.rs`.
