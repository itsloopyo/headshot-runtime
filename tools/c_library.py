# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
"""Builds the C library package for this machine into target/c-library/headshot, for a game on its own engine: the
engine library (crates/headshot-engine; on Windows with the import library a C or C++ program links) and ONNX Runtime's
(tools/fetch_onnxruntime.py's, from packages/headshot/build/native), under bin/<system>; the header under include;
Native.cs, its functions and structs from C#; the models; and the licences. On macOS the models include the Core ML
nets (tools/coreml_models.py's, from the same folder as ONNX Runtime), as the native tracker ships them: the engine
looks for them in models_dir unless coreml_dir names another folder. tools/publish_engines.py zips the package, with
distribution/c-library's README.md and example.c, as headshot-c-library-<version>.zip.

    python -I tools/c_library.py

Windows x64, Linux x64 and macOS on Apple silicon, each built on itself: a package has the libraries of the one
system it was built on, and tools/publish_engines.py puts the three together for a release. On Linux, pixi's linker leaves the lib folder of
the pixi environment it was built in as a run path in the engine library.

Run where `cargo` builds for this machine (pixi run -e native c-library), after
pixi run -e native native-onnxruntime, and on macOS native-coreml.
"""
import platform
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from engine_build import ROOT, build_engine, fresh, licences, onnxruntime, version  # noqa: E402

PACKAGE = ROOT / "target" / "c-library" / "headshot"

# Per system and processor: Node's name for it (packages/headshot/build/native's folders), the folder under bin, the
# engine library's files, and ONNX Runtime's library.
SYSTEMS = {
    ("Windows", "AMD64"): ("win32-x64", "windows-x86_64", ("headshot_engine.dll", "headshot_engine.dll.lib"), "onnxruntime.dll"),
    ("Linux", "x86_64"): ("linux-x64", "linux-x86_64", ("libheadshot_engine.so",), "libonnxruntime.so"),
    ("Darwin", "arm64"): ("darwin-arm64", "macos-arm64", ("libheadshot_engine.dylib",), "libonnxruntime.dylib"),
}

# The models the engine library reads (crates/headshot/src/nets.rs: POSE_MODEL, LOCALIZER_MODEL, LANDMARK_MODEL;
# crates/headshot/src/camera_tilt.rs: TILT_MODEL), each with the licence that goes with it.
MODELS = ("headshot/pose-c5-int8conv.onnx", "headshot/head-localizer.onnx", "headshot/head-landmarks.onnx", "headshot/LICENSE",
          "geocalib/geocalib-pinhole-int8w.onnx", "geocalib/LICENSE")
# The Core ML nets it reads on macOS (crates/headshot-host/src/coreml.rs: BATCHES, LOCALIZER, LANDMARK).
COREML = ("headshot/pose-c5-b4.mlpackage", "headshot/pose-c5-b1.mlpackage", "headshot/head-localizer.mlpackage", "headshot/head-landmarks.mlpackage")
NATIVE_CS = ROOT / "engines" / "unity" / "com.itsloopyo.headshot" / "Runtime" / "Native.cs"


def main() -> None:
    this = (platform.system(), platform.machine())
    if this not in SYSTEMS:
        sys.exit(f"c_library: the C library package is built on {', '.join(' '.join(s) for s in SYSTEMS)}, and this is {' '.join(this)}")
    node, folder, engine, onnxruntime_library = SYSTEMS[this]
    # (The package's README says the file has nothing of Unity in it: it is Unity's own copy, shipped as it is.)
    if "UnityEngine" in NATIVE_CS.read_text(encoding="utf-8"):
        sys.exit(f"c_library: {NATIVE_CS.relative_to(ROOT).as_posix()} names UnityEngine, and the C library package ships it for games without Unity")
    ort = onnxruntime(node, onnxruntime_library)
    coreml = COREML if node == "darwin-arm64" else ()
    for name in coreml:
        if not (ort / name).is_dir():
            sys.exit(f"c_library: no Core ML net at {ort / name}: pixi run -e native native-coreml writes it")
    built = build_engine()

    fresh(PACKAGE, PACKAGE.parent)
    out = PACKAGE / "bin" / folder
    out.mkdir(parents=True)
    for name in engine:
        shutil.copy2(built / name, out / name)
    shutil.copy2(ort / onnxruntime_library, out / onnxruntime_library)
    (PACKAGE / "include").mkdir()
    shutil.copy2(ROOT / "crates" / "headshot-engine" / "include" / "headshot_engine.h", PACKAGE / "include" / "headshot_engine.h")
    (PACKAGE / "csharp").mkdir()
    shutil.copy2(NATIVE_CS, PACKAGE / "csharp" / "Native.cs")
    for name in MODELS:
        (PACKAGE / "models" / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / "models" / name, PACKAGE / "models" / name)
    for name in coreml:
        shutil.copytree(ort / name, PACKAGE / "models" / name)
    count = licences(PACKAGE / "licenses", ort, PACKAGE.parent)
    (PACKAGE / "version.txt").write_text(version() + "\n", encoding="utf-8")
    print(f"built the C library package's {folder} libraries, header, models and licences (with {count} crates') into {PACKAGE}")


main()
