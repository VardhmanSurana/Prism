# Questionnaire — safe ICM overlay

No secrets. **No app source moved.** Source dirty current worktree; backup `/tmp/opencode/prism-pre-icm-backup`. 

1. **Repeating unit?** Prism app repo. 
2. **One run start→stop/check?** `AGENTS.md`→`CONTEXT.md`→`map/`→source→`python -I map/_tools/links.py`; app checks `pnpm test`,`cargo test` separate. 
3. **Stable vs per-run?** Factory source/config vs `map/_index`,`_meta/graph`,runtime `uploads`,`thumbnails`,`models`,`target`,`dist`,`*.db*`,`*.key`,`logs`. 
4. **Done artifact?** safe overlay `CONTEXT`,`_shared`,`_templates`,`_tools`,`setup`,`map`; no app change. 
5. **Who touches?** frontend,backend,cli,Docker,docs,skills; outside **ask owner**. 
6. **Secrets?** no; `.env`,`*.key`,`.prism-vault.key`,`DATABASE_URL`,`API_KEY`,`PRISM_API_KEY`,`TAURI_SIGNING_PRIVATE_KEY` not written. 
7. **Unknowns?** dirty `M/D/??`; per-file classification not exhaustive; outside consumers unknown; **no full restructure**.
