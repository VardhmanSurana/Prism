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

### Single-user library

`users`, roles and revocable sessions exist, but `photos` has no owner column: the library is
one shared pool. There are no per-user libraries, no shared albums between accounts and no
partner sharing. `shares` is a token link (password, expiry, download cap, EXIF/GPS redaction),
which is a public share, not a collaboration feature.

### Remote access is opt-in

Discovery is a UDP beacon on port 8272 over the local subnet, so devices find each other on the
LAN by default. For access from outside the LAN there are two options:

- **Built-in relay (off by default).** Set `PRISM_RELAY_URL` and `PRISM_RELAY_TOKEN` on the
  server and run the `relay/` crate (`prism-relay`) on a host you control. The server dials out,
  so the home network needs no open port. Only `/api/` and `/health` are forwarded.
- **Reverse proxy.** Caddy or nginx with `X-Forwarded-For`; see
  [`prism-server/README.md`](../prism-server/README.md) § Reverse Proxy.

### Mobile

- No tests in the repo (the desktop has 246 Rust tests and 58 frontend test files).
- Certificate pinning needs a build that includes the `PrismTls` native module; in Expo Go the
  Server screen warns that pinning is not enforced.
- Background backup is a no-op in Expo Go (it needs a development or production build).
- Video re-encode of a trimmed clip is not implemented (needs a native video module).
- Downloading an album for offline use and restoring deleted items from the server trash are
  not implemented.

### Sync

- Replicated fields: favorites, captions, dates, locations, album names, person names, tags,
  people, and the edit recipe (`adjustments`). The per-photo undo/redo stack is not replicated;
  it is session-only on desktop and needs a design decision before it can sync.
- Vaulted photos are invisible to sync on both sides (server and phone).
- Concurrent edits are resolved deterministically and the loser is kept in `sync_conflicts`
  for a person to pick; nothing is silently dropped, but a conflict is not auto-merged.

### AI

- Models are not in the repo: first run downloads them, so the first experience is a download
  wizard rather than instant.
- The phone's models and the server's are separate. The phone can pull the server's OCR text,
  tags, captions, face labels and embedding vectors, but a vector is only used when the phone
  has no different model stored for that photo.

### Setup

- `ffmpeg` is a hard external dependency for video thumbnails and the NLE.
- Plugin manifests now declare a `permissions` list that is validated at load time (unknown
  permissions cause the pack to be skipped), but schema-driven plugin settings are still open.
