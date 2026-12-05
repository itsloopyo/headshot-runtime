// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

fn main() {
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
