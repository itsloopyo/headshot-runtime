# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
"""What the engine packages' build scripts (tools/godot_addon.py, unity_package.py, unreal_plugin.py, c_library.py)
share: the engine library they all ship, ONNX Runtime's folder, the licences every package carries, and folders replaced in
place. Imported, not run."""
import os
import platform
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

import native_bundle

ROOT = Path(__file__).resolve().parent.parent
# (A target folder of its own, so that the engine's flags do not rebuild target/native's every time.)
ENGINE_RELEASE = ROOT / "target" / "engine" / "release"


def run(*command: str | Path, env: dict | None = None) -> None:
    print("+", " ".join(str(c) for c in command), flush=True)
    subprocess.run([str(c) for c in command], check=True, cwd=ROOT, env=env)


def fresh(path: Path, inside: Path) -> None:
    """An empty folder at `path`, which is in `inside`."""
    if path.exists():
        assert path.resolve().is_relative_to(inside.resolve()), f"{path} is not in {inside}"
        shutil.rmtree(path)
    path.mkdir(parents=True)


def version() -> str:
    """The workspace's version, which the packages record they were built at."""
    return tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]


def onnxruntime(node: str, library: str) -> Path:
    """The folder tools/fetch_onnxruntime.py put ONNX Runtime's library for `node` (Node's platform name) in."""
    ort = ROOT / "packages" / "headshot" / "build" / "native" / node
    if not (ort / library).exists():
        sys.exit(f"no ONNX Runtime in {ort}: pixi run -e native native-onnxruntime puts it there")
    return ort


def build_engine() -> Path:
    """Builds the engine library into ENGINE_RELEASE and returns that folder. On Windows with the C runtime linked in:
    Godot, Unity and Unreal ship without the Visual C++ runtime, and a library that needs it does not load where it
    is missing."""
    env = dict(os.environ, MACOSX_DEPLOYMENT_TARGET="11.0")
    if platform.system() == "Windows":
        env["RUSTFLAGS"] = (env.get("RUSTFLAGS", "") + " -C target-feature=+crt-static").strip()
    run("cargo", "build", "--release", "--locked", "-p", "headshot-engine", "--target-dir", ENGINE_RELEASE.parent, env=env)
    return ENGINE_RELEASE


def licences(out: Path, ort: Path, inside: Path) -> int:
    """Replaces `out` (in `inside`) with the licences every engine package carries: this repository's, the models',
    GeoCalib's, ONNX Runtime's (from `ort`), the third-party notices and every crate's compiled into the engine.
    Returns the number of crates."""
    fresh(out, inside)
    shutil.copy2(ROOT / "LICENSE", out / "LICENSE")
    shutil.copy2(ROOT / "models" / "headshot" / "LICENSE", out / "headshot.LICENSE")
    shutil.copy2(ROOT / "models" / "geocalib" / "LICENSE", out / "geocalib.LICENSE")
    shutil.copy2(ort / "onnxruntime.LICENSE", out / "onnxruntime.LICENSE")
    shutil.copy2(ort / "onnxruntime.ThirdPartyNotices.txt", out / "onnxruntime.ThirdPartyNotices.txt")
    shutil.copy2(ROOT / "THIRD-PARTY-NOTICES.md", out / "THIRD-PARTY-NOTICES.md")
    return native_bundle.crate_licences(out / "rust", "headshot-engine", inside)
