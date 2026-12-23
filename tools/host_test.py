# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
"""Runs the tests of crates/headshot-host/tests/session.rs, a session driven by frames pushed in, with the host's own
camera built and without. They read the frames with the nets, so `cargo test` skips them: they need ONNX Runtime
(tools/fetch_onnxruntime.py's, from packages/headshot/build/native, or the library HEADSHOT_ORT names). Then runs them
with a recording in place of the camera: HEADSHOT_REPLAY_HCR names it (a .hcr from tools/record_hcr.py).

    pixi run -e native host-test
"""
import os
import platform
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from engine_build import onnxruntime, run  # noqa: E402
from native_bundle import this_platform  # noqa: E402

env = dict(os.environ)
if not env.get("HEADSHOT_REPLAY_HCR"):
    sys.exit("HEADSHOT_REPLAY_HCR names the clip (a .hcr from tools/record_hcr.py) played as the session's camera")
if "HEADSHOT_ORT" not in env:
    library = {"Windows": "onnxruntime.dll", "Linux": "libonnxruntime.so", "Darwin": "libonnxruntime.dylib"}[platform.system()]
    env["HEADSHOT_ORT"] = str(onnxruntime(this_platform(), library) / library)
for features in ([], ["--no-default-features"], ["--features", "replay"]):
    run("cargo", "test", "--release", "--locked", "-p", "headshot-host", *features, "--target-dir", "target/native", "--test", "session", "--", "--ignored", env=env)
