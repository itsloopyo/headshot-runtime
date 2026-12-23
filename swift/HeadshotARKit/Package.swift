// swift-tools-version:5.9
// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The tracker's output for ARKit's face tracking, for a Swift app. HeadshotFFI.xcframework is
// the headshot-ffi crate, built by `pixi run ios-lib` and then `pixi run ios-xcframework`.

import PackageDescription

let package = Package(
    name: "HeadshotARKit",
    platforms: [.iOS(.v15)],
    products: [
        .library(name: "HeadshotARKit", targets: ["HeadshotARKit"]),
        // The C ABI by itself.
        .library(name: "HeadshotFFI", targets: ["HeadshotFFI"]),
    ],
    targets: [
        .binaryTarget(name: "HeadshotFFI", path: "HeadshotFFI.xcframework"),
        .target(name: "HeadshotARKit", dependencies: ["HeadshotFFI"]),
    ]
)
