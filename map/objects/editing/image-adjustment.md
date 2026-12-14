---
type: object
cluster: editing
universe: live
status: verified
entity: `Photo.adjustments_json`; `frontend/components/Editor`; non-destructive image editor
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/models.rs, backend_rust/src/models.rs:14, frontend/components/Editor, frontend/store/editStore.ts, frontend/store/editDraftStore.ts, frontend/components/Editor/ImageEditor, README.md]
---

# Image Adjustment

Product image editor; no `Adjustment` struct backend; `Photo.adjustments_json`,`frontend/components/Editor`,`editStore`. **non-destructive**. **`adjustments_json` omitted `PHOTO_LIST_COLUMNS`, detail route.** not `NLE`,`LUT` separate. 

## Why this shape

19 tools light/color/tone/presets/selective/portrait/healing/effects/transform; `adjustments_json`; `editing`. `editStore`,`editDraftStore`,`draftStore`. `history`. Export. `frontend`. Not claim full tool list not needed; README. 

## Shape

- `Photo.adjustments_json`,`PHOTO_LIST_COLUMNS` omits,`frontend Editor`,`editStore`,`editDraftStore`,`LUT`,`history`,`masks`,`AiSegmentation`,`LaMa`,`inpaint`. `render/export`. 

## Connected to

- **owns:** nothing backend separate.
- **owned-by:** `Photo`,`frontend`.
- **joins:** `Photo`,`lut`,`inpaint`,`history`,`export`,`nle` separate,`frontend`,`onnx`.
- **looks-like-but-is-not:** `cull`,`XMP`,`NLE`,`video_project`,`original file` non-destructive.

## If you change this

- **Hits:** `Photo`,`photos`,`adjustments_json`,`frontend`,`editStore`,`export`,`PHOTO_LIST_COLUMNS`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `video_projects`,`photos_fts`,`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `Photo`,`adjustments_json`,`routes` AI editing |
| `frontend` | `components/Editor`,`editStore`,`ImageEditor` |

## See

- Source: `backend_rust/src/models.rs`, `frontend/components/Editor/`, `frontend/store/editStore.ts`.
