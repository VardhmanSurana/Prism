# Prism — ICM context (safe overlay)

**What:** privacy-first local-first photo/video library; app repo. **ICM restructure = safe non-destructive overlay; no app source moved; no facts restated; no secrets.** Source wins; current worktree (dirty `M/D/??`, 34 files) at `99b1914`, not a clean tree. 

**Entry:** root `AGENTS.md` + this `CONTEXT.md` + `README`; `map/AGENTS.md`. **Route by task:** app→`frontend/`/`backend_rust/`, CLI→`cli/`, Docker→`prism-server/`, design→`DESIGN`,`PRODUCT`,`docs`, changes→`map/effects/CONTEXT.md`, orientation→`map/`. 

**Hidden form:** not pipeline; **app + CLI + Docker + docs + `map/` ICM**; extract not replace. **Repeating unit** app repo; **entry/exit** `AGENTS`→frontend/backend→`/api/v1`,`cli`,`prism-server`→artifacts. 

## Where things live

| Area | Holds |
|---|---|
| `AGENTS.md` | **Catalog**; no content dup; `CONTEXT.md`; `map/AGENTS.md` |
| `CONTEXT.md` | **Contract**; this ICM context |
| `map/` | **Factory + System map**; `AGENTS`,`CONTEXT`,`effects`,`_meta`,`_templates`,`_tools`,`objects`,`processes` |
| `_shared/` | **Factory** links only; no secrets; see `_shared/README.md` |
| `_templates/` | one-line pointer `map/_templates`; no copied second home |
| `_tools/` | one-line pointer `map/_tools`; `links.py`,`index.py`,`viz`? only `index`,`links` |
| `setup/questionnaire.md` | per-user **Contract**; no secrets |
| `frontend/`,`backend_rust/`,`cli/`,`prism-server/` | **Factory unchanged**; source packages |
| `docs/`,`DESIGN`,`PRODUCT`,`CONTRIBUTING`,`README` | **Catalog/Contract unchanged** |
| `.agents/skills/`,`.github/`,`scripts/`,`prism-server`,`run*.sh`,`stop-web.sh`,`package*`,`Cargo*`,`tsconfig`,`vite`,`tauri`,`docker` | unchanged |
| `*.db*`,`*.key`,`models`,`uploads`,`thumbnails`,`luts`,`target`,`dist`,`gen`,`.agent`,`backend.pid`,`*.log` | **Product/local generated; not source; no commit** |

## Invariants kept

One folder one job; small `AGENTS.md`; numbering not forced on app; every contract inputs/process/output/check; **factory vs product**; **every step check**; load only what needed; plain Markdown+links; **status on disk**; **generated indexes `index.py`,`graph`,never hand-edit**; **no second copy**. 

**No ICM restructure of `frontend`/`backend_rust` app source; no `_archive`, no delete; no secret; no `CURRENT_SCHEMA_VERSION` change; no migration files; no source move.**

## Tools

`python -I map/_tools/links.py`; `python -I map/_tools/index.py map/objects/<cluster>`; `python -I map/_tools/links.py --graph map/_meta/graph.json`. `pnpm test`,`pnpm tsc`,`cargo test` **not run by this overlay**; verify separately. **`CONTEXT.md` + `AGENTS` < ~8k tokens.**

## Outside unknown

`map/effects/CONTEXT.md` **outside→owner**; `unknown≠nothing`; no `git mv`,no commit,no push; **backup `/tmp/opencode/prism-pre-icm-backup`.** **Stop.**
