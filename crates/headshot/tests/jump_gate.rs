// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::jump_gate::{Held, JumpGate};
use headshot::quat::from_euler_yxz;

fn pose(yaw: f64, pitch: f64, roll: f64, x: f64, y: f64, z: f64) -> Held {
    Held { quat: from_euler_yxz(yaw, pitch, roll), yaw, pitch, roll, x, y, z }
}

fn feed(g: &mut JumpGate, yaw: f64) -> bool {
    g.accept(pose(yaw, 0.0, 0.0, 0.0, 0.0, 0.0))
}

fn feed_rot(g: &mut JumpGate, yaw: f64, pitch: f64, roll: f64) -> bool {
    g.accept(pose(yaw, pitch, roll, 0.0, 0.0, 0.0))
}

fn near(expected: f64, actual: f64) {
    assert!((expected - actual).abs() <= 1e-9, "expected {expected} actual {actual}");
}

#[test]
fn first_pose_always_accepted() {
    let mut g = JumpGate::default();
    assert!(feed_rot(&mut g, 150.0, -80.0, 40.0));
    near(150.0, g.held().yaw);
}

#[test]
fn small_motion_passes_through() {
    let mut g = JumpGate::default();
    feed(&mut g, 0.0);
    for i in 1..=20 {
        assert!(feed(&mut g, i as f64 * 2.0), "frame {i}");
    }
    near(40.0, g.held().yaw);
}

#[test]
fn single_frame_flip_is_fully_masked() {
    let mut g = JumpGate::default();
    feed(&mut g, 10.0);
    assert!(!feed(&mut g, 150.0));
    near(10.0, g.held().yaw);
    assert!(feed(&mut g, 11.0));
    near(11.0, g.held().yaw);
}

#[test]
fn flip_and_return_after_two_frames_never_leaks() {
    let mut g = JumpGate::default();
    feed(&mut g, 10.0);
    assert!(!feed(&mut g, 150.0));
    assert!(!feed(&mut g, 151.0));
    assert!(feed(&mut g, 12.0));
    near(12.0, g.held().yaw);
}

#[test]
fn genuine_fast_turn_confirms_in_three_frames() {
    let mut g = JumpGate::default();
    feed(&mut g, 0.0);
    assert!(!feed(&mut g, 40.0));
    assert!(!feed(&mut g, 70.0));
    assert!(feed(&mut g, 100.0));
    near(100.0, g.held().yaw);
}

#[test]
fn persistent_stable_pose_confirms_in_three_frames() {
    let mut g = JumpGate::default();
    feed(&mut g, 0.0);
    assert!(!feed(&mut g, 90.0));
    assert!(!feed(&mut g, 91.0));
    assert!(feed(&mut g, 90.5));
    near(90.5, g.held().yaw);
}

#[test]
fn inconsistent_garbage_accepts_at_max_hold() {
    let mut g = JumpGate::default();
    feed(&mut g, 0.0);
    for v in [120.0, -110.0, 60.0, 170.0, -150.0] {
        assert!(!feed(&mut g, v), "garbage {v} was accepted");
    }
    assert!(feed(&mut g, 100.0));
}

#[test]
fn position_held_with_rotation() {
    let mut g = JumpGate::default();
    g.accept(pose(0.0, 0.0, 0.0, 1.0, 2.0, 3.0));
    assert!(!g.accept(pose(150.0, 0.0, 0.0, 9.0, 9.0, 9.0)));
    near(1.0, g.held().x);
    near(2.0, g.held().y);
    near(3.0, g.held().z);
    assert!(g.accept(pose(1.0, 0.0, 0.0, 1.1, 2.1, 3.1)));
    near(1.1, g.held().x);
}

#[test]
fn jump_measured_through_wrap_seam() {
    let mut g = JumpGate::default();
    feed(&mut g, 179.0);
    assert!(feed(&mut g, -179.0));
    near(-179.0, g.held().yaw);
}

#[test]
fn reset_forgets_accepted_pose() {
    let mut g = JumpGate::default();
    feed(&mut g, 0.0);
    g.reset();
    assert!(feed(&mut g, 120.0));
    near(120.0, g.held().yaw);
}

#[test]
fn any_axis_can_trigger_the_gate() {
    let mut g = JumpGate::default();
    feed_rot(&mut g, 0.0, 0.0, 0.0);
    assert!(!feed_rot(&mut g, 0.0, 0.0, 90.0));
}

#[test]
fn legitimate_motion_across_pitch_pole_is_not_a_jump() {
    let mut g = JumpGate::default();
    assert!(feed_rot(&mut g, 0.0, 85.0, 0.0));
    assert!(feed_rot(&mut g, 178.0, 88.0, 178.0));
    near(178.0, g.held().yaw);
}

#[test]
fn genuine_flip_at_the_pole_is_still_caught() {
    let mut g = JumpGate::default();
    feed_rot(&mut g, 0.0, 85.0, 0.0);
    assert!(!feed_rot(&mut g, 0.0, -85.0, 0.0));
    near(85.0, g.held().pitch);
}

#[test]
fn held_quat_tracks_accepted_pose() {
    let mut g = JumpGate::default();
    let q = from_euler_yxz(20.0, 10.0, 5.0);
    g.accept(pose(20.0, 10.0, 5.0, 0.0, 0.0, 0.0));
    assert_eq!(q, g.held().quat);
    assert!(!feed(&mut g, 160.0));
    assert_eq!(q, g.held().quat);
}
