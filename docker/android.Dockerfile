# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo

# The Rust toolchain of rust.Dockerfile with Android's targets and the NDK's linkers, for the
# Android shared library (crates/headshot-jni). NDK r29 (29.0.14206865), checked
# against the SHA-1 Google publishes for it.
FROM rust:1.92.0-slim-bookworm@sha256:f1f73538ebe623fd3673a35aff3df358ae1084c64c55646516e5b17b321b6c9b
RUN apt-get update && apt-get install -y --no-install-recommends curl ca-certificates unzip && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL -o /tmp/ndk.zip https://dl.google.com/android/repository/android-ndk-r29-linux.zip \
    && echo "87e2bb7e9be5d6a1c6cdf5ec40dd4e0c6d07c30b  /tmp/ndk.zip" | sha1sum -c - \
    && unzip -q /tmp/ndk.zip -d /opt && rm /tmp/ndk.zip
RUN rustup target add aarch64-linux-android armv7-linux-androideabi && rustup component add clippy
ENV ANDROID_NDK_HOME=/opt/android-ndk-r29
ENV NDK_BIN=/opt/android-ndk-r29/toolchains/llvm/prebuilt/linux-x86_64/bin
# minSdk 28.
ENV CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$NDK_BIN/aarch64-linux-android28-clang \
    CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER=$NDK_BIN/armv7a-linux-androideabi28-clang \
    AR_aarch64_linux_android=$NDK_BIN/llvm-ar \
    AR_armv7_linux_androideabi=$NDK_BIN/llvm-ar \
    CC_aarch64_linux_android=$NDK_BIN/aarch64-linux-android28-clang \
    CC_armv7_linux_androideabi=$NDK_BIN/armv7a-linux-androideabi28-clang
