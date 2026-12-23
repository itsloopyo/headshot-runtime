# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
"""Puts the native tracker built for this machine where the npm package takes it from:
packages/headshot/build/native/<platform>/, beside the ONNX Runtime library that
tools/fetch_onnxruntime.py put there, with the licence files of the Rust crates compiled into
it. A package already built (packages/headshot/dist) is given the folder too, so the tracker
can be rebuilt without rebuilding the package.

    python -I tools/native_bundle.py

Run where `cargo` is the one that built it (pixi run native), after the build.
"""
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BUILD = ROOT / "packages" / "headshot"
LICENCE_NAMES = ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE")


def this_platform() -> str:
    """As Node names it, which is how the package finds the folder (src/host/index.js)."""
    system = {"Darwin": "darwin", "Linux": "linux", "Windows": "win32"}[platform.system()]
    machine = {"arm64": "arm64", "aarch64": "arm64", "x86_64": "x64", "AMD64": "x64"}[platform.machine()]
    return f"{system}-{machine}"


def crate_licences(out: Path, package: str = "headshot-native", inside: Path = BUILD) -> int:
    """The licence files of every crate compiled into `package` (not those that only build it) for any target, and the
    standard library's, into `out`, which is replaced and must be in `inside`. Every target's, since an engine package
    carries libraries built on several machines and only one machine's copy of this folder."""
    if out.exists():
        assert out.resolve().is_relative_to(inside.resolve()), f"{out} is not in {inside}"
        shutil.rmtree(out)
    out.mkdir(parents=True)
    sysroot = Path(subprocess.run(["rustc", "--print", "sysroot"], check=True, capture_output=True, text=True).stdout.strip())
    shutil.copyfile(sysroot / "share" / "doc" / "rust" / "COPYRIGHT-library.html", out / "RUST-STANDARD-LIBRARY-COPYRIGHT.html")
    # (A build downloads only its own target's crates; the licences are copied from every target's.)
    subprocess.run(["cargo", "fetch", "--locked"], check=True, cwd=ROOT)
    tree = subprocess.run(
        ["cargo", "tree", "-q", "--locked", "-p", package, "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}", "--target", "all"],
        check=True, capture_output=True, text=True, cwd=ROOT,
    ).stdout
    registry = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry" / "src"
    crates = set()
    for line in tree.splitlines():
        line = line.replace(" (*)", "")
        name, version, *source = line.split(maxsplit=2)
        if source:
            # (This repository's own crates are named with their path. A crate from anywhere
            # else, as from git, is not in the registry's folders this copies from.)
            where = Path(source[0].strip("()"))
            if not where.is_absolute() or not where.resolve().is_relative_to(ROOT):
                sys.exit(f"{name} {version} comes from {source[0]}, not Cargo's registry: its licence would be left out")
            continue
        crates.add(f"{name}-{version.removeprefix('v')}")
    for crate in sorted(crates):
        found = [d for d in registry.glob(f"*/{crate}") if d.is_dir()]
        if not found:
            sys.exit(f"{crate} is not in Cargo's registry at {registry}")
        files = [f for f in found[0].iterdir() if f.is_file() and f.name.upper().startswith(LICENCE_NAMES)]
        if not files:
            sys.exit(f"{crate} has no licence file in {found[0]}")
        (out / crate).mkdir()
        for f in files:
            shutil.copyfile(f, out / crate / f.name)
    return len(crates)


def main() -> None:
    plat = this_platform()
    program = "headshot-tracker.exe" if plat.startswith("win32") else "headshot-tracker"
    built = ROOT / "target" / "native" / "release" / program
    to = ROOT / "packages" / "headshot" / "build" / "native" / plat
    if not built.exists():
        sys.exit(f"{built} is missing: build the tracker first (pixi run native-build)")
    if not (to / "onnxruntime.version").exists():
        sys.exit(f"{to} holds no ONNX Runtime: fetch it first (pixi run native-onnxruntime)")
    shutil.copy2(built, to / program)
    count = crate_licences(to / "licenses" / "rust")
    print(f"{to}: the tracker, ONNX Runtime {(to / 'onnxruntime.version').read_text().strip()} and the licences of {count} crates")
    dist = ROOT / "packages" / "headshot" / "dist" / "host"
    if dist.exists():
        if (dist / plat).exists():
            assert (dist / plat).resolve().is_relative_to(BUILD), f"{dist / plat} is not in {BUILD}"
            shutil.rmtree(dist / plat)
        shutil.copytree(to, dist / plat)
        print(f"{dist / plat}: brought up to date")


if __name__ == "__main__":
    main()
