# Prism system map

A walkable graph of **Prism** (local-first photo/video library; `backend_rust` Axum+SQLite :8269 `/api/v1`; `frontend` React18+TS+Vite+Tauri v2; `cli`; `prism-server` Docker). Subject tree is source of truth; this map cites it, never restates it. Not a second spec. **Slices 1-5 + safe ICM overlay; `effects`; `_meta/graph.json`; `links.py`; dirty worktree; verified reads current source,not clean commit; no source moved.**

## Where things live

| Folder | What it holds |
|---|---|
| `objects/<cluster>/` | one object card per noun; `status: stub\|verified\|stale`; per-cluster generated `_index.md` |
| `processes/` | verb cards (`consumes`/`produces` links to objects); slice 3; not created empty |
| `effects/CONTEXT.md` | change-impact index; slice 4; not created empty |
| `_meta/schema.md` | closed node types + universes + citation rules |
| `_templates/` | `object.md`, `process.md`; new card = copy |
| `_tools/` | `index.py`, `links.py` (stdlib Python 3) |

Clusters: `media` `library` `organization` `people` `search` `auth` `vault` `sharing` `ai` `jobs` `editing` `settings`.

## Route by what you want

| If | Go to | Then |
|---|---|---|
| "what is X / what does X mean" | matching `objects/<cluster>/<noun>.md`, else cluster `_index.md` | open cited source |
| "what moves / what happens when…" | `processes/<verb>.md` | follow `consumes`/`produces` |
| "what would a change hit" | `effects/CONTEXT.md` then linked cards | open listed cards |
| "name collides / live vs leftover vs ghost" | `CONTEXT.md` + `_meta/schema.md` | — |
| name collision `prism`(pkg)vs product `Photo` `Event` `Person` `background_jobs` final (v1 dropped; `_v2` transient renamed) `User`vs`UserRecord` `process` | `CONTEXT.md` | `_meta/schema.md` |

## Tools

`python -I _tools/links.py` · `python -I _tools/index.py objects/<cluster>` (writes `_index.md`; rebuild after batch, never hand-edit) · `python -I _tools/links.py --graph`.

## Universes

`live` implement against · `leftover` old path, touch only if in scope · `ghost` named/filed not wired, **do not implement against**. See `_meta/schema.md`. `status: verified` only with `checked:` date + `cites:` + branch/commit. `stub` ≠ verified.

## One rule

One home per fact; a link beats a copy. Subject's entry `AGENTS.md` links here; this map links to source, never duplicates it. What points INTO the tree from outside it is not visible here — recorded on cards when known, else ask owner. **Do not slurp `objects/`.**
