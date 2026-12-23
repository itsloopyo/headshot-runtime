# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
"""Records a webcam to an .hcr clip, the recording the replay camera (crates/headshot-host/src/camera/replay.rs) plays
as its camera in the engine tests: big-endian "HCR1", the frame count, width and height, then per frame its capture
time in nanoseconds (i64), the focal length in pixels at a 56 degree diagonal field of view, whatever the camera's (f64) and the
luma.

    python -I tools/record_hcr.py "Microsoft® LifeCam Studio(TM)" out.hcr [seconds] [width] [height]

Windows only (DirectShow, through ffmpeg on the PATH). Frames are taken at 15 a second, the replay's pace, and a frame
the same as the one before is left out, as the tracker lets a repeated frame go.
"""
import math
import struct
import subprocess
import sys

FPS = 15


def main() -> None:
    camera, out = sys.argv[1], sys.argv[2]
    seconds = float(sys.argv[3]) if len(sys.argv) > 3 else 8.0
    width = int(sys.argv[4]) if len(sys.argv) > 4 else 1280
    height = int(sys.argv[5]) if len(sys.argv) > 5 else 720
    size = width * height
    ffmpeg = subprocess.run(
        ["ffmpeg", "-hide_banner", "-loglevel", "error", "-f", "dshow", "-video_size", f"{width}x{height}",
         "-i", f"video={camera}", "-t", str(seconds), "-vf", f"fps={FPS}", "-pix_fmt", "gray", "-f", "rawvideo", "-"],
        stdout=subprocess.PIPE, check=True)
    raw = ffmpeg.stdout
    if len(raw) % size:
        raise SystemExit(f"ffmpeg gave {len(raw)} bytes, not a whole number of {width}x{height} frames")
    taken = [raw[i * size:(i + 1) * size] for i in range(len(raw) // size)]
    frames = [(i, f) for i, f in enumerate(taken) if i == 0 or f != taken[i - 1]]
    count = len(frames)
    focal = math.hypot(width, height) / 2 / math.tan(math.radians(56 / 2))
    with open(out, "wb") as f:
        f.write(struct.pack(">4i", 0x48435231, count, width, height))
        for i, luma in frames:
            f.write(struct.pack(">qd", i * 1_000_000_000 // FPS, focal))
            f.write(luma)
    print(f"{out}: {count} frames of {width}x{height}")


main()
