---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/media/photo.md, ../objects/search/photos-fts.md, ../objects/media/video.md, ../objects/media/motion-photo.md, ../objects/media/exif.md, ../objects/organization/album.md, ../objects/people/person.md]
produces: [../objects/media/photo.md]
---

# hydrate

Movement: load `Photo` projection + `normalize_display_fields`. **not `import`,not `edit`,not `serve` only,not `index`.** `PHOTO_LIST_COLUMNS`,`get_photo`,`apiFetch`. 

## Input → Movement → Output

**Input** `photos`,`PHOTO_LIST_COLUMNS`,`key`,`detail`,`thumbnail`,`animated`,`motion`,`ocr`,`adjustments`. **Movement** `routes/photos/listing`,`get_photo`,`get_photo_metadata`,`Photo::normalize_display_fields`,`key`,`url`,`date`,`is_video`,`frontend apiFetch`. **Output** `Photo` + `/thumbnail`,`/animated`,`/motion`,`date`,`PHOTO_LIST_COLUMNS` narrower vs detail `ocr_bboxes`,`adjustments_json`,`embedding*`. 

## Why this shape

Grid vs detail; `PHOTO_LIST_COLUMNS` omits heavy; `normalize_display_fields`; `url`; `motion_video_url`; `ocr_text`. not claim list pagination. 

## Steps

1. `PHOTO_LIST_COLUMNS`,`Photo`,`PHOTO_LIST`. `routes/photos/listing`. `get_photo`. `get_photo_metadata`. 
2. `normalize_display_fields` `key`,`is_video`,`url`,`animated`,`motion`,`date`. 
3. `PHOTO_LIST_COLUMNS` vs `embedding`,`embedding_blob`,`ocr_bboxes`,`adjustments_json`,`motion_video_path`. 
4. `frontend apiFetch`,`getApiBase`,`withMediaToken`. **not `import`.** Citations `models.rs`,`routes/photos`,`frontend`. 

## If you change this

- **Hits:** `PHOTO_LIST_COLUMNS`,`normalize_display_fields`,`routes/photos`,`apiFetch`,`thumbnail`,`animated`,`motion`,`frontend`. 
- **Does not hit:** `import`,`photos_fts` triggers unless content,`auth`,`vault`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `Photo`,`routes/photos`,`PHOTO_LIST_COLUMNS` |
| `frontend` | `apiFetch`,`Photo`,`PhotoGrid`,`getApiBase`,`withMediaToken` |

## See

- Objects `../objects/media/photo.md`. Source `backend_rust/src/models.rs`,`backend_rust/src/routes/photos/`,`frontend/services/apiFetch.ts`.
