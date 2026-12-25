# Video Editor (Linear)

Prism ships a linear video editor built for quick, everyday edits: trim and
reorder a single video spine, drop in text and stickers, add music, apply
transitions and color, and export an MP4. It is deliberately *not* a
multi-track NLE — there is no add-track, no layer stacking beyond the fixed
lanes below, and no keyframe animation. Heavier editing belongs in a dedicated
video suite; this editor covers the daily loop.

## Overview

The video editor opens from the photo lightbox when viewing a video file. The
layout is a linear-editor classic:

- **Top bar** — project name, undo/redo, save, compare mode, export.
- **Far-left icon rail** — tool panels (Assets, Text & Stickers, Looks,
  Transitions, Settings).
- **Center preview** — WebGL playback of the timeline at project resolution.
- **Right inspector** — properties for the selected clip (transform, speed,
  color, EQ, transitions).
- **Bottom timeline** — the fixed 3-lane timeline.

## Timeline

The timeline has exactly three lanes, top to bottom:

| Lane | Contents | Behavior |
|---|---|---|
| **Overlays** | Text elements and vector stickers | Free positioning over the video |
| **Spine** | The main video sequence (video, photos, freeze frames) | Magnetic and gapless: clips snap together, no gaps, no layering |
| **Audio** | Music, voiceover, detached audio | Free positioning along the timeline |

### Clip Operations

- **Add clip** — drag from the assets panel or split an existing clip.
- **Split** — cut the clip at the playhead (`S`).
- **Trim** — drag clip edges to adjust in/out points.
- **Move** — drag clips within their lane; spine clips repack magnetically.
- **Copy/paste** — duplicate clips (`Ctrl+C` / `Ctrl+V`).
- **Delete** — remove the selected clip (`Del`).
- **Freeze frame** — a video clip with speed 0 holds one frame for its duration.
- **Detach audio** — pull a clip's audio onto the audio lane.

### Timeline Controls

- **Zoom** — scroll wheel or slider.
- **Playhead** — click to seek, drag to scrub.
- **Bookmarks** — colored markers on the ruler.
- **Snap** — toggle snapping to clip edges.

## Clip Properties

### Transform

Position (`x`, `y`), scale, rotation, and opacity per clip, with fit/fill
framing modes.

### Speed

Per-clip speed from 0.1x to 8x (0 renders a freeze frame). Audio time-stretches
with chained `atempo` filters so speech stays intelligible at extreme speeds.

### Color Grading

Per-clip light and color adjustments — exposure, contrast, temperature, tint,
saturation, vignette, sharpening, and noise reduction — plus saved looks from
the Looks panel.

### Audio

Per-clip volume, mute, fade in/out, and a 3-band EQ (bass/voice/treble) with
auto-ducking so background music dips under spine-clip speech.

## Effects & Transitions

- **Video effects** — per-clip grading stack (see above) applied in export.
- **Transitions** — crossfade, dissolve, dip to black/white, zoom, slide, and
  wipe transitions placed on the seam between spine clips.

## Text & Stickers

The overlay lane carries text elements (font, size, color, background) and
vector stickers (shapes such as sparkle, heart, star), each with position,
scale, rotation, and opacity.

## Proxy System

Long or high-resolution sources are transcoded in the background to an
H.264 proxy the browser can decode smoothly (`/nle/clips/proxy`). The timeline
edits against the proxy; export always renders from the original files.

## Export

- **Formats** — MP4 (H.264 via libx264 or the hardware encoder where
  available).
- **Quality** — quality presets that map to CRF/bitrate settings.
- **Process** — export runs as a background job with progress polling; the
  finished file is downloadable from the job status endpoint.
- **Pipeline** — a single ffmpeg filter graph renders the spine (grading,
  transforms, transitions, EQ/ducking, amix) plus burn-in subtitles and
  overlay text.

## Project Management

- **Save/load** — projects persist as a linear document (schema version 2:
  `spine`, `overlays`, `audio`, canvas size, fps) in the SQLite `nle_projects`
  table and reopen with their proxies re-attached.
- **Missing media** — a relink flow re-binds moved source files.

## Keyboard Shortcuts

| Key | Action |
|---|---|
| `S` | Split clip at playhead |
| `Del` | Delete selected clip |
| `Ctrl+C` / `Ctrl+V` | Copy / paste clip |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo |
| `Space` | Play / pause |
| `←` / `→` | Step one frame |
