# Release Checklist

How to cut a Prism desktop release. The pipeline lives in
`.github/workflows/release.yml`; it publishes signed desktop installers (with the Tauri updater
manifest) and the Android APK.

## 1. Prepare the version

```bash
# From the repository root, on a clean main branch
git switch main && git pull
node scripts/bump-version.mjs 0.2.0     # updates package.json, frontend, tauri.conf, Cargo.toml + Cargo.lock
```

Confirm the bump touched every manifest:

```bash
git diff --stat
```

The mobile Expo app lives in the separate `prism-mobile` repository and is not part of this
release. Bump its `package.json` version in its own repo when it is tagged.

## 2. Update docs

- [ ] Add a `## [0.2.0] - YYYY-MM-DD` section to `CHANGELOG.md`.
- [ ] `node scripts/check-docs.mjs` passes (schema docs in sync).
- [ ] README download/quick-start text still matches the shipped behaviour.

## 3. Verify locally (same checks as CI/preflight)

```bash
node scripts/check-docs.mjs
(cd backend_rust && cargo test --locked)
(cd frontend && pnpm install --frozen-lockfile && pnpm run tsc && pnpm test)
```

Or let the `preflight` job in `release.yml` do it — it must be green before any build job runs.

## 4. Secrets and repository settings

The workflow needs these repository secrets:

| Secret | Purpose |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | Signs updater artifacts; its public key must match `plugins.updater.pubkey` in `frontend/src-tauri/tauri.conf.json`. |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Password for the signing key (empty if none). |

Also confirm:

- [ ] GitHub Actions is enabled for `VardhmanSurana/Prism`.
- [ ] The updater endpoint in `tauri.conf.json`
      (`https://github.com/VardhmanSurana/Prism/releases/latest/download/latest.json`) matches the
      repository that receives the tag.
- [ ] `workflow_dispatch` can run the workflow manually for a dry run.

## 5. Dry run (recommended for the first release or pipeline changes)

Push a pre-release tag, or run the workflow manually from Actions:

```bash
git tag -a v0.2.0-rc.1 -m "Prism v0.2.0-rc.1"
git push origin v0.2.0-rc.1
```

Watch `preflight` → `build-desktop` (Linux/macOS/Windows) → `build-android`. Fix any pipeline
failure before tagging the final version. Delete the RC tag/release afterwards if desired.

Known failure points to expect on a first run:

- macOS signing/notarization secrets and the minisign updater key.
- Android NDK/Gradle setup: the job installs NDK `27.0.12077973`, runs
  `pnpm exec tauri android init --ci`, then builds the APK. Android builds skip the desktop
  sidecar (mobile shells talk to a server).
- `ort`/CUDA link errors in the backend build on a runner without CUDA (see the CI watch-outs).

## 6. Tag the final release

```bash
git tag -a v0.2.0 -m "Prism v0.2.0"
git push origin v0.2.0
```

The tag push triggers `release.yml`. It creates a published GitHub Release containing:

- [ ] Linux `.deb`, `.rpm`, `.AppImage`
- [ ] macOS `.dmg` (aarch64 and x86_64)
- [ ] Windows `.msi`/`.exe`
- [ ] `latest.json` and its `.sig` updater signatures
- [ ] `prism-<version>-android.apk` and `android-latest.json`

## 7. Post-release verification

- [ ] Download each desktop installer on a clean machine/VM and launch it.
- [ ] Install the previous release, let the updater pick up `latest.json`, and confirm it
      upgrades to the new version.
- [ ] Start the Linux sidecar smoke test locally or confirm the CI smoke step passed
      (`/health` answered).
- [ ] Install the APK on a device and confirm it reaches a Prism server.
- [ ] Check the Docker image still builds (`cd prism-server && docker compose build`) and the
      setup-code flow works on a fresh volume.
- [ ] Close the milestone / announce the release.
