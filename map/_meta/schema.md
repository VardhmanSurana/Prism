# Schema — closed node types

Only these `type:` values. Cards = Markdown + YAML frontmatter. Links relative; must resolve; no wikilinks (not an Obsidian vault). First `#` heading names file + job. One home per fact; link beats copy. `grep -rm1 '^# ' map` lists tree.

## `object` (noun card) — `_templates/object.md`

```yaml
type: object
cluster: <one of map clusters>
universe: live | leftover | ghost
status: stub | verified | stale
entity: <path to owning file/table/type>   # unknown if unverified
checked: <YYYY-MM-DD>                       # required if status: verified
branch: <git branch or commit>              # required if status: verified
cites: [<path:line>, ...]                   # required if status: verified
```

Required body sections (order): one sentence (product + code name if differ) · **Why this shape** · **Shape** · **Connected to** (owns/owned-by/joins/looks-like-but-is-not) · **If you change this** (Hits / Does not hit, first-order only; "Does not hit" names obvious wrong noun) · **Surfaces** · **See** (source; ≤1 as-built page). Source wins over comment; note disagreement. `status: verified` needs `checked` + `branch` + `cites`. **Never paste an audit report into a card.**

## `process` (verb card) — `_templates/process.md`

```yaml
type: process
status: stub | verified | stale
consumes: [<object links>]
produces: [<object links>]
checked: <YYYY-MM-DD>
branch: <git branch or commit>
```

Required: one sentence (movement not nouns) · **Input → Movement → Output** · **Why this shape** · **Steps** (cite `path:line`) · **If you change this** (Hits / Does not hit) · **Surfaces** · **See**. Only movements that actually run / are followed. `consumes`/`produces` link object cards.

## Catalog

`AGENTS.md`, `CONTEXT.md`, generated `_index.md`, `_meta/schema.md`. Catalog routes + labels; **holds no content.** Other agents' names → one-line pointer, never second copy. (Slice 1.)

## `_index.md`

**Generated** by `python -I _tools/index.py objects/<cluster>`. `_meta/graph.json` generated `python -I _tools/links.py --graph _meta/graph.json`.; **it is JSONL, not one JSON document: one JSON object per line** (root, then each file and link); one line per card + status; never hand-edit; rebuild after batch. Known limitation: `links.py --graph` without a FILE argument raises `IndexError`, so always pass the output path. `python -I _tools/links.py` verifies links + contract inputs; after restructure shows inside-tree refs resolve; outside consumers = owner's list.

## Universes

`live` · `leftover` · `ghost`. Aspiration/stub-not-wired = `ghost` or `status: stub`; **do not implement against ghost.** `verified`≠`live`. 

## `check.md` (ICM-wide, not map-specific)

A check that isn't a person writes `check.md` beside output; first line `pass` or `fail: <why>`; fail stops. Map slices: stop after each; human/cold-walk reads before next. **Walk test** `references/system-map.md`.
