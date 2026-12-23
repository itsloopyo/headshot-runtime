// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

fn main() {
    // (The name a program linked to the library looks for it by when it runs. With none given, macOS's linker
    // writes in the path it was built at, and a program linked by the library's path on Linux keeps that path.)
    match std::env::var("CARGO_CFG_TARGET_OS").expect("cargo names the target").as_str() {
        "macos" => println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@rpath/libheadshot_engine.dylib"),
        "linux" => println!("cargo:rustc-cdylib-link-arg=-Wl,-soname,libheadshot_engine.so"),
        _ => {}
    }
    println!("cargo:rerun-if-changed=include/headshot_engine.h");
    println!("cargo:rerun-if-changed=tests/abi.c");
    println!("cargo:rerun-if-changed=../../distribution/c-library/example.c");
    // (Only for the layout test: the C compiler's own sizes and offsets for the header's structs.)
    if std::env::var_os("CARGO_FEATURE_ABI_CHECK").is_some() {
        cc::Build::new().file("tests/abi.c").include("include").warnings(true).compile("headshot_engine_abi");
        // (The example the C library package ships, held to the header: compiled, and linked into nothing.)
        cc::Build::new()
            .file("../../distribution/c-library/example.c")
            .include("include")
            .warnings(true)
            .warnings_into_errors(true)
            .cargo_metadata(false)
            .compile("headshot_c_example");
    }
}
