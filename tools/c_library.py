# SPDX-License-Identifier: MIT
# Copyright (c) 2026 itsloopyo
"""Builds the C library package into target/c-library/headshot, for a game on its own engine: the engine library
(crates/headshot-engine) with the import library a C or C++ program links, and ONNX Runtime's
(tools/fetch_onnxruntime.py's, from packages/headshot/build/native), under bin/windows-x86_64; the header under
include; Native.cs, its functions and structs from C#; the models; and the licences. tools/publish_engines.py zips
it, with distribution/c-library's README.md and example.c, as headshot-c-library-<version>.zip.

    python -I tools/c_library.py

Windows x64 only so far. The library builds on macOS and Linux, but it has never been linked into a C program
there, and nothing sets the install name or the soname such a program would find it by.

Run where `cargo` builds for this machine (pixi run -e native c-library), after
pixi run -e native native-onnxruntime.
"""
import platform
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from engine_build import ROOT, build_engine, fresh, licences, onnxruntime, version  # noqa: E402

PACKAGE = ROOT / "target" / "c-library" / "headshot"

# The models the engine library reads (crates/headshot/src/nets.rs: POSE_MODEL, LOCALIZER_MODEL, LANDMARK_MODEL;
# crates/headshot/src/camera_tilt.rs: TILT_MODEL), each with the licence that goes with it.
MODELS = ("headshot/pose-c4-int8conv.onnx", "headshot/head-localizer.onnx", "headshot/head-landmarks.onnx", "headshot/LICENSE",
          "geocalib/geocalib-pinhole-int8w.onnx", "geocalib/LICENSE")
NATIVE_CS = ROOT / "engines" / "unity" / "com.itsloopyo.headshot" / "Runtime" / "Native.cs"


def main() -> None:
    if (platform.system(), platform.machine()) != ("Windows", "AMD64"):
        sys.exit(f"c_library: the C library package is built on Windows x64 only so far, and this is {platform.system()} {platform.machine()}")
    # (The package's README says the file has nothing of Unity in it: it is Unity's own copy, shipped as it is.)
    if "UnityEngine" in NATIVE_CS.read_text(encoding="utf-8"):
        sys.exit(f"c_library: {NATIVE_CS.relative_to(ROOT).as_posix()} names UnityEngine, and the C library package ships it for games without Unity")
    ort = onnxruntime("win32-x64", "onnxruntime.dll")
    built = build_engine()

    fresh(PACKAGE, PACKAGE.parent)
    out = PACKAGE / "bin" / "windows-x86_64"
    out.mkdir(parents=True)
    for name in ("headshot_engine.dll", "headshot_engine.dll.lib"):
        shutil.copy2(built / name, out / name)
    shutil.copy2(ort / "onnxruntime.dll", out / "onnxruntime.dll")
    (PACKAGE / "include").mkdir()
    shutil.copy2(ROOT / "crates" / "headshot-engine" / "include" / "headshot_engine.h", PACKAGE / "include" / "headshot_engine.h")
    (PACKAGE / "csharp").mkdir()
    shutil.copy2(NATIVE_CS, PACKAGE / "csharp" / "Native.cs")
    for name in MODELS:
        (PACKAGE / "models" / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / "models" / name, PACKAGE / "models" / name)
    count = licences(PACKAGE / "licenses", ort, PACKAGE.parent)
    (PACKAGE / "version.txt").write_text(version() + "\n", encoding="utf-8")
    print(f"built the C library package's libraries, header, models and licences (with {count} crates') into {PACKAGE}")


main()
