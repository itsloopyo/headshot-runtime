#!/bin/sh
# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
# Builds the Vision tracker (vision/main.swift: Apple's face reading, macOS 12 and later, linked
# with the Headshot tracker's pipeline, crates/headshot-ffi) where the npm package takes it from,
# packages/headshot/build/native/darwin-<arch>/, beside the native tracker's own files; and into
# a package already built (packages/headshot/dist/host), so it can be rebuilt without rebuilding
# the package. On a Mac only, with Xcode's command line tools, in pixi's native environment
# (its Rust).
#
#     pixi run vision
set -e
cd "$(dirname "$0")/.."
[ "$(uname -s)" = Darwin ] || { echo "the Vision tracker is for macOS only" >&2; exit 1; }
arch=$(uname -m)
case $arch in arm64) node=arm64 ;; x86_64) node=x64 ;; *) echo "no Vision tracker for $arch" >&2; exit 1 ;; esac
MACOSX_DEPLOYMENT_TARGET=12.0 cargo build --release --locked -p headshot-ffi --target-dir target/native
to=packages/headshot/build/native/darwin-$node
mkdir -p "$to"
xcrun swiftc -O -target "$arch-apple-macos12" -import-objc-header crates/headshot-ffi/include/headshot_ffi.h \
  vision/main.swift vision/render.swift target/native/release/libheadshot_ffi.a -o "$to/headshot-vision"
echo "$to/headshot-vision: built"
dist=packages/headshot/dist/host
if [ -d "$dist" ]; then
  mkdir -p "$dist/darwin-$node"
  cp "$to/headshot-vision" "$dist/darwin-$node/headshot-vision"
  echo "$dist/darwin-$node/headshot-vision: brought up to date"
fi
