# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
"""Runs the Unity package's editor tests (engines/unity/com.itsloopyo.headshot/Tests/Editor), with its Demo sample
compiled beside them, in an editor of every Unity LTS line the package supports and of every other line installed
from the package's minimum on, each in a project of its own under target/unity-test/<editor version>. An editor fails
when the package does not resolve, when the compiler reports an error or a warning in the package or the sample, when
a test fails or a test in the source did not run, or when Unity exits with an error. Every editor runs whatever the
others did; the tally comes last.

    python -I tools/unity_test.py

Run after pixi run -e native unity-package (pixi run -e native unity-test does both). Needs HEADSHOT_REPLAY_HCR naming
the golden's clip (a .hcr from tools/record_hcr.py), an activated Unity licence, and for each line in LTS an editor installed where Unity Hub puts
them or in a folder that UNITY_EDITORS names (several separated by the system's path separator), as
<folder>/<version>/; the newest installed release of each line is the one run.
"""
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGE = ROOT / "engines" / "unity" / "com.itsloopyo.headshot"
WORK = ROOT / "target" / "unity-test"

# The LTS lines, each of which has to be installed; the first is the package's minimum, package.json's "unity".
LTS = ("2021.3", "2022.3", "6000.0", "6000.3")

# Per system: where Unity Hub installs editors, the editor under <folder>/<version>, and its built-in packages there.
SYSTEMS = {
    "Windows": (r"C:\Program Files\Unity\Hub\Editor", "Editor/Unity.exe", "Editor/Data/Resources/PackageManager/BuiltInPackages"),
    "Darwin": ("/Applications/Unity/Hub/Editor", "Unity.app/Contents/MacOS/Unity", "Unity.app/Contents/Resources/PackageManager/BuiltInPackages"),
    "Linux": (str(Path.home() / "Unity" / "Hub" / "Editor"), "Editor/Unity", "Editor/Data/Resources/PackageManager/BuiltInPackages"),
}
# The test framework from the registry, for an editor that has none built in.
TEST_FRAMEWORK = "1.1.33"
# Longer than an editor takes to import a new project and run the tests.
TIMEOUT_S = 1800


def release_key(version: str):
    """6000.3.28f1 as (6000, 3, 28, "f", 1), which sorts releases in order; None for a name that is not a release."""
    found = re.match(r"(\d+)\.(\d+)\.(\d+)([abfp])(\d+)", version)
    if not found:
        return None
    major, minor, patch, kind, build = found.groups()
    return int(major), int(minor), int(patch), kind, int(build)


def editors(minimum: tuple[int, int]) -> dict[str, Path]:
    """The newest installed release of each line from the minimum on, by line."""
    hub, binary, _ = SYSTEMS[platform.system()]
    folders = [Path(hub)] + [Path(f) for f in os.environ.get("UNITY_EDITORS", "").split(os.pathsep) if f]
    found = {}
    for folder in folders:
        if not folder.is_dir():
            continue
        for each in folder.iterdir():
            key = release_key(each.name)
            if key is None or key[:2] < minimum or not (each / binary).exists():
                continue
            line = f"{key[0]}.{key[1]}"
            if line not in found or key > release_key(found[line].name):
                found[line] = each
    return dict(sorted(found.items(), key=lambda item: release_key(item[1].name)))


def built_in(editor: Path, name: str) -> str | None:
    package = editor / SYSTEMS[platform.system()][2] / name / "package.json"
    return json.loads(package.read_text(encoding="utf-8"))["version"] if package.exists() else None


def expected_tests() -> set[tuple[str, str]]:
    """Each test method in the source, as its class and its name."""
    names = set()
    method = re.compile(r"\[\s*(?:Test|UnityTest|TestCase|TestCaseSource)\b[^\]]*\](?:\s*\[[^\]]*\])*\s*"
                        r"(?:(?:public|private|protected|internal|static|async|virtual|override)\s+)*[\w<>\[\],.]+\s+(\w+)\s*\(")
    for source in (PACKAGE / "Tests" / "Editor").rglob("*.cs"):
        # (Comments, strings and characters blanked, at the same length, so that a brace in one is not counted.)
        text = re.sub(r'//[^\n]*|/\*.*?\*/|@"(?:[^"]|"")*"|"(?:\\.|[^"\\\n])*"|\'(?:\\.|[^\'\\\n])\'',
                      lambda m: " " * len(m.group()), source.read_text(encoding="utf-8"), flags=re.S)
        bodies = []
        for c in re.finditer(r"\bclass\s+(\w+)[^{;]*\{", text):
            depth, end = 1, c.end()
            while depth:
                if end == len(text):
                    sys.exit(f"{source}: class {c.group(1)}'s braces do not close")
                depth += {"{": 1, "}": -1}.get(text[end], 0)
                end += 1
            bodies.append((c.end(), end, c.group(1)))
        for m in method.finditer(text):
            # (The innermost class around it: the last to open of those it is in.)
            owner = [name for start, end, name in bodies if start < m.start() < end][-1]
            names.add((owner, m.group(1)))
    return names


def remove(path: Path) -> None:
    if path.exists():
        assert path.resolve().is_relative_to(WORK.resolve()), f"{path} is not in {WORK}"
        shutil.rmtree(path)


def project(editor: Path) -> Path:
    """A project for this editor with the package in it by its path, the tests of it enabled, and the Demo sample
    imported; with nothing compiled, so that the compiler's warnings are in this run's log."""
    folder = WORK / editor.name
    for sub in ("Packages", "ProjectSettings"):
        (folder / sub).mkdir(parents=True, exist_ok=True)
    (folder / "Packages" / "manifest.json").write_text(json.dumps({
        "dependencies": {
            "com.itsloopyo.headshot": "file:" + PACKAGE.as_posix(),
            "com.unity.test-framework": built_in(editor, "com.unity.test-framework") or TEST_FRAMEWORK,
            "com.unity.ugui": built_in(editor, "com.unity.ugui"),
        },
        "testables": ["com.itsloopyo.headshot"],
    }, indent=2) + "\n", encoding="utf-8")
    (folder / "ProjectSettings" / "ProjectVersion.txt").write_text(f"m_EditorVersion: {editor.name}\n", encoding="utf-8")
    remove(folder / "Assets")
    shutil.copytree(PACKAGE / "Samples~" / "Demo", folder / "Assets" / "HeadshotDemo")
    remove(folder / "Library" / "Bee")
    remove(folder / "Library" / "ScriptAssemblies")
    return folder


def run(editor: Path, expected: set[tuple[str, str]]) -> list[str]:
    """The failures in this editor, none when it passed."""
    if built_in(editor, "com.unity.ugui") is None:
        return ["the editor has no built-in com.unity.ugui, which the tests use"]
    folder = project(editor)
    results, log = folder / "results.xml", folder / "editor.log"
    for old in (results, log):
        old.unlink(missing_ok=True)
    command = [str(editor / SYSTEMS[platform.system()][1]), "-batchmode", "-nographics", "-projectPath", str(folder),
               "-runTests", "-testPlatform", "EditMode", "-testResults", str(results), "-logFile", str(log)]
    print(f"{editor.name}: {' '.join(command)}", flush=True)
    try:
        exit_code = subprocess.run(command, cwd=folder, timeout=TIMEOUT_S).returncode
    except subprocess.TimeoutExpired:
        return [f"Unity ran past {TIMEOUT_S} s and was stopped: see {log}"]
    text = log.read_text(encoding="utf-8", errors="replace") if log.exists() else ""
    failures = []
    lines = text.splitlines()
    for i, line in enumerate(lines):
        if line.startswith("An error occurred while resolving packages"):
            failures.append("\n".join(lines[i:i + 4]))
    failures += sorted({line.strip() for line in lines
                        if ("com.itsloopyo.headshot" in line or "HeadshotDemo" in line) and re.search(r"\b(error|warning) CS\d+", line)})
    if not results.exists():
        return failures + [f"Unity exited {exit_code} and wrote no test report: see {log}"]
    try:
        cases = list(ET.parse(results).getroot().iter("test-case"))
    except ET.ParseError as e:
        return failures + [f"the test report {results} does not parse ({e}); Unity exited {exit_code}"]
    ran = set()
    for case in cases:
        ran.add((case.get("classname").rsplit(".", 1)[-1], case.get("methodname")))
        if case.get("result") != "Passed":
            message = case.find("failure/message")
            failures.append(f"{case.get('fullname')} {case.get('result')}: {(message.text or '').strip() if message is not None else ''}")
    failures += [f"{owner}.{name} did not run" for owner, name in sorted(expected - ran)]
    if exit_code != 0 and not failures:
        failures.append(f"Unity exited {exit_code} with every test passed: see {log}")
    return failures


def main() -> None:
    clip = os.environ.get("HEADSHOT_REPLAY_HCR")
    if not clip or not Path(clip).is_file():
        sys.exit("HEADSHOT_REPLAY_HCR names the golden's clip (a .hcr from tools/record_hcr.py) the golden test pushes in")
    minimum = json.loads((PACKAGE / "package.json").read_text(encoding="utf-8"))["unity"]
    if minimum != LTS[0]:
        sys.exit(f"package.json says Unity {minimum} or later and the oldest LTS line tested is {LTS[0]}: make them agree")
    if not (PACKAGE / "Plugins" / "version.txt").exists():
        sys.exit("the package has no plugins: pixi run -e native unity-package builds them")
    found = editors(tuple(int(n) for n in minimum.split(".")))
    missing = [line for line in LTS if line not in found]
    if missing:
        sys.exit(f"no editor installed for Unity {', '.join(missing)}: install one (unity install <version> -d <folder>, "
                 "and name the folder in UNITY_EDITORS), each LTS line is tested")
    expected = expected_tests()
    tally = {}
    for editor in found.values():
        failures = run(editor, expected)
        tally[editor.name] = failures
        for failure in failures:
            print(f"{editor.name}: {failure}", flush=True)
    for version, failures in tally.items():
        print(f"{version}: {f'{len(failures)} failures' if failures else f'passed, {len(expected)} tests'}")
    if any(tally.values()):
        sys.exit(f"the Unity tests failed in {sum(1 for f in tally.values() if f)} of {len(tally)} editors")


main()
