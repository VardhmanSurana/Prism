# Security & Privacy

Prism is built with privacy as a core principle. All data stays on your machine, and no information is sent to external services without explicit consent.

## Core Security Principles

<p align="center">
  <img src="diagrams/security-trust-boundaries.svg" alt="Prism Core Security Principles and Trust Boundaries" width="100%" />
</p>

## Locked Folder / Encrypted Vault

### What is the Locked Folder?
Locked Folder provides a protected, access-restricted enclave for your most private photos and videos. Files in the Locked Folder are:

- **Isolated from Queries** — Excluded from general photo queries, FTS5 search indexes, face recognition, and explore views (`is_locked = 0` enforcement).
- **Hidden from UI** — Not visible in the gallery, albums, map, or timeline without active authentication.
- **Passcode Protected** — Verified using memory-hard **Argon2id** key derivation function (KDF). The Locked Folder passcode check locks out for 15 minutes after 5 failed attempts; `POST /vault/unlock` itself is not rate-limited.
- **Dedicated Sessions** — Unlocking the vault keeps the master key in memory for the life of the process. There is **no inactivity timeout**: the key is cleared only by an explicit lock (`POST /api/v1/vault/lock`) or a restart. The 15-minute windows elsewhere are the passcode brute-force lockout and the sign-in/setup rate limit, not a vault session expiry.
- **Encrypted at Rest** — Locking a photo while the vault is initialized encrypts the original with **AES-256-GCM** (unique 96-bit nonce per file) into a `.prism_enc` sidecar and deletes the plaintext original. That deletion is a plain file unlink, not a secure erase. Cached plaintext thumbnails are removed as well.
- **Zero-Knowledge Serving** — Vaulted photos are decrypted in memory when served (`GET /photos/:id/file`, `GET /photos/:id/thumbnail`); decrypted data is never written back to disk. Thumbnails for locked photos are generated from decrypted bytes on the fly.
- **Dual-Mode Recovery** — Vault setup produces a downloadable Emergency Recovery Kit (armored recovery token that unwraps the master key and resets the password) and, optionally, an OS keyring escrow token for biometric/system-login unlock.

> [!NOTE]
> **Scope of Protection**: When the vault is initialized, media files locked into the vault are file-level encrypted at rest using AES-256-GCM with keys derived via Argon2id (`vault_initialized` setting gates this behavior). Photos locked before vault setup are protected by database filtering and session gating only; re-locking them after vault setup upgrades them to full encryption. Direct physical disk access by unauthorized local OS users remains best mitigated by host-level full disk encryption (LUKS, FileVault, BitLocker).

### Vault Endpoints

| Endpoint | Purpose |
|----------|---------|
| `POST /api/v1/vault/setup` | Initialize vault: Argon2id salt, wrapped master key, Emergency Recovery Kit, optional OS escrow |
| `POST /api/v1/vault/unlock` | Unlock with password |
| `POST /api/v1/vault/recover` | Unlock with Emergency Recovery Kit token and reset password |
| `POST /api/v1/vault/unlock-escrow` | Unlock via OS keyring escrow token |
| `POST /api/v1/vault/lock` | Lock the vault session |
| `GET /api/v1/vault/status` | Initialization, unlock state, escrow flag, locked photo count |

> [!NOTE]
> **Two independent passcode mechanisms.** The vault (`/api/v1/vault/*`) stores an Argon2id-derived `vault_salt` and a wrapped master key (`vault_wrapped_key`), and gates decryption. The Locked Folder passcode (`/api/v1/settings/locked-folder/{setup,verify,lock-session}`) stores a separate `locked_folder_passcode_hash` and a session flag (`locked_folder_session_active`). They are configured and verified separately: a Locked Folder session does not unlock the vault, and unlocking the vault does not verify the Locked Folder passcode.

## Sign-in

Any device that is not the machine running the server has to sign in before it can read the
library. The machine running the server does not.

| You connect from | What you need |
|---|---|
| The server itself (`127.0.0.1`, `::1`, `tauri://localhost`) | nothing — loopback is trusted while *Trust this machine* (`auth_trust_loopback`) is on |
| Another device on the LAN, a phone, a browser over a domain | username and password |
| A script or integration | username and password, or `X-API-Key` if key protection is on |

The desktop app and `./run-web.sh` on the server machine behave exactly as they did before:
same URLs, same cache keys, no login screen.

Trust is decided from the socket peer address (demoted by `X-Forwarded-For`, see *Forwarded headers*), never from the `Origin` header. Loopback trust is conditional on the `auth_trust_loopback` setting, which can be turned off in *Utilities → Security*.

### First account

Prism ships no default password. While the user table is empty, `POST /api/v1/auth/setup` is
open for the first account. To keep a LAN client from claiming the library by being first, Prism
generates a one-time **setup code** (`XXXX-XXXX`, 40 bits from OS randomness) on first boot,
stores it as `auth_setup_token`, logs it at `warn` level, and writes it to `setup-code.txt` next
to the database with mode `0600`.

- **Remote clients** must supply the code (`403 setup_token_required` otherwise). A second
  claimer after the first success gets `409`.
- **Loopback clients** (the desktop app, or a browser on the server machine) are exempt while
  loopback trust is on, so a local install still claims with no extra step. With loopback trust
  off, the local client needs the code too.
- **The code is cleared on the first successful claim**, along with `setup-code.txt`.

Set `PRISM_SETUP_TOKEN` to supply your own code (at least 8 characters) instead of the generated
one, or replace it later from *Utilities → Security* (`auth_setup_token`). Until someone claims
the library, the server logs the code on every boot and the app shows a banner.

The remaining window is mitigated, not hidden: single-winner transaction, a per-IP rate limit on
setup, the claiming address recorded on the account, the startup log, and the banner.

If you upgraded from a build that created an `admin` with a password no one was ever shown,
reset it from the server machine:

```bash
curl -X POST http://127.0.0.1:8269/api/v1/auth/recover-admin \
  -H 'Content-Type: application/json' \
  -d '{"username":"admin","new_password":"…"}'
```

Loopback only (`403 loopback_only` from anywhere else), and it revokes every session that
account had.

### Sessions

- **30 days, sliding**, capped at 90 days from creation. Activity past a day pushes the expiry.
- **Revocation is immediate.** Logout, sign-out-everywhere, and a password change take effect on
  the next request, not at token expiry — sessions are opaque random strings looked up in the
  database, deliberately not JWTs.
- Changing a password keeps the device that changed it signed in and signs out every other one.
- Each session records a device label, IP, and user agent; they are listed under
  *Utilities → Security*, with a revoke button per row.
- Expired and long-revoked rows are swept every six hours.

### Media in a gallery that cannot send headers

`<img>`, `<video>`, and `EventSource` cannot attach `Authorization`, so image and stream URLs
carry `?auth_token=…` — an HMAC-SHA256 signature over `{user_id}:{session_id}:{expires_at}`,
valid for `GET`/`HEAD` only, for 7 days, and cross-checked against a session-liveness cache
that is at most 60 seconds stale. A token cannot outlive its session by more than a minute.

**Accepted tradeoff: a media credential appears in a URL.** That means browser history, and any
proxy access log that prints the full request line. Mitigations: the trace layer records the
path only (never the query), so `backend.log` stays clean; responses carrying a media token are
`private` with no stored variant under a token that has already been rotated; the token is
read-only and cannot be replayed as a write credential; and reverse proxies should log
`$uri`/`$request_uri` without the query (a `log_format` example is in
[`prism-server/README.md`](../prism-server/README.md)). Loopback clients never receive or send
one, so the desktop app has no exposure to this at all.

### Tokens in `localStorage`, not cookies

Tauri's origin is `tauri://localhost`, which makes the API cross-site; `SameSite=Lax` cookies
are dropped there and `SameSite=None` requires TLS that Prism does not run. So tokens live in
`localStorage`, where a successful XSS can read them. The CSP is the control that prevents the
XSS. A remote attacker who has already achieved script execution in your browser has, at that
point, the library anyway.

## API Security

### API Key Authentication

An **additional** credential for scripts, not a replacement for sign-in:

```bash
# Set API key
export API_KEY=your-secret-key

# Client must include header
X-API-Key: your-secret-key
```

Turning key protection on does not lock out the web UI, and does not make the header mandatory
on every request — a session or loopback trust is accepted in its place. This is a change from
earlier documentation, which described the key as required on every request.

### Rate Limiting

Built-in rate limiting for expensive endpoints:

- **Video endpoints** — 20 requests per minute
- **Inpainting** — 20 requests per minute
- **Per-IP tracking** — Separate limits per client, keyed on the first `X-Forwarded-For` value with a literal `unknown` fallback. The peer/socket address is never used, so clients that send no header share one bucket, and the header itself is client-controlled (see *Forwarded headers*).
- **Login** — 5 failures per IP+username and 20 per IP per 15 minutes, answered with
  `429 too_many_attempts` and a `Retry-After` header; the client shows a countdown rather than
  letting you hammer the hash
- **Setup** — 5 attempts per IP per 15 minutes; the attempt is recorded before the credentials are validated, and the limit is skipped entirely for loopback peers

Password verification is Argon2id at crate defaults, run in `spawn_blocking` so a login attempt
cannot block the async runtime.

### Forwarded headers

`X-Forwarded-For` **can only remove trust, never grant it.** A request that arrives from
loopback while naming another address is treated as that other address — this is what stops a
reverse proxy from making every browser look like the server itself. A request from a non-loopback
peer is judged on its peer address; its `X-Forwarded-For` is kept only as a rate-limit label.
Behind a proxy, set `X-Forwarded-For` and do not strip it, or you have published the library.

### CORS Policy

There is no fixed allow-list. The policy is chosen at startup from `ALLOWED_ORIGINS`:

- **Unset (default)** — The origin predicate accepts Tauri (`tauri://localhost`, `http://tauri.localhost`), loopback hosts (`localhost`, `127.0.0.1`, `::1`), and any loopback, private (RFC 1918) or link-local IPv4 address, on any port. Public origins are rejected.
- **Comma-separated origins** (e.g. `https://photos.example.com`) — Only those exact origins are allowed.
- **`*`** — `CorsLayer::very_permissive()`, which allows any origin.

In every case the layer allows any method and any header.

### Content Security Policy (CSP)

Tauri enforces the CSP declared in `frontend/src-tauri/tauri.conf.json`:

```
default-src 'self'; img-src 'self' http: https: data: blob:; media-src 'self' http: https: data: blob:; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self' http: https: ws: wss;
```

It does not pin a single API origin: images, media and connections may use any `http:`/`https:` origin (`ws:`/`wss:` for live updates), so a LAN address or a configured server URL works without changing the policy. Scripts remain restricted to `'self'`, and inline styles are allowed (`'unsafe-inline'`).

## Data Storage

### Local Database
- **SQLite** — Stored in `backend_rust/prism.db`
- **WAL Mode** — Write-ahead logging for performance
- **No Remote Sync** — Database never leaves your machine

### Media Files
- **Original Files** — Stored in `uploads/` directory
- **Thumbnails** — Generated and stored in `thumbnails/`
- **Zero Cloud Architecture** — Core media processing, computer vision inference, indexing, and storage require zero cloud services and run completely offline. Optional software updates, model weight packages, and plugin downloads contact external registries only upon explicit user request.

### Local Network Sharing & QR Scope
- **LAN-Only Reachability** — Ephemeral share URLs and Canvas QR codes encode private LAN IPv4 addresses (e.g. `192.168.x.x`). A QR code does not make a private IP internet-accessible; recipients must be connected to the same local Wi-Fi or Ethernet subnet.
- **Discovery vs. Trust** — UDP beacon discovery (port `8272`) broadcasts presence metadata across the LAN to announce reachable instances; it does not grant automatic access. Pairing establishes authenticated peer identities, and file pushes require explicit user initiation.

### Configuration
- **Settings** — Stored in SQLite database
- **Environment Variables** — For sensitive configuration
- **No Cloud Config** — Configuration is local only

## Privacy Features

### Telemetry (Local, On by Default, Opt-Out)
- **Opt-Out, Not Opt-In** — Telemetry is enabled by default (`TELEM_ENABLED` starts `true`) and samples 1 in 10 requests; it can be turned off at runtime in the telemetry settings (`telemetry_enabled`)
- **What Is Recorded** — For every error (4xx/5xx) and every sampled request: method, path, status and duration, optionally with a response summary
- **Local Only** — Events go to the local `telemetry_events` table and are pruned after 7 days; nothing is sent off the machine
- **No User Identification** — No account, device, or fingerprint is attached to an event
- **Transparent** — All telemetry code is open source

### Data Export
- **Full Export** — Export all your data at any time
- **No Lock-in** — Your data is always accessible
- **Standard Formats** — Export in common formats (JPEG, MP4, JSON)

### Secure Deletion
- **Trash Purge** — Permanent deletion of trashed files
- **Locked Folder** — Secure wipe of encrypted files
- **Database Cleanup** — Remove metadata permanently

## Threat Model

<p align="center">
  <img src="diagrams/security-threat-model.svg" alt="Prism Threat Model and Protective Boundaries" width="100%" />
</p>

### Accepted risks

These are the tradeoffs the sign-in design makes on purpose. They are written down rather than
left for someone to discover:

- **Loopback is trusted completely.** Any process that can connect to `127.0.0.1:8269` is
  answered as the server itself: it can read the whole library and reset the administrator
  password through `/auth/recover-admin`. That is the local-first contract — your machine is
  yours — but on a shared or hosted machine it is too much. Turn **Trust this machine** off in
  *Utilities → Security* (`auth_trust_loopback`) and the server asks for a sign-in like any
  other device.
- **First-run claims need the generated setup code from a remote client.** See *First account*
  above. A local client still claims without one, and a losing claimer gets `409`, but anyone
  who can read the server log or `setup-code.txt` can claim while the library is unclaimed —
  claim it promptly after `docker compose up`.
- **Media credentials appear in URLs.** GET/HEAD only, session-linked, revoked within about a
  minute of the session dying, path-only logging in Prism itself. Proxy access logs and browser
  history are outside our control — configure the proxy to log `$uri`.
- **Session tokens live in `localStorage`.** Readable by any XSS that lands in the SPA; CSP is
  the mitigation, and no cookie jar exists to hide them in because the Tauri origin makes the
  API cross-site.
- **Anonymous share links carry no credential.** `/shares/{token}` stays public on purpose — a
  recipient must be able to open a QR code without an account — so a share URL is a bearer
  capability. Expiry, download caps, and EXIF/GPS stripping are the controls.
- **Telemetry beacons are uncredentialed.** `navigator.sendBeacon` cannot set headers, so the
  fire-and-forget events it drops do not carry a session. They are local-only, and telemetry is on by default with an opt-out.

## Best Practices

### For Users
1. **Use Strong Passwords** — For sign-in, the Locked Folder, and API keys
2. **Claim the admin account from the server itself** — before other devices can reach the port; remote claimers need the generated setup code
3. **Review signed-in devices** — *Utilities → Security* lists every session with its IP; revoke
   the ones you do not recognise, or sign out everywhere
4. **Turn off loopback trust on a shared machine** — see *Accepted risks*
5. **Encrypt Backups** — When backing up your library
6. **Keep Software Updated** — For security patches
7. **Review Permissions** — Check what Prism can access
8. **Turn Telemetry Off If You Don't Want It** — It is on by default; the switch is in the telemetry settings

### For Developers
1. **Never Commit Secrets** — Use environment variables
2. **Validate Input** — Sanitize all user input
3. **Use Parameterized Queries** — Prevent SQL injection
4. **Rate Limit Endpoints** — Prevent abuse
5. **Log Security Events** — Track authentication attempts

## Compliance

### GDPR
- **No Personal Data Collection** — We don't collect any data
- **Right to Export** — Full data export capability
- **Right to Delete** — Permanent deletion of all data
- **No Third-party Sharing** — No data is shared

### CCPA
- **No Data Selling** — We never sell your data
- **No Tracking** — No user tracking or profiling
- **Full Control** — Export or delete anytime

## Security Auditing

### Open Source
- **Full Transparency** — All code is public
- **Community Review** — Anyone can audit the code
- **No Backdoors** — No hidden functionality

### Dependencies
- **Minimal Dependencies** — Fewer dependencies = smaller attack surface
- **Regular Updates** — Keep dependencies current
- **Known Vulnerabilities** — Monitor for CVEs

## Reporting Security Issues

If you discover a security vulnerability:

1. **Do Not** open a public issue
2. **Email** security@prism.app (or maintainer email)
3. **Include** detailed reproduction steps
4. **Allow** reasonable time for response

We will:
- Acknowledge receipt within 48 hours
- Provide an initial assessment within 1 week
- Release a fix within 30 days (for critical issues)
- Credit researchers (with permission)

## WAN Relay Security

The relay (`relay/`) is **off by default** and requires two independent secrets:

- `PRISM_RELAY_TOKEN` is shared with the relay and gates tunnel registration and client HTTP access.
- `PRISM_RELAY_SECRET` is shared only between your home server and your remote clients; it is never sent to the relay. The relay sees only `hex(SHA256("prism-relay-auth-v1:" || secret))` and uses it to reject clients that are not paired with the device. All frames are AES-256-GCM encrypted with `SHA256("prism-relay-e2e-v1:" || secret)`, with the device id, request id and frame sequence bound as AAD, and responses are streamed in chunks rather than buffered in memory.

Relayed requests arrive on `127.0.0.1` but **never inherit loopback machine-owner trust**: `relay_client` injects `x-prism-relay-bridge: 1` after decryption, and the auth gate refuses loopback principal rights on those requests, so a valid session or API key is still required. Use `wss://` in production so the relay sees only ciphertext and opaque routing metadata. A compromised relay can still replay captured requests or deny service; it cannot forge a new request or read a response.

## Security Checklist

- [x] Local-first architecture
- [x] No cloud dependencies
- [x] Encrypted Locked Folder
- [x] API key authentication
- [x] Sign-in required for every non-loopback client
- [x] End-to-end encrypted, client-authenticated WAN relay with no loopback-trust bypass
- [x] Revocable server-side sessions (30 d sliding, 90 d cap)
- [x] Rate limiting
- [x] Strict CSP
- [x] Telemetry stored locally only (on by default, opt-out)
- [x] Data export capability
- [x] Secure deletion
- [x] Open source
