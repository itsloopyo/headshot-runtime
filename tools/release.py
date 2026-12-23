# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
"""Cuts a release: runs the whole suite, bumps the version the npm package and the crates share,
commits that, tags it vX.Y.Z and pushes main and the tag. The tag starts
.github/workflows/release.yml, which builds everything and makes the GitHub Release as a draft.
This waits for it, then runs `pixi run -e native publish-engines vX.Y.Z`, which adds the engine
packages and the plugin, and publishes it.

    pixi run release patch|minor|major

The engine tests run here, on Windows, so it needs the golden's clip and the Unity editors. Each
is taken from the environment, or from this clone's git config, set once:

    git config headshot.replayHcr <the golden's clip>       (or HEADSHOT_REPLAY_HCR)
    git config headshot.unityEditors <the editors' folder>  (or UNITY_EDITORS; only when they are
                                                             not in Unity Hub's folder)
"""
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import time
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


def engine_settings() -> dict[str, str]:
    """The environment the engine tests run in."""
    env = dict(os.environ)
    for name, key in (("HEADSHOT_REPLAY_HCR", "headshot.replayHcr"), ("UNITY_EDITORS", "headshot.unityEditors")):
        kept = subprocess.run(["git", "config", "--get", key], cwd=ROOT, capture_output=True, text=True, encoding="utf-8").stdout.strip()
        if not env.get(name) and kept:
            env[name] = kept
    clip = env.get("HEADSHOT_REPLAY_HCR")
    if not clip or not Path(clip).is_file():
        fail(f"the engine tests need the golden's clip, and it is {clip or 'not set'}: git config headshot.replayHcr <the .hcr>")
    return env


def wait_for_workflow(tag: str) -> None:
    commit = git("rev-parse", "HEAD")
    asked = time.monotonic()
    while True:
        # (The run takes a few seconds to appear after the push.)
        runs = json.loads(subprocess.run(["gh", "run", "list", "--workflow", "release.yml", "--commit", commit, "--event", "push",
                                          "--json", "databaseId"], cwd=ROOT, check=True, capture_output=True, text=True).stdout)
        if runs:
            break
        if time.monotonic() - asked > 300:
            fail(f"{tag} is pushed, and GitHub started no release workflow for it within five minutes")
        time.sleep(5)
    run = str(runs[0]["databaseId"])
    print(f"release: pushed {tag}; waiting for its release workflow, https://github.com/itsloopyo/headshot-runtime/actions/runs/{run}", flush=True)
    finish = f"check {tag} out and finish with: pixi run -e native publish-engines {tag}"
    unanswered = 0
    while True:
        asked = subprocess.run(["gh", "run", "view", run, "--json", "status,conclusion"], cwd=ROOT, capture_output=True, text=True)
        # (An hour of asking meets a dropped connection now and then.)
        unanswered = unanswered + 1 if asked.returncode != 0 else 0
        if unanswered == 10:
            fail(f"GitHub could not be asked about the release workflow: {asked.stderr.strip()}\nOnce it has succeeded, {finish}")
        if not unanswered:
            state = json.loads(asked.stdout)
            if state["status"] == "completed":
                break
        time.sleep(30)
    if state["conclusion"] != "success":
        fail(f"the release workflow ended in {state['conclusion']}, so {tag} is a tag with no published release. Fix it and release the next patch")
    if git("rev-parse", "HEAD") != git("rev-parse", f"{tag}^{{commit}}"):
        fail(f"this checkout moved off {tag} while its workflow ran: {finish}")


def replaced_once(path: Path, pattern: str, replacement: str) -> str:
    new, count = re.subn(pattern, replacement, path.read_text(encoding="utf-8"), count=1, flags=re.MULTILINE)
    if count != 1:
        fail(f"{path.name}: found no {pattern!r} to change")
    return new


def main() -> None:
    if len(sys.argv) != 2 or sys.argv[1] not in ("major", "minor", "patch"):
        fail("say which part to bump: pixi run release patch|minor|major")
    bump = sys.argv[1]
    if platform.system() != "Windows":
        fail("the engine packages are built and tested on Windows, so a release is cut there")
    engines = engine_settings()
    for program in ("gh", "claude"):
        if not shutil.which(program):
            fail(f"publishing needs {program} on the PATH")
    if subprocess.run(["gh", "auth", "status"], cwd=ROOT, capture_output=True).returncode != 0:
        fail("gh is not logged in: gh auth login")

    if git("rev-parse", "--abbrev-ref", "HEAD") != "main":
        fail("releases are cut from main")
    if git("status", "--porcelain"):
        fail("the working tree has changes: commit them first")
    git("fetch", "origin", "main", "--tags")
    tested = git("rev-parse", "HEAD")
    if tested != git("rev-parse", "origin/main"):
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
    # (Before the tag, so that a failure in one does not leave a tag that cannot be published.)
    for task in ("host-test", "godot-test", "unity-test", "unreal-test", "c-library"):
        print(f"release: running {task}", flush=True)
        if subprocess.run(["pixi", "run", "-e", "native", task], cwd=ROOT, env=engines).returncode != 0:
            fail(f"{task} failed: nothing was changed")
    if git("rev-parse", "HEAD") != tested:
        fail("main moved while the tests ran, so they were not of this commit: run it again")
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
    wait_for_workflow(tag)
    if subprocess.run(["pixi", "run", "-e", "native", "publish-engines", tag], cwd=ROOT, env=engines).returncode != 0:
        fail(f"{tag} is still a draft: see what failed above, then check {tag} out and finish with: pixi run -e native publish-engines {tag}\n"
             f"with HEADSHOT_REPLAY_HCR={engines['HEADSHOT_REPLAY_HCR']}" + (f" and UNITY_EDITORS={engines['UNITY_EDITORS']}" if engines.get("UNITY_EDITORS") else ""))


main()
