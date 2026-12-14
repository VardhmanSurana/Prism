---
type: object
cluster: editing
universe: live
status: verified
entity: backend_rust/luts; frontend LUT support; `routes` LUT
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/luts, backend_rust/src/routes/nle.rs, frontend/components/Editor, .gitignore, backend_rust/Cargo.toml]
---

# LUT

Product LUT; `.cube`,`backend_rust/luts`,`frontend`. `backend_rust/luts/*` **gitignored**. not `adjustments_json`,`preset`. 

## Why this shape

Lookup table color grading; `backend_rust/luts`,`frontend`,`NLE` per-clip color grading. `lut`. not claim format details. 

## Shape

- `backend_rust/luts`,`frontend`,`routes/nle`,`adjustments`,`LUT`,`backend_rust/luts/*`. `.cube`. 

## Connected to

- **owns:** LUT files.
- **owned-by:** `backend_rust`,`frontend`.
- **joins:** `image-adjustment`,`nle`,`color`,`export`.
- **looks-like-but-is-not:** `preset`,`adjustment`,`model`,`ONNX`,`Pack`.

## If you change this

- **Hits:** `luts`,`routes/nle`,`frontend`,`editing`,`export`. **not commit generated `backend_rust/luts/*`.** 
- **Does not hit:** `photos`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `luts`,`routes/nle` |
| `frontend` | LUT UI |

## See

- Source: `backend_rust/luts/`, `backend_rust/src/routes/nle.rs`, `.gitignore`.
