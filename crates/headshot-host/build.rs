// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

fn main() {
    println!("cargo:rerun-if-changed=src/camera/macos.m");
    println!("cargo:rerun-if-changed=src/camera/windows.c");
    println!("cargo:rerun-if-changed=src/coreml.m");
    println!("cargo:rerun-if-changed=src/motion.m");
    let os = std::env::var("CARGO_CFG_TARGET_OS").expect("Cargo names the target's system");
    let camera = std::env::var_os("CARGO_FEATURE_CAMERA").is_some();
    if os == "windows" && camera {
        cc::Build::new().file("src/camera/windows.c").warnings(true).compile("headshot_camera");
        for library in ["mfplat", "mf", "mfreadwrite", "mfuuid", "ole32"] {
            println!("cargo:rustc-link-lib={library}");
        }
    }
    if os == "macos" || os == "ios" {
        let mut build = cc::Build::new();
        build.file("src/coreml.m").flag("-fobjc-arc").warnings(true);
        if camera {
            build.file("src/camera/macos.m");
            for framework in ["AVFoundation", "CoreMedia", "CoreVideo"] {
                println!("cargo:rustc-link-lib=framework={framework}");
            }
            if os == "macos" {
                println!("cargo:rustc-link-lib=framework=CoreGraphics");
            }
        }
        if os == "macos" {
            println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
            // Unset, the C compiler builds for the macOS it is on, and the program would start on
            // no older one; Rust's own default for Apple silicon is 11.0.
            if std::env::var_os("MACOSX_DEPLOYMENT_TARGET").is_none() {
                build.flag("-mmacosx-version-min=11.0");
            }
        } else {
            build.file("src/motion.m");
            println!("cargo:rustc-link-lib=framework=CoreMotion");
            // The camera's rotation coordinator is iOS 17's. Refused here rather than given as a flag: rustc links for
            // the version in the variable too, and unset that is an iOS without the coordinator.
            println!("cargo:rerun-if-env-changed=IPHONEOS_DEPLOYMENT_TARGET");
            let least = std::env::var("IPHONEOS_DEPLOYMENT_TARGET").unwrap_or_default();
            if least.split('.').next().and_then(|major| major.parse::<u32>().ok()).is_none_or(|major| major < 17) {
                panic!("IPHONEOS_DEPLOYMENT_TARGET is {least:?}: headshot-host needs iOS 17.0 or later, so set it to 17.0 (pixi run -e native ios-engine-lib does)");
            }
        }
        build.compile("headshot_camera");
        for framework in ["CoreML", "Foundation"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
