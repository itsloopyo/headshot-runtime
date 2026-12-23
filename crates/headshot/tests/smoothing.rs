// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::pose::Pose;
use headshot::quat::{from_euler_yxz, to_euler_yxz, Quat};
use headshot::smoothing::{Engine, SmoothingParams, Smoother, Spline, DEFAULT_KNOB};
use std::f64::consts::PI;

fn near(expected: f64, actual: f64, tol: f64) {
    assert!((expected - actual).abs() <= tol, "expected ~{expected} actual {actual} (tol {tol})");
}

fn pose(yaw: f64, pitch: f64, roll: f64, x: f64, y: f64, z: f64) -> Pose {
    Pose { x, y, z, yaw, pitch, roll, quat: from_euler_yxz(yaw, pitch, roll), capture_ns: 0 }
}

fn px(x: f64) -> Pose {
    pose(0.0, 0.0, 0.0, x, 0.0, 0.0)
}

fn pyaw(yaw: f64) -> Pose {
    pose(yaw, 0.0, 0.0, 0.0, 0.0, 0.0)
}

fn pz(z: f64) -> Pose {
    pose(0.0, 0.0, 0.0, 0.0, 0.0, z)
}

fn quat_pose(q: Quat) -> Pose {
    Pose { quat: q, ..Pose::ZERO }
}

fn accela_params(rotation_deadzone: f64, position_deadzone: f64, rotation_smoothing: f64, position_smoothing: f64) -> SmoothingParams {
    SmoothingParams {
        accela_rotation_deadzone: rotation_deadzone,
        accela_position_deadzone: position_deadzone,
        accela_rotation_smoothing: rotation_smoothing,
        accela_position_smoothing: position_smoothing,
        ..SmoothingParams::from_knob(DEFAULT_KNOB)
    }
}

fn default_accela() -> Smoother {
    Smoother::new(&accela_params(0.03, 0.02, 1.6, 1.8))
}

fn one_euro_params(pos_min_cutoff: f64, pos_beta: f64, rot_min_cutoff: f64, rot_beta: f64) -> SmoothingParams {
    SmoothingParams {
        one_euro_pos_min_cutoff: pos_min_cutoff,
        one_euro_pos_beta: pos_beta,
        one_euro_rot_min_cutoff: rot_min_cutoff,
        one_euro_rot_beta: rot_beta,
        ..SmoothingParams::from_knob(DEFAULT_KNOB)
    }
}

/// Drives the One-Euro engine with an explicit dt per call, as the Android axis and 6DOF
/// tests do. The Smoother's first call only records the time (dt 0 leaves the axes
/// untouched), so every call after it hands the axes the dt given.
struct OneEuroDriver {
    smoother: Smoother,
    time: f64,
}

impl OneEuroDriver {
    fn new(p: &SmoothingParams) -> OneEuroDriver {
        let mut smoother = Smoother::new(p);
        smoother.filter(&Pose::ZERO, 1.0, Engine::OneEuro);
        OneEuroDriver { smoother, time: 1.0 }
    }

    fn filter(&mut self, d: &Pose, dt: f64) -> Pose {
        self.time += dt;
        self.smoother.filter(d, self.time, Engine::OneEuro)
    }

    fn x(&mut self, value: f64, dt: f64) -> f64 {
        self.filter(&px(value), dt).x
    }

    fn reset(&mut self, p: &SmoothingParams) {
        self.smoother.reset(p);
        self.smoother.filter(&Pose::ZERO, self.time, Engine::OneEuro);
    }
}

fn one_euro_axis(min_cutoff: f64, beta: f64) -> OneEuroDriver {
    OneEuroDriver::new(&one_euro_params(min_cutoff, beta, min_cutoff, beta))
}

fn one_euro_6dof() -> SmoothingParams {
    one_euro_params(1.5, 0.5, 2.0, 0.4)
}

const T0: f64 = 1.0;

#[test]
fn dropped_camera_frames_do_not_pulse_constant_motion() {
    for speed in [10.0, 30.0, 60.0] {
        let mut f = Smoother::new(&accela_params(0.020649047728786892, 0.01580082623726755, 0.8292122897635248, 0.9056083436614054));
        let mut time = T0;
        let mut previous = f.filter(&Pose::ZERO, time, Engine::Accela);
        for frame in 0..180 {
            let dt = (if frame % 6 == 5 { 2.0 / 30.0 } else { 1.0 / 30.0 }) + if frame % 2 == 0 { 0.00005 } else { -0.00005 };
            time += dt;
            let input = (time - T0) * speed;
            let out = f.filter(&pose(input, 0.0, 0.0, input, 0.0, 0.0), time, Engine::Accela);
            if frame >= 60 {
                let yaw_step = ((out.yaw - previous.yaw + 540.0) % 360.0) - 180.0;
                near(speed, yaw_step / dt, 1.0);
                near(speed, (out.x - previous.x) / dt, 1.0);
            }
            previous = out;
        }
    }
}

#[test]
fn first_frame_outputs_input_unchanged() {
    let input = pose(12.0, 0.0, 0.0, 5.0, 0.0, 0.0);
    let out = default_accela().filter(&input, T0, Engine::Accela);
    near(input.x, out.x, 1e-9);
    near(input.yaw, out.yaw, 1e-3);
}

#[test]
fn deadzone_suppresses_sub_threshold_motion() {
    let mut f = default_accela();
    f.filter(&px(0.0), T0, Engine::Accela);
    let mut out = Pose::ZERO;
    let mut t = T0 + 0.016;
    for _ in 0..20 {
        out = f.filter(&px(0.01), t, Engine::Accela);
        t += 0.016;
    }
    assert_eq!(0.0, out.x);
}

#[test]
fn output_never_overshoots_input_and_approaches_asymptotically() {
    let mut f = default_accela();
    f.filter(&px(0.0), T0, Engine::Accela);
    let mut t = T0 + 0.016;
    let (mut max, mut first_out, mut last_out) = (0.0f64, 0.0, 0.0);
    for i in 0..2000 {
        let o = f.filter(&px(1.0), t, Engine::Accela);
        max = max.max(o.x);
        if i == 0 {
            first_out = o.x;
        }
        last_out = o.x;
        t += 0.016;
    }
    assert!(max <= 1.0 + 1e-6, "output overshot target: max={max}");
    assert!(last_out > first_out && last_out < 1.0, "filter is not converging: first={first_out} last={last_out}");
}

#[test]
fn long_gap_dt_cap_at_66_ms() {
    let mut f = default_accela();
    f.filter(&px(0.0), T0, Engine::Accela);
    let out = f.filter(&px(1.0), T0 + 10.0, Engine::Accela);
    let mut capped = default_accela();
    capped.filter(&px(0.0), T0, Engine::Accela);
    let at_cap = capped.filter(&px(1.0), T0 + 0.066, Engine::Accela);
    assert!(out.x < 1.0, "expected small step, got {}", out.x);
    near(at_cap.x, out.x, 1e-9);
}

#[test]
fn reset_restores_first_frame_behaviour() {
    let p = accela_params(0.03, 0.02, 1.6, 1.8);
    let mut f = Smoother::new(&p);
    f.filter(&px(5.0), T0, Engine::Accela);
    for i in 0..30 {
        f.filter(&px(5.0), T0 + 0.016 * (i + 1) as f64, Engine::Accela);
    }
    f.reset(&p);
    assert_eq!(9.0, f.filter(&px(9.0), 100.0, Engine::Accela).x);
}

#[test]
fn reverse_timestamp_is_ignored() {
    let mut f = default_accela();
    let first = f.filter(&px(1.0), 1.0, Engine::Accela);
    let second = f.filter(&px(99.0), 0.5, Engine::Accela);
    assert_eq!(first.x, second.x);
}

#[test]
fn rotation_axis_accumulates_via_quaternion() {
    let mut f = default_accela();
    f.filter(&pyaw(0.0), T0, Engine::Accela);
    let mut t = T0 + 0.016;
    let mut out = Pose::ZERO;
    let mut max_yaw = 0.0f64;
    for _ in 0..2000 {
        out = f.filter(&pyaw(20.0), t, Engine::Accela);
        max_yaw = max_yaw.max(out.yaw);
        t += 0.016;
    }
    assert!(max_yaw <= 20.0 + 1e-3, "yaw overshot 20 (max={max_yaw})");
    assert!(out.yaw > 10.0, "yaw did not converge meaningfully (final={})", out.yaw);
}

fn quat_accela(deadzone: f64) -> (Smoother, SmoothingParams) {
    let p = accela_params(deadzone, 0.0, 1.0, 1.0);
    (Smoother::new(&p), p)
}

#[test]
fn quaternion_accela_first_frame_returns_input_quaternion() {
    let (mut f, _) = quat_accela(0.0);
    let q = Quat::from_axis_angle(0.5, 0.0, 1.0, 0.0);
    assert_eq!(q, f.filter(&quat_pose(q), T0, Engine::Accela).quat);
}

#[test]
fn quaternion_accela_deadzone_swallows_sub_threshold_rotation() {
    let (mut f, _) = quat_accela(5.0);
    let q0 = Quat::from_axis_angle(0.0, 0.0, 1.0, 0.0);
    f.filter(&quat_pose(q0), T0, Engine::Accela);
    let tiny = Quat::from_axis_angle((0.5 * PI / 180.0) as f32, 0.0, 1.0, 0.0);
    assert_eq!(q0, f.filter(&quat_pose(tiny), T0 + 0.016, Engine::Accela).quat);
}

#[test]
fn quaternion_accela_shortest_path_handles_quaternion_double_cover() {
    let (mut f, _) = quat_accela(0.0);
    let q = Quat::from_axis_angle(0.3, 0.0, 1.0, 0.0);
    f.filter(&quat_pose(q), T0, Engine::Accela);
    let out = f.filter(&quat_pose(-q), T0 + 0.016, Engine::Accela).quat;
    let rel = (out * q.inverse()).angle();
    assert!(rel < 0.1, "relative angle = {rel} rad (should be ~0)");
}

#[test]
fn quaternion_accela_non_positive_dt_keeps_last_output() {
    let (mut f, _) = quat_accela(0.0);
    f.filter(&quat_pose(Quat::IDENTITY), T0, Engine::Accela);
    let out = f.filter(&quat_pose(Quat::from_axis_angle(1.0, 0.0, 1.0, 0.0)), T0 - 0.5, Engine::Accela);
    assert_eq!(Quat::IDENTITY, out.quat);
}

#[test]
fn quaternion_accela_reset_returns_to_identity_and_init_state() {
    let (mut f, p) = quat_accela(0.0);
    f.filter(&quat_pose(Quat::from_axis_angle(1.0, 0.0, 1.0, 0.0)), T0, Engine::Accela);
    f.reset(&p);
    let fresh = f.filter(&quat_pose(Quat::from_axis_angle(0.5, 1.0, 0.0, 0.0)), 50.0, Engine::Accela);
    assert_eq!(Quat::from_axis_angle(0.5, 1.0, 0.0, 0.0), fresh.quat);
}

#[test]
#[should_panic(expected = "at least one point")]
fn empty_curve_is_refused() {
    Spline::new(vec![]);
}

#[test]
fn single_point_clamps_in_both_directions() {
    let s = Spline::new(vec![(2.0, 7.0)]);
    assert_eq!(7.0, s.value(0.5));
    assert_eq!(7.0, s.value(2.0));
    assert_eq!(7.0, s.value(100.0));
}

#[test]
fn before_first_point_clamps_to_first_y() {
    let s = Spline::new(vec![(1.0, 5.0), (3.0, 9.0)]);
    assert_eq!(5.0, s.value(0.0));
    assert_eq!(5.0, s.value(-0.5));
}

#[test]
fn after_last_point_clamps_to_last_y() {
    let s = Spline::new(vec![(0.0, 0.0), (1.0, 2.0), (2.0, 4.0)]);
    assert_eq!(4.0, s.value(2.5));
    assert_eq!(4.0, s.value(999.0));
}

#[test]
fn exact_knot_returns_exact_value() {
    assert_eq!(10.0, Spline::new(vec![(0.0, 0.0), (1.0, 10.0), (2.0, 20.0)]).value(1.0));
}

#[test]
fn midpoint_interpolates_linearly() {
    near(5.0, Spline::new(vec![(0.0, 0.0), (2.0, 10.0)]).value(1.0), 1e-12);
}

#[test]
fn uses_absolute_value_of_input() {
    near(5.0, Spline::new(vec![(0.0, 0.0), (2.0, 10.0)]).value(-1.0), 1e-12);
}

#[test]
fn unsorted_points_are_sorted_internally() {
    near(5.0, Spline::new(vec![(2.0, 10.0), (0.0, 0.0)]).value(1.0), 1e-12);
}

#[test]
fn matches_default_rotation_curve_at_tabulated_knots() {
    let s = Spline::new(vec![(0.0, 0.0), (0.2, 0.05), (0.4, 0.15), (0.7, 0.4), (1.0, 0.9), (1.5, 2.0), (2.2, 4.5), (3.0, 8.0)]);
    near(0.05, s.value(0.2), 1e-12);
    near(0.9, s.value(1.0), 1e-12);
    near(1.45, s.value(1.25), 1e-12);
}

#[test]
fn one_euro_first_frame_returns_input_unchanged() {
    let mut f = one_euro_axis(1.0, 0.7);
    near(2.5, f.x(2.5, 1.0 / 60.0), 1e-9);
}

#[test]
fn one_euro_non_positive_dt_returns_input_unchanged() {
    let mut f = one_euro_axis(1.0, 0.7);
    f.x(0.0, 1.0 / 60.0);
    assert_eq!(5.0, f.x(5.0, 0.0));
    assert_eq!(5.0, f.x(5.0, -1.0));
}

#[test]
fn one_euro_constant_input_converges_to_constant_value() {
    let mut f = one_euro_axis(1.0, 0.7);
    let mut last = 0.0;
    for _ in 0..200 {
        last = f.x(2.5, 1.0 / 60.0);
    }
    near(2.5, last, 1e-3);
}

#[test]
fn one_euro_reset_returns_to_first_frame_behaviour() {
    let p = one_euro_params(1.0, 0.7, 1.0, 0.7);
    let mut f = OneEuroDriver::new(&p);
    for _ in 0..50 {
        f.x(7.0, 1.0 / 60.0);
    }
    f.reset(&p);
    assert_eq!(9.5, f.x(9.5, 1.0 / 60.0));
}

#[test]
fn one_euro_smoothing_lags_behind_step() {
    let mut f = one_euro_axis(1.0, 0.0);
    f.x(0.0, 1.0 / 60.0);
    let out = f.x(10.0, 1.0 / 60.0);
    assert!(out > 0.0 && out < 10.0, "expected 0 < {out} < 10");
}

#[test]
fn one_euro_angle_wrapping_blends_shortest_path_across_boundary() {
    let mut f = one_euro_axis(1.0, 0.0);
    f.filter(&pose(179.0, 0.0, 0.0, 179.0, 0.0, 0.0), 1.0 / 60.0);
    let out = f.filter(&pose(-179.0, 0.0, 0.0, -179.0, 0.0, 0.0), 1.0 / 60.0);
    let (wrap_out, no_wrap_out) = (out.yaw, out.x);
    assert!(wrap_out.abs() > 170.0, "wrapOut={wrap_out} should stay near the +180 seam");
    assert!(no_wrap_out.abs() < 170.0, "noWrapOut={no_wrap_out} should drift toward 0 (linear blend)");
}

#[test]
fn one_euro_faster_movement_produces_less_smoothing() {
    let mut slow = one_euro_axis(0.5, 1.0);
    let mut fast = one_euro_axis(0.5, 1.0);
    slow.x(0.0, 1.0 / 60.0);
    fast.x(0.0, 1.0 / 60.0);
    let (mut slow_out, mut fast_out) = (0.0, 0.0);
    for i in 1..=3 {
        slow_out = slow.x(0.01 * i as f64, 1.0 / 60.0);
        fast_out = fast.x(i as f64, 1.0 / 60.0);
    }
    let (slow_ratio, fast_ratio) = (slow_out / 0.03, fast_out / 3.0);
    assert!(fast_ratio > slow_ratio, "fast={fast_ratio} slow={slow_ratio}");
}

#[test]
fn one_euro_6dof_first_frame_matches_input_euler_components() {
    let mut f = OneEuroDriver::new(&one_euro_6dof());
    let input = pose(10.0, -5.0, 3.0, 1.0, 2.0, 3.0);
    let out = f.filter(&input, 1.0 / 60.0);
    near(input.yaw, out.yaw, 1e-9);
    near(input.pitch, out.pitch, 1e-9);
    near(input.roll, out.roll, 1e-9);
    near(input.x, out.x, 1e-9);
    near(input.y, out.y, 1e-9);
    near(input.z, out.z, 1e-9);
}

#[test]
fn one_euro_6dof_filtered_quaternion_rebuilt_from_filtered_euler() {
    let mut f = OneEuroDriver::new(&one_euro_6dof());
    f.filter(&pyaw(0.0), 1.0 / 60.0);
    let out = f.filter(&pyaw(30.0), 1.0 / 60.0);
    let (yq, pq, rq) = to_euler_yxz(out.quat);
    near(out.yaw, yq, 1e-3);
    near(out.pitch, pq, 1e-3);
    near(out.roll, rq, 1e-3);
}

#[test]
fn one_euro_6dof_reset_forgets_history() {
    let p = one_euro_6dof();
    let mut f = OneEuroDriver::new(&p);
    for _ in 0..60 {
        f.filter(&pyaw(30.0), 1.0 / 60.0);
    }
    f.reset(&p);
    near(99.0, f.filter(&pyaw(99.0), 1.0 / 60.0).yaw, 1e-9);
}

#[test]
fn one_euro_6dof_update_parameters_affects_smoothing_aggressiveness() {
    let mut sharp = OneEuroDriver::new(&one_euro_6dof());
    sharp.smoother.set(&one_euro_params(50.0, 5.0, 50.0, 5.0));
    let mut smooth = OneEuroDriver::new(&one_euro_6dof());
    smooth.smoother.set(&one_euro_params(0.1, 0.0, 0.1, 0.0));
    sharp.filter(&pyaw(0.0), 1.0 / 60.0);
    smooth.filter(&pyaw(0.0), 1.0 / 60.0);
    let sharp_out = sharp.filter(&pyaw(10.0), 1.0 / 60.0);
    let smooth_out = smooth.filter(&pyaw(10.0), 1.0 / 60.0);
    assert!(sharp_out.yaw > smooth_out.yaw, "sharp={} smooth={}", sharp_out.yaw, smooth_out.yaw);
}

fn depth_params() -> SmoothingParams {
    accela_params(0.03, 0.02 * 2.5f64.powf(0.32), 1.6, 1.6 * (2.6f64 / 1.6).powf(0.32))
}

#[test]
fn small_depth_steps_settle_within_one_second_at_camera_rates() {
    for fps in [15, 30, 60] {
        let mut f = Smoother::new(&depth_params());
        f.filter(&Pose::ZERO, 10.0, Engine::Accela);
        let mut result = Pose::ZERO;
        for i in 1..=fps {
            result = f.filter(&pz(1.0), 10.0 + i as f64 / fps as f64, Engine::Accela);
            assert_eq!(0.0, result.x);
            assert_eq!(0.0, result.y);
            assert!((0.0..=1.0).contains(&result.z), "{fps} Hz frame {i}: z={}", result.z);
        }
        assert!(result.z > 0.95, "{fps} Hz: {} cm", result.z);
    }
}

#[test]
fn slow_centimetre_movement_retains_its_direction_and_amplitude() {
    let mut f = Smoother::new(&depth_params());
    let (mut covariance, mut variance) = (0.0, 0.0);
    for i in 0..1200 {
        let input = (2.0 * PI * i as f64 / 240.0).sin();
        let output = f.filter(&pz(input), 10.0 + i as f64 / 30.0, Engine::Accela).z;
        if i >= 240 {
            covariance += input * output;
            variance += input * input;
        }
    }
    assert!(covariance / variance > 0.9, "ratio {}", covariance / variance);
}

#[test]
fn reset_reinitializes_depth_without_an_old_reference() {
    let p = depth_params();
    let mut f = Smoother::new(&p);
    f.filter(&pz(90.0), 10.0, Engine::Accela);
    f.filter(&pz(85.0), 10.1, Engine::Accela);
    f.reset(&p);
    assert_eq!(40.0, f.filter(&pz(40.0), 12.0, Engine::Accela).z);
}

fn processor() -> Smoother {
    Smoother::new(&SmoothingParams::from_knob(DEFAULT_KNOB))
}

#[test]
fn off_engine_returns_input_unchanged() {
    let input = pose(12.3, 0.0, 0.0, 4.5, 0.0, 0.0);
    let out = processor().filter(&input, 0.0, Engine::Off);
    assert_eq!(input.x, out.x);
    assert_eq!(input.yaw, out.yaw);
    assert_eq!(input.quat, out.quat);
}

#[test]
fn accela_engine_smooths_toward_target_over_time() {
    let mut p = processor();
    p.filter(&px(0.0), 1.0, Engine::Accela);
    let out = p.filter(&px(1.0), 1.016, Engine::Accela);
    assert!((0.0..=1.0).contains(&out.x), "Accela should be smoothing (got x={})", out.x);
    assert_ne!(1.0, out.x);
}

#[test]
fn one_euro_engine_smooths_first_frame_pass_through() {
    let input = pose(5.0, 0.0, 0.0, 2.0, 0.0, 0.0);
    let out = processor().filter(&input, 1.0, Engine::OneEuro);
    near(input.x, out.x, 1e-9);
    near(input.yaw, out.yaw, 1e-9);
}

#[test]
fn one_euro_dt_capped_at_66_ms() {
    // The first frame has no time before it, and the second only starts the filter off, so
    // the step comes third.
    let mut p = processor();
    p.filter(&px(0.0), 1.0, Engine::OneEuro);
    p.filter(&px(0.0), 1.016, Engine::OneEuro);
    let out_small = p.filter(&px(1.0), 1.082, Engine::OneEuro);
    let mut p2 = processor();
    p2.filter(&px(0.0), 1.0, Engine::OneEuro);
    p2.filter(&px(0.0), 1.016, Engine::OneEuro);
    let out_big = p2.filter(&px(1.0), 11.016, Engine::OneEuro);
    assert!(out_small.x < 1.0, "expected a smoothed step, got {}", out_small.x);
    assert!(
        (out_small.x - out_big.x).abs() < 1e-6,
        "10s gap should be capped to ~66ms: small={} big={}",
        out_small.x,
        out_big.x
    );
}

#[test]
fn processor_reset_forgets_history() {
    let params = SmoothingParams::from_knob(DEFAULT_KNOB);
    let mut p = Smoother::new(&params);
    for i in 0..60 {
        p.filter(&px(1.0), 1.0 + 0.016 * (i + 1) as f64, Engine::Accela);
    }
    p.reset(&params);
    assert_eq!(9.0, p.filter(&px(9.0), 100.0, Engine::Accela).x);
}

#[test]
fn update_filter_reconfigures_parameters() {
    let mut p = processor();
    let mut baseline = processor();
    p.filter(&px(0.0), 1.0, Engine::Accela);
    baseline.filter(&px(0.0), 1.0, Engine::Accela);
    let tight = SmoothingParams {
        accela_rotation_deadzone: 0.0,
        accela_position_deadzone: 0.0,
        accela_position_smoothing: 0.01,
        accela_rotation_smoothing: 0.01,
        ..SmoothingParams::from_knob(DEFAULT_KNOB)
    };
    p.set(&tight);
    let out = p.filter(&px(1.0), 1.016, Engine::Accela);
    let original = baseline.filter(&px(1.0), 1.016, Engine::Accela);
    assert!(out.x > original.x, "tight {} vs original {}", out.x, original.x);
    assert!(out.x < 1.0, "retuning must preserve filter state");
}

#[test]
fn switching_engines_between_frames_is_stable() {
    let mut p = processor();
    p.filter(&px(0.0), 1.0, Engine::Off);
    let a = p.filter(&px(0.5), 1.016, Engine::Accela);
    let e = p.filter(&px(1.0), 1.032, Engine::OneEuro);
    assert!(a.x.is_finite() && e.x.is_finite());
}

#[test]
fn headshot_default_knob_restores_the_measured_one_euro_profile() {
    assert_eq!(0.75, DEFAULT_KNOB);
    let s = SmoothingParams::from_knob(DEFAULT_KNOB);
    near(0.351327121257782, s.one_euro_rot_min_cutoff, 1e-9);
    near(0.019368723034858704, s.one_euro_rot_beta, 1e-9);
    near(0.548589506527675, s.one_euro_pos_min_cutoff, 1e-9);
    near(0.011848488281361477, s.one_euro_pos_beta, 1e-9);
}

#[test]
fn out_of_range_inputs_clamp_to_endpoints() {
    assert_eq!(SmoothingParams::from_knob(0.0), SmoothingParams::from_knob(-5.0));
    assert_eq!(SmoothingParams::from_knob(1.0), SmoothingParams::from_knob(9.0));
}

#[test]
fn endpoints_hit_ridge_extremes() {
    let lo = SmoothingParams::from_knob(0.0);
    let hi = SmoothingParams::from_knob(1.0);
    near(3.0, lo.one_euro_rot_min_cutoff, 1e-9);
    near(0.35, hi.one_euro_rot_min_cutoff, 1e-9);
    near(0.3, lo.accela_rotation_smoothing, 1e-9);
    near(2.4, hi.accela_rotation_smoothing, 1e-9);
    assert!(hi.accela_rotation_deadzone <= 0.1, "top-of-knob deadzone must stay small");
}

#[test]
fn more_smoothing_lowers_one_euro_cutoff_and_raises_accela_gain() {
    let samples: Vec<_> = (0..=10).map(|i| SmoothingParams::from_knob(i as f64 / 10.0)).collect();
    for w in samples.windows(2) {
        let (prev, cur) = (w[0], w[1]);
        assert!(cur.one_euro_rot_min_cutoff < prev.one_euro_rot_min_cutoff, "oneEuroRotMinCutoff should decrease");
        assert!(cur.one_euro_rot_beta < prev.one_euro_rot_beta, "oneEuroRotBeta should decrease");
        assert!(cur.one_euro_pos_min_cutoff < prev.one_euro_pos_min_cutoff, "oneEuroPosMinCutoff should decrease");
        assert!(cur.accela_rotation_smoothing > prev.accela_rotation_smoothing, "accelaRotationSmoothing should increase");
        assert!(cur.accela_rotation_deadzone > prev.accela_rotation_deadzone, "accelaRotationDeadzone should increase");
    }
}

#[test]
fn the_smoothing_filters_are_named_as_the_package_names_them() {
    assert_eq!(Engine::from_name("headlock"), Ok(Engine::Headlock));
    assert_eq!(Engine::from_name("one-euro"), Ok(Engine::OneEuro));
    assert_eq!(Engine::from_name("accela"), Ok(Engine::Accela));
    assert_eq!(Engine::from_name("off"), Ok(Engine::Off));
    assert!(Engine::from_name("wobble").unwrap_err().contains("wobble"));
    assert_eq!(Engine::after_headlock_from_name(None), Ok(headshot::output::WEBCAM_SMOOTHING.after_engine));
    assert_eq!(Engine::after_headlock_from_name(Some("one-euro")), Ok(Engine::OneEuro));
    assert_eq!(Engine::after_headlock_from_name(Some("accela")), Ok(Engine::Accela));
    assert!(Engine::after_headlock_from_name(Some("headlock")).unwrap_err().contains("headlock"));
}
