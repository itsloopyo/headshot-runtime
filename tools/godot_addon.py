"""Builds the Godot addon for this machine into engines/godot/project/addons/headshot: the
GDExtension (engines/godot, over godot-cpp at the commit pinned here), the engine library
(crates/headshot-engine), ONNX Runtime's library (tools/fetch_onnxruntime.py's, from
packages/headshot/build/native), the ONNX models and the licences.

    python -I tools/godot_addon.py

Run where `cargo` and CMake build for this machine (pixi run -e native godot-addon), after
pixi run -e native native-onnxruntime. Needs no Godot.
"""
import hashlib
import io
import platform
import shutil
import sys
import tarfile
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from engine_build import ROOT, build_engine, fresh, licences, onnxruntime, run, version  # noqa: E402

GODOT = ROOT / "engines" / "godot"
ADDON = GODOT / "project" / "addons" / "headshot"
WORK = ROOT / "target" / "godot"

# godot-cpp's godot-4.3-stable tag (2024-08-15): built against Godot 4.3's API, an extension
# Godot 4.3 and every later 4.x loads.
GODOT_CPP_COMMIT = "fbbf9ec4efd8f1055d00edb8d926eef8ba4c2cce"
GODOT_CPP_SHA256 = "86eb417ca278622d54b6d26844ea2fa76474bb929183fd98523ded7778ffaea1"
GODOT_CPP_URL = f"https://codeload.github.com/godotengine/godot-cpp/tar.gz/{GODOT_CPP_COMMIT}"

# The platforms headshot.gdextension has libraries for.
PLATFORMS = ("windows-x86_64", "linux-x86_64", "macos-arm64")

# The models the native tracker reads (crates/headshot/src/nets.rs: POSE_MODEL, LOCALIZER_MODEL, LANDMARK_MODEL;
# crates/headshot/src/camera_tilt.rs: TILT_MODEL), each folder with its own licence.
MODELS = ("headshot/pose-c5-int8conv.onnx", "headshot/head-localizer.onnx", "headshot/head-landmarks.onnx", "headshot/LICENSE",
          "geocalib/geocalib-pinhole-int8w.onnx", "geocalib/LICENSE")


def this_platform() -> tuple[str, str, str]:
    """Node's name for the platform (packages/headshot/build/native's folders), Godot's
    feature tags for it (the .gdextension's keys), and the folder under bin."""
    system = platform.system()
    machine = {"arm64": "arm64", "aarch64": "arm64", "x86_64": "x86_64", "AMD64": "x86_64"}[platform.machine()]
    node = {"Darwin": "darwin", "Linux": "linux", "Windows": "win32"}[system] + "-" + ("x64" if machine == "x86_64" else "arm64")
    godot = {"Darwin": "macos", "Linux": "linux", "Windows": "windows"}[system]
    return node, f"{godot}.{machine}", f"{godot}-{machine}"


def library(name: str) -> str:
    system = platform.system()
    return {"Windows": f"{name}.dll", "Darwin": f"lib{name}.dylib", "Linux": f"lib{name}.so"}[system]


def godot_cpp() -> Path:
    """godot-cpp's source, fetched once. (Unpacked beside its place and moved there whole, so that a fetch cut short
    leaves nothing that looks fetched.)"""
    source = WORK / f"godot-cpp-{GODOT_CPP_COMMIT}"
    if source.exists():
        return source
    with urllib.request.urlopen(GODOT_CPP_URL, timeout=120) as r:
        data = r.read()
    got = hashlib.sha256(data).hexdigest()
    if got != GODOT_CPP_SHA256:
        sys.exit(f"{GODOT_CPP_URL}: sha256 {got}, not the {GODOT_CPP_SHA256} written here")
    unpacking = WORK / "unpacking"
    fresh(unpacking, WORK)
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        archive.extractall(unpacking, filter="data")
    (unpacking / source.name).rename(source)
    unpacking.rmdir()
    return source


def main() -> None:
    node, godot_tag, folder = this_platform()
    if folder not in PLATFORMS:
        sys.exit(f"headshot.gdextension has no library for {folder} (it has {', '.join(PLATFORMS)}): add one there first")
    ort = onnxruntime(node, library("onnxruntime"))
    source = godot_cpp()
    engine = build_engine() / library("headshot_engine")
    build = WORK / "build"
    run("cmake", "-S", GODOT, "-B", build, f"-DGODOT_CPP_DIR={source}", "-DCMAKE_BUILD_TYPE=Release",
        # (The engine library's own least macOS; with none given it is the building machine's. Other systems ignore it.)
        "-DCMAKE_OSX_DEPLOYMENT_TARGET=11.0")
    # (A number, always: --parallel alone is `make -j` with no limit, which starts godot-cpp's thousand or so compilers at
    # once and took a 16 GB Mac down.)
    run("cmake", "--build", build, "--config", "Release", "--target", "headshot_godot", "--parallel", "2")
    built = [p for p in build.rglob(library("headshot_godot")) if p.is_file()]
    if len(built) != 1:
        sys.exit(f"the GDExtension was not found once under {build}: {built}")

    bin_dir = ADDON / "bin" / folder
    fresh(bin_dir, ADDON)
    shutil.copy2(built[0], bin_dir / library("headshot_godot"))
    shutil.copy2(engine, bin_dir / library("headshot_engine"))
    shutil.copy2(ort / library("onnxruntime"), bin_dir / library("onnxruntime"))
    # (Per platform as well: a build here leaves the other platforms' folders as they were, which
    # tools/publish_engines.py refuses unless they were built at the same version.)
    (bin_dir / "version.txt").write_text(version() + "\n", encoding="utf-8")
    models = ADDON / "models"
    fresh(models, ADDON)
    for name in MODELS:
        (models / name).parent.mkdir(exist_ok=True)
        shutil.copy2(ROOT / "models" / name, models / name)
    count = licences(ADDON / "licenses", ort, ADDON)
    shutil.copy2(source / "LICENSE.md", ADDON / "licenses" / "godot-cpp.LICENSE.md")
    # (What an upgrade reads to know which version a project has.)
    (ADDON / "version.txt").write_text(version() + "\n", encoding="utf-8")
    # The test project loads the extension at startup, not in the first scan of a fresh checkout: Godot 4.7.2 headless
    # crashes on leaving an --import whose scan found a GDExtension.
    cache = GODOT / "project" / ".godot"
    cache.mkdir(exist_ok=True)
    (cache / "extension_list.cfg").write_text("res://addons/headshot/headshot.gdextension\n", encoding="utf-8")
    print(f"built the addon for {godot_tag} into {ADDON}, with the licences of {count} crates")


main()
