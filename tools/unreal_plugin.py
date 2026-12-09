"""Builds the Unreal plugin for this machine: stages the engine library (crates/headshot-engine), ONNX Runtime's
library (tools/fetch_onnxruntime.py's, from packages/headshot/build/native), the C header, the models and the
licences into engines/unreal/Headshot, then has Unreal's BuildPlugin compile it into target/unreal/Headshot and
puts that in the test project (engines/unreal/project/Plugins/Headshot).

    python -I tools/unreal_plugin.py           # build
    python -I tools/unreal_plugin.py --test    # run the Headshot automation tests in the test project

Run where `cargo` builds for this machine (pixi run -e native unreal-plugin), after pixi run -e native
native-onnxruntime. Needs Unreal Engine 5.8 at UE_ROOT, or where Epic's launcher installs it. --test needs
HEADSHOT_REPLAY_HCR naming the golden's clip (a .hcr from tools/record_hcr.py).
"""
import json
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from engine_build import ROOT, build_engine, fresh, licences, onnxruntime, run  # noqa: E402

UNREAL = ROOT / "engines" / "unreal"
PLUGIN = UNREAL / "Headshot"
PROJECT = UNREAL / "project"
WORK = ROOT / "target" / "unreal"

# The models the engine library reads (crates/headshot/src/nets.rs, crates/headshot/src/camera_tilt.rs), each folder
# with its own licence.
MODELS = ("headshot/pose-c5-int8conv.onnx", "headshot/head-localizer.onnx", "headshot/head-landmarks.onnx", "headshot/LICENSE",
          "geocalib/geocalib-pinhole-int8w.onnx", "geocalib/LICENSE")

# Per system: Node's name for it (packages/headshot/build/native's folders), Unreal's platform, the libraries' file
# names, where Epic's launcher puts Unreal 5.8, and the editor's command-line program in it.
SYSTEMS = {
    "Windows": ("win32-x64", "Win64", "headshot_engine.dll", "onnxruntime.dll", "C:/Program Files/Epic Games/UE_5.8", "Engine/Binaries/Win64/UnrealEditor-Cmd.exe", "Engine/Build/BatchFiles/RunUAT.bat"),
    "Darwin": ("darwin-arm64", "Mac", "libheadshot_engine.dylib", "libonnxruntime.dylib", "/Users/Shared/Epic Games/UE_5.8", "Engine/Binaries/Mac/UnrealEditor-Cmd", "Engine/Build/BatchFiles/RunUAT.sh"),
    "Linux": ("linux-x64", "Linux", "libheadshot_engine.so", "libonnxruntime.so", "", "Engine/Binaries/Linux/UnrealEditor-Cmd", "Engine/Build/BatchFiles/RunUAT.sh"),
}


def unreal() -> Path:
    system = SYSTEMS[platform.system()]
    folder = Path(os.environ.get("UE_ROOT") or system[4])
    if not (folder / system[5]).exists():
        sys.exit(f"no Unreal Engine at {folder}: set UE_ROOT to an Unreal 5.8 install")
    return folder


def build() -> None:
    node, unreal_platform, engine, onnxruntime_library, _, _, uat = SYSTEMS[platform.system()]
    if platform.system() == "Darwin" and platform.machine() != "arm64":
        sys.exit(f"the plugin has Apple silicon's macOS libraries only, and this Mac is {platform.machine()}")
    ort = onnxruntime(node, onnxruntime_library)
    ue = unreal()
    built = build_engine()

    libraries = PLUGIN / "Binaries" / "ThirdParty" / "Headshot" / unreal_platform
    fresh(libraries, PLUGIN)
    shutil.copy2(built / engine, libraries / engine)
    shutil.copy2(ort / onnxruntime_library, libraries / onnxruntime_library)
    shutil.copy2(ROOT / "crates" / "headshot-engine" / "include" / "headshot_engine.h", PLUGIN / "Source" / "Headshot" / "Public" / "headshot_engine.h")
    models = PLUGIN / "Models"
    fresh(models, PLUGIN)
    for name in MODELS:
        (models / name).parent.mkdir(exist_ok=True)
        shutil.copy2(ROOT / "models" / name, models / name)
    count = licences(PLUGIN / "Licenses", ort, PLUGIN)

    package = WORK / "Headshot"
    fresh(package, WORK)
    run(ue / uat, "BuildPlugin", f"-Plugin={PLUGIN / 'Headshot.uplugin'}", f"-Package={package}", f"-TargetPlatforms={unreal_platform}")
    installed = PROJECT / "Plugins" / "Headshot"
    if installed.exists():
        assert installed.resolve().is_relative_to(PROJECT.resolve()), f"{installed} is not in {PROJECT}"
        shutil.rmtree(installed)
    shutil.copytree(package, installed)
    print(f"built the plugin for {unreal_platform} into {package}, with the licences of {count} crates, and put it in {installed}")


def test() -> None:
    clip = os.environ.get("HEADSHOT_REPLAY_HCR")
    if not clip:
        sys.exit("HEADSHOT_REPLAY_HCR names the golden's clip (a .hcr from tools/record_hcr.py) the golden test pushes in")
    ue = unreal()
    report = WORK / "report"
    fresh(report, WORK)
    env = dict(os.environ, HEADSHOT_GOLDEN=str(ROOT / "crates" / "headshot-native" / "tests" / "data" / "shake-golden.json"))
    editor = ue / SYSTEMS[platform.system()][5]
    command = [editor, PROJECT / "HeadshotTest.uproject", "-ExecCmds=Automation RunTests Headshot; Quit", "-testexit=Automation Test Queue Empty",
               f"-ReportExportPath={report}", "-unattended", "-nullrhi", "-nosplash", "-nopause", "-nosound", f"-abslog={WORK / 'test.log'}"]
    print("+", " ".join(str(c) for c in command), flush=True)
    # (The editor's own exit code does not say whether the tests passed; the report does.)
    subprocess.run([str(c) for c in command], cwd=ROOT, env=env)
    index = report / "index.json"
    if not index.exists():
        sys.exit(f"the editor wrote no test report: see {WORK / 'test.log'}")
    results = json.loads(index.read_text(encoding="utf-8-sig"))
    failed = 0
    for t in results["tests"]:
        print(f"{t['state']:>8}  {t['fullTestPath']}")
        for entry in t.get("entries", []):
            event = entry["event"]
            if event["type"] in ("Error", "Warning") or t["state"] != "Success":
                print(f"          {event['type']}: {event['message']}")
        failed += t["state"] != "Success"
    for t in results["tests"]:
        if any(e["event"]["message"].startswith("not run:") for e in t.get("entries", [])):
            print(f"{t['fullTestPath']} did not run")
            failed += 1
    names = {t["fullTestPath"] for t in results["tests"]}
    expected = {"Headshot.Aim", "Headshot.Axes", "Headshot.Golden", "Headshot.Reticle", "Headshot.Subsystem"}
    if not expected <= names:
        sys.exit(f"tests that did not run: {sorted(expected - names)}")
    if failed:
        sys.exit(f"{failed} failed")
    print(f"{len(results['tests'])} passed")


if __name__ == "__main__":
    test() if sys.argv[1:] == ["--test"] else build()
