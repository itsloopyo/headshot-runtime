#!/bin/sh
# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo
# HeadshotFFI.xcframework, which the Swift package links and the npm package carries in dist/ios,
# from the static libraries `pixi run ios-lib` put in swift/HeadshotARKit/build. On a Mac, with
# Xcode's xcodebuild.
set -e
cd "$(dirname "$0")/.."
rm -rf swift/HeadshotARKit/HeadshotFFI.xcframework
xcodebuild -create-xcframework \
  -library swift/HeadshotARKit/build/aarch64-apple-ios/libheadshot_ffi.a -headers crates/headshot-ffi/include \
  -library swift/HeadshotARKit/build/aarch64-apple-ios-sim/libheadshot_ffi.a -headers crates/headshot-ffi/include \
  -output swift/HeadshotARKit/HeadshotFFI.xcframework
