// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::pose::Pose;
use headshot::quat::{from_euler_yxz, to_euler_yxz, Quat};

fn pose(yaw: f64, pitch: f64, roll: f64, x: f64, y: f64, z: f64) -> Pose {
    Pose { x, y, z, yaw, pitch, roll, quat: from_euler_yxz(yaw, pitch, roll), capture_ns: 0 }
}

fn rot(yaw: f64, pitch: f64, roll: f64) -> Pose {
    pose(yaw, pitch, roll, 0.0, 0.0, 0.0)
}

fn near(expected: f64, actual: f64, tol: f64) {
    assert!((expected - actual).abs() <= tol, "expected ~{expected} actual {actual} (tol {tol})");
}

#[test]
fn zero_is_identity() {
    assert_eq!(0.0, Pose::ZERO.x);
    assert_eq!(Quat::IDENTITY, Pose::ZERO.quat);
}

#[test]
fn minus_subtracts_position_and_angle_components() {
    let d = pose(30.0, 0.0, 0.0, 5.0, 0.0, 0.0).minus(&pose(10.0, 0.0, 0.0, 2.0, 0.0, 0.0));
    near(3.0, d.x, 1e-9);
    near(20.0, d.yaw, 1e-9);
}

#[test]
fn minus_quaternion_is_relative_rotation() {
    let d = rot(30.0, 0.0, 0.0).minus(&rot(10.0, 0.0, 0.0));
    let (yaw, _, _) = to_euler_yxz(d.quat);
    near(20.0, yaw, 1e-3);
}

#[test]
fn capture_ns_survives_minus() {
    let live = Pose { x: 1.0, yaw: 10.0, capture_ns: 123_456_789, ..Pose::ZERO };
    let offset = Pose { x: 0.5, yaw: 5.0, capture_ns: 42, ..Pose::ZERO };
    assert_eq!(123_456_789, live.minus(&offset).capture_ns);
}

#[test]
fn eye_anchored_at_neutral_adds_the_constant_offset() {
    let out = Pose::ZERO.eye_anchored(3.0, 2.0);
    near(0.0, out.x, 1e-5);
    near(3.0, out.y, 1e-5);
    near(-2.0, out.z, 1e-5);
    assert_eq!(rot(0.0, 0.0, 0.0).quat, rot(0.0, 0.0, 0.0).eye_anchored(3.0, 2.0).quat);
}

#[test]
fn eye_anchored_looking_straight_down_drops_the_eyes_below_head_centre() {
    let out = rot(0.0, -90.0, 0.0).eye_anchored(3.0, 2.0);
    near(0.0, out.x, 1e-5);
    near(-2.0, out.y, 1e-5);
    near(-3.0, out.z, 1e-5);
}

#[test]
fn eye_anchored_yaw_swings_the_eyes_laterally() {
    let out = rot(90.0, 0.0, 0.0).eye_anchored(3.0, 2.0);
    near(-2.0, out.x, 1e-5);
    near(3.0, out.y, 1e-5);
    near(0.0, out.z, 1e-5);
}

#[test]
fn eye_anchored_lean_shows_up_as_lateral_x() {
    let out = rot(0.0, 0.0, 90.0).eye_anchored(3.0, 2.0);
    near(3.0, out.x, 1e-5);
    near(0.0, out.y, 1e-5);
    near(-2.0, out.z, 1e-5);
}
