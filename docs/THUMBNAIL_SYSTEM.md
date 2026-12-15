# Prism Thumbnail & Preview System

This document provides a comprehensive, self-contained reference for the thumbnail and preview architecture in Prism. Any developer, AI agent, or operator reading this document will understand how media thumbnails and video hover previews are generated, cached, encrypted, served, invalidated, and displayed across the stack without needing to inspect the underlying source code.

---

## 1. Architecture Overview

Prism follows a **privacy-first, local-only, non-destructive** architecture. 
- Original user files (`photos.path`) are **never modified, resized, or overwritten**.
- All thumbnails, hover clips, transcode buffers, and AI segmentation masks are derived assets stored inside a dedicated thumbnails directory (defaults to `<app_root>/thumbnails` or configured via `THUMBNAILS_DIR`).
- Thumbnail generation operates on a **hybrid model**:
  1. **Pre-generation at Ingestion**: Asynchronously triggered upon file upload or batch folder import (`tokio::task::spawn_blocking`).
  2. **On-Demand Generation with Fast-Path Serving**: When requested via API, if a thumbnail already exists on disk, it is served in microseconds via direct filesystem streaming with HTTP `ETag` and `304 Not Modified` conditional validation. If absent, it is generated and written atomically.
  3. **Encrypted Vault Storage**: Media marked as private/locked (`is_locked = 1`) generates encrypted thumbnails (`.thumb_enc`) using AES-256-GCM. Plaintext thumbnails are never written to disk.

```
┌────────────────────────────────────────────────────────────────────────┐
│                        Frontend (React / Vite)                         │
│  - PhotoGrid / PhotoItem (LazyImage with IntersectionObserver)         │
│  - Video hover preview (short looping WebP)                            │
│  - Explore / Lightbox / Filmstrip (Dynamic resolution: 400, 600, 800)  │
└───────────────────────────────────┬────────────────────────────────────┘
                                    │ HTTP GET /api/v1/photos/:id/thumbnail[?size=N]
                                    │ HTTP GET /api/v1/photos/:id/animated
┌───────────────────────────────────▼────────────────────────────────────┐
│                       Backend Router & Handlers                        │
│             backend_rust/src/routes/photos/listing.rs                  │
└─────────────────┬──────────────────┬─────────────────┬─────────────────┘
                  │                  │                 │
         [Standard Image]     [Video File]      [Vault Encrypted]
                  │                  │                 │
                  ▼                  ▼                 ▼
          thumbnail.rs         video_thumb.rs    vault_crypto.rs
       (image-rs + HEIC)       (ffmpeg frame)   (AES-256-GCM in RAM)
                  │                  │                 │
                  └──────────────────┼─────────────────┘
                                     ▼
                      Thumbnails Storage Directory
                     (thumbnails/{id}_thumb*.jpg)
```

---

## 2. Storage Organization & Naming Conventions

All derived thumbnail artifacts reside within `thumbnails_dir`:

| Artifact File Pattern | Format & Encoding | Purpose & Lifecycle |
| :--- | :--- | :--- |
| `{id}_thumb.{ext}` | JPEG (Quality: 60/85/95, 400px default) or WebP (`ext` = `jpg`/`webp`) | Canonical gallery grid thumbnail. |
| `{id}_thumb_{size}.{ext}` | JPEG or WebP (e.g. `256`, `512`, `640`, `800`) | Sized variants for high-DPI cards, lightbox, explore hero. |
| `{id}_thumb.{ext}.thumb_enc` | AES-256-GCM Encrypted JPEG/WebP | Vault thumbnail. Ciphertext at rest; decrypted to RAM on serve. |
| `{id}_thumb_{size}.{ext}.thumb_enc` | AES-256-GCM Encrypted JPEG/WebP | Sized vault thumbnail variant. |
| `{id}_anim.webp` | Animated WebP (8 fps, 400px, ~2.5s) | Looping video micro-preview displayed on cursor hover. |
| `.heic-cache/` | Cached intermediate JPEGs | Shared decode cache for expensive HEIC/AVIF files. |
| `masks/mask_{id}_*.png` | Grayscale PNG masks | AI segmentation masks for background removal / inpainting. |
| `.{id}_{tag}_{pid}_{seq}_{nanos}.{ext}` | Temporary files (atomic write) | Concurrency-safe scratch files renamed upon completion. |

`{ext}` is `jpg` for the default JPEG format and `webp` when the `thumb_format` setting is `webp` (see §3); the serve path returns `image/webp` for WebP thumbnails.

---

## 3. Quality Presets & Dimension Resolution

Prism defines three global presets configured via `app_config` (the `thumb_quality` key, default `balanced`) or chosen during the Onboarding Wizard:

| Quality Preset | Default Max Dimension | JPEG Quality | Est. File Size | Use Case |
| :--- | :--- | :--- | :--- | :--- |
| **`fast`** | 256px | 60% | ~8 KB | Low-spec hardware, minimal disk space. |
| **`balanced`** *(Default)* | 400px | 85% | ~15 KB | Standard desktop grid view with crisp sharpness. |
| **`quality`** | 800px | 95% | ~40 KB | High-DPI / 4K displays, photography-focused workflows. |

### Dimension vs. Quality Decoupling
When an API request provides an explicit `?size=N` query parameter (e.g. `?size=800`):
- The requested dimension (`max_dim = 800`) is **strictly preserved**.
- The active preset dictates the JPEG compression factor (e.g. `balanced` = 85%).
- When `?size=` is omitted, `max_dim` defaults to the preset's standard dimension (256px for `fast`, 400px for `balanced`, 800px for `quality`).

---

## 4. Generation Pipelines

### A. Still Images (`services/thumbnail.rs`)
1. **Sniffing and Format Handling**:
   - Reads source image using `image_decode::decode_file`.
   - Native decoding for standard formats (JPEG, PNG, WebP, BMP, TIFF) via `image-rs`.
   - External transcoder fallback for HEIC/HEIF/AVIF (`heif-convert`, `magick`, `convert`, `ffmpeg`, or macOS `sips`), cached in `<thumbnails_dir>/.heic-cache`.
2. **Aspect Ratio Preservation**:
   - Scales the image down using `img.thumbnail(effective_max_dim, effective_max_dim)`.
   - Uses an integer sampling algorithm where each source pixel maps to exactly one target pixel (fast, alias-free).
3. **Atomic Buffered Output**:
   - Writes directly to a buffered file stream (`std::io::BufWriter`) in a hidden temporary file.
   - Atomically moves the temporary file to `{id}_thumb[_<dim>].jpg` via `fs::rename`, preventing partial reads.

### B. Videos: High-Performance Single-Pass Extraction (`services/video_thumb.rs`)
1. **Duration Optimization**:
   - Inspects `photo.duration` directly from the SQLite database.
   - If missing, falls back to `ffprobe` duration extraction.
2. **Timestamp Selection**:
   - Picks a representative frame past any introductory fade-in:
     $$\text{timestamp} = \text{clamp}(0.1 \times \text{duration},\, 0.5,\, 5.0)$$
3. **Single-Pass Hardware/SIMD Extraction**:
   - Executes a single, fast `ffmpeg` invocation:
     ```bash
     ffmpeg -nostdin -y -ss <timestamp> -i <source_path> \
       -frames:v 1 \
       -vf "scale=min(<dim>\,iw):-2:flags=fast_bilinear" \
       -q:v <ffmpeg_q> \
       -f image2 <temp_output.jpg>
     ```
   - Seeking is placed *before* `-i` for fast keyframe positioning.
   - Rescaling (`scale=...:-2`) ensures height is divisible by 2 and maintains aspect ratio.
   - Bypasses raw uncompressed PNG writes, Rust CPU image decoding, and Rust memory allocations. Drops video frame thumbnail generation from ~2–3s to ~50–80ms.
   - Falls back to `image`-crate software resizing if the single-pass filter fails.

### C. Video Animated Hover Previews (`services/video_thumb.rs`)
- Builds a short looping animated WebP cached at `{id}_anim.webp`:
  - **Start & Duration**: Starts at $\min(0.1 \times \text{duration}, 1.0\text{s})$ with a maximum runtime of 2.5 seconds.
  - **Resolution**: Width capped at 400px (`scale=min(400\,iw):-2:flags=lanczos`).
  - **Framerate & Quality**: 8 fps, `libwebp_anim` quality 45, loop count 0 (infinite).
  - **Output Size**: Typically 100–200 KB.

### D. Encrypted Vault Thumbnails (`services/thumbnail.rs`, `services/vault_crypto.rs`)
1. **Zero Plaintext at Rest**: Locked photos (`is_locked = 1`) never store unencrypted files on disk.
2. **Generation**:
   - The original media is decrypted in RAM.
   - The thumbnail is rendered in memory.
   - The resulting JPEG bytes are encrypted using AES-256-GCM with the active vault key into `{id}_thumb[_<dim>].jpg.thumb_enc`.
3. **Fast-Path Serving**:
   - If `{id}_thumb.jpg.thumb_enc` exists on disk, the server decrypts only the ~15KB ciphertext into RAM and streams it directly.
   - It **does not** decrypt the original 50MB media file on subsequent thumbnail views.

### E. Video Editing NLE Timeline Filmstrips (`routes/nle.rs`)
- Endpoint: `POST /api/v1/nle/timeline/thumbnail-strip`
- Generates up to 50 interval frame thumbnails scaled to 160px width at equal time intervals for video editor timeline tracks.

---

## 5. API Endpoints & HTTP Contracts

### `GET /api/v1/photos/:id/thumbnail`
Retrieves the still thumbnail for a photo or video.

* **Parameters**:
  * `:id` — Photo database ID (`i64`) or UUID (`string`).
  * `size` *(optional query parameter)* — Max bounding dimension in pixels (clamped between 64 and 2048). Defaults to preset size (e.g. 400).
* **Caching & Headers**:
  * **Standard Photos**:
    * `Content-Type: image/jpeg` (or `image/webp` when `thumb_format` is `webp`)
    * `ETag: "thumb-{photo_id}-{max_dim}-{thumb_format}-{hash}"`
    * `Cache-Control: private, max-age=86400, stale-while-revalidate=604800`
    * Supports `If-None-Match` returning `304 Not Modified` with an empty body.
  * **Vault Photos**:
    * `Content-Type: image/jpeg` (or `image/webp` for WebP vault thumbnails)
    * `Cache-Control: no-store, no-cache, must-revalidate`
    * Returns `423 Locked` if the vault is currently locked.
* **Fast-Path Execution**:
  * If the thumbnail already exists on disk, the route streams the file directly and bypasses photo content resolution, database relational queries, and Tokio blocking threadpool dispatch.

### `GET /api/v1/photos/:id/animated`
Retrieves the animated WebP hover preview for a video.
* **Headers**: `Content-Type: image/webp`, `Cache-Control: private, max-age=86400`.
* Returns `404 Not Found` if requested for a still photo or locked media.

---

## 6. Frontend Integration & Display Mechanics

### A. URL Resolution Helper (`frontend/constants.ts`)
The `photoSrc` helper standardizes thumbnail URL resolution across all views:
```typescript
photoSrc(photo: { url?: string | null; uuid?: string; id?: string | number }, size?: number): string
```
- Automatically resolves to `/api/v1/photos/{id}/thumbnail`.
- Appends `?size={size}` when requesting custom preview dimensions (> 400px).

### B. Viewport Lazy Loading (`frontend/components/ui/LazyImage.tsx`)
- Wraps images in an `IntersectionObserver` with a **`rootMargin: '300px'`**.
- Thumbnails begin loading 300px before scrolling into the visible viewport, preventing blank cards.
- Provides automatic fallback: if thumbnail loading fails (`onError`), it attempts falling back to `local://{photo.path}`.

### C. Hover Video Previews (`frontend/components/PhotoGrid/PhotoItem.tsx`)
- On desktop, hovering over any video card triggers an overlay `<img>` pointing to `photo.animated_url` (`/api/v1/photos/:id/animated`).
- If animated preview generation or loading fails, the card sets `animFailed = true` and falls back seamlessly to the still thumbnail.

### D. Cache Busting (`?h=...`)
- Edits (filters, crop, AI depth/bokeh, face enhancement) invalidate on-disk thumbnails and update `photos.hash` to a new timestamp.
- Frontend components append `?h={photo.hash}` to force browser cache refreshes after edits.

---

## 7. Lifecycle, Invalidation & Purge

```mermaid
flowchart TD
    A["File Import / Upload"] --> B["tokio::task::spawn_blocking"]
    B --> C["Pre-generate 400px Thumbnail"]
    
    D["User Views Photo Grid"] --> E{"Thumbnail Exists on Disk?"}
    E -- Yes --> F["Stream Existing Thumbnail (or 304 Not Modified)"]
    E -- No --> G["On-Demand Generation & Cache to Disk"]
    
    H["AI Edits (Bokeh, Inpaint, Face Restore)"] --> I["invalidate_photo_thumbnails()"]
    I --> J["Delete {id}_thumb* from Disk"]
    J --> K["Update Photo Hash to Bust Client Cache"]
    
    L["Photo Purge / Library Delete"] --> M["purge_photo_app_data()"]
    M --> N["Remove All {id}_thumb* and mask_{id}_*"]
```

1. **AI Pipeline Invalidation (`invalidate_photo_thumbnails`)**:
   - Calling depth bokeh, face restore (GFPGAN), inpainting/erase, or image editor saves triggers `invalidate_photo_thumbnails(dir, photo_id)`.
   - Deletes all disk files matching `{photo_id}_thumb*`.
   - Updates `photos.hash = now()` to bust client caches.
2. **Vault Locking Transition**:
   - Moving a photo into the vault (`POST /api/v1/photos/:id/vault`) removes all cached plaintext thumbnails (`{photo_id}_thumb*.jpg`) from disk immediately.
3. **Full Cache Wiping (`POST /api/v1/settings/clear-cache`)**:
   - Clears and recreates `thumbnails_dir`. All thumbnails regenerate on-demand when next scrolled into view.
4. **App Data Purge (`purge_photo_app_data`)**:
   - Deleting a photo from Prism permanently deletes its records from SQLite, its derived thumbnails (`{id}_thumb*`), and its segmentation masks (`mask_{id}_*`). Original source media files on disk are **never touched**.
5. **System Metrics (`GET /api/v1/utilities/system-info`)**:
   - Reports `thumbnail_cache_size_bytes` calculated recursively.
   - Reports `thumbnail.processed` vs `thumbnail.total` indexing progress.

---

## 8. Complete File Reference Index

The following table lists every file in the codebase participating in the thumbnail system:

| File Path | Role & Primary Responsibility |
| :--- | :--- |
| [`backend_rust/src/services/thumbnail.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/services/thumbnail.rs) | Image thumbnail generation, quality preset mapping, atomic writes, vault encrypted thumbnails. |
| [`backend_rust/src/services/video_thumb.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/services/video_thumb.rs) | Single-pass ffmpeg video frame thumbnailing, looping WebP animated preview generation. |
| [`backend_rust/src/services/image_decode.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/services/image_decode.rs) | Format-aware decoding with HEIC/HEIF/AVIF transcode fallback and `.heic-cache` caching. |
| [`backend_rust/src/routes/photos/listing.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/routes/photos/listing.rs) | Handlers `get_photo_thumbnail` & `get_photo_animated`, ETag/304 caching, fast-path disk check. |
| [`backend_rust/src/routes/photos/upload.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/routes/photos/upload.rs) | Background pre-generation of thumbnails during single and batch uploads. |
| [`backend_rust/src/services/importer.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/services/importer.rs) | Background pre-generation of thumbnails during local folder scanning and library import. |
| [`backend_rust/src/routes/photos_ai.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/routes/photos_ai.rs) | `invalidate_photo_thumbnails` implementation, cache invalidation after AI adjustments, vault purge. |
| [`backend_rust/src/routes/photos/purge.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/routes/photos/purge.rs) | `purge_photo_app_data` implementation for cleaning up thumbnails and masks from disk. |
| [`backend_rust/src/routes/settings.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/routes/settings.rs) | `clear-cache` endpoint for wiping `thumbnails/` and setting thumbnail quality presets. |
| [`backend_rust/src/routes/utilities.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/routes/utilities.rs) | Computes thumbnail cache size in bytes and thumbnail generation progress percentage. |
| [`backend_rust/src/routes/nle.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/routes/nle.rs) | `thumbnail-strip` endpoint generating timeline interval thumbnails for video editing. |
| [`backend_rust/src/config.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/config.rs) | Configuration reader for `THUMBNAILS_DIR` and default thumbnail quality settings. |
| [`backend_rust/src/models.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/models.rs) | `Photo` struct definition, `is_video()`, `normalize_display_fields()`, `url`, and `animated_url`. |
| [`frontend/constants.ts`](file:///home/vardhmans/Projects/Prism/frontend/constants.ts) | `resolveUrl()` and `photoSrc()` helper functions for building thumbnail URLs with sizes. |
| [`frontend/components/ui/LazyImage.tsx`](file:///home/vardhmans/Projects/Prism/frontend/components/ui/LazyImage.tsx) | Viewport lazy-loading with 300px root margin, spinner, error states, and local fallback. |
| [`frontend/components/PhotoGrid/PhotoItem.tsx`](file:///home/vardhmans/Projects/Prism/frontend/components/PhotoGrid/PhotoItem.tsx) | Main grid item rendering `LazyImage` and triggering animated WebP hover previews on video cards. |
| [`frontend/components/onboarding/FirstRunWizardModal.tsx`](file:///home/vardhmans/Projects/Prism/frontend/components/onboarding/FirstRunWizardModal.tsx) | UI for selecting thumbnail quality presets (`fast`, `balanced`, `quality`) on initial setup. |
| [`frontend/components/utilities/UtilitiesView.tsx`](file:///home/vardhmans/Projects/Prism/frontend/components/utilities/UtilitiesView.tsx) | Displays thumbnail cache size to user and provides cache clear actions. |
