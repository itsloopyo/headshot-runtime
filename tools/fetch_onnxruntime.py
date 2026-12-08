# SPDX-License-Identifier: MIT
# Copyright (c) 2026 itsloopyo
"""ONNX Runtime's shared library for this machine, from Microsoft's NuGet package, into
<out>/<platform>/: the native tracker loads it at run time (crates/headshot-ort), and the
package ships it beside the tracker. The package is checked against the digest written here.

    python -I tools/fetch_onnxruntime.py <out> [platform]

Platforms: darwin-arm64, linux-x64, linux-arm64 (Node's names). The package has no library for a
Mac with an Intel processor. win32-x64 is built from source instead, on Windows only, with the C
runtime linked in (tools/build_onnxruntime.py): the package's library needs the Visual C++
runtime, which Windows does not include.
"""
import hashlib
import io
import shutil
import subprocess
import sys
import urllib.request
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from native_bundle import this_platform  # noqa: E402

VERSION = "1.26.0"
# One package holds every platform's library.
PACKAGE = f"https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/{VERSION}/microsoft.ml.onnxruntime.{VERSION}.nupkg"
SHA256 = "50cc3772668f04b8373ad65a36793f94699bc4e818f6e691fc68f1578c38ce42"
# platform: (the library inside the package, the name it is shipped under)
LIBRARIES = {
    "darwin-arm64": ("runtimes/osx-arm64/native/libonnxruntime.dylib", "libonnxruntime.dylib"),
    "linux-x64": ("runtimes/linux-x64/native/libonnxruntime.so", "libonnxruntime.so"),
    "linux-arm64": ("runtimes/linux-arm64/native/libonnxruntime.so", "libonnxruntime.so"),
}


def main() -> None:
    out = Path(sys.argv[1])
    plat = sys.argv[2] if len(sys.argv) > 2 else this_platform()
    if plat == "win32-x64":
        subprocess.run([sys.executable, "-I", str(Path(__file__).resolve().parent / "build_onnxruntime.py"), str(out)], check=True)
        return
    if plat not in LIBRARIES:
        sys.exit(f"{plat}: no ONNX Runtime library for it (there are: {', '.join(LIBRARIES)}, and win32-x64 built on Windows)")
    inside, name = LIBRARIES[plat]
    to = out / plat
    target = to / name
    stamp = to / "onnxruntime.version"
    if target.exists() and stamp.exists() and stamp.read_text().strip() == VERSION:
        print(f"{target}: ONNX Runtime {VERSION}, already there")
        return
    with urllib.request.urlopen(PACKAGE, timeout=60) as r:
        data = r.read()
    got = hashlib.sha256(data).hexdigest()
    if got != SHA256:
        sys.exit(f"{PACKAGE}: sha256 {got}, not the {SHA256} written here")
    # A NuGet package is a zip.
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        lib, licence, notices = z.read(inside), z.read("LICENSE"), z.read("ThirdPartyNotices.txt")
    if to.exists():
        build = Path(__file__).resolve().parent.parent / "packages" / "headshot" / "build"
        assert to.resolve().is_relative_to(build), f"{to} is not in {build}"
        shutil.rmtree(to)
    to.mkdir(parents=True)
    target.write_bytes(lib)
    (to / "onnxruntime.LICENSE").write_bytes(licence)
    (to / "onnxruntime.ThirdPartyNotices.txt").write_bytes(notices)
    stamp.write_text(VERSION + "\n")
    print(f"{target}: ONNX Runtime {VERSION} ({len(lib)} bytes)")


main()
