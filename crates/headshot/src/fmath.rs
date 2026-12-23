// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Single-precision maths rounded as kotlin.math rounds it on the JVM: computed in double,
//! rounded to float once. The C runtime's float functions can land an ulp away, and the
//! phone's INT8 pose net turns an ulp in a crop's centre into a different answer, so a
//! replay run with that net can only match the phone's frame for frame with these.

pub fn sin(x: f32) -> f32 {
    (x as f64).sin() as f32
}

pub fn cos(x: f32) -> f32 {
    (x as f64).cos() as f32
}

pub fn exp(x: f32) -> f32 {
    (x as f64).exp() as f32
}

pub fn acos(x: f32) -> f32 {
    (x as f64).acos() as f32
}

pub fn atan2(y: f32, x: f32) -> f32 {
    (y as f64).atan2(x as f64) as f32
}

pub fn hypot(x: f32, y: f32) -> f32 {
    (x as f64).hypot(y as f64) as f32
}

pub fn powi(x: f32, n: i32) -> f32 {
    (x as f64).powf(n as f64) as f32
}
