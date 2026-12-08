# SPDX-License-Identifier: MIT
# Copyright (c) 2026 itsloopyo
"""Cuts a release: runs the whole suite, bumps the version the npm package and the crates share,
commits that, tags it vX.Y.Z and pushes main and the tag. The tag starts
.github/workflows/release.yml, which builds everything and makes the GitHub Release as a draft;
`pixi run -e native publish-engines vX.Y.Z` then adds the engine packages and the plugin, and
publishes it.

    pixi run release patch|minor|major
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CARGO = ROOT / "Cargo.toml"
LOCK = ROOT / "Cargo.lock"
PACKAGE = ROOT / "packages" / "headshot" / "package.json"
UNITY = ROOT / "engines" / "unity" / "com.itsloopyo.headshot" / "package.json"
UPLUGIN = ROOT / "engines" / "unreal" / "Headshot" / "Headshot.uplugin"


def fail(message: str) -> None:
    sys.exit(f"release: {message}")


def git(*args: str) -> str:
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout.strip()


def replaced_once(path: Path, pattern: str, replacement: str) -> str:
    new, count = re.subn(pattern, replacement, path.read_text(encoding="utf-8"), count=1, flags=re.MULTILINE)
    if count != 1:
        fail(f"{path.name}: found no {pattern!r} to change")
    return new


def main() -> None:
    if len(sys.argv) != 2 or sys.argv[1] not in ("major", "minor", "patch"):
        fail("say which part to bump: pixi run release patch|minor|major")
    bump = sys.argv[1]

    if git("rev-parse", "--abbrev-ref", "HEAD") != "main":
        fail("releases are cut from main")
    if git("status", "--porcelain"):
        fail("the working tree has changes: commit them first")
    git("fetch", "origin", "main", "--tags")
    if git("rev-parse", "HEAD") != git("rev-parse", "origin/main"):
        fail("main is not the same as origin/main: pull or push first")
    if subprocess.run(["git", "check-ignore", "-q", ".lab/x"], cwd=ROOT).returncode != 0:
        fail(".lab/ is not in .gitignore")
    if git("ls-files", ".lab"):
        fail(".lab content is tracked in git: it must come out of the history before anything is pushed")

    cargo_version = re.search(r'^\[workspace\.package\]\nversion = "(\d+)\.(\d+)\.(\d+)"', CARGO.read_text(encoding="utf-8"), re.MULTILINE)
    package_version = re.search(r'^  "version": "([^"]+)"', PACKAGE.read_text(encoding="utf-8"), re.MULTILINE)
    if not cargo_version or not package_version:
        fail("could not read the version from Cargo.toml or packages/headshot/package.json")
    current = ".".join(cargo_version.groups())
    if package_version.group(1) != current:
        fail(f"Cargo.toml says {current} and package.json says {package_version.group(1)}: make them agree first")
    unity_version = re.search(r'^  "version": "([^"]+)"', UNITY.read_text(encoding="utf-8"), re.MULTILINE)
    plugin_version = re.search(r'^\t"VersionName": "([^"]+)"', UPLUGIN.read_text(encoding="utf-8"), re.MULTILINE)
    for path, found in ((UNITY, unity_version), (UPLUGIN, plugin_version)):
        if not found or found.group(1) != current:
            fail(f"{path.relative_to(ROOT)} does not say {current}: make it agree first")
    major, minor, patch = map(int, cargo_version.groups())
    major, minor, patch = {"major": (major + 1, 0, 0), "minor": (major, minor + 1, 0), "patch": (major, minor, patch + 1)}[bump]
    version = f"{major}.{minor}.{patch}"
    tag = f"v{version}"
    if git("tag", "--list", tag):
        fail(f"{tag} already exists")
    # (The release workflow's notes run from the last release's tag, read from GitHub: without it there,
    # they would run from an older one and carry two releases, or with none, fail after the tag was pushed.)
    if git("log", "--format=%s", "--fixed-strings", f"--grep=chore: release v{current}", "HEAD"):
        on_github = subprocess.run(["git", "ls-remote", "--exit-code", "--tags", "origin", f"refs/tags/v{current}"], cwd=ROOT, capture_output=True, text=True)
        # (2 is ls-remote's "no such ref"; anything else is a failure to ask, said as it is.)
        if on_github.returncode == 2:
            fail(f"v{current} is not on GitHub, and the release workflow writes the notes from it: push it first (git push origin v{current})")
        if on_github.returncode != 0:
            fail(f"could not ask GitHub for v{current}: {on_github.stderr.strip()}")

    print(f"release: running the whole suite before {current} -> {version}", flush=True)
    if subprocess.run(["pixi", "run", "test"], cwd=ROOT).returncode != 0:
        fail("the suite failed: nothing was changed")
    if git("status", "--porcelain"):
        fail("the suite left changes in the tree: commit them first\n" + git("status", "--porcelain"))

    # (Every file is worked out before any is written, so a refusal leaves the tree as it was.)
    cargo = replaced_once(CARGO, r'^(\[workspace\.package\]\nversion = )"[^"]+"', rf'\g<1>"{version}"')
    package = replaced_once(PACKAGE, r'^(  "version": )"[^"]+"', rf'\g<1>"{version}"')
    unity = replaced_once(UNITY, r'^(  "version": )"[^"]+"', rf'\g<1>"{version}"')
    # (Unreal compares plugins by Version, a whole number, and shows VersionName.)
    plugin = replaced_once(UPLUGIN, r'^(\t"VersionName": )"[^"]+"', rf'\g<1>"{version}"')
    plugin = re.sub(r'^(\t"Version": )\d+', rf'\g<1>{major * 10000 + minor * 100 + patch}', plugin, count=1, flags=re.MULTILINE)
    lock, count = re.subn(rf'^(name = "headshot(?:-[a-z0-9]+)?"\nversion = )"{re.escape(current)}"', rf'\g<1>"{version}"', LOCK.read_text(encoding="utf-8"), flags=re.MULTILINE)
    members = len(re.search(r"^members = \[(.*)\]", cargo, re.MULTILINE).group(1).split(","))
    if count != members:
        fail(f"Cargo.lock: {count} of the workspace's {members} crates were at {current}")
    for path, text in ((CARGO, cargo), (PACKAGE, package), (LOCK, lock), (UNITY, unity), (UPLUGIN, plugin)):
        path.write_text(text, encoding="utf-8", newline="")

    git("add", "Cargo.toml", "Cargo.lock", "packages/headshot/package.json", str(UNITY.relative_to(ROOT)), str(UPLUGIN.relative_to(ROOT)))
    git("commit", "-m", f"chore: release {tag}")
    git("tag", "-a", tag, "-m", f"headshot-runtime {tag}")
    # (One atomic push, so main never reaches GitHub with the new version and no tag beside it.)
    if subprocess.run(["git", "push", "--atomic", "origin", "main", tag], cwd=ROOT).returncode != 0:
        fail(f"the push failed, so nothing reached GitHub. Push again with: git push --atomic origin main {tag}\n"
             f"or undo the release locally with: git tag -d {tag} && git reset --hard HEAD~1")
    print(f"release: pushed {tag}. The release workflow builds it and makes the release a draft: https://github.com/itsloopyo/headshot-runtime/actions\n"
          f"Once it has finished, from this checkout: pixi run -e native publish-engines {tag}")


main()
