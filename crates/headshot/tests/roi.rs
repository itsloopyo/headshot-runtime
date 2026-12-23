// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::rect::Rect;
use headshot::roi::RoiAccela;

fn near(expected: f32, actual: f32, tol: f32) {
    assert!((expected - actual).abs() <= tol, "expected ~{expected} actual {actual} (tol {tol})");
}

fn fresh_step(prev: f32, cur: f32) -> f32 {
    RoiAccela::default().step(prev, cur)
}

#[test]
fn first_sample_passes_through() {
    let out = RoiAccela::default().filter(Rect::new(123.4, 10.0, 200.0, 90.0));
    near(123.4, out.left, 1e-6);
    near(10.0, out.top, 1e-6);
    near(200.0, out.right, 1e-6);
    near(90.0, out.bottom, 1e-6);
}

#[test]
fn sub_deadzone_jitter_is_frozen() {
    near(100.0, fresh_step(100.0, 102.9), 1e-6);
    near(100.0, fresh_step(100.0, 97.2), 1e-6);
}

#[test]
fn just_above_deadzone_keeps_light_smoothing() {
    let out = fresh_step(100.0, 105.5);
    near(100.0 + 2.0 * 0.415, out, 1e-3);
    assert!(out < 101.5, "small motion must stay heavily smoothed, got {out}");
}

#[test]
fn large_delta_passes_through_nearly_fully() {
    let out = fresh_step(100.0, 160.0);
    near(156.5, out, 1e-3);
    assert!(out >= 156.0, "box must not be outrun by fast motion, got {out}");
}

#[test]
fn response_is_monotone_in_delta() {
    let mut prev_out = 100.0;
    for delta in [4.0, 8.0, 15.0, 25.0, 40.0, 80.0] {
        let out = fresh_step(100.0, 100.0 + delta);
        assert!(out >= prev_out, "output must increase with delta: {delta} gave {out} after {prev_out}");
        prev_out = out;
    }
}

#[test]
fn a_fast_sweep_converges_within_a_few_frames() {
    let mut f = RoiAccela::default();
    let mut target = 0.0f32;
    let mut pos = f.filter(Rect::new(0.0, 0.0, 10.0, 10.0)).left;
    for _ in 0..20 {
        target += 25.0;
        pos = f.filter(Rect::new(target, 0.0, target + 10.0, 10.0)).left;
    }
    assert!(target - pos <= 5.0, "lag after sweep was {}px", target - pos);
}
