// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The camera's up, through the C ABI as an app calls it.

use headshot::quat::{from_euler_yxz, Quat};
use headshot_ffi::*;

const FRAME_NS: i64 = 16_666_667;
const START_NS: i64 = 5_000_000_000;

fn transform(q: Quat, [x, y, z]: [f32; 3]) -> [f32; 16] {
    let m = q.to_rotation_matrix();
    [m[0], m[1], m[2], 0.0, m[3], m[4], m[5], 0.0, m[6], m[7], m[8], 0.0, x, y, z, 1.0]
}

/// FNV-1a over every number a script's steps gave, bit for bit.
struct Digest(u64);

impl Digest {
    fn new() -> Digest {
        Digest(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, bits: u64) {
        for byte in bits.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn pose(&mut self, p: &HeadshotPose) {
        for v in [p.x, p.y, p.z, p.yaw, p.pitch, p.roll] {
            self.add(v.to_bits());
        }
        for v in [p.qw, p.qx, p.qy, p.qz] {
            self.add(u64::from(v.to_bits()));
        }
    }
}

/// The head's wander through a script: turning, nodding, tilting and moving at once.
fn wander(n: i64) -> (Quat, [f32; 3]) {
    let t = n as f64 / 60.0;
    let q = from_euler_yxz(25.0 * (0.9 * t).sin(), 12.0 * (1.3 * t).sin() - 8.0, 6.0 * (0.7 * t).cos());
    (q, [0.03 * (0.5 * t).sin() as f32, 0.01 * (0.8 * t).cos() as f32, 0.42 + 0.02 * (0.3 * t).sin() as f32])
}

/// A stand session through `headshot_arkit_*`, with `before` called on the handle first.
unsafe fn stand_script(before: impl Fn(*mut HeadshotArkit)) -> u64 {
    let handle = headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.5);
    before(handle);
    let mut digest = Digest::new();
    for n in 0..400 {
        let at = START_NS + n * FRAME_NS;
        if n == 150 {
            assert!(headshot_arkit_recenter(handle, HEADSHOT_REASON_MANUAL, at));
        }
        let camera = transform(from_euler_yxz(0.0, -20.0 + 0.001 * n as f64, 0.0), [0.0, 0.0, 0.0]);
        headshot_arkit_set_device(handle, camera.as_ptr());
        let (q, at_m) = wander(if (150..260).contains(&n) { 150 } else { n });
        let raw = headshot_arkit_face_pose(transform(q, at_m).as_ptr());
        let step = headshot_arkit_step(handle, &raw, at, at);
        digest.pose(&step.pose);
        digest.add(((step.taken as u64) << 32) | (step.taken_reason as u32 as u64));
        digest.add(step.pending as u64);
    }
    headshot_arkit_free(handle);
    digest.0
}

/// A hand-held session through `headshot_handheld_*`, with `before` called on the handle first.
unsafe fn handheld_script(before: impl Fn(*mut HeadshotHandheld)) -> u64 {
    let handle = headshot_handheld_new();
    before(handle);
    let mut digest = Digest::new();
    for n in 0..400 {
        let at = START_NS + n * FRAME_NS;
        if n == 200 {
            let attitude = [0.1f64, 0.2, -0.1, 0.97];
            let length = attitude.iter().map(|v| v * v).sum::<f64>().sqrt();
            headshot_handheld_set_headphones(handle, attitude.map(|v| v / length).as_ptr());
        }
        if n == 300 {
            headshot_handheld_recenter(handle, at);
        }
        let (q, at_m) = wander(if n < 120 { 0 } else { n });
        let head = transform(q, [at_m[0], at_m[1], -at_m[2]]);
        let step = headshot_handheld_step(handle, if n % 50 == 49 { std::ptr::null() } else { head.as_ptr() }, at, at, n >= 200);
        digest.pose(&step.pose);
        digest.add(u64::from(step.has_pose) | (u64::from(step.recentered) << 1) | (u64::from(step.from_headphones) << 2));
        digest.add(step.centre as u64);
    }
    headshot_handheld_free(handle);
    digest.0
}

/// What both scripts gave at ee0e65d, before the camera's up was added.
const STAND_BEFORE: u64 = 0x8c84_78a6_a8f7_c509;
const HANDHELD_BEFORE: u64 = 0xfafa_349d_6dfa_30a1;

#[test]
fn with_no_up_given_or_null_given_both_paths_are_as_they_were() {
    unsafe {
        assert_eq!(stand_script(|_| {}), STAND_BEFORE);
        assert_eq!(stand_script(|h| assert!(headshot_arkit_set_camera_up(h, std::ptr::null()))), STAND_BEFORE);
        assert_eq!(handheld_script(|_| {}), HANDHELD_BEFORE);
        assert_eq!(handheld_script(|h| assert!(headshot_handheld_set_camera_up(h, std::ptr::null()))), HANDHELD_BEFORE);
        // An up given and taken back leaves no trace.
        let given_and_taken_back = |h: *mut HeadshotArkit| {
            assert!(headshot_arkit_set_camera_up(h, tipped_up().as_ptr()));
            assert!(headshot_arkit_set_camera_up(h, std::ptr::null()));
        };
        assert_eq!(stand_script(given_and_taken_back), STAND_BEFORE);
    }
}

#[test]
fn an_up_with_no_direction_is_refused() {
    unsafe {
        let (stand, held) = (headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.0), headshot_handheld_new());
        for bad in [[0.0, 0.0, 0.0], [f64::NAN, 1.0, 0.0], [0.0, f64::INFINITY, 0.0]] {
            assert!(!headshot_arkit_set_camera_up(stand, bad.as_ptr()), "{bad:?}");
            assert!(!headshot_handheld_set_camera_up(held, bad.as_ptr()), "{bad:?}");
        }
        for odd in [[1e-200, 0.0, 0.0], [1e200, 1e200, 1e200]] {
            assert!(headshot_arkit_set_camera_up(stand, odd.as_ptr()), "{odd:?}");
        }
        headshot_arkit_free(stand);
        headshot_handheld_free(held);
    }
}

/// A device pitched back 25 degrees and rolled 8: gravity's up in its own frame, at a length
/// a gravity sensor might give.
fn tipped_up() -> [f64; 3] {
    let m = from_euler_yxz(0.0, -25.0, 8.0).inverse().to_rotation_matrix().map(f64::from);
    [m[3] * 0.98, m[4] * 0.98, m[5] * 0.98]
}

fn turn_about(deg: f32, up: [f64; 3]) -> Quat {
    let l = up.iter().map(|v| v * v).sum::<f64>().sqrt();
    Quat::from_axis_angle(deg.to_radians(), (up[0] / l) as f32, (up[1] / l) as f32, (up[2] / l) as f32)
}

#[test]
fn a_pose_in_the_cameras_frame_turning_about_the_up_given_is_yaw_alone() {
    unsafe {
        let up = tipped_up();
        let level = headshot::quat::rotation_from_two_vectors([0.0, 1.0, 0.0], up.map(|v| v as f32));
        for given in [false, true] {
            let handle = headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.0);
            if given {
                assert!(headshot_arkit_set_camera_up(handle, up.as_ptr()));
            }
            let step = |q: Quat, n: i64| {
                let raw = HeadshotPose { x: 0.0, y: 0.0, z: 50.0, yaw: 0.0, pitch: 0.0, roll: 0.0, qw: q.w, qx: q.x, qy: q.y, qz: q.z };
                headshot_arkit_step(handle, &raw, START_NS + n * FRAME_NS, START_NS + n * FRAME_NS)
            };
            assert_eq!(step(level, 0).taken, HEADSHOT_TAKEN_SILENTLY);
            let p = step(turn_about(30.0, up) * level, 1).pose;
            if given {
                assert!((p.yaw - 30.0).abs() < 0.05 && p.pitch.abs() < 0.05 && p.roll.abs() < 0.05, "{p:?}");
            } else {
                assert!(p.pitch.abs() + p.roll.abs() > 5.0, "the camera's tip did not leak with no up given: {p:?}");
            }
            headshot_arkit_free(handle);
        }
    }
}

#[test]
fn a_hand_held_head_turning_about_the_up_given_is_yaw_alone() {
    unsafe {
        let up = tipped_up();
        let level = headshot::quat::rotation_from_two_vectors([0.0, 1.0, 0.0], up.map(|v| v as f32));
        let handle = headshot_handheld_new();
        assert!(headshot_handheld_set_camera_up(handle, up.as_ptr()));
        headshot_handheld_recenter(handle, START_NS);
        let centre = transform(level, [0.0, 0.0, -0.4]);
        assert_eq!(headshot_handheld_step(handle, centre.as_ptr(), START_NS, START_NS, false).centre, HEADSHOT_CENTRE_TAKEN);
        let turned = transform(turn_about(30.0, up) * level, [0.0, 0.0, -0.4]);
        let p = headshot_handheld_step(handle, turned.as_ptr(), START_NS + FRAME_NS, START_NS + FRAME_NS, false).pose;
        assert!((p.yaw - 30.0).abs() < 0.05 && p.pitch.abs() < 0.05 && p.roll.abs() < 0.05, "{p:?}");
        headshot_handheld_free(handle);
    }
}
