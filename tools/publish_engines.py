# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
"""Finishes a release on this machine. The tag's workflow makes its GitHub Release as a draft,
with the npm package, the Android library and the iOS engine library, and builds the Godot, Unity and C
library packages' macOS and Linux libraries as artifacts; this adds the packages, built and tested on a Windows machine
with the game engines, with those libraries put in, and the Claude Code plugin that installs them all:

- headshot-godot-<version>.zip: addons/headshot;
- headshot-unity-<version>.zip: com.itsloopyo.headshot, an embedded package;
- headshot-unreal-5.8-<version>.zip: Headshot, the built plugin;
- headshot-c-library-<version>.zip: headshot, the engine library with its C header, for a game on
  its own engine (those four from what `pixi run -e native godot-test`, `unity-test`,
  `unreal-test` and `c-library` built on this machine; with --local they have this machine's
  libraries only, and Unreal's always does);
- claude_plugin.zip: distribution/claude-plugin, whose skill gets release.json naming those four
  files and the draft's headshot-<version>.tgz, headshot-android-<version>.zip and headshot-ios-<version>.zip (with
  --local, as built in this checkout, the iOS one only on a Mac) by address and SHA-256, CHANGES.md with every release's notes and
  the models' licence, with plugin.json's version.

It checks every file GitHub serves against the one it has, publishes the release as the latest,
and checks that the address the README gives for the latest plugin serves it. Until then the
release is a draft, which consumers' bumps and that address do not see.

    python -I tools/publish_engines.py <tag>            (on a checkout of the tag, once its
                                                         release workflow has made the draft)
    python -I tools/publish_engines.py --local          (into release/engines only, at Cargo.toml's
                                                         version, the packages' addresses on this
                                                         disk, for a test run of the skill with
                                                         claude --plugin-dir; pixi run -e native
                                                         publish-engines-local builds them first)
    python -I tools/publish_engines.py --local --only <key>[,<key>...]
                                                        (the same with only those packages, as
                                                         release.json names them: godot, unity,
                                                         unreal, c, web, android, ios; tools/try_skill.py
                                                         builds one and runs this)
"""
import hashlib
import importlib.util
import json
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "release" / "engines"
SOURCE = "itsloopyo/headshot-runtime"
GODOT = ROOT / "engines" / "godot" / "project" / "addons" / "headshot"
UNITY = ROOT / "engines" / "unity" / "com.itsloopyo.headshot"
UNREAL = ROOT / "target" / "unreal" / "Headshot"
C_LIBRARY = ROOT / "target" / "c-library" / "headshot"
IOS = ROOT / "target" / "ios-engine" / "headshot" / "HeadshotEngine.framework"
PLUGIN = ROOT / "distribution" / "claude-plugin"
# (Where the plugin's one skill is, in the plugin: release.json, CHANGES.md and the models' licence go beside its
# SKILL.md, so the skill's folder is whole by itself, for an agent that is handed it without the plugin around it.)
SKILL = "skills/head-tracking"
PLUGIN_ZIP = "claude_plugin.zip"
# The platforms each package built here can have libraries for: the folder that holds them, and the name
# release.json gives the platform.
PLATFORMS = {
    "godot": {"bin/windows-x86_64": "windows-x86_64", "bin/macos-arm64": "macos-arm64", "bin/linux-x86_64": "linux-x86_64"},
    "unity": {"Plugins/Windows/x86_64": "windows-x86_64", "Plugins/macOS/arm64": "macos-arm64", "Plugins/Linux/x86_64": "linux-x86_64"},
    "unreal": {"Binaries/Win64": "windows-x86_64", "Binaries/Mac": "macos-arm64", "Binaries/Linux": "linux-x86_64"},
    "c": {"bin/windows-x86_64": "windows-x86_64", "bin/macos-arm64": "macos-arm64", "bin/linux-x86_64": "linux-x86_64"},
}
# The release workflow's artifacts with the other systems' libraries (release.yml's macos and linux jobs), by the name
# release.json gives the system. Each holds the folders PLATFORMS names for it, at their places in a checkout.
OTHER_SYSTEMS = {"macos-arm64": "engines-macos-arm64", "linux-x86_64": "engines-linux-x86_64"}
# What the release workflow puts in the draft (tools/release_assets.py refuses a release short of any of it): the folder in
# the archive that holds each thing, and the name release.json gives it. The npm package's are its native trackers
# and the Capacitor iOS plugin's library; the page's own tracker needs none.
CARRIED = {
    "web": {"package/dist/host/win32-x64/": "windows-x86_64", "package/dist/host/darwin-arm64/": "macos-arm64",
            "package/dist/ios/HeadshotFFI.xcframework/": "ios"},
    "android": {"jniLibs/arm64-v8a/": "android-arm64-v8a", "jniLibs/armeabi-v7a/": "android-armeabi-v7a"},
    "ios": {"headshot/HeadshotEngine.framework/": "ios"},
}
# Every package, by the key release.json gives it.
KEYS = ("godot", "unity", "unreal", "c", "web", "android", "ios")
# What each package is for, in release.json.
FOR = {
    "godot": "Godot 4.3 or later",
    "unity": "Unity 2021.3 or later",
    "unreal": "Unreal Engine 5.8",
    "c": "A game on its own engine: C, C++, C# or anything that calls C",
    "web": "Web pages and browser games, Electron apps, Capacitor iPhone and iPad apps (the npm package)",
    "android": "Native Android apps and games",
    "ios": "Native iPhone and iPad apps and games: the engine library with its C header",
}
DESCRIPTION = ("Adds Headshot webcam head tracking to a game, or upgrades or checks it: Godot, Unity and Unreal "
               "projects, web games, Electron apps, games on their own engine, and iPhone, iPad and Android apps. "
               "The plugin is under the Headshot Runtime Licence; the Headshot models it installs are under the "
               "Headshot Model Licence, and "
               "GeoCalib's camera tilt net under CC BY 4.0.")


def fail(message: str) -> None:
    sys.exit(f"publish_engines: {message}")


def run(*args: str, cwd: Path = ROOT) -> str:
    done = subprocess.run(args, cwd=cwd, capture_output=True, text=True, encoding="utf-8")
    if done.returncode != 0:
        fail(f"{' '.join(args)} failed ({done.returncode}):\n{done.stdout}{done.stderr}")
    return done.stdout.strip()


def release_assets():
    spec = importlib.util.spec_from_file_location("release_assets", ROOT / "tools" / "release_assets.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def fresh(path: Path) -> Path:
    if path.exists():
        shutil.rmtree(path)
    path.mkdir(parents=True)
    return path


def write_zip(path: Path, entries: list[tuple[Path, str]], extra: dict[str, str]) -> None:
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for source, name in entries:
            z.write(source, name)
        for name, text in extra.items():
            z.writestr(name, text)


def tree(base: Path, under: str, skip=lambda p: False) -> list[tuple[Path, str]]:
    return [(f, f"{under}/{f.relative_to(base).as_posix()}") for f in sorted(base.rglob("*")) if f.is_file() and not skip(f)]


def platforms(engine: str, base: Path, version: str) -> list[str]:
    found = [(folder, name) for folder, name in PLATFORMS[engine].items() if (base / folder).is_dir()]
    if not found:
        fail(f"the {engine} package at {base} has libraries for no platform: build it first")
    # (Godot's and Unity's builds rebuild only this machine's folder; one left from another version's build would
    # ship an old library beside new models. Unreal's BuildPlugin output and the C library package are made afresh
    # each time.)
    if engine in ("godot", "unity"):
        for folder, name in found:
            stamp = base / folder / "version.txt"
            built = stamp.read_text(encoding="utf-8").strip() if stamp.exists() else "an unknown version"
            if built != version:
                fail(f"the {engine} package's {name} libraries were built at {built}, not {version}: build them again or take {(base / folder).relative_to(ROOT).as_posix()} out")
    return [name for _, name in found]


def add_other_systems(tag: str, version: str) -> None:
    """Puts the macOS and Linux libraries the tag's release workflow built into the Godot, Unity and C library packages
    built here."""
    runs = json.loads(run("gh", "run", "list", "-R", SOURCE, "--workflow", "release.yml", "--branch", tag, "--event", "push",
                          "--limit", "1", "--json", "databaseId,headSha"))
    if not runs or runs[0]["headSha"] != run("git", "rev-parse", "HEAD"):
        fail(f"there is no release workflow run for {tag} at this commit: the macOS and Linux libraries come from it")
    got = fresh(OUT / "other-systems")
    run("gh", "run", "download", str(runs[0]["databaseId"]), "-R", SOURCE, "--dir", str(got), *(a for name in OTHER_SYSTEMS.values() for a in ("-n", name)))
    for system, artifact in OTHER_SYSTEMS.items():
        for engine, base in (("godot", GODOT), ("unity", UNITY), ("c", C_LIBRARY)):
            built = got / artifact / base.relative_to(ROOT)
            folder = next(f for f, name in PLATFORMS[engine].items() if name == system)
            if not (built / folder).is_dir():
                fail(f"the workflow's {artifact} has no {engine} libraries")
            if engine == "c":
                # (Only this package's version is written once for the whole of it: platforms() checks the others'.)
                if (built / "version.txt").read_text(encoding="utf-8").strip() != version:
                    fail(f"the workflow's {artifact} was not built at {version}")
                # (The Core ML nets, which only a Mac makes.)
                for net in sorted((built / "models").glob("*/*.mlpackage")):
                    shutil.copytree(net, base / net.relative_to(built), dirs_exist_ok=True)
            if (base / folder).exists():
                shutil.rmtree(base / folder)
            shutil.copytree(built / folder, base / folder)
            if engine == "unity":
                # (Unity wants a .meta beside each folder: Plugins/macOS's and Plugins/macOS/arm64's.)
                for part in (Path(folder), Path(folder).parent):
                    meta = part.with_name(part.name + ".meta")
                    shutil.copy2(built / meta, base / meta)


def check_built(version: str, keys: list[str]) -> None:
    # (Each build writes the version it was built at, so a package left from another version's build is refused.)
    stamps = {
        "godot": GODOT / "version.txt",
        "unity": UNITY / "Plugins" / "version.txt",
        "unreal": UNREAL / "Headshot.uplugin",
        "c": C_LIBRARY / "version.txt",
    }
    for engine, stamp in stamps.items():
        if engine not in keys:
            continue
        if not stamp.exists():
            fail(f"{stamp.relative_to(ROOT).as_posix()} is missing: build the {engine} package first")
        text = stamp.read_text(encoding="utf-8")
        built = json.loads(text)["VersionName"] if stamp.suffix == ".uplugin" else text.strip()
        if built != version:
            fail(f"the {engine} package was built at {built}, not {version}: build it from this checkout first")
    licences = {
        "godot": (GODOT / "models" / "headshot" / "LICENSE", GODOT / "models" / "geocalib" / "LICENSE"),
        "unity": (UNITY / "Runtime" / "Resources" / "Headshot" / "headshot" / "LICENSE.txt", UNITY / "Runtime" / "Resources" / "Headshot" / "geocalib" / "LICENSE.txt"),
        "unreal": (UNREAL / "Models" / "headshot" / "LICENSE", UNREAL / "Models" / "geocalib" / "LICENSE"),
        "c": (C_LIBRARY / "models" / "headshot" / "LICENSE", C_LIBRARY / "models" / "geocalib" / "LICENSE"),
    }
    for needed in (f for engine, files in licences.items() if engine in keys for f in files):
        if not needed.exists():
            fail(f"{needed.relative_to(ROOT).as_posix()} is missing: build the packages first")


def unity_readme_meta() -> str:
    # (As tools/unity_package.py makes each file's: the same GUID for the same path in every build.)
    guid = hashlib.md5(b"README.md").hexdigest()
    return (f"fileFormatVersion: 2\nguid: {guid}\nTextScriptImporter:\n  externalObjects: {{}}\n"
            "  userData: \n  assetBundleName: \n  assetBundleVariant: \n")


def entry(key: str, path: Path, address, found: list[str]) -> dict:
    return {"file": path.name, "url": address(path.name), "sha256": sha256(path), "bytes": path.stat().st_size, "platforms": found, "for": FOR[key]}


def packages(version: str, address, keys: list[str]) -> dict:
    readme = lambda engine: (ROOT / "engines" / engine / "README.md").read_text(encoding="utf-8")
    c_library = lambda name: (ROOT / "distribution" / "c-library" / name).read_text(encoding="utf-8")
    made = {
        # (Not the copies of its libraries Godot can leave beside them, "~" before the name.)
        "godot": (f"headshot-godot-{version}.zip", GODOT, tree(GODOT, "addons/headshot", lambda f: f.name.startswith("~")), {"addons/headshot/README.md": readme("godot")}),
        # (Without the package's own tests. Unity compiles an embedded package's tests into the project it is in, and
        # these need the Test Framework and Unity UI packages, which a game may not have.)
        "unity": (f"headshot-unity-{version}.zip", UNITY, tree(UNITY, "com.itsloopyo.headshot", lambda f: f.relative_to(UNITY).parts[0] in ("Tests", "Tests.meta")),
                  {"com.itsloopyo.headshot/README.md": readme("unity"), "com.itsloopyo.headshot/README.md.meta": unity_readme_meta()}),
        # (Without the debug symbols, which only a debugger reads.)
        "unreal": (f"headshot-unreal-5.8-{version}.zip", UNREAL, tree(UNREAL, "Headshot", lambda f: f.suffix == ".pdb"), {"Headshot/README.md": readme("unreal")}),
        "c": (f"headshot-c-library-{version}.zip", C_LIBRARY, tree(C_LIBRARY, "headshot"),
              {"headshot/README.md": c_library("README.md"), "headshot/example.c": c_library("example.c")}),
    }
    release = {}
    for engine, (name, base, entries, extra) in made.items():
        if engine not in keys:
            continue
        path = OUT / name
        write_zip(path, entries, extra)
        release[engine] = entry(engine, path, address, platforms(engine, base, version))
        print(f"publish_engines: wrote {path.relative_to(ROOT).as_posix()}")
    return release


def carried(key: str, version: str, local: bool, address, assets) -> dict:
    """The npm package ("web"), the Android library ("android") or the iOS engine library ("ios"): the file the release workflow put in the draft, or with
    `local` the one tools/release_assets.py makes from what this checkout has built."""
    name, needs, make = {
        "web": (f"headshot-{version}.tgz", ROOT / "packages" / "headshot" / "dist" / "index.js", assets.npm_tarball),
        "android": (f"headshot-android-{version}.zip", ROOT / "android" / "build" / "licenses" / "rust", assets.android_zip),
        "ios": (f"headshot-ios-{version}.zip", IOS, assets.ios_zip),
    }[key]
    path = OUT / name
    if local:
        if not needs.exists():
            fail(f"{needs.relative_to(ROOT).as_posix()} is missing: pixi run -e native publish-engines-local builds it first")
        make(version, OUT)
    else:
        run("gh", "release", "download", f"v{version}", "-R", SOURCE, "--pattern", name, "--dir", str(OUT), "--clobber")
    if key == "web":
        with tarfile.open(path) as archive:
            names = archive.getnames()
            # (The skill reads a project's installed version from the copy of this file it puts beside index.js.)
            packaged = json.load(archive.extractfile("package/package.json"))["version"]
        if packaged != version:
            fail(f"{name}'s package.json says version {packaged}, not {version}")
    else:
        with zipfile.ZipFile(path) as archive:
            names = archive.namelist()
    found = [name for folder, name in CARRIED[key].items() if any(n.startswith(folder) for n in names)]
    needed = list(CARRIED[key].values())
    if local and key == "web":
        # (A local npm package has the native tracker the native task built on this machine, and no other.)
        systems = {"Windows": "windows-x86_64", "Darwin": "macos-arm64"}
        if platform.system() not in systems:
            fail(f"a release's npm package carries native trackers for Windows and macOS only, so a local one is made on those, not on {platform.system()}")
        needed = [systems[platform.system()]]
    missing = [p for p in needed if p not in found]
    if missing:
        fail(f"{name} has nothing for {', '.join(missing)}")
    print(f"publish_engines: wrote {path.relative_to(ROOT).as_posix()}")
    return entry(key, path, address, found)


def changes(tag: str, assets) -> str:
    tags = [t for t in run("git", "tag", "--list", "v*.*.*", "--merged", tag).splitlines() if re.fullmatch(r"v\d+\.\d+\.\d+", t)]
    tags.sort(key=lambda t: tuple(int(n) for n in t[1:].split(".")), reverse=True)
    text = "# Headshot releases, newest first\n"
    for each in tags:
        body = re.sub(r"^## ", "### ", assets.notes_text(each), flags=re.M)
        text += f"\n## {each}\n\n{body}"
    return text


def latest_plugin() -> str:
    """GitHub's address for the plugin of whichever release is the latest: what the README tells a developer to start
    Claude Code with."""
    return f"https://github.com/{SOURCE}/releases/latest/download/{PLUGIN_ZIP}"


def validate(folder: Path, what: str) -> None:
    validated = subprocess.run(["claude", "plugin", "validate", str(folder)], capture_output=True, text=True, encoding="utf-8")
    if validated.returncode != 0:
        fail(f"claude plugin validate refused the {what}:\n{validated.stdout}{validated.stderr}")


def claude_plugin(version: str, tag: str, release: dict, local: bool, assets) -> Path:
    staged = OUT / "claude-plugin"
    if staged.exists():
        shutil.rmtree(staged)
    shutil.copytree(PLUGIN, staged)
    skill = staged / SKILL
    (staged / ".claude-plugin").mkdir()
    (staged / ".claude-plugin" / "plugin.json").write_text(json.dumps({
        "name": "headshot",
        "version": version,
        "description": DESCRIPTION,
        "author": {"name": "itsloopyo"},
        "homepage": f"https://github.com/{SOURCE}",
        "license": "LicenseRef-Headshot-Runtime",
    }, indent=2) + "\n", encoding="utf-8")
    # (Where a newer release is looked for, and its plugin got. A local build has no release to look for.)
    newer = {"downloads": None, "latest": None, "plugin_latest": None} if local else {
        "downloads": f"https://github.com/{SOURCE}/releases",
        "latest": f"https://api.github.com/repos/{SOURCE}/releases/latest",
        "plugin_latest": latest_plugin(),
    }
    (skill / "release.json").write_text(json.dumps({"version": version, "tag": tag, **newer, "packages": release}, indent=2) + "\n", encoding="utf-8")
    (skill / "CHANGES.md").write_text(changes(tag, assets), encoding="utf-8")
    shutil.copy2(ROOT / "models" / "headshot" / "LICENSE", skill / "MODELS-LICENSE.txt")
    shutil.copy2(ROOT / "LICENSE", staged / "LICENSE")
    validate(staged, "plugin")
    path = OUT / PLUGIN_ZIP
    write_zip(path, tree(staged, "."), {})
    print(f"publish_engines: wrote {path.relative_to(ROOT).as_posix()}")
    return path


def check_publishable(tag: str) -> None:
    if platform.system() != "Windows":
        fail(f"a release's engine packages are built and tested on Windows, and this is {platform.system()}: --local makes this machine's")
    at = subprocess.run(["git", "describe", "--exact-match", "--tags", "HEAD"], cwd=ROOT, capture_output=True, text=True, encoding="utf-8").stdout.strip()
    if at != tag:
        fail(f"this checkout is not at {tag}: check the tag out, build, then publish")
    if run("git", "status", "--porcelain", "--untracked-files=no"):
        fail("this checkout has changes: publish from a clean checkout of the tag")
    shown = subprocess.run(["gh", "release", "view", tag, "-R", SOURCE, "--json", "isDraft"], capture_output=True, text=True, encoding="utf-8")
    if shown.returncode != 0 and "release not found" in shown.stderr:
        fail(f"{SOURCE} has no release {tag} yet: its release workflow makes the draft, so wait for it to finish")
    if shown.returncode != 0:
        fail(f"could not see {SOURCE}'s release {tag}: {shown.stderr.strip()}")
    if not json.loads(shown.stdout)["isDraft"]:
        fail(f"{SOURCE}'s release {tag} is already published, and a published release is never changed: cut the next one")


def notes_head(tag: str, plugin_zip: Path) -> str:
    """What a release's notes open with: how to put it in a game, written so that a coding agent handed the
    release's address can act on it, and what the downloads are licensed under."""
    plugin = f"https://github.com/{SOURCE}/releases/download/{tag}/{PLUGIN_ZIP}"
    return (f"**Add Headshot to a game, or upgrade it, with Claude Code.** From the game's folder, start it with "
            f"`claude --plugin-url {plugin}` and ask it to add or upgrade head tracking. With another coding agent, or "
            f"in a session already running: download `{PLUGIN_ZIP}` from this release (SHA-256 `{sha256(plugin_zip)}`), "
            f"unpack it outside the project, and follow `{SKILL}/SKILL.md` in it. It says everything it will change "
            f"before it changes anything.\n\n"
            f"The Headshot models in these downloads are under the Headshot Model Licence "
            f"(https://github.com/{SOURCE}/blob/{tag}/models/headshot/LICENSE). The camera tilt net in the "
            f"geocalib models folder is GeoCalib's, under CC BY 4.0, with its licence beside it. The code is "
            f"under the Headshot Runtime Licence (https://github.com/{SOURCE}/blob/{tag}/LICENSE). Neither may go in a clone, port or remake of someone else's "
            f"game made without their permission.\n\n")


def publish(tag: str, files: list[Path], notes: str) -> None:
    notes_file = OUT / "notes.md"
    notes_file.write_text(notes_head(tag, OUT / PLUGIN_ZIP) + notes, encoding="utf-8")
    # (--clobber: the release is still a draft, so a run that stopped part way is run again over it.)
    run("gh", "release", "upload", tag, "-R", SOURCE, "--clobber", *map(str, files))
    served = fresh(OUT / "served")
    run("gh", "release", "download", tag, "-R", SOURCE, "--dir", str(served))
    for f in files:
        if not (served / f.name).exists() or sha256(served / f.name) != sha256(f):
            fail(f"GitHub serves {f.name} other than as it is here. The release {tag} is left a draft: look at it and run again")
    run("gh", "release", "edit", tag, "-R", SOURCE, "--notes-file", str(notes_file), "--draft=false", "--latest")
    # (The README tells a developer to start Claude Code with this address, and every skill out there tells its user to
    # upgrade with it.)
    done = f"The release {tag} is published as the latest: find out what GitHub serves at that address before telling anyone to use it"
    try:
        with urllib.request.urlopen(latest_plugin(), timeout=120) as answer:
            latest = hashlib.sha256(answer.read()).hexdigest()
    except OSError as error:  # (URLError is one, and so is a timeout or a reset while reading.)
        fail(f"{latest_plugin()} could not be fetched: {error}. {done}")
    if latest != sha256(OUT / PLUGIN_ZIP):
        fail(f"{latest_plugin()} does not serve the release {tag}'s {PLUGIN_ZIP}: it gave SHA-256 {latest}, not "
             f"{sha256(OUT / PLUGIN_ZIP)}. GitHub can take a moment to move that address to a new release. {done}")
    print(f"publish_engines: published https://github.com/{SOURCE}/releases/tag/{tag} as the latest release, and "
          f"{latest_plugin()} serves its plugin")


def main() -> None:
    args = sys.argv[1:]
    usage = "usage: python -I tools/publish_engines.py <tag> | --local [--only <key>[,<key>...]]"
    keys = list(KEYS)
    if "--only" in args:
        at = args.index("--only")
        if "--local" not in args or at + 1 == len(args):
            sys.exit(usage)
        keys = args[at + 1].split(",")
        if any(k not in KEYS for k in keys) or len(set(keys)) != len(keys):
            sys.exit(f"publish_engines: --only takes packages from {', '.join(KEYS)}, each once, not {args[at + 1]}")
        del args[at:at + 2]
    local = "--local" in args
    if local and keys == list(KEYS) and not IOS.exists():
        print("publish_engines: leaving the iOS engine library out: a Mac builds it (pixi run -e native ios-engine-lib)")
        keys.remove("ios")
    args = [a for a in args if a != "--local"]
    if len(args) != (0 if local else 1):
        sys.exit(usage)
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    tag = f"v{version}" if local else args[0]
    if tag != f"v{version}":
        fail(f"the tag {tag} is not Cargo.toml's version, {version}")
    if not local:
        check_publishable(tag)
    check_built(version, keys)
    OUT.mkdir(parents=True, exist_ok=True)
    if not local:
        add_other_systems(tag, version)
    address = (lambda name: (OUT / name).as_uri()) if local else (lambda name: f"https://github.com/{SOURCE}/releases/download/{tag}/{name}")
    assets = release_assets()
    release = packages(version, address, keys)
    for key in CARRIED:
        if key in keys:
            release[key] = carried(key, version, local, address, assets)
    plugin_zip = claude_plugin(version, tag, release, local, assets)
    if local:
        print(f"publish_engines: try it with claude --plugin-dir {(OUT / 'claude-plugin').as_posix()}")
        return
    publish(tag, [OUT / release[k]["file"] for k in ("godot", "unity", "unreal", "c")] + [plugin_zip], assets.notes_text(tag))


if __name__ == "__main__":
    main()
