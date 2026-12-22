# Is Prism ready for you?

An honest, single-page status of what works today and what does not. Updated as
issues are closed. If you are evaluating Prism for a real photo library, read
this before installing.

**Short answer:** Prism is usable as a **self-hosted, local-first photo library
in single-machine or trusted-LAN use**. It is **not** yet a polished,
cross-device product with an official mobile release. Expect rough edges,
manual setup, and a few features that exist in the API but not yet in a UI.

- **Installable today:** Docker (`prism-server`, see [SETUP.md](SETUP.md)) or a
  dev/local desktop build (`./run-web.sh`, `./run-desktop.sh`).
- **Releases:** `0.1.0` is prepared with CI preflight and a release workflow
  ([RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md)); the tag and first GitHub
  release still need to be pushed by the maintainer.
- **Mobile:** Expo app lives in the separate `prism-mobile` repository with a
  dev-build guide ([CONNECT.md](../../prism-mobile/docs/CONNECT.md)); no remote
  or published APK yet.

## Status table

| Goal | Status | Known gap |
|---|---|---|
| Run the server (Docker / local) | **Works** | Docker install docs include the first-boot setup-code commands; Docker image is built locally, not published to a registry. |
| Desktop UI (Tauri v2 / web) | **Works** | Release binaries require the `v0.1.0` tag push; auto-updater needs a published `latest.json`. |
| First-boot authentication | **Works** | `XXXX-XXXX` setup code is logged and written to `setup-code.txt` (`0600`); `PRISM_SETUP_TOKEN` overrides it. Remote claimers must present it. |
| Backup & restore of the SQLite DB | **Works** | `POST /api/v1/utilities/backup/{export,restore}` refuses restore while background jobs run; keep external copies of `uploads/`. |
| Offsite copy (S3 / WebDAV / Telegram) | **Works** | Parts are content-hash named; enable in Settings and test the destination first. |
| One-click restore from S3 / WebDAV | **Works** | Hash-verified, resumable, dedupes by `photos.content_sha256`; import into the current library (not a separate restore point). |
| Per-user libraries | **Partial** | Read/write routes scope by `photos.owner_id` in per-user mode; face clustering/merge, memory rescan and library-wide admin ops remain library-wide. Shared mode is the default. |
| Sharing links | **Works** | Server-side list/revoke and `created_by` scoping; mobile share UI in dev builds. |
| Stories (LLM) | **Partial** | Endpoints and desktop UI exist, wired to a local LLM; requires downloading the Agent model in Settings → Models, otherwise HTTP 503 with instructions. |
| Advanced runtime settings | **Partial** | Relay, worker concurrency, CORS origins, Whisper/embedding models and semantic distance are DB-backed; server/network fields apply on restart. |
| First-run onboarding | **Works** | Wizard recommends model downloads, shows LAN QR/URL for the phone, tracked via `shouldShowOnboarding`. |
| LAN discovery | **Works** | mDNS (`_prism._tcp.local.`) plus UDP beacon (8272) plus `/24` probe fallback; iOS shows a local-network permission prompt, Android holds a multicast lock while browsing. |
| Mobile pairing & server browsing | **Works (dev build)** | Bonjour/NSD native modules need a dev build; Expo Go falls back to `/24` probing. iOS/Android native code is untested on physical devices in this repo. |
| Mobile vault (`PRISMVA2`) | **Works** | Journaled resumable migration from the legacy vault format, data key + KEK, biometric unlock; verify with a real device before trusting it with production data. |
| Mobile offline album download | **Works** | Resumable Range downloads with storage check and cancellation; large albums still need real-device QA. |
| Mobile server trash | **Works** | List, restore, confirm-purge; 30-day auto-purge follows server policy. |
| Mobile video trim / re-encode | **Partial** | Native AVFoundation / Media3 modules implemented (`prism-video-trim`); Expo Go falls back to poster-frame save. Media3 1.4.1 approximates speed by shortening the kept range rather than a true speed effect. Needs on-device verification. |
| Two-way desktop-to-desktop media sync | **Works (API)** | `POST /api/v1/lan/peers/:peer_id/sync` pulls and pushes media with SHA-256 dedupe over `/api/v1/lan/*`; requires a shared `lan_sync_pin` and private/loopback peer IP. No dedicated UI button yet (EasyShare push is in ShareModal). |
| WAN relay tunnel | **Off by default** | Two-secret design: relay token + E2E secret never sent to the relay; AES-256-GCM frames, streamed responses, no loopback-trust bypass. No public relay host or remote client UI yet. |
| Mobile release path | **Prepared, not published** | `prism-mobile` has a git remote, CI and an EAS `release.yml`; requires `EXPO_TOKEN` and a real-device pass before attaching a signed APK to a tag. |

## Known limitations & sharp edges

1. **Single-node storage.** The library is SQLite + files on one machine. There
   is no multi-server replication; relay is a tunnel to your own server.
2. **Heavy optional AI models.** Semantic search, OCR, captions, stories and
   face recognition download models on demand and need significant RAM/disk.
   GPU acceleration depends on the host and is not guaranteed.
3. **Security perimeter.** Loopback trust is a convenience for the desktop
   owner; disable it before exposing the server beyond your own machine. Use
   TLS/relay or a trusted VPN over untrusted networks. Relayed requests are
   explicitly denied loopback rights, but a compromised relay can still replay
   captured frames or deny service.
4. **Mobile native modules are source-complete, device-unverified.** The Swift
   and Kotlin code for TLS pinning, UDP beacon, mDNS, video trim and Android
   Argon2id has not been compiled or exercised on physical devices in this
   environment. On iOS the vault KDF falls back to pure-JS Argon2id.
5. **Release signing.** Android/iOS signing credentials and EAS accounts are
   maintainer-managed; CI will not produce signed mobile builds until configured.

## 0.1.0 feature freeze & acceptance gates

Do not add new pillars until each of the four supported ways of using Prism
works end to end for a non-technical user:

1. **Desktop only** — install, first-boot setup code, import, edit, vault, auto-update.
2. **Browser only** — `prism-server` container from a published registry, sign-in, LAN QR.
3. **Server + desktop + phone** — pair over LAN, two-way metadata sync, media backup, vault.
4. **Fully connected** — two-way desktop-to-desktop media sync plus an optional
   self-hosted encrypted relay for off-LAN access.

Before tagging `v0.1.0`, run the device-verification pass on a real Android and
a real iOS device: pairing/mDNS, TLS pinning, background backup, vault create
and unlock (including the native Android Argon2id module), video trim, and
offline album download. Note any failure in this table rather than shipping it
as "Works".

## Where to go next

- [SETUP.md](SETUP.md) — install and first-boot setup
- [API.md](API.md) — REST endpoints
- [DATABASE.md](DATABASE.md) — schema and migrations (v10)
- [RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md) — cutting a release
- [../../prism-mobile/docs/CONNECT.md](../../prism-mobile/docs/CONNECT.md) — mobile feature checklist
