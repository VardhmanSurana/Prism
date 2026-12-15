# Prism Quick Look (`prism-view`)

**Prism Quick Look** is an ultra-fast, standalone media viewer built into Prism for instant previewing of photos and videos. When associated as your OS default viewer, double-clicking any image or video in your file manager opens it immediately **without launching the full Prism Studio** (no waiting for database initialization, background AI schedulers, or heavy models).

---

## Features

- **Blistering Cold Start (<80ms)**: Bypasses the heavy studio backend entirely for instantaneous visual feedback.
- **Unified Media Support**:
  - **Photos**: Full resolution JPEG, PNG, WebP, HEIC/HEIF, GIF, AVIF, BMP, and TIFF. Smooth mouse-wheel zoom, pan by dragging, 1:1 pixel view toggle, and 90° rotation.
  - **Videos**: Hardware-accelerated playback for MP4, WebM, MOV, and MKV with seek scrubbing, play/pause, volume control, loop toggle, and fullscreen.
- **Folder Traversal**: Left / Right chevrons or keyboard arrows (`←` / `→`) traverse all adjacent photos and videos in the same directory.
- **EXIF & Metadata Drawer**: Press `I` to inspect camera model, ISO, focal length, resolution, and file size.
- **"✦ Open in Prism Studio" (Enter / `O`)**: Seamlessly imports the media file into Prism in-place (if not already indexed) and transitions into the full editor and AI studio.

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| **`←` / `h`** | Previous media in directory |
| **`→` / `l`** | Next media in directory |
| **`Space`** | Play / Pause video, or toggle 1:1 zoom on photos |
| **`Enter` / `O`** | **Open in Prism Studio** |
| **`+` / `-` / `Wheel`** | Zoom in / Zoom out |
| **`0`** | Reset zoom (fit to window) |
| **`1`** | 100% Actual Size (1:1 zoom) |
| **`R`** | Rotate 90° clockwise |
| **`F` / `F11`** | Toggle Fullscreen |
| **`I`** | Toggle EXIF & File Details Drawer |
| **`M`** | Mute / Unmute video audio |
| **`L`** | Toggle video loop |
| **`Esc`** | Close Quick Look |

---

## How to Launch

### From Terminal or Script
```bash
# Using the standalone launcher:
./scripts/prism-view /path/to/vacation.jpg
./scripts/prism-view /path/to/clip.mp4

# Or using the Prism CLI:
prism view /path/to/vacation.jpg
```

---

## Setting Prism Quick Look as Default Media Viewer in Linux

1. Create a desktop entry in your local applications directory (there is no bundled
   `scripts/prism-view.desktop`; the launcher is `scripts/prism-view`):
   ```bash
   cat > ~/.local/share/applications/prism-view.desktop <<'EOF'
   [Desktop Entry]
   Type=Application
   Name=Prism Quick Look
   Exec=/home/vardhmans/Projects/Prism/scripts/prism-view %f
   MimeType=image/jpeg;image/png;image/webp;image/heic;image/gif;image/avif;video/mp4;video/quicktime;video/webm;video/x-matroska;
   NoDisplay=true
   EOF
   update-desktop-database ~/.local/share/applications/
   ```

2. Register as the default handler for images and videos:
   ```bash
   # Images
   xdg-mime default prism-view.desktop image/jpeg image/png image/webp image/heic image/gif image/avif
   
   # Videos
   xdg-mime default prism-view.desktop video/mp4 video/quicktime video/webm video/x-matroska
   ```

3. Or simply right-click any image or video in your file manager (**Files / Nautilus / Dolphin / Thunar**), select **"Open With" → "Other Application" → "Prism Quick Look"**, and check **"Always use for this file type"**.

---

## Source Architecture

- **Frontend Component**: [`frontend/components/QuickLook/QuickLookView.tsx`](file:///home/vardhmans/Projects/Prism/frontend/components/QuickLook/QuickLookView.tsx)
- **App Router Gate**: [`frontend/App.tsx`](file:///home/vardhmans/Projects/Prism/frontend/App.tsx)
- **Backend API Routes**:
  - `GET /api/v1/quicklook/info?path=...`: [`backend_rust/src/routes/quicklook.rs`](file:///home/vardhmans/Projects/Prism/backend_rust/src/routes/quicklook.rs)
  - `GET /api/v1/quicklook/stream?path=...`: RFC 9110 HTTP Range 206 partial streaming
  - `POST /api/v1/quicklook/open-in-prism`: In-place library import & handoff
- **CLI Subcommand**: [`cli/src/main.rs`](file:///home/vardhmans/Projects/Prism/cli/src/main.rs) (`prism view <path>`)
- **Launcher Script**: [`scripts/prism-view`](file:///home/vardhmans/Projects/Prism/scripts/prism-view) (no `.desktop` file is shipped; create one as shown above)
