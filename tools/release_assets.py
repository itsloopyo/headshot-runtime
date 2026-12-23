# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
"""The files a GitHub Release carries, into release/, from what `pixi run package` and
`pixi run android-lib` left:

- headshot-<version>.tgz: the npm package, in npm's own tarball layout, so an app installs it
  with `npm install <url or path of the .tgz>`;
- headshot-android-<version>.zip: the Android library (jniLibs, the Kotlin sources, the models,
  the licences and distribution/android's README, which says how to use them);
- headshot-ios-<version>.zip: the engine library for a native iPhone or iPad app (what `pixi run -e native
  ios-engine-lib` left, with distribution/ios's README). Made by itself on a Mac with --ios, and for a release
  already there, from the workflow's macOS job: a zip keeps the framework's file modes, and a job's artifact does not;
- notes.md: the release notes, from the commits since the last tag. A commit whose body has a
  line starting "Breaking:" is listed under "Breaking changes" with that line, and one with a
  line starting "Default:" (a changed default) under "Changed defaults";
- pages/: the demo as a static site for GitHub Pages, `demo` beside `dist` as the demo expects,
  without the native trackers and the iOS library, which a browser never loads.

    python -I tools/release_assets.py <tag>
    python -I tools/release_assets.py --ios
"""
import json
import shutil
import subprocess
import sys
import tarfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGE = ROOT / "packages" / "headshot"
OUT = ROOT / "release"
ANDROID_MODELS = ("headshot/head-localizer.onnx", "headshot/head-landmarks.onnx", "headshot/pose-c5-int8conv.onnx", "headshot/LICENSE")


def git(*args: str) -> str:
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout.strip()


def plain(info: tarfile.TarInfo) -> tarfile.TarInfo:
    # (The native programs come from other jobs as artifacts, which do not keep the executable
    # bit, so it is set here from the name.)
    name = info.name.rsplit("/", 1)[-1]
    info.mode = 0o755 if name in ("headshot-tracker", "headshot-vision") else 0o644
    info.uid = info.gid = 0
    info.uname = info.gname = ""
    return info


def npm_tarball(version: str, out: Path = OUT) -> Path:
    path = out / f"headshot-{version}.tgz"
    with tarfile.open(path, "w:gz") as tar:
        tar.add(PACKAGE / "package.json", arcname="package/package.json", filter=plain)
        for f in sorted((PACKAGE / "dist").rglob("*")):
            if f.is_file():
                tar.add(f, arcname=f"package/{f.relative_to(PACKAGE).as_posix()}", filter=plain)
    return path


def android_zip(version: str, out: Path = OUT) -> Path:
    path = out / f"headshot-android-{version}.zip"
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for base, under in ((ROOT / "android" / "build", ""), (ROOT / "android" / "kotlin", "kotlin/")):
            for f in sorted(base.rglob("*")):
                if f.is_file():
                    z.write(f, under + f.relative_to(base).as_posix())
        for name in ANDROID_MODELS:
            z.write(ROOT / "models" / name, f"models/{name}")
        z.write(ROOT / "distribution" / "android" / "README.md", "README.md")
        # (What an upgrade reads to know which version an app has.)
        z.writestr("version.txt", version + "\n")
    return path


def ios_zip(version: str, out: Path = OUT) -> Path:
    built = ROOT / "target" / "ios-engine" / "headshot"
    at = (built / "version.txt").read_text(encoding="utf-8").strip() if (built / "version.txt").exists() else None
    if at != version:
        sys.exit(f"release_assets: {built.relative_to(ROOT).as_posix()} was built at {at}, not {version}: pixi run -e native ios-engine-lib builds it")
    out.mkdir(parents=True, exist_ok=True)
    path = out / f"headshot-ios-{version}.zip"
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for f in sorted(built.rglob("*")):
            if f.is_file():
                z.write(f, f"headshot/{f.relative_to(built).as_posix()}")
        z.write(ROOT / "distribution" / "ios" / "README.md", "headshot/README.md")
    return path


def notes(tag: str) -> Path:
    path = OUT / "notes.md"
    path.write_text(notes_text(tag), encoding="utf-8")
    return path


def notes_text(tag: str) -> str:
    previous = subprocess.run(["git", "describe", "--tags", "--abbrev=0", f"{tag}^"], cwd=ROOT, capture_output=True, text=True)
    if previous.returncode == 0:
        span = f"{previous.stdout.strip()}..{tag}"
    elif "No tags can describe" in previous.stderr or "No names found" in previous.stderr:
        # The first release: every commit up to it. An earlier release's commit with no tag here
        # is a tag never pushed or not fetched, and these notes would be all of history.
        released = [s for s in git("log", "--format=%s", f"{tag}^").splitlines() if s.startswith("chore: release v")]
        if released:
            sys.exit(f"release_assets: no tag before {tag}, though its history has \"{released[0]}\": push or fetch that tag")
        span = tag
    else:
        sys.exit(f"release_assets: git describe {tag}^ failed: {previous.stderr.strip()}")
    marked: dict[str, list[str]] = {"Breaking:": [], "Default:": []}
    changes = []
    for commit in git("log", "--reverse", "--format=%H", span).splitlines():
        subject = git("log", "-1", "--format=%s", commit)
        if subject == f"chore: release {tag}":
            continue
        changes.append(f"- {subject}")
        for line in git("log", "-1", "--format=%b", commit).splitlines():
            for mark, lines in marked.items():
                if line.strip().startswith(mark):
                    lines.append(f"- {line.strip()[len(mark):].strip()}")
    text = ""
    for heading, mark in (("Breaking changes", "Breaking:"), ("Changed defaults", "Default:")):
        if marked[mark]:
            text += f"## {heading}\n\n" + "\n".join(marked[mark]) + "\n\n"
    text += "## Changes\n\n" + "\n".join(changes) + "\n"
    return text


def pages_site() -> Path:
    path = OUT / "pages"
    if path.exists():
        shutil.rmtree(path)
    shutil.copytree(PACKAGE / "demo", path / "demo")
    shutil.copytree(PACKAGE / "dist", path / "dist", ignore=lambda folder, _: ("host", "ios") if Path(folder) == PACKAGE / "dist" else ())
    (path / "index.html").write_text(
        '<!doctype html>\n<meta charset="utf-8">\n<title>Headshot demo</title>\n'
        '<meta http-equiv="refresh" content="0; url=demo/">\n<a href="demo/">Headshot demo</a>\n',
        encoding="utf-8",
    )
    return path


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit("usage: python -I tools/release_assets.py <tag> | --ios")
    if sys.argv[1] == "--ios":
        made = ios_zip(tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"])
        print(f"release_assets: wrote {made.relative_to(ROOT).as_posix()}")
        return
    tag = sys.argv[1]
    version = json.loads((PACKAGE / "package.json").read_text(encoding="utf-8"))["version"]
    if tag != f"v{version}":
        sys.exit(f"release_assets: the tag {tag} is not package.json's version, {version}")
    crates = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    if crates != version:
        sys.exit(f"release_assets: Cargo.toml's version, {crates}, is not package.json's, {version}")
    # (The package's build only logs what it did not find, so a release missing a part is refused here.)
    dist = PACKAGE / "dist"
    needed = [
        dist / "index.js",
        dist / "host" / "darwin-arm64" / "headshot-tracker",
        dist / "host" / "darwin-arm64" / "headshot-vision",
        dist / "host" / "darwin-arm64" / "libonnxruntime.dylib",
        dist / "host" / "darwin-arm64" / "headshot" / "pose-c5-b4.mlpackage",
        dist / "host" / "darwin-arm64" / "headshot" / "pose-c5-b1.mlpackage",
        dist / "host" / "darwin-arm64" / "headshot" / "head-localizer.mlpackage",
        dist / "host" / "darwin-arm64" / "headshot" / "head-landmarks.mlpackage",
        dist / "host" / "darwin-arm64" / "headshot" / "LICENSE",
        dist / "host" / "darwin-arm64" / "geocalib" / "geocalib-pinhole-544x320.mlpackage",
        dist / "host" / "darwin-arm64" / "geocalib" / "geocalib-pinhole-416x320.mlpackage",
        dist / "host" / "darwin-arm64" / "geocalib" / "LICENSE",
        dist / "host" / "win32-x64" / "headshot-tracker.exe",
        dist / "host" / "win32-x64" / "onnxruntime.dll",
        dist / "ios" / "HeadshotFFI.xcframework",
        dist / "ios" / "licenses" / "rust",
        ROOT / "android" / "build" / "jniLibs" / "arm64-v8a" / "libheadshot_jni.so",
        ROOT / "android" / "build" / "jniLibs" / "armeabi-v7a" / "libheadshot_jni.so",
        OUT / f"headshot-ios-{version}.zip",
    ]
    missing = [p.relative_to(ROOT).as_posix() for p in needed if not p.exists()]
    if missing:
        sys.exit("release_assets: the release would be missing:\n  " + "\n  ".join(missing))
    OUT.mkdir(exist_ok=True)
    for made in (npm_tarball(version), android_zip(version), notes(tag), pages_site()):
        print(f"release_assets: wrote {made.relative_to(ROOT).as_posix()}")


if __name__ == "__main__":
    main()
