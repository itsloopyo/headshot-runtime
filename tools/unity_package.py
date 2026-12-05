"""Builds the Unity package's native part for this machine into engines/unity/com.itsloopyo.headshot:
the engine library (crates/headshot-engine) and ONNX Runtime's (tools/fetch_onnxruntime.py's, from
packages/headshot/build/native) under Plugins/<system>, the ONNX models as .bytes under Resources/Headshot
(the Headshot nets in headshot and GeoCalib's tilt net in geocalib, each folder with its licence as LICENSE.txt), and the
licences under Licenses~. Each file it puts there gets a .meta, the plugins' saying which
system and editor load them.

    python -I tools/unity_package.py

Run where `cargo` builds for this machine (pixi run -e native unity-package), after
pixi run -e native native-onnxruntime. Needs no Unity.
"""
import hashlib
import platform
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from engine_build import ROOT, build_engine, fresh, licences, onnxruntime, version  # noqa: E402

PACKAGE = ROOT / "engines" / "unity" / "com.itsloopyo.headshot"

# The models the native tracker reads (crates/headshot/src/nets.rs: POSE_MODEL, LOCALIZER_MODEL, LANDMARK_MODEL;
# crates/headshot/src/camera_tilt.rs: TILT_MODEL).
MODELS = ("headshot/pose-c4-int8conv.onnx", "headshot/head-localizer.onnx", "headshot/head-landmarks.onnx", "geocalib/geocalib-pinhole-int8w.onnx")

# Per system: Node's name for it (packages/headshot/build/native's folders), the folder under Plugins, the
# libraries' file names, and the importer's names for it (the editor's OS and the standalone build target).
SYSTEMS = {
    "Windows": ("win32-x64", "Windows/x86_64", "headshot_engine.dll", "onnxruntime.dll", "Windows", "Win64"),
    "Linux": ("linux-x64", "Linux/x86_64", "libheadshot_engine.so", "libonnxruntime.so", "Linux", "Linux64"),
    "Darwin": ("darwin-arm64", "macOS/arm64", "libheadshot_engine.dylib", "libonnxruntime.dylib", "OSX", "OSXUniversal"),
}
TARGETS = ("Win64", "Linux64", "OSXUniversal")


def guid(path: Path) -> str:
    """A GUID that is the same for the same file in the package every time it is built."""
    return hashlib.md5(path.relative_to(PACKAGE).as_posix().encode()).hexdigest()


def folder_meta(path: Path) -> None:
    path.with_name(path.name + ".meta").write_text(
        f"fileFormatVersion: 2\nguid: {guid(path)}\nfolderAsset: yes\nDefaultImporter:\n  externalObjects: {{}}\n"
        "  userData: \n  assetBundleName: \n  assetBundleVariant: \n"
    )


def text_meta(path: Path) -> None:
    path.with_name(path.name + ".meta").write_text(
        f"fileFormatVersion: 2\nguid: {guid(path)}\nTextScriptImporter:\n  externalObjects: {{}}\n"
        "  userData: \n  assetBundleName: \n  assetBundleVariant: \n"
    )


def plugin_meta(path: Path, editor_os: str, target: str) -> None:
    """A native plugin loaded by the editor on `editor_os` and by standalone builds for `target`, x86_64 or arm64 as
    the folder says, and by nothing else."""
    cpu = "ARM64" if "arm64" in path.parent.name else "x86_64"
    excluded = "".join(f"        Exclude {t}: {0 if t == target else 1}\n" for t in TARGETS)
    standalone = "".join(
        f"  - first:\n      Standalone: {t}\n    second:\n      enabled: {1 if t == target else 0}\n"
        f"      settings:\n        CPU: {cpu if t == target else 'None'}\n"
        for t in TARGETS
    )
    path.with_name(path.name + ".meta").write_text(
        f"fileFormatVersion: 2\nguid: {guid(path)}\nPluginImporter:\n  externalObjects: {{}}\n  serializedVersion: 2\n"
        "  iconMap: {}\n  executionOrder: {}\n  defineConstraints: []\n  isPreloaded: 0\n  isOverridable: 0\n"
        "  isExplicitlyReferenced: 0\n  validateReferences: 1\n  platformData:\n"
        f"  - first:\n      : Any\n    second:\n      enabled: 0\n      settings:\n        Exclude Editor: 0\n{excluded}"
        "  - first:\n      Any: \n    second:\n      enabled: 0\n      settings: {}\n"
        f"  - first:\n      Editor: Editor\n    second:\n      enabled: 1\n      settings:\n        CPU: {cpu}\n"
        f"        DefaultValueInitialized: true\n        OS: {editor_os}\n"
        f"{standalone}"
        "  userData: \n  assetBundleName: \n  assetBundleVariant: \n"
    )


def main() -> None:
    node, plugins, engine, onnxruntime_library, editor_os, target = SYSTEMS[platform.system()]
    if platform.system() == "Darwin" and platform.machine() != "arm64":
        sys.exit(f"the package has Apple silicon's macOS libraries only, and this Mac is {platform.machine()}")
    ort = onnxruntime(node, onnxruntime_library)
    built_engine = build_engine() / engine

    top = PACKAGE / "Plugins"
    if not top.exists():
        top.mkdir()
    folder_meta(top)
    system_dir = top / plugins.split("/")[0]
    system_dir.mkdir(exist_ok=True)
    folder_meta(system_dir)
    out = top / plugins
    fresh(out, PACKAGE)
    folder_meta(out)
    for built, name in ((built_engine, engine), (ort / onnxruntime_library, onnxruntime_library)):
        shutil.copy2(built, out / name)
        plugin_meta(out / name, editor_os, target)
    # (Per platform as well: a build here leaves the other platforms' folders as they were, which
    # tools/publish_engines.py refuses unless they were built at the same version.)
    (out / "version.txt").write_text(version() + "\n", encoding="utf-8")
    text_meta(out / "version.txt")
    # (The version these libraries were built at, which tools/publish_engines.py checks: package.json is in git, so
    # it says the checkout's version whatever was built.)
    (top / "version.txt").write_text(version() + "\n", encoding="utf-8")
    text_meta(top / "version.txt")

    resources = PACKAGE / "Runtime" / "Resources"
    fresh(resources / "Headshot", PACKAGE)
    folder_meta(resources)
    folder_meta(resources / "Headshot")
    for folder in ("headshot", "geocalib"):
        (resources / "Headshot" / folder).mkdir()
        folder_meta(resources / "Headshot" / folder)
        # (Beside the models, so that it goes into a player build with them; HeadshotSession.ExtractModels copies
        # it out beside them as LICENSE.)
        shutil.copy2(ROOT / "models" / folder / "LICENSE", resources / "Headshot" / folder / "LICENSE.txt")
        text_meta(resources / "Headshot" / folder / "LICENSE.txt")
    for name in MODELS:
        to = resources / "Headshot" / (name + ".bytes")
        shutil.copy2(ROOT / "models" / name, to)
        text_meta(to)

    count = licences(PACKAGE / "Licenses~", ort, PACKAGE)
    print(f"built the package's {plugins} plugins, models and licences (with {count} crates') into {PACKAGE}")


main()
