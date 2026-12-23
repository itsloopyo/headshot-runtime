#!/bin/sh
# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo

# headshot-jni for the ABIs an Android app ships, into android/build/jniLibs/<abi>, where an
# app's Gradle takes them from. Run in the android container (compose.yaml), as
# `pixi run android-lib` does.
set -eu
cargo build --release --locked -p headshot-jni --target aarch64-linux-android --target armv7-linux-androideabi
for pair in aarch64-linux-android:arm64-v8a armv7-linux-androideabi:armeabi-v7a; do
    target=${pair%%:*}
    abi=${pair#*:}
    mkdir -p "android/build/jniLibs/$abi"
    cp "$CARGO_TARGET_DIR/$target/release/libheadshot_jni.so" "android/build/jniLibs/$abi/"
done
# The two targets build the same crates (cargo tree, checked when this was written), so one
# target's licences cover both.
sh tools/crate-licenses.sh headshot-jni aarch64-linux-android android/build/licenses/rust
cp LICENSE THIRD-PARTY-NOTICES.md android/build/
