# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo

# The Rust toolchain for every build and test: the compiler the app's crates are built with
# (1.92), the wasm32 target, the iOS targets headshot-ffi's static library is built for, and the
# wasm-bindgen CLI matching the crate's exact version.
FROM rust:1.92.0-slim-bookworm@sha256:f1f73538ebe623fd3673a35aff3df358ae1084c64c55646516e5b17b321b6c9b
RUN rustup target add wasm32-unknown-unknown aarch64-apple-ios aarch64-apple-ios-sim && rustup component add clippy
RUN cargo install wasm-bindgen-cli --version 0.2.129 --locked --root /usr/local
