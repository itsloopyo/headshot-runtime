// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

fn main() {
    println!("cargo:rerun-if-changed=src/camera/macos.m");
    println!("cargo:rerun-if-changed=src/camera/windows.c");
    println!("cargo:rerun-if-changed=src/coreml.m");
    let os = std::env::var("CARGO_CFG_TARGET_OS").expect("Cargo names the target's system");
    if os == "windows" {
        cc::Build::new().file("src/camera/windows.c").warnings(true).compile("headshot_camera");
        for library in ["mfplat", "mf", "mfreadwrite", "mfuuid", "ole32"] {
            println!("cargo:rustc-link-lib={library}");
        }
    }
    if os == "macos" {
        println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
        let mut build = cc::Build::new();
        build.file("src/camera/macos.m").file("src/coreml.m").flag("-fobjc-arc").warnings(true);
        // Unset, the C compiler builds for the macOS it is on, and the program would start on
        // no older one; Rust's own default for Apple silicon is 11.0.
        if std::env::var_os("MACOSX_DEPLOYMENT_TARGET").is_none() {
            build.flag("-mmacosx-version-min=11.0");
        }
        build.compile("headshot_camera");
        for framework in ["AVFoundation", "CoreMedia", "CoreML", "CoreVideo", "Foundation"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
