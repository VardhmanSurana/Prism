# Known limitations

What Prism does not do yet, in one place. This page is the honest answer to "will this
work for me?" — it links the detailed gap lists rather than repeating them.

- Desktop / server gaps: [`AUDIT_TODO.md`](AUDIT_TODO.md) and
  [`AUDIT_TODO_ECOSYSTEM_10_10.md`](AUDIT_TODO_ECOSYSTEM_10_10.md)
- Mobile gaps: [`prism-mobile/docs/CONNECT.md`](../../prism-mobile/docs/CONNECT.md) and
  [`prism-mobile/docs/FEATURES.md`](../../prism-mobile/docs/FEATURES.md)

## The short list

### No release has been cut yet

There is no tag and no GitHub release, so there is nothing to download. Building from source
needs Rust, Node 22, pnpm and ffmpeg. The release workflow (`.github/workflows/release.yml`)
now builds the backend sidecar on Linux, macOS and Windows and publishes the Android APK, so
the first `v*` tag will produce installable artifacts — but that tag has not been pushed.

### Per-user libraries are opt-in and partial

The default (`library_mode = "shared"`) is still one shared pool: every signed-in account sees
every photo. Setting `library_mode = "per_user"` (`GET`/`PUT /api/v1/library/mode`, admin only)
stamps new imports with `photos.owner_id` and scopes:

- the photo listing (`GET /api/v1/photos`) and the fused search results,
- every single-photo request (`/api/v1/photos/:id…`: metadata, file, thumbnail, edit history
  and mutations), enforced once in the credential gate.

Admins and the loopback machine owner always see the whole library; `owner_id IS NULL` means a
shared photo visible to everyone. Not yet scoped: albums, memories, the map, people and the
duplicate finder still query the whole library, and importing through Google Takeout or the
folder watcher does not stamp an owner (the watcher has no signed-in user). There is still no
sharing between accounts or partner access. `shares` is a token link (password, expiry,
download cap, EXIF/GPS redaction), which is a public share, not a collaboration feature.

### Remote access is opt-in

Discovery is a UDP beacon on port 8272 over the local subnet, so devices find each other on the
LAN by default. For access from outside the LAN there are two options:

- **Built-in relay (off by default).** Set `PRISM_RELAY_URL` and `PRISM_RELAY_TOKEN` on the
  server and run the `relay/` crate (`prism-relay`) on a host you control. The server dials out,
  so the home network needs no open port. Only `/api/` and `/health` are forwarded.
- **Reverse proxy.** Caddy or nginx with `X-Forwarded-For`; see
  [`prism-server/README.md`](../prism-server/README.md) § Reverse Proxy.

### Mobile

- Jest is wired up (`npm test`): the concurrency pool and the shared sync protocol are covered
  (2 suites, 20 tests). UI, storage and camera screens still have no tests.
- The desktop has 256 Rust test functions and 59 frontend test files.
- Certificate pinning needs a build that includes the `PrismTls` native module; in Expo Go the
  Server screen warns that pinning is not enforced.
- Background backup is a no-op in Expo Go (it needs a development or production build).
- Video re-encode of a trimmed clip is not implemented (needs a native video module).
- Downloading an album for offline use and restoring deleted items from the server trash are
  not implemented.

### Sync

- Replicated fields: favorites, captions, dates, locations, album names, person names, tags,
  people, the edit recipe (`adjustments`) and the per-photo undo/redo stack (`edit_history`).
  The stack is persisted in `photo_edit_history` (bounded to 30 entries, newest wins as one
  field) so reopening a photo restores its timeline. Entries travel without `imageSrc`: blob
  URLs die with the session, so a restored stack shows the current image for every step.
- Vaulted photos are invisible to sync on both sides (server and phone).
- Concurrent edits are resolved deterministically and the loser is kept in `sync_conflicts`
  for a person to pick; nothing is silently dropped, but a conflict is not auto-merged.

### AI

- Models are not in the repo: first run downloads them, so the first experience is a download
  wizard rather than instant.
- The phone's models and the server's are separate. The phone can pull the server's OCR text,
  tags, captions, face labels and embedding vectors, but a vector is only used when the phone
  has no different model stored for that photo.

### Backup destinations

Telegram and WebDAV are the two built-in upload queues; a third, any S3-compatible bucket
(Amazon S3, Backblaze B2, Cloudflare R2, MinIO), is available from Settings → Backup with a
hand-written SigV4 client — no AWS SDK. Restoring *from* a bucket is not automated: parts are
named by content hash under the key prefix so they can be reassembled, but there is no
one-click restore yet.

### Setup

- `ffmpeg` is a hard external dependency for video thumbnails and the NLE.
- Plugin manifests now declare a `permissions` list that is validated at load time (unknown
  permissions cause the pack to be skipped), but schema-driven plugin settings are still open.
