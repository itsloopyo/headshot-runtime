# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
"""ONNX Runtime's Windows x64 library, built from source with the C runtime linked in, into
<out>/win32-x64/. Microsoft's own onnxruntime.dll needs the Visual C++ runtime (MSVCP140.dll and
VCRUNTIME140.dll), which Windows does not include, so a player without it would get no tracking.
Built like this it needs only what every Windows 10 and later has.

    python -I tools/build_onnxruntime.py <out>

Runs on Windows only, with git, CMake and the C++ build tools of Visual Studio 2022 or 2026. It
builds with the newest released one of those installed (2026 needs a CMake with its generator,
which 4.2 has).

The source is the commit Microsoft's NuGet package Microsoft.ML.OnnxRuntime 1.32.0 names as the
one it was built from (its .nuspec's <repository commit>). Microsoft's telemetry, which a build
includes from 1.29 unless told not to, is left out (--no_telemetry). The build
fetches its own dependencies, each checked against the SHA-1 in the source's cmake/deps.txt. It takes an hour or more, and is done once per user on a
machine, whatever checkout or worktree asks: the source, the build and the finished files go in
%LOCALAPPDATA%/headshot/ort-<commit>, and a finished build there is copied, not redone (a CI job
can cache that folder's `out`). A lock file there makes a second build wait for the first.
"""
import os
import platform
import shutil
import struct
import subprocess
import sys
import time
from pathlib import Path

VERSION = "1.32.0"
COMMIT = "fab30a46491a40f5e4c968b80e8a59acbbb91b53"
REMOTE = "https://github.com/microsoft/onnxruntime.git"
STAMP = f"{VERSION} static C runtime"
# The finished files, by the names they are shipped under.
FILES = ("onnxruntime.dll", "onnxruntime.LICENSE", "onnxruntime.ThirdPartyNotices.txt")
# (Not needed for a CPU build, and some of their paths are past Windows' 260 characters.)
SPARSE = ["/*", "!/onnxruntime/test/testdata/", "!/js/"]
GENERATORS = {"17": "Visual Studio 17 2022", "18": "Visual Studio 18 2026"}
# The C runtime's DLLs: an import of any of them means a player needs the Visual C++ runtime.
VC_RUNTIME = ("msvcp", "vcruntime", "concrt", "vccorlib")
# What ONNX Runtime's telemetry sends through.
HTTP = ("winhttp", "wininet")


def git(source: Path, *args: str) -> None:
    subprocess.run(["git", "-c", "core.longpaths=true", *args], cwd=source, check=True)


def imports(dll: Path) -> list[str]:
    """The DLLs a PE file imports, from its import and delay-load import directories."""
    data = dll.read_bytes()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        sys.exit(f"{dll} is not a PE file")
    sections_count = struct.unpack_from("<H", data, pe + 6)[0]
    optional_size = struct.unpack_from("<H", data, pe + 20)[0]
    optional = pe + 24
    if struct.unpack_from("<H", data, optional)[0] != 0x20B:
        sys.exit(f"{dll} is not a 64-bit PE file")
    import_rva = struct.unpack_from("<I", data, optional + 120)[0]
    delay_rva = struct.unpack_from("<I", data, optional + 216)[0]
    sections = []
    for i in range(sections_count):
        at = optional + optional_size + 40 * i
        size, rva, _, raw = struct.unpack_from("<IIII", data, at + 8)
        sections.append((rva, size, raw))

    def offset(rva: int) -> int:
        for start, size, raw in sections:
            if start <= rva < start + size:
                return raw + rva - start
        sys.exit(f"{dll}: an address outside every section")

    names = []
    # (directory, entry size, where in an entry the DLL name's address is)
    for rva, size, name_at in ((import_rva, 20, 12), (delay_rva, 32, 4)):
        if rva == 0:
            continue
        at = offset(rva)
        while name_rva := struct.unpack_from("<I", data, at + name_at)[0]:
            start = offset(name_rva)
            names.append(data[start:data.index(b"\0", start)].decode("ascii"))
            at += size
    return names


def fetch(source: Path) -> None:
    if (source / ".git").exists():
        got = subprocess.run(["git", "rev-parse", "HEAD"], cwd=source, capture_output=True, text=True)
        if got.returncode != 0:
            sys.exit(f"{source} has no commit checked out (a fetch stopped part way?): remove it and run again\n{got.stderr}")
        head = got.stdout.strip()
        if head == COMMIT:
            return
        sys.exit(f"{source} holds {head}, not {COMMIT}: move it aside and run again")
    source.mkdir(parents=True)
    git(source, "init", "-q")
    git(source, "remote", "add", "origin", REMOTE)
    git(source, "sparse-checkout", "set", "--no-cone", *SPARSE)
    git(source, "fetch", "-q", "--depth", "1", "origin", COMMIT)
    git(source, "checkout", "-q", COMMIT)


def generator() -> str:
    """The CMake generator for the newest Visual Studio installed with its C++ build tools."""
    vswhere = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft Visual Studio" / "Installer" / "vswhere.exe"
    if not vswhere.exists():
        sys.exit(f"{vswhere} is missing: install Visual Studio 2022 or 2026 with its C++ build tools")
    version = subprocess.run([
        str(vswhere), "-latest", "-version", "[17.0,19.0)", "-products", "*",
        "-requires", "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationVersion",
    ], stdout=subprocess.PIPE, text=True, check=True).stdout.strip()
    if not version:
        sys.exit("no released Visual Studio 2022 or 2026 with its C++ build tools is installed")
    return GENERATORS[version.split(".")[0]]


def check_imports(dll: Path) -> None:
    for what, prefixes in (("the Visual C++ runtime", VC_RUNTIME), ("Windows' HTTP client, so it has telemetry in it", HTTP)):
        needs = [name for name in imports(dll) if name.lower().startswith(prefixes)]
        if needs:
            sys.exit(f"{dll} imports {what}: {', '.join(needs)}")


def build(cache: Path) -> None:
    """Fetches and builds into cache, then puts the finished files in cache/out."""
    source, build_dir, done = cache / "src", cache / "build", cache / "out"
    fetch(source)
    built = build_dir / "Release" / "Release" / "onnxruntime.dll"
    if not built.exists():
        cmake_generator = generator()
        print(f"building ONNX Runtime {VERSION} with {cmake_generator}", flush=True)
        subprocess.run([
            # (Not -I: build.py imports its neighbours. The source is the pinned commit.)
            sys.executable, str(source / "tools" / "ci_build" / "build.py"),
            "--build_dir", str(build_dir), "--config", "Release", "--build_shared_lib", "--update", "--build",
            "--parallel", "4", "--skip_tests", "--skip_submodule_sync", "--no_telemetry", "--enable_msvc_static_runtime",
            "--compile_no_warning_as_error", "--cmake_generator", cmake_generator,
            "--cmake_extra_defines", "onnxruntime_BUILD_UNIT_TESTS=OFF", "CMAKE_POLICY_VERSION_MINIMUM=3.5",
        ], cwd=source, check=True)
    check_imports(built)
    # (Filled beside out and renamed, so a copy stopped part way is never taken for a finished one.)
    partial = cache / "out.partial"
    partial.mkdir(exist_ok=True)
    for got, name in zip((built, source / "LICENSE", source / "ThirdPartyNotices.txt"), FILES):
        shutil.copy2(got, partial / name)
    partial.rename(done)


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit("usage: python -I tools/build_onnxruntime.py <out>")
    if platform.system() != "Windows":
        sys.exit("ONNX Runtime for win32-x64 is built on Windows only")
    import msvcrt

    to = Path(sys.argv[1]) / "win32-x64"
    stamp = to / "onnxruntime.version"
    if (to / "onnxruntime.dll").exists() and stamp.exists() and stamp.read_text().strip() == STAMP:
        print(f"{to / 'onnxruntime.dll'}: ONNX Runtime {STAMP}, already there")
        return
    cache = Path(os.environ["LOCALAPPDATA"]) / "headshot" / f"ort-{COMMIT[:12]}"
    done = cache / "out"
    if not done.exists():
        cache.mkdir(parents=True, exist_ok=True)
        with open(cache / "lock", "a+b") as lock:
            for waited in range(10**9):
                try:
                    msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
                    break
                except OSError:
                    if waited == 0:
                        print(f"{cache}: another build of ONNX Runtime is running there; waiting for it")
                    time.sleep(10)
            if not done.exists():
                build(cache)
    check_imports(done / "onnxruntime.dll")
    # (Only the files written here are replaced: the folder holds others' too, such as the tracker.)
    to.mkdir(parents=True, exist_ok=True)
    for name in FILES:
        shutil.copy2(done / name, to / name)
    stamp.write_text(STAMP + "\n")
    print(f"{to / 'onnxruntime.dll'}: ONNX Runtime {STAMP}, from {done}, imports {', '.join(imports(done / 'onnxruntime.dll'))}")


if __name__ == "__main__":
    main()
