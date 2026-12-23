# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
"""Tries the Claude Code plugin's head-tracking skill on a project, from this checkout and with nothing published:
builds the one package named, makes the plugin with only that package in it (tools/publish_engines.py --local
--only), copies it to release/engines/try-<package>, and starts a coding agent in the project with the skill.

    pixi run -e native try-skill <package> <project folder> [--agent <command>] [--prompt <text>]

<package> is the key release.json gives it: godot, unity, unreal, c (a game on its own engine), web (web pages, and
Electron and Capacitor apps), android or ios (native iPhone and iPad apps, on a Mac). Claude Code starts with the plugin loaded, with no --agent or with one such as
`--agent "claude --model opus"`. Any other agent is started as `<command> <prompt>`, the prompt telling it where
SKILL.md is: `--agent codex`, or `--agent "opencode --prompt"` for one that takes its prompt after a flag. Write a
path in --agent with forward slashes. The default prompt asks to add head tracking; --prompt replaces it ("upgrade
the head tracking", "check the head tracking"). Making the plugin runs `claude plugin validate`, so Claude Code has to
be installed whichever agent is used.
"""
import os
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ENGINES = ROOT / "release" / "engines"
# The pixi tasks that build each package for this machine (the web package with this machine's native tracker).
BUILDS = {
    "godot": ["godot-addon"],
    "unity": ["unity-package"],
    "unreal": ["unreal-plugin"],
    "c": ["c-library"],
    "web": ["native", "build-js"],
    "android": ["android-lib"],
    "ios": ["ios-engine-lib"],
}
USAGE = "usage: pixi run -e native try-skill <package> <project folder> [--agent <command>] [--prompt <text>]"


def option(args: list[str], name: str) -> str | None:
    if name not in args:
        return None
    at = args.index(name)
    if at + 1 == len(args) or not args[at + 1].strip():
        sys.exit(USAGE)
    value = args[at + 1]
    del args[at:at + 2]
    return value


def outside_pixi() -> dict[str, str]:
    """This environment without what pixi's activation added, for the agent: a project's own cargo, python or node,
    not this checkout's."""
    pixi = os.path.normcase(str(ROOT / ".pixi")) + os.sep
    inside = lambda value: os.path.normcase(os.path.normpath(value)).startswith(pixi)
    env = {}
    for key, value in os.environ.items():
        if key.upper() == "PATH":
            env[key] = os.pathsep.join(e for e in value.split(os.pathsep) if not inside(e))
        elif not (key.upper().startswith(("PIXI_", "CONDA_", "__CONDA_")) or key.upper() == "INIT_CWD" or inside(value)):
            env[key] = value
    return env


def main() -> None:
    if "PIXI_EXE" not in os.environ:
        sys.exit(USAGE)
    args = sys.argv[1:]
    agent = option(args, "--agent")
    prompt = option(args, "--prompt") or "Add Headshot head tracking to this project."
    if len(args) != 2:
        sys.exit(USAGE)
    # (pixi runs a task in the repository's folder, and names the one it was started in INIT_CWD.)
    package, project = args[0], (Path(os.environ["INIT_CWD"]) / Path(args[1]).expanduser()).resolve()
    if package not in BUILDS:
        sys.exit(f"try_skill: no package called {package}: it is one of {', '.join(BUILDS)}")
    if not project.is_dir():
        sys.exit(f"try_skill: {project} is not a folder")
    common = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=ROOT, check=True,
                            capture_output=True, text=True).stdout.strip()
    for checkout in {ROOT, Path(common).resolve().parent}:
        if project.is_relative_to(checkout) or checkout.is_relative_to(project):
            sys.exit(f"try_skill: {project} holds or is inside a checkout of this repository ({checkout}): "
                     f"try the skill on a project of its own")
    command = shlex.split(agent or "claude")
    found = shutil.which(command[0])
    if found is None:
        sys.exit(f"try_skill: {command[0]} is not on the PATH")
    if shutil.which("claude") is None:
        sys.exit("try_skill: making the plugin runs `claude plugin validate`, and claude is not on the PATH")
    plugin = ENGINES / f"try-{package}"
    skill = plugin / "skills" / "head-tracking" / "SKILL.md"
    if Path(found).stem.lower() == "claude":
        # (--add-dir lets the skill read its own files and the package beside them without a permission prompt. It
        # takes several folders, so it goes before --plugin-dir, which takes one, and the prompt.)
        command += ["--add-dir", str(ENGINES), "--plugin-dir", str(plugin)]
    else:
        prompt = (f"{prompt} Follow the instructions in {skill.as_posix()}, whose folder holds the files it names: "
                  f"release.json, CHANGES.md, MODELS-LICENSE.txt and the guides in platforms.")
    if Path(found).suffix.lower() in (".cmd", ".bat") and any(c in prompt for c in '"%&|<>^'):
        sys.exit(f"try_skill: {found} is a batch file, which Windows runs through cmd.exe, so the prompt can hold none of "
                 f"\" % & | < > ^")

    for task in BUILDS[package]:
        if subprocess.run([os.environ["PIXI_EXE"], "run", "-e", "native", task], cwd=ROOT).returncode:
            sys.exit(f"try_skill: pixi run -e native {task} failed")
    subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "publish_engines.py"), "--local", "--only", package],
                   cwd=ROOT, check=True)
    # (Its own copy, so a trial of another package, which makes claude-plugin again, leaves this one's session alone.)
    if plugin.exists():
        shutil.rmtree(plugin)
    shutil.copytree(ENGINES / "claude-plugin", plugin)

    print(f"try_skill: starting {' '.join(command)} in {project}, asked: {prompt}", flush=True)
    sys.exit(subprocess.run([found, *command[1:], prompt], cwd=project, env=outside_pixi()).returncode)


main()
