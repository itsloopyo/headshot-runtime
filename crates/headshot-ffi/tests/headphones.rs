// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Headphones lined up with ARKit's face on a stand, and Vision's second average, through the
//! C ABI as an app calls them.

use headshot::quat::{geodesic_deg, slerp, to_euler_yxz, Quat};
use headshot_ffi::*;

fn about(rad: f32, axis: [f32; 3]) -> Quat {
    Quat::from_axis_angle(rad, axis[0], axis[1], axis[2])
}

/// A head on OpenTrack's axes as Core Motion would give it: the inverse of the quarter turn
/// about x that puts Core Motion's z up on y.
fn core_motion(q: Quat) -> [f64; 4] {
    [q.x, q.z, -q.y, q.w].map(f64::from)
}

fn xyzw(q: Quat) -> [f32; 4] {
    [q.x, q.y, q.z, q.w]
}

fn corrected(handle: *const HeadshotHeadphones, attitude: [f64; 4]) -> Quat {
    let mut out = [0f32; 4];
    unsafe { headshot_headphones_correct(handle, attitude.as_ptr(), out.as_mut_ptr()) };
    Quat::new(out[3], out[0], out[1], out[2])
}

/// A head nodding, turning and tilting slowly about each of six axes in turn, out to 0.44
/// radians and back, near enough facing the camera and slowly enough for every pair to be kept.
fn slow_head() -> Vec<Quat> {
    let n = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|x| x / l)
    };
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], n([1.0, 1.0, 0.0]), n([0.0, 1.0, 1.0]), n([1.0, 0.0, 1.0])];
    let mut head = Quat::IDENTITY;
    let mut heads = Vec::new();
    for round in 0..4 {
        for (i, axis) in axes.iter().enumerate() {
            let sign = if (round + i) % 2 == 0 { 1.0 } else { -1.0 };
            for frame in 0..80 {
                let step = if frame < 40 { 0.011 } else { -0.011 };
                head = (about(sign * step, *axis) * head).normalize();
                heads.push(head);
            }
        }
    }
    heads
}

#[test]
fn before_any_pair_the_headphones_are_on_opentracks_axes() {
    let handle = headshot_headphones_new();
    // Core Motion's turn (about z, up) is OpenTrack's about y; its nod (about x) about x; its
    // tilt (about y, forward) about z.
    for (core_motion_axis, opentrack_axis) in [([0.0, 0.0, 1.0], [0.0, -1.0, 0.0]), ([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0])] {
        let q = about(0.5, core_motion_axis);
        let got = corrected(handle, [q.x, q.y, q.z, q.w].map(f64::from));
        assert!(geodesic_deg(got, about(0.5, opentrack_axis)) < 1e-3, "{core_motion_axis:?}: {got:?}");
    }
    unsafe { headshot_headphones_free(handle) };
}

#[test]
fn the_fit_recovers_both_offsets_from_motion_and_holds_at_any_pose() {
    let a = about(0.6, [0.2, 0.5, -0.3]);
    let b = about(0.5, [0.7, -0.2, 0.4]);
    let headphones_for = |camera: Quat| core_motion(a.inverse() * camera * b.inverse());
    let handle = headshot_headphones_new();
    let heads = slow_head();
    for camera in &heads {
        unsafe { headshot_headphones_add(handle, xyzw(*camera).as_ptr(), headphones_for(*camera).as_ptr()) };
    }
    let unfitted = headshot_headphones_new();
    // A pose the fit never saw, far past where pairs are kept.
    let far = (about(1.2, [0.2, -0.5, 0.8]) * heads[heads.len() - 1]).normalize();
    let fitted = geodesic_deg(corrected(handle, headphones_for(far)), far);
    assert!(fitted < 3.0, "{fitted} degrees off once fitted");
    assert!(geodesic_deg(corrected(unfitted, headphones_for(far)), far) > 20.0);

    unsafe { headshot_headphones_reset(handle) };
    assert_eq!(corrected(handle, headphones_for(far)), corrected(unfitted, headphones_for(far)), "a reset forgets the fit");
    for camera in &heads {
        unsafe { headshot_headphones_add(handle, xyzw(*camera).as_ptr(), headphones_for(*camera).as_ptr()) };
    }
    assert_ne!(corrected(handle, headphones_for(far)), corrected(unfitted, headphones_for(far)));
    unsafe { headshot_headphones_camera_restarted(handle) };
    assert_eq!(corrected(handle, headphones_for(far)), corrected(unfitted, headphones_for(far)), "a camera restarted forgets the fit");
    unsafe {
        headshot_headphones_free(handle);
        headshot_headphones_free(unfitted);
    }
}

#[test]
fn headphones_on_the_cameras_frame_fit_to_no_offset() {
    let handle = headshot_headphones_new();
    for camera in slow_head() {
        unsafe { headshot_headphones_add(handle, xyzw(camera).as_ptr(), core_motion(camera).as_ptr()) };
    }
    for q in [about(0.9, [0.3, 1.0, 0.2]), about(-1.4, [1.0, 0.1, 0.0]), Quat::IDENTITY] {
        let got = geodesic_deg(corrected(handle, core_motion(q)), q);
        assert!(got < 1.0, "{got} degrees off");
    }
    unsafe { headshot_headphones_free(handle) };
}

#[test]
fn pairs_turned_far_from_the_camera_or_fast_are_not_fitted() {
    let a = about(0.6, [0.2, 0.5, -0.3]);
    let headphones_for = |camera: Quat| core_motion(a.inverse() * camera);
    let (far, fast, unfitted) = (headshot_headphones_new(), headshot_headphones_new(), headshot_headphones_new());
    for camera in slow_head() {
        let turned_away = about(1.6, [0.0, 1.0, 0.0]) * camera;
        unsafe { headshot_headphones_add(far, xyzw(turned_away).as_ptr(), headphones_for(turned_away).as_ptr()) };
    }
    // Every other frame 0.02 radians on from the one before.
    let mut camera = Quat::IDENTITY;
    for i in 0..2000 {
        camera = (about(if i % 40 < 20 { 0.02 } else { -0.02 }, [0.0, 1.0, 0.0]) * camera).normalize();
        unsafe { headshot_headphones_add(fast, xyzw(camera).as_ptr(), headphones_for(camera).as_ptr()) };
    }
    let probe = headphones_for(about(0.3, [1.0, 0.0, 0.0]));
    assert_eq!(corrected(far, probe), corrected(unfitted, probe));
    assert_eq!(corrected(fast, probe), corrected(unfitted, probe));
    unsafe {
        headshot_headphones_free(far);
        headshot_headphones_free(fast);
        headshot_headphones_free(unfitted);
    }
}

fn step(handle: *mut HeadshotArkit, x: f64, ns: i64) -> HeadshotArkitStep {
    let raw = HeadshotPose { x, y: 0.0, z: -50.0, yaw: 0.0, pitch: 0.0, roll: 0.0, qw: 1.0, qx: 0.0, qy: 0.0, qz: 0.0 };
    unsafe { headshot_arkit_step(handle, &raw, ns, ns) }
}

#[test]
fn vision_s_average_follows_the_first_with_its_own_time_constant() {
    let frame = 33_333_333;
    let (plain, vision) = (headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.5), headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.5));
    unsafe { headshot_arkit_set_vision_average(vision, true) };
    let a = 1.0 - (-(frame as f64 / 1e9) / 0.055).exp();
    let mut last = None;
    for (i, x) in [0.0, 0.0, 6.0, 6.0, 6.0, -3.0].into_iter().enumerate() {
        let ns = 5_000_000_000 + i as i64 * frame;
        let (p, v) = (step(plain, x, ns), step(vision, x, ns));
        assert_eq!(p.taken, v.taken);
        let want = match last {
            Some(last) if p.taken == HEADSHOT_TAKEN_NO => a * p.pose.x + (1.0 - a) * last,
            _ => p.pose.x,
        };
        assert!((v.pose.x - want).abs() < 1e-9, "frame {i}: {} for {want}", v.pose.x);
        last = Some(v.pose.x);
    }
    // The screen turned starts it again.
    unsafe {
        headshot_arkit_turned(plain, 6_000_000_000);
        headshot_arkit_turned(vision, 6_000_000_000);
    }
    let (p, v) = (step(plain, 1.0, 6_000_000_000), step(vision, 1.0, 6_000_000_000));
    assert_eq!(p.pose.x, v.pose.x);
    unsafe {
        headshot_arkit_free(plain);
        headshot_arkit_free(vision);
    }
}

fn turned_pose(handle: *mut HeadshotArkit, x: f64, yaw_rad: f32, ns: i64) -> HeadshotArkitStep {
    let q = about(yaw_rad, [0.3, 1.0, 0.1]);
    let raw = HeadshotPose { x, y: 0.0, z: -50.0, yaw: 0.0, pitch: 0.0, roll: 0.0, qw: q.w, qx: q.x, qy: q.y, qz: q.z };
    unsafe { headshot_arkit_step(handle, &raw, ns, ns) }
}

fn quat(p: &HeadshotPose) -> Quat {
    Quat::new(p.qw, p.qx, p.qy, p.qz)
}

#[test]
fn vision_s_average_turns_by_a_slerp_and_starts_again_at_a_centre_taken() {
    let frame = 33_333_333;
    let (plain, vision) = (headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.5), headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.5));
    unsafe { headshot_arkit_set_vision_average(vision, true) };
    let a = 1.0 - (-(frame as f64 / 1e9) / 0.055).exp();
    let mut last: Option<HeadshotPose> = None;
    for (i, yaw) in [0.0, 0.3, 0.6, 0.6, 0.2].into_iter().enumerate() {
        let ns = 5_000_000_000 + i as i64 * frame;
        let (p, v) = (turned_pose(plain, 0.0, yaw, ns), turned_pose(vision, 0.0, yaw, ns));
        if let (Some(last), HEADSHOT_TAKEN_NO) = (last, p.taken) {
            let want = slerp(quat(&last), quat(&p.pose), a as f32);
            assert_eq!(quat(&v.pose), want, "frame {i}");
            let (yaw, pitch, roll) = to_euler_yxz(want);
            assert_eq!((v.pose.yaw, v.pose.pitch, v.pose.roll), (yaw, pitch, roll));
        }
        last = Some(v.pose);
    }
    // A centre taken with a pose in hand: the average starts again from it.
    unsafe {
        headshot_arkit_take_next_frame(plain);
        headshot_arkit_take_next_frame(vision);
    }
    let ns = 5_000_000_000 + 5 * frame;
    let (p, v) = (turned_pose(plain, 4.0, 0.4, ns), turned_pose(vision, 4.0, 0.4, ns));
    assert_ne!(p.taken, HEADSHOT_TAKEN_NO);
    assert_eq!(p.pose, v.pose);
    unsafe {
        headshot_arkit_free(plain);
        headshot_arkit_free(vision);
    }
}

#[test]
fn vision_s_average_goes_on_from_the_last_pose_read_with_the_knob_at_nothing() {
    let frame = 33_333_333;
    let (plain, vision) = (headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.0), headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.0));
    unsafe { headshot_arkit_set_vision_average(vision, true) };
    let mut last = 0.0;
    for (i, x) in [0.0, 5.0].into_iter().enumerate() {
        step(plain, x, 5_000_000_000 + i as i64 * frame);
        last = step(vision, x, 5_000_000_000 + i as i64 * frame).pose.x;
    }
    unsafe {
        assert!(headshot_arkit_set_smoothing(plain, HEADSHOT_ENGINE_ACCELA, 0.5));
        assert!(headshot_arkit_set_smoothing(vision, HEADSHOT_ENGINE_ACCELA, 0.5));
    }
    let ns = 5_000_000_000 + 3 * frame;
    let (p, v) = (step(plain, -2.0, ns), step(vision, -2.0, ns));
    let a = 1.0 - (-(2.0 * frame as f64 / 1e9) / 0.055).exp();
    assert!((v.pose.x - (a * p.pose.x + (1.0 - a) * last)).abs() < 1e-9, "{} after {last}", v.pose.x);
    unsafe {
        headshot_arkit_free(plain);
        headshot_arkit_free(vision);
    }
}

#[test]
fn vision_s_average_is_skipped_with_the_knob_at_nothing() {
    let (plain, vision) = (headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.0), headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.0));
    unsafe { headshot_arkit_set_vision_average(vision, true) };
    for (i, x) in [0.0, 4.0, -2.0, 7.0].into_iter().enumerate() {
        let ns = 5_000_000_000 + i as i64 * 33_333_333;
        assert_eq!(step(plain, x, ns).pose, step(vision, x, ns).pose);
    }
    unsafe {
        headshot_arkit_free(plain);
        headshot_arkit_free(vision);
    }
}
