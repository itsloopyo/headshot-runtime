// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::quat::{from_euler_yxz, rotation_from_two_vectors, slerp, to_euler_yxz, Quat};
use std::f32::consts::PI;

fn near_f(expected: f32, actual: f32, tol: f32) {
    assert!((expected - actual).abs() <= tol, "expected ~{expected} actual {actual} (tol {tol})");
}

fn near_d(expected: f64, actual: f64, tol: f64) {
    assert!((expected - actual).abs() <= tol, "expected ~{expected} actual {actual} (tol {tol})");
}

const EPS_F: f32 = 1e-5;
const EPS_DEG: f64 = 1e-4;

#[test]
fn identity_has_unit_w_and_zero_vector() {
    let q = Quat::IDENTITY;
    assert_eq!((q.w, q.x, q.y, q.z), (1.0, 0.0, 0.0, 0.0));
    near_f(1.0, q.length(), EPS_F);
}

#[test]
fn from_axis_angle_with_a_degenerate_axis_returns_identity() {
    assert_eq!(Quat::from_axis_angle(1.0, 0.0, 0.0, 0.0), Quat::IDENTITY);
}

#[test]
fn from_axis_angle_normalises_the_axis() {
    let q = Quat::from_axis_angle(PI / 2.0, 0.0, 2.0, 0.0);
    near_f(1.0, q.length(), 1e-6);
    near_f((PI / 4.0).cos(), q.w, EPS_F);
    near_f((PI / 4.0).sin(), q.y, EPS_F);
    near_f(0.0, q.x, EPS_F);
    near_f(0.0, q.z, EPS_F);
}

#[test]
fn multiplication_by_identity_is_a_no_op() {
    let q = Quat::from_axis_angle(0.7, 0.3, 0.1, -0.2);
    let r = q * Quat::IDENTITY;
    near_f(q.w, r.w, EPS_F);
    near_f(q.x, r.x, EPS_F);
    near_f(q.y, r.y, EPS_F);
    near_f(q.z, r.z, EPS_F);
}

#[test]
fn multiplication_by_the_inverse_gives_identity() {
    let q = Quat::from_axis_angle(0.9, 0.5, -0.4, 0.7);
    let r = q * q.inverse();
    near_f(1.0, r.w, 1e-5);
    near_f(0.0, r.x, 1e-5);
    near_f(0.0, r.y, 1e-5);
    near_f(0.0, r.z, 1e-5);
}

#[test]
fn multiplication_is_not_commutative() {
    let a = Quat::from_axis_angle(PI / 2.0, 1.0, 0.0, 0.0);
    let b = Quat::from_axis_angle(PI / 2.0, 0.0, 1.0, 0.0);
    let (ab, ba) = (a * b, b * a);
    assert!(
        (ab.w - ba.w).abs() > 1e-6 || (ab.x - ba.x).abs() > 1e-6 || (ab.y - ba.y).abs() > 1e-6 || (ab.z - ba.z).abs() > 1e-6
    );
}

#[test]
fn normalize_rescales_to_unit() {
    let q = Quat::new(2.0, 0.0, 0.0, 0.0).normalize();
    near_f(1.0, q.w, EPS_F);
    near_f(1.0, q.length(), EPS_F);
}

#[test]
fn normalize_of_near_zero_returns_identity() {
    assert_eq!(Quat::new(0.0, 0.0, 0.0, 0.0).normalize(), Quat::IDENTITY);
}

#[test]
fn unary_minus_negates_all_components() {
    let n = -Quat::new(0.5, 0.5, 0.5, 0.5);
    assert_eq!((n.w, n.x, n.y, n.z), (-0.5, -0.5, -0.5, -0.5));
}

#[test]
fn angle_and_axis_recover_their_inputs() {
    let q = Quat::from_axis_angle(0.8, 0.0, 0.0, 1.0);
    near_f(0.8, q.angle(), 1e-5);
    let axis = q.axis();
    near_f(0.0, axis[0], EPS_F);
    near_f(0.0, axis[1], EPS_F);
    near_f(1.0, axis[2], EPS_F);
}

#[test]
fn angle_is_always_positive() {
    let q = -Quat::from_axis_angle(0.5, 0.0, 1.0, 0.0);
    assert!(q.angle() >= 0.0, "angle was {}", q.angle());
    near_f(0.5, q.angle(), 1e-5);
}

#[test]
fn axis_of_identity_is_the_default() {
    assert_eq!(Quat::IDENTITY.axis(), [0.0, 1.0, 0.0]);
}

#[test]
fn rotation_matrix_of_identity_is_identity() {
    let m = Quat::IDENTITY.to_rotation_matrix();
    let expected = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    for i in 0..9 {
        near_f(expected[i], m[i], EPS_F);
    }
}

#[test]
fn rotation_matrix_for_90_degrees_of_yaw_matches() {
    let m = Quat::from_axis_angle(PI / 2.0, 0.0, 1.0, 0.0).to_rotation_matrix();
    near_f(0.0, m[0], 1e-6);
    near_f(1.0, m[6], 1e-6);
    near_f(0.0, m[8], 1e-6);
}

#[test]
fn slerp_at_the_endpoints_returns_the_endpoints() {
    let a = Quat::from_axis_angle(0.2, 0.0, 1.0, 0.0);
    let b = Quat::from_axis_angle(1.1, 1.0, 0.0, 0.0);
    let (s0, s1) = (slerp(a, b, 0.0), slerp(a, b, 1.0));
    for (e, g) in [(a, s0), (b, s1)] {
        near_f(e.w, g.w, 1e-5);
        near_f(e.x, g.x, 1e-5);
        near_f(e.y, g.y, 1e-5);
        near_f(e.z, g.z, 1e-5);
    }
}

#[test]
fn slerp_halfway_between_zero_and_90_degrees_of_yaw_is_45_degrees() {
    let b = Quat::from_axis_angle(PI / 2.0, 0.0, 1.0, 0.0);
    near_f(PI / 4.0, slerp(Quat::IDENTITY, b, 0.5).angle(), 1e-5);
}

#[test]
fn slerp_takes_the_shortest_path() {
    let b = Quat::from_axis_angle(0.2, 0.0, 1.0, 0.0);
    near_f(slerp(Quat::IDENTITY, b, 0.5).angle(), slerp(Quat::IDENTITY, -b, 0.5).angle(), 1e-5);
}

#[test]
fn slerp_of_close_quaternions_falls_back_to_lerp_without_nan() {
    let a = Quat::new(1.0, 1e-4, 0.0, 0.0).normalize();
    let b = Quat::new(1.0, 2e-4, 0.0, 0.0).normalize();
    let m = slerp(a, b, 0.5);
    assert!(m.is_finite());
    near_f(1.0, m.length(), 1e-5);
}

#[test]
fn identity_quaternion_euler_is_zero() {
    let (y, p, r) = to_euler_yxz(Quat::IDENTITY);
    near_d(0.0, y, 1e-9);
    near_d(0.0, p, 1e-9);
    near_d(0.0, r, 1e-9);
}

#[test]
fn yaw_only_round_trips() {
    let (y, p, r) = to_euler_yxz(from_euler_yxz(30.0, 0.0, 0.0));
    near_d(30.0, y, EPS_DEG);
    near_d(0.0, p, EPS_DEG);
    near_d(0.0, r, EPS_DEG);
}

#[test]
fn pitch_only_round_trips() {
    let (y, p, r) = to_euler_yxz(from_euler_yxz(0.0, 25.0, 0.0));
    near_d(0.0, y, EPS_DEG);
    near_d(25.0, p, EPS_DEG);
    near_d(0.0, r, EPS_DEG);
}

#[test]
fn roll_only_round_trips() {
    let (y, p, r) = to_euler_yxz(from_euler_yxz(0.0, 0.0, -40.0));
    near_d(0.0, y, EPS_DEG);
    near_d(0.0, p, EPS_DEG);
    near_d(-40.0, r, EPS_DEG);
}

#[test]
fn combined_euler_round_trips_within_tolerance() {
    for (y0, p0, r0) in [(10.0, 5.0, -15.0), (-45.0, 30.0, 20.0), (80.0, -20.0, 60.0), (-179.0, 10.0, 0.0)] {
        let (y, p, r) = to_euler_yxz(from_euler_yxz(y0, p0, r0));
        near_d(y0, y, 1e-3);
        near_d(p0, p, 1e-3);
        near_d(r0, r, 1e-3);
    }
}

#[test]
fn gimbal_lock_gives_finite_values_and_zero_roll() {
    let (y, p, r) = to_euler_yxz(from_euler_yxz(0.0, 90.0, 0.0));
    assert!(y.is_finite() && p.is_finite() && r.is_finite());
    near_d(90.0, p, 1e-3);
    near_d(0.0, r, 1e-9);
}

#[test]
fn euler_of_a_non_normalised_quaternion_is_still_finite() {
    let (y, p, r) = to_euler_yxz(Quat::new(1.001, 0.01, 0.02, 0.005));
    assert!(y.is_finite() && p.is_finite() && r.is_finite());
}

#[test]
fn euler_to_quaternion_returns_a_unit_quaternion() {
    near_f(1.0, from_euler_yxz(33.0, -12.0, 7.0).length(), 1e-6);
}

fn rotate(q: Quat, v: [f32; 3]) -> [f32; 3] {
    let m = q.to_rotation_matrix();
    [
        m[0] * v[0] + m[3] * v[1] + m[6] * v[2],
        m[1] * v[0] + m[4] * v[1] + m[7] * v[2],
        m[2] * v[0] + m[5] * v[1] + m[8] * v[2],
    ]
}

#[test]
fn rotation_from_two_vectors_maps_a_onto_b() {
    let out = rotate(rotation_from_two_vectors([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), [-1.0, 0.0, 0.0]);
    near_f(0.0, out[0], 1e-6);
    near_f(0.0, out[1], 1e-6);
    near_f(1.0, out[2], 1e-6);
}

#[test]
fn rotation_from_two_vectors_handles_unnormalized_inputs() {
    let out = rotate(rotation_from_two_vectors([-2.0, 0.0, 0.0], [0.0, 30.0, 40.0]), [-1.0, 0.0, 0.0]);
    near_f(0.0, out[0], 1e-6);
    near_f(0.6, out[1], 1e-6);
    near_f(0.8, out[2], 1e-6);
}

#[test]
fn zero_length_input_returns_identity_instead_of_nan() {
    assert_eq!(rotation_from_two_vectors([-1.0, 0.0, 0.0], [0.0, 0.0, 0.0]), Quat::IDENTITY);
    assert_eq!(rotation_from_two_vectors([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]), Quat::IDENTITY);
}

#[test]
fn non_finite_input_returns_identity() {
    assert_eq!(rotation_from_two_vectors([-1.0, 0.0, 0.0], [f32::NAN, 0.0, 0.0]), Quat::IDENTITY);
}

#[test]
fn antiparallel_inputs_give_a_half_turn() {
    let out = rotate(rotation_from_two_vectors([1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]), [1.0, 0.0, 0.0]);
    near_f(-1.0, out[0], 1e-6);
}
