#!/usr/bin/env python3
"""CorridorKey sidecar for Prism.

Runs inside the engine's uv-managed virtualenv. The backend passes a source
clip and a time range; this script:

1. trims the source to an H.264 plate at the project frame rate,
2. builds a coarse chroma-key hint sequence (green/blue screen prior),
3. runs CorridorKey's neural matte inference,
4. encodes ``matte.mp4`` (gray) and ``fg.mp4`` (despilled foreground + audio),
5. writes ``meta.json`` and removes intermediate frames.

Progress is emitted as JSONL on stdout; logs go to stderr so the backend can
parse progress without swallowing Python warnings.
"""

from __future__ import annotations

import argparse
import datetime as _dt
import json
import os
import shutil
import subprocess
import sys
import traceback

import cv2
import numpy as np

HINT_MAX_WIDTH = 960
PROGRESS_STEP = 0.5


def log(message: str) -> None:
    print(message, file=sys.stderr, flush=True)


class Progress:
    def __init__(self) -> None:
        self._last = -1.0

    def emit(self, stage: str, progress: float) -> None:
        progress = max(0.0, min(100.0, float(progress)))
        if progress - self._last < PROGRESS_STEP and progress < 100.0:
            return
        self._last = progress
        print(
            json.dumps(
                {
                    "type": "progress",
                    "stage": stage,
                    "progress": round(progress, 1),
                }
            ),
            flush=True,
        )


def run(cmd: list[str], what: str) -> None:
    result = subprocess.run(cmd, capture_output=True, text=True)
    if result.returncode != 0:
        tail = " | ".join((result.stderr or "").strip().splitlines()[-8:])
        raise RuntimeError(f"{what} failed (exit {result.returncode}): {tail}")


def has_audio(path: str) -> bool:
    try:
        result = subprocess.run(
            [
                "ffprobe",
                "-v",
                "error",
                "-select_streams",
                "a",
                "-show_entries",
                "stream=index",
                "-of",
                "csv=p=0",
                path,
            ],
            capture_output=True,
            text=True,
        )
        return result.returncode == 0 and bool(result.stdout.strip())
    except FileNotFoundError:
        return False


def trim_to_plate(source: str, start: float, end: float, fps: float, plate: str) -> None:
    duration = max(0.01, end - start)
    run(
        [
            "ffmpeg",
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-ss",
            f"{start:.6f}",
            "-i",
            source,
            "-t",
            f"{duration:.6f}",
            "-vf",
            f"fps={fps:.6f}",
            "-an",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "14",
            "-pix_fmt",
            "yuv420p",
            plate,
        ],
        "plate transcode",
    )


def detect_screen_color(frame: np.ndarray) -> str:
    """Pick the dominant screen color from a BGR frame."""
    small = frame[::8, ::8].astype(np.int16)
    blue, green, red = small[:, :, 0], small[:, :, 1], small[:, :, 2]
    dominant_green = (green > red + 18) & (green > blue + 18) & (green > 60)
    dominant_blue = (blue > red + 18) & (blue > green + 18) & (blue > 60)
    green_score = int(np.count_nonzero(dominant_green))
    blue_score = int(np.count_nonzero(dominant_blue))
    return "blue" if blue_score > green_score * 1.2 else "green"


def build_hint(frame: np.ndarray, screen_color: str) -> np.ndarray:
    """Coarse alpha hint: 0 on screen pixels, 255 on the subject."""
    hsv = cv2.cvtColor(frame, cv2.COLOR_BGR2HSV)
    hue, saturation, value = cv2.split(hsv)

    if screen_color == "blue":
        hue_ok = (hue >= 90) & (hue <= 140)
    else:
        hue_ok = (hue >= 35) & (hue <= 95)

    screen = (hue_ok & (saturation > 60) & (value > 30)).astype(np.uint8)
    kernel = np.ones((5, 5), np.uint8)
    screen = cv2.morphologyEx(screen, cv2.MORPH_CLOSE, kernel)
    screen = cv2.morphologyEx(screen, cv2.MORPH_OPEN, kernel)

    alpha = np.where(screen > 0, 0, 255).astype(np.uint8)
    return cv2.GaussianBlur(alpha, (5, 5), 0)


def generate_hint_sequence(
    plate: str, hint_dir: str, screen_color: str, progress: Progress
) -> int:
    os.makedirs(hint_dir, exist_ok=True)
    cap = cv2.VideoCapture(plate)
    if not cap.isOpened():
        raise RuntimeError(f"cannot open plate video: {plate}")

    total = max(1, int(cap.get(cv2.CAP_PROP_FRAME_COUNT)))
    index = 0
    while True:
        ok, frame = cap.read()
        if not ok:
            break

        height, width = frame.shape[:2]
        if width > HINT_MAX_WIDTH:
            scale = HINT_MAX_WIDTH / float(width)
            frame = cv2.resize(
                frame,
                (HINT_MAX_WIDTH, max(1, int(round(height * scale)))),
                interpolation=cv2.INTER_AREA,
            )

        alpha = build_hint(frame, screen_color)
        path = os.path.join(hint_dir, f"{index:05d}.png")
        if not cv2.imwrite(path, alpha):
            cap.release()
            raise RuntimeError(f"failed to write hint frame {path}")
        index += 1
        progress.emit("Building chroma hint", 4.0 + 16.0 * min(1.0, index / total))

    cap.release()
    if index == 0:
        raise RuntimeError("plate video contained no decodable frames")

    pad_hint_sequence(hint_dir, index, total)
    return index


def pad_hint_sequence(hint_dir: str, written: int, expected: int) -> None:
    """Keep hint frame count aligned with the plate's reported frame count.

    CorridorKey validates that both assets have the same length. Containers
    occasionally under-report or over-report by a frame; pad or trim rather
    than failing the whole job.
    """
    if expected <= 0 or written == expected:
        return
    if written < expected and written > 0:
        last = os.path.join(hint_dir, f"{written - 1:05d}.png")
        frame = cv2.imread(last, cv2.IMREAD_GRAYSCALE)
        if frame is None:
            return
        for index in range(written, expected):
            cv2.imwrite(os.path.join(hint_dir, f"{index:05d}.png"), frame)
        return
    for index in range(expected, written):
        try:
            os.remove(os.path.join(hint_dir, f"{index:05d}.png"))
        except OSError:
            pass


def infer(
    engine_dir: str,
    plate: str,
    hint_dir: str,
    out_dir: str,
    screen_color: str,
    args: argparse.Namespace,
    progress: Progress,
) -> None:
    sys.path.insert(0, engine_dir)

    # ROCm environment must be configured before torch is imported.
    from device_utils import setup_rocm_env

    setup_rocm_env()

    from backend.clip_state import ClipAsset, ClipEntry, ClipState
    from backend.service import CorridorKeyService, InferenceParams, OutputConfig

    clip = ClipEntry(
        name="prism_clip",
        root_path=out_dir,
        state=ClipState.READY,
        input_asset=ClipAsset(plate, "video"),
        alpha_asset=ClipAsset(hint_dir, "sequence"),
    )

    params = InferenceParams(
        input_is_linear=False,
        despill_strength=args.despill,
        auto_despeckle=args.despeckle,
        despeckle_size=args.despeckle_size,
        refiner_scale=args.refiner_scale,
        screen_color=screen_color,
    )
    output_config = OutputConfig(
        fg_enabled=True,
        fg_format="png",
        matte_enabled=True,
        matte_format="png",
        comp_enabled=False,
        processed_enabled=False,
    )

    def on_progress(_clip_name: str, current: int, total: int) -> None:
        fraction = current / max(1, total)
        progress.emit("Neural inference", 22.0 + 60.0 * fraction)

    progress.emit("Loading model (first run downloads weights)", 22.0)
    service = CorridorKeyService()
    service.run_inference(
        clip,
        params,
        on_progress=on_progress,
        on_warning=lambda message: log(f"[CorridorKey] {message}"),
        output_config=output_config,
    )


def encode_outputs(
    out_dir: str,
    fps: float,
    audio: bool,
    progress: Progress,
) -> None:
    output_root = os.path.join(out_dir, "Output")
    matte_dir = os.path.join(output_root, "Matte")
    fg_dir = os.path.join(output_root, "FG")
    matte = os.path.join(out_dir, "matte.mp4")
    foreground = os.path.join(out_dir, "fg.mp4")

    if not os.path.isdir(matte_dir) or not os.listdir(matte_dir):
        raise RuntimeError("CorridorKey produced no matte frames")

    progress.emit("Encoding matte", 84.0)
    run(
        [
            "ffmpeg",
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-framerate",
            f"{fps:.6f}",
            "-i",
            os.path.join(matte_dir, "%05d.png"),
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "12",
            "-pix_fmt",
            "gray",
            matte,
        ],
        "matte encode",
    )

    progress.emit("Encoding foreground", 90.0)
    command = [
        "ffmpeg",
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-framerate",
        f"{fps:.6f}",
        "-i",
        os.path.join(fg_dir, "%05d.png"),
        "-i",
        os.path.join(out_dir, "plate.mp4"),
        "-map",
        "0:v:0",
        "-map",
        "1:a:0?",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "14",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-b:a",
        "192k",
        "-shortest",
        foreground,
    ]
    run(command, "foreground encode")
    progress.emit("Finalizing", 98.0)

    if audio and not has_audio(foreground):
        log("[CorridorKey] warning: source audio was not muxed into fg.mp4")


def write_meta(out_dir: str, fps: float, audio: bool) -> None:
    meta = {
        "matte": "matte.mp4",
        "foreground": "fg.mp4",
        "hasAudio": audio,
        "fps": fps,
        "generatedAt": _dt.datetime.now(_dt.timezone.utc).isoformat(),
    }
    path = os.path.join(out_dir, "meta.json")
    tmp = f"{path}.tmp"
    with open(tmp, "w", encoding="utf-8") as handle:
        json.dump(meta, handle)
    os.replace(tmp, path)


def cleanup_intermediate(out_dir: str) -> None:
    for name in ("Output", "hint"):
        shutil.rmtree(os.path.join(out_dir, name), ignore_errors=True)
    try:
        os.remove(os.path.join(out_dir, "plate.mp4"))
    except OSError:
        pass


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="CorridorKey worker for Prism")
    parser.add_argument("--engine-dir", required=True)
    parser.add_argument("--source", required=True)
    parser.add_argument("--start", type=float, required=True)
    parser.add_argument("--end", type=float, required=True)
    parser.add_argument("--fps", type=float, required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument(
        "--screen-color", choices=["auto", "green", "blue"], default="auto"
    )
    parser.add_argument("--despill", type=float, default=1.0)
    parser.add_argument("--despeckle", action=argparse.BooleanOptionalAction, default=True)
    parser.add_argument("--despeckle-size", type=int, default=400)
    parser.add_argument("--refiner-scale", type=float, default=1.0)
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    progress = Progress()

    try:
        os.makedirs(args.out, exist_ok=True)
        plate = os.path.join(args.out, "plate.mp4")

        progress.emit("Rendering plate", 1.0)
        trim_to_plate(args.source, args.start, args.end, args.fps, plate)

        cap = cv2.VideoCapture(plate)
        ok, first = cap.read()
        cap.release()
        if not ok or first is None:
            raise RuntimeError("could not read a frame from the rendered plate")
        screen_color = (
            detect_screen_color(first) if args.screen_color == "auto" else args.screen_color
        )
        log(f"[CorridorKey] screen color: {screen_color}")

        hint_dir = os.path.join(args.out, "hint")
        generate_hint_sequence(plate, hint_dir, screen_color, progress)

        infer(
            args.engine_dir,
            plate,
            hint_dir,
            args.out,
            screen_color,
            args,
            progress,
        )

        audio = has_audio(plate)
        encode_outputs(args.out, args.fps, audio, progress)
        write_meta(args.out, args.fps, audio)
        cleanup_intermediate(args.out)
        progress.emit("Key complete", 100.0)
        return 0
    except Exception as exc:  # noqa: BLE001 - surfaced to the backend stderr tail
        traceback.print_exc()
        log(f"[CorridorKey] worker failed: {exc}")
        return 1


if __name__ == "__main__":
    sys.exit(main())
