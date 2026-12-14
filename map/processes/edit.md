---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/media/photo.md, ../objects/editing/image-adjustment.md, ../objects/editing/lut.md, ../objects/editing/video-project.md, ../objects/editing/nle-timeline.md, ../objects/editing/keyframe.md, ../objects/media/cull.md, ../objects/ai/onnx-model.md]
produces: [../objects/editing/image-adjustment.md, ../objects/editing/video-project.md, ../objects/editing/nle-timeline.md, ../objects/editing/keyframe.md, ../objects/editing/export.md]
---

# edit

Movement: non-destructive edit → write `adjustments_json`/`project_json` → render/export separate. **Original not overwritten.** Image editor 19 tools + NLE. **not `import`,not `cull` only,not `XMP`.** 

## Input → Movement → Output

**Input** `Photo`,`adjustments_json`,`LUT`,`masks`,`history`,`Photo`,`video_projects`,`project_json`,`nle`,`keyframe`. **Movement** `frontend/components/Editor`,`ImageEditor`,`editStore`,`editDraftStore`,`history`,`masks`,`AiSegmentation`,`LaMa`,`inpaint`,`routes/nle`,`nleStore`,`LUT`,`cull`,`AI editing`. **Output** edited state `adjustments_json`/`project_json`,`editing/export`. 

## Why this shape

Non-destructive; separate `editing/export`. `adjustments_json` not `PHOTO_LIST_COLUMNS`. `video_projects`. not claim render engine internals. 

## Steps

1. image `Photo.adjustments_json`,`frontend Editor`,`editStore`,`history`,`LUT`,`masks`,`inpaint`. 
2. NLE `video_projects.project_json`,`routes/nle`,`nleStore`,`keyframe`,`multicam`,`proxies`. 
3. `routes/photos_ai`,`routes/nle`,`services/inpaint`,`sam`,`segmentation`,`enhance`,`denoise`. 
4. **`processes/render-export`.** Citations `models.rs`,`frontend`,`routes/nle`,`routes/photos_ai`. 

## If you change this

- **Hits:** `Photo`,`adjustments_json`,`video_projects`,`project_json`,`nleStore`,`Edit`,`routes/nle`,`routes/photos_ai`,`frontend`,`PHOTO_LIST_COLUMNS`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `original file`,`photos_fts`(unless source changes),`auth`,`vault`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `frontend` | `components/Editor`,`editStore`,`nleStore`,NLE |
| `backend_rust` | `routes/nle`,`routes/photos_ai`,`Photo`,`video_projects`,AI |

## See

- Objects `../objects/editing/`, `../objects/media/photo.md`. Source `backend_rust/src/models.rs`,`frontend/components/Editor/`,`backend_rust/src/routes/nle.rs`,`frontend/store/nleStore.ts`.
