# SPDX-License-Identifier: MIT
# Copyright (c) 2026 itsloopyo
"""Builds the engine library (crates/headshot-engine) for an iPhone or iPad app to embed, into target/ios-engine/headshot:

    HeadshotEngine.framework    the library, with headshot_engine.h and a module map
    nets/                       the Core ML nets (tools/coreml_models.py's), compiled: headshot/ and geocalib/, each with its licence
    licenses/                   this repository's, the models', the third-party notices and every crate's
    version.txt

    python -I tools/ios_engine.py

There is no ONNX Runtime in it: on iOS every net reads on Core ML. The framework is not signed, which Xcode does as it
embeds it, and is for a device, not the simulator.

On an Apple silicon Mac with Xcode (pixi run -e native ios-engine-lib).
"""
import os
import platform
import plistlib
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from engine_build import ROOT, fresh, run, version  # noqa: E402
from native_bundle import crate_licences  # noqa: E402

PACKAGE = ROOT / "target" / "ios-engine" / "headshot"
NAME = "HeadshotEngine"
INSTALL_NAME = f"@rpath/{NAME}.framework/{NAME}"
TARGET = "aarch64-apple-ios"
# The camera's rotation coordinator is iOS 17's (crates/headshot-host/build.rs refuses less).
LEAST_IOS = "17.0"
ENGINE_TARGET = ROOT / "target" / "engine"


def main() -> None:
    if (platform.system(), platform.machine()) != ("Darwin", "arm64"):
        sys.exit(f"ios_engine: the iOS engine library is built on an Apple silicon Mac, and this is {platform.system()} {platform.machine()}")
    run("cargo", "build", "--release", "--locked", "-p", "headshot-engine", "--target", TARGET, "--target-dir", ENGINE_TARGET,
        env=dict(os.environ, IPHONEOS_DEPLOYMENT_TARGET=LEAST_IOS))

    fresh(PACKAGE, PACKAGE.parent)
    framework = PACKAGE / f"{NAME}.framework"
    (framework / "Headers").mkdir(parents=True)
    (framework / "Modules").mkdir()
    binary = framework / NAME
    shutil.copy2(ENGINE_TARGET / TARGET / "release" / "libheadshot_engine.dylib", binary)
    run("xcrun", "install_name_tool", "-id", INSTALL_NAME, binary)
    # (otool -D prints the file's name, then the install name.)
    named = subprocess.run(["xcrun", "otool", "-D", str(binary)], check=True, capture_output=True, text=True).stdout.split("\n")
    if INSTALL_NAME not in named:
        sys.exit(f"ios_engine: {binary} has the install name {named[1:]}, not {INSTALL_NAME}")
    shutil.copy2(ROOT / "crates" / "headshot-engine" / "include" / "headshot_engine.h", framework / "Headers" / "headshot_engine.h")
    (framework / "Modules" / "module.modulemap").write_text(f'framework module {NAME} {{\n    header "headshot_engine.h"\n    export *\n}}\n', encoding="utf-8")
    with open(framework / "Info.plist", "wb") as f:
        plistlib.dump(
            {
                "CFBundleDevelopmentRegion": "en",
                "CFBundleExecutable": NAME,
                "CFBundleIdentifier": "com.itsloopyo.headshot.engine",
                "CFBundleInfoDictionaryVersion": "6.0",
                "CFBundleName": NAME,
                "CFBundlePackageType": "FMWK",
                "CFBundleShortVersionString": version(),
                "CFBundleSupportedPlatforms": ["iPhoneOS"],
                "CFBundleVersion": version(),
                "MinimumOSVersion": LEAST_IOS,
            },
            f,
        )

    packages = PACKAGE.parent / "packages"
    fresh(packages, PACKAGE.parent)
    run(sys.executable, "-I", ROOT / "tools" / "coreml_models.py", ROOT / "models", packages)
    for folder in ("headshot", "geocalib"):
        to = PACKAGE / "nets" / folder
        to.mkdir(parents=True)
        shutil.copy2(packages / folder / "LICENSE", to / "LICENSE")
        for net in sorted((packages / folder).glob("*.mlpackage")):
            run("xcrun", "coremlcompiler", "compile", net, to, "--platform", "ios", "--deployment-target", LEAST_IOS)
            if not (to / f"{net.stem}.mlmodelc").is_dir():
                sys.exit(f"ios_engine: coremlcompiler left no {net.stem}.mlmodelc in {to}")

    licences = PACKAGE / "licenses"
    licences.mkdir()
    shutil.copy2(ROOT / "LICENSE", licences / "LICENSE")
    shutil.copy2(ROOT / "THIRD-PARTY-NOTICES.md", licences / "THIRD-PARTY-NOTICES.md")
    shutil.copy2(ROOT / "models" / "headshot" / "LICENSE", licences / "headshot.LICENSE")
    shutil.copy2(ROOT / "models" / "geocalib" / "LICENSE", licences / "geocalib.LICENSE")
    count = crate_licences(licences / "rust", "headshot-engine", PACKAGE)
    (PACKAGE / "version.txt").write_text(version() + "\n", encoding="utf-8")
    print(f"built {NAME}.framework, the Core ML nets and the licences (with {count} crates') into {PACKAGE}")


main()
