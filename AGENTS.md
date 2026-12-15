# Prism

Privacy-first local-first photo/video library. No shared JS workspace; **pnpm** (not npm/bun). `frontend/` React 18 + TS + Vite SPA with Tauri v2 shell in `frontend/src-tauri` (own lockfile); `backend_rust/` Axum + sqlx SQLite Rust `prism-backend-rust` (own Cargo workspace); `cli/` separate `prism-cli` crate, REST client; `prism-server/` Docker deploy only; root pnpm pkg only for `framer-motion`. See `docs/ARCHITECTURE.md`, `docs/SETUP.md`, `CONTRIBUTING.md`.

## Commands (root has wrappers; `cd` in for focused work)

- `pnpm dev` / `./run-web.sh`: backend `cargo run` **8269** + Vite **3005**, kills anything on those ports; `pnpm stop`. `./run-desktop.sh`: Tauri. `pnpm server`: prism-server docker compose.
- Root `pnpm test` = `frontend:typecheck` + `cargo test`, **not** frontend vitest.
- Frontend (`cd frontend`): `pnpm tsc` (`tsc --noEmit`), `pnpm lint`, `pnpm test` (`vitest run --environment jsdom`, setup `test/setupEnv.ts`; `@`→`frontend/`, `@plugins`→`frontend/components/plugins`), `pnpm build`. Single test: `pnpm exec vitest run <path>`. Package name is `prism`.
- Backend (`cd backend_rust`): `cargo test`, `cargo clippy`, `cargo fmt`, `cargo run`. Single test: `cargo test <name>`. Linux links with `mold` (`backend_rust/.cargo/config.toml`). `PORT=8269`, `DATABASE_URL`, `UPLOAD_DIR`, `THUMBNAILS_DIR`, `RUST_LOG`, `GPU_MODE`.
- `pnpm cli` / `pnpm cli:build`: separate `cli/` crate, `prism` bin; env `PRISM_API_URL`, `PRISM_API_KEY`, `PRISM_AUTH_TOKEN`.

## Things easy to miss

- **Frontend source is at `frontend/` root, not `frontend/src`.** Entry `index.tsx`, `App.tsx`. No codegen step; generated output `frontend/dist`, `frontend/src-tauri/{target,gen}`, `backend_rust/target`, `.agent/`, `*.log`, `backend.pid` — don't edit. `frontend/` has `pnpm-lock.yaml`; install in `frontend/` separately.
- Backend REST `/api/v1`; frontend API base `http://127.0.0.1:8269` (`getApiBase`, `VITE_API_BASE`, `localStorage prism_server_url`); raw fetch goes through `frontend/services/apiFetch.ts` which attaches session/media token only to own server. `run-web.sh`/`run-desktop.sh` export `PORT`, log `backend_rust/backend.log`, pid `backend_rust/backend.pid`, need `lsof`/`ss` + `curl`.
- SQLite WAL `prism.db`; **schema created in `backend_rust/src/db.rs` `create_tables`, bump `CURRENT_SCHEMA_VERSION`, no migration files**; tests use `sqlite::memory:`. `*.db`, `*-wal`, `*-shm`, `*.key` (`.prism-vault.key`), `backend_rust/models/*`, `models/`, `uploads/`, `thumbnails/`, `backend_rust/luts/*` gitignored — local state, never commit.
- Local AI in-process ONNX (`ort`); AI features flagged off by default; **models not in repo**, download to `backend_rust/models/`; `GPU_MODE`.
- Frontend `@tauri-apps` Tauri v2; Tauri `pnpm tauri` loads `~/.tauri/prism.key`; releases tag `v*` + `scripts/setup-updates.sh`, `.github/workflows/release.yml`.
- Conventional commits + scopes; no clippy warnings + `cargo fmt`; prettier/eslint frontend. `DESIGN.md` = design tokens, `PRODUCT.md` product notes.
- **ICM system map** at `map/` (`map/AGENTS.md`): walkable graph of Prism nouns/verbs + change-impact; cites source, never moves/source-of-truth. Not to be confused with `.agents/skills/icm-architect`.
- **Safe ICM overlay**: root `CONTEXT.md`,`_shared/`,`_templates/`,`_tools/`,`setup/`; **no app source moved; no secrets**.
