// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::flow::Flow;
use headshot::headlock::{Headlock, HeadlockParams, Signals};
use headshot::pose::Pose;
use headshot::quat::from_euler_yxz;

const FRAME_NS: i64 = 33_333_333;
/// A still picture's change in the face box (owner1.hcr reads about 0.003).
const STILL: f32 = 0.003;
/// A picture of a head turning faster than about 10 degrees a second.
const MOVING: f32 = 0.03;

fn pose(yaw: f64, x: f64, frame: i64) -> Pose {
    Pose { yaw, x, quat: from_euler_yxz(yaw, 0.0, 0.0), capture_ns: (frame + 1) * FRAME_NS, ..Pose::ZERO }
}

/// The registered motion of a face turning `deg` of yaw this frame, by the mapping Headlock
/// tells moving from still with ([`headshot::headlock`]'s SPEED_PER_SHIFT).
fn turned(deg: f64) -> Option<Flow> {
    Some(Flow { dx: -deg / 69.0, dy: 0.0, log_scale: 0.0, turn: 0.0 })
}

/// Gaussian noise, the same every run.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f64 {
        let mut u = || {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        };
        (-2.0 * u().ln()).sqrt() * (2.0 * std::f64::consts::PI * u()).cos()
    }
}

#[test]
fn a_still_heads_noise_does_not_move_the_view() {
    // Through crate::steady a still head's yaw moves about 0.07 degrees a frame and wanders
    // 0.6 peak to peak a second (owner1.hcr): white noise of 0.3 here is rougher than that.
    let params = HeadlockParams::new(0.75, 0.0);
    let mut headlock = Headlock::default();
    let mut noise = Noise(7);
    let mut last: Option<f64> = None;
    let mut steps = Vec::new();
    for frame in 0..300 {
        let out = headlock.filter(&pose(10.0 + 0.3 * noise.next(), 0.0, frame), &Signals { motion: STILL, flow: Some(Flow { dx: 0.0005 * noise.next(), dy: 0.0005 * noise.next(), log_scale: 0.0, turn: 0.0 }), distance_cm: Some(80.0) }, &params);
        if let Some(l) = last {
            steps.push((out.yaw - l).abs());
        }
        last = Some(out.yaw);
        assert!((out.yaw - 10.0).abs() < 0.5, "frame {frame}: a still head's view drifted to {:.2}", out.yaw);
    }
    let rms = (steps.iter().map(|s| s * s).sum::<f64>() / steps.len() as f64).sqrt();
    assert!(rms < 0.02, "a still head's view moved {rms:.3} degrees a frame");
}

#[test]
fn a_turn_the_picture_shows_is_followed_without_lag() {
    let params = HeadlockParams::new(1.0, 0.0);
    let mut headlock = Headlock::default();
    for frame in 0..10 {
        headlock.filter(&pose(0.0, 0.0, frame), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    }
    // A turn at 60 degrees a second, at the firmest setting.
    for k in 1..=15 {
        let yaw = 2.0 * k as f64;
        let out = headlock.filter(&pose(yaw, 0.0, 10 + k), &Signals { motion: MOVING, flow: turned(2.0), distance_cm: Some(80.0) }, &params);
        assert!((out.yaw - yaw).abs() < 1e-9, "frame {k} of the turn: the view is at {:.2}, the head at {yaw}", out.yaw);
    }
}

/// A head turning at `deg_per_s` with depth read as `depth(frame)`, at `moves`: the view's
/// yaw error at each frame of the turn and its depth's steps.
fn turn_with_depth(moves: f64, deg_per_s: f64, depth: impl Fn(i64) -> f64) -> (Vec<f64>, Vec<f64>) {
    let params = HeadlockParams::new(1.0, moves);
    let mut headlock = Headlock::default();
    let at = |yaw: f64, z: f64, frame: i64| Pose { yaw, z, quat: from_euler_yxz(yaw, 0.0, 0.0), capture_ns: (frame + 1) * FRAME_NS, ..Pose::ZERO };
    for frame in 0..10 {
        headlock.filter(&at(0.0, 80.0, frame), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    }
    let per_frame = deg_per_s / 30.0;
    let (mut errors, mut steps) = (Vec::new(), Vec::new());
    let mut last_z = 80.0;
    for k in 1..=60 {
        let yaw = per_frame * k as f64;
        let out = headlock.filter(&at(yaw, depth(k), 10 + k), &Signals { motion: MOVING, flow: Some(Flow { dx: -per_frame / 120.0, dy: 0.0, log_scale: 0.0, turn: 0.0 }), distance_cm: Some(80.0) }, &params);
        errors.push(out.yaw - yaw);
        steps.push(out.z - last_z);
        last_z = out.z;
    }
    (errors, steps)
}

fn rms(v: &[f64]) -> f64 {
    (v.iter().map(|s| s * s).sum::<f64>() / v.len() as f64).sqrt()
}

#[test]
fn depth_the_head_is_not_moving_is_held_through_a_turn() {
    // Depth read 0.5 cm off, alternately, through a turn, as the net reads a turning face.
    let wobbling = |k: i64| 80.0 + if k % 2 == 0 { 0.25 } else { -0.25 };
    let (errors, held) = turn_with_depth(1.0, 60.0, wobbling);
    assert!(errors.iter().all(|e| e.abs() < 1e-9), "at the most move smoothing the turn is not followed as made: {errors:?}");
    let (_, passed) = turn_with_depth(0.0, 60.0, wobbling);
    assert!(rms(&passed) > 0.45, "with no move smoothing the depth is shown as read, {:.3} cm a frame", rms(&passed));
    assert!(rms(&held) < 0.1, "at the most move smoothing a turn still shook the depth {:.3} cm a frame", rms(&held));
}

/// The pitch shown at the end of a 60 degree turn at 60 degrees a second whose pose pitch rises
/// `pitch_per_yaw` a degree of yaw, with the face registered moving `dy` a frame up or down.
fn pitch_after_a_turn(moves: f64, pitch_per_yaw: f64, dy: f64) -> f64 {
    let params = HeadlockParams::new(1.0, moves);
    let mut headlock = Headlock::default();
    let at = |yaw: f64, pitch: f64, frame: i64| Pose { yaw, pitch, quat: from_euler_yxz(yaw, pitch, 0.0), capture_ns: (frame + 1) * FRAME_NS, ..Pose::ZERO };
    for frame in 0..10 {
        headlock.filter(&at(0.0, 0.0, frame), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    }
    let mut out = Pose::ZERO;
    for k in 1..=30 {
        let yaw = 2.0 * k as f64;
        let flow = Some(Flow { dy, ..turned(2.0).unwrap() });
        out = headlock.filter(&at(yaw, pitch_per_yaw * yaw, 10 + k), &Signals { motion: MOVING, flow, distance_cm: Some(80.0) }, &params);
    }
    out.pitch
}

#[test]
fn a_nod_the_net_reads_into_a_turn_is_not_shown() {
    // The net's pitch rose 3 to 5 degrees through a 30 to 60 degree turn on the owner's takes of
    // 3 December, the face going neither up nor down in the picture.
    let held = pitch_after_a_turn(1.0, 0.15, 0.0);
    assert!(held.abs() < 1.0, "at the most move smoothing a turn's 9 degree false nod showed {held:.2}");
    let passed = pitch_after_a_turn(0.0, 0.15, 0.0);
    assert!(passed > 8.0, "with no move smoothing the pitch is shown as read, {passed:.2}");
}

#[test]
fn a_nod_made_while_turning_is_shown() {
    // A tenth of a degree of pitch a frame alongside the turn, too slow to count as moving, which
    // the face shows moving down the picture: the held pitch is carried by that motion.
    let nodded = pitch_after_a_turn(1.0, 0.05, -0.1 / 70.0);
    assert!((nodded - 3.0).abs() < 0.3, "a 3 degree nod made slowly through a turn showed {nodded:.2}");
}

#[test]
fn a_held_axis_is_carried_at_its_own_speed_and_never_past_the_pose() {
    // Depth creeping 3 cm a second through a turn, then stopping: held, it keeps up, and stops
    // where the pose does.
    let creeping = |k: i64| 80.0 + 0.1 * k.min(30) as f64;
    let params = HeadlockParams::new(1.0, 1.0);
    let mut headlock = Headlock::default();
    let at = |yaw: f64, z: f64, frame: i64| Pose { yaw, z, quat: from_euler_yxz(yaw, 0.0, 0.0), capture_ns: (frame + 1) * FRAME_NS, ..Pose::ZERO };
    for frame in 0..10 {
        headlock.filter(&at(0.0, 80.0, frame), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    }
    for k in 1..=60 {
        let out = headlock.filter(&at(2.0 * k as f64, creeping(k), 10 + k), &Signals { motion: MOVING, flow: turned(2.0), distance_cm: Some(80.0) }, &params);
        if k == 30 {
            assert!(creeping(k) - out.z < 0.35, "a held depth fell {:.2} cm behind a 3 cm a second creep", creeping(k) - out.z);
        }
        assert!(out.z <= creeping(k) + 1e-9, "frame {k}: the held depth went past the pose, to {:.3} with the pose at {:.3}", out.z, creeping(k));
    }
}

#[test]
fn roll_follows_the_face_turning_in_the_picture() {
    // A roll of 6 degrees a second, under what makes roll the pose: held, it is carried by the
    // face's own turn in the picture.
    let params = HeadlockParams::new(1.0, 1.0);
    let mut headlock = Headlock::default();
    let at = |roll: f64, frame: i64| Pose { roll, quat: from_euler_yxz(0.0, 0.0, roll), capture_ns: (frame + 1) * FRAME_NS, ..Pose::ZERO };
    for frame in 0..10 {
        headlock.filter(&at(0.0, frame), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    }
    for k in 1..=30 {
        let roll = 0.2 * k as f64;
        let out = headlock.filter(&at(roll, 10 + k), &Signals { motion: MOVING, flow: Some(Flow { dx: 0.0, dy: 0.0, log_scale: 0.0, turn: 0.2f64.to_radians() }), distance_cm: Some(80.0) }, &params);
        assert!((out.roll - roll).abs() < 1e-9, "frame {k} of the roll: the view is at {:.3}, the head at {roll:.1}", out.roll);
    }
}

#[test]
fn a_lean_the_face_shows_is_followed() {
    // A lean in of 6 cm a second, the face growing in the picture as it comes: under the speed
    // that makes depth the pose or the lead, it is carried at its own speed and stays within
    // about a frame of the head once that speed is known.
    let params = HeadlockParams::new(1.0, 1.0);
    let mut headlock = Headlock::default();
    let at = |z: f64, frame: i64| Pose { z, capture_ns: (frame + 1) * FRAME_NS, ..Pose::ZERO };
    for frame in 0..10 {
        headlock.filter(&at(80.0, frame), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    }
    for k in 1..=45 {
        let z = 80.0 - 0.2 * k as f64;
        let out = headlock.filter(&at(z, 10 + k), &Signals { motion: MOVING, flow: Some(Flow { dx: 0.0, dy: 0.0, log_scale: 0.2 / z, turn: 0.0 }), distance_cm: Some(z) }, &params);
        if k >= 15 {
            assert!((out.z - z).abs() < 0.25, "frame {k} of the lean: the view is at {:.2} cm, the head at {z:.1}", out.z);
        }
    }
}

#[test]
fn a_lean_from_the_centre_is_followed_by_the_face_growing_in_the_picture() {
    // Headlock is given the centred pose, whose depth starts at nothing, while the head is 80 cm from
    // the camera: the face's growth is a change of that distance.
    let params = HeadlockParams::new(1.0, 1.0);
    let mut headlock = Headlock::default();
    let at = |z: f64, frame: i64| Pose { z, capture_ns: (frame + 1) * FRAME_NS, ..Pose::ZERO };
    for frame in 0..10 {
        headlock.filter(&at(0.0, frame), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    }
    for k in 1..=12 {
        let (z, distance) = (-0.2 * k as f64, 80.0 - 0.2 * k as f64);
        let flow = Some(Flow { dx: 0.0, dy: 0.0, log_scale: 0.2 / distance, turn: 0.0 });
        let out = headlock.filter(&at(z, 10 + k), &Signals { motion: MOVING, flow, distance_cm: Some(distance) }, &params);
        // Taking the lean's speed from the centred depth instead left the view 0.25 to 0.3 cm
        // behind over these frames, until the pose's own change caught up.
        if (3..=8).contains(&k) {
            assert!((out.z - z).abs() < 0.18, "frame {k} of the lean: the view is at {:.2} cm, the head at {z:.1}", out.z);
        }
    }
}

#[test]
fn a_slow_turn_the_picture_hardly_shows_is_followed_closely() {
    // 3 degrees a second: under what the picture's change shows, over what the registration does.
    let params = HeadlockParams::new(1.0, 0.0);
    let mut headlock = Headlock::default();
    let mut worst: f64 = 0.0;
    for frame in 0..90 {
        let yaw = 0.1 * frame as f64;
        let out = headlock.filter(&pose(yaw, 0.0, frame), &Signals { motion: STILL, flow: turned(0.1), distance_cm: Some(80.0) }, &params);
        if frame > 15 {
            worst = worst.max((out.yaw - yaw).abs());
        }
    }
    assert!(worst < 0.6, "a slow turn left the view {worst:.2} degrees behind");
}

#[test]
fn a_lean_that_ends_off_the_old_place_is_reached() {
    let params = HeadlockParams::new(1.0, 0.0);
    let mut headlock = Headlock::default();
    for frame in 0..10 {
        headlock.filter(&pose(0.0, 0.0, frame), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    }
    // A small, slow lean of 0.25 cm, under the band, that neither the picture nor the
    // registration shows: it settles over the setting's settling time rather than staying off.
    let frames = (3.0 * params.settle_s * 30.0) as i64;
    let mut out = Pose::ZERO;
    for frame in 10..10 + frames {
        out = headlock.filter(&pose(0.0, 0.25, frame), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    }
    assert!((out.x - 0.25).abs() < 0.02, "{:.0} s after a 0.25 cm lean the view is at {:.3} cm", 3.0 * params.settle_s, out.x);
}

/// The view's yaw a second and a half after a still head's reading steps to 2 degrees and stays
/// there, the face's registered motion `flow(k)` on the k-th frame from the step.
fn view_after_a_step_of_the_reading(flow: impl Fn(i64) -> Option<Flow>) -> f64 {
    let params = HeadlockParams::new(0.5, 0.0);
    let mut headlock = Headlock::default();
    for frame in 0..30 {
        headlock.filter(&pose(0.0, 0.0, frame), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    }
    let mut out = Pose::ZERO;
    for frame in 30..75 {
        out = headlock.filter(&pose(2.0, 0.0, frame), &Signals { motion: STILL, flow: flow(frame - 30), distance_cm: Some(80.0) }, &params);
    }
    out.yaw
}

#[test]
fn a_reading_that_leaves_while_the_face_stays_put_moves_the_view_slowly() {
    // Eyes that open, a light that changes: the net's reading goes 2 degrees and the face is
    // registered where it was. The view goes the slack past the band at once and the rest over
    // seconds; a face that does not register shows nothing, and the view follows as it did.
    let unseen = view_after_a_step_of_the_reading(|_| turned(0.0));
    let unregistered = view_after_a_step_of_the_reading(|_| None);
    assert!(unseen < 0.95, "a second and a half after a 2 degree step the face did not show, the view is at {unseen:.2}");
    assert!(unseen > 0.5, "a step the face did not show is still closed over seconds: the view is at {unseen:.2}");
    assert!(unregistered > 1.6, "with no registration the view follows the reading past the band: it is at {unregistered:.2}");
}

#[test]
fn a_reading_that_leaves_as_far_as_the_face_is_seen_to_go_is_followed() {
    // The face registers a shift worth 2 degrees of yaw (1/120 of the crop a degree) over the
    // 18 frames from the step, under 2 degrees a second of registered speed, so the head counts
    // as still throughout.
    let seen = view_after_a_step_of_the_reading(|k| Some(Flow { dx: if k < 18 { -2.0 / 120.0 / 18.0 } else { 0.0 }, dy: 0.0, log_scale: 0.0, turn: 0.0 }));
    assert!(seen > 1.6, "a second and a half after a 2 degree step the face showed, the view is at {seen:.2}");
}

#[test]
fn a_reading_that_springs_back_after_a_turn_while_the_face_stays_put_moves_the_view_slowly() {
    // A turn that slows to a stop, then the net's reading slides 2 degrees back over a quarter
    // second while the face is registered where it stopped (swivel-20261203-1243, 89.7 s: the
    // reading turned back 0.15 s after the stop). The turn itself is no reach for the still head
    // after it.
    let params = HeadlockParams::new(0.5, 0.0);
    let mut headlock = Headlock::default();
    let mut frame = 0;
    let mut feed = |yaw: f64, motion: f32, deg: f64| {
        frame += 1;
        headlock.filter(&pose(yaw, 0.0, frame), &Signals { motion, flow: turned(deg), distance_cm: Some(80.0) }, &params)
    };
    for _ in 0..30 {
        feed(0.0, STILL, 0.0);
    }
    let mut yaw = 0.0;
    for deg in [2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 1.5, 1.0, 0.5, 0.25, 0.1] {
        yaw += deg;
        feed(yaw, if deg > 0.5 { MOVING } else { STILL }, deg);
    }
    for _ in 0..3 {
        feed(yaw, STILL, 0.0);
    }
    let mut out = Pose::ZERO;
    for k in 1..=45 {
        out = feed(yaw - 2.0 * (k as f64 / 8.0).min(1.0), STILL, 0.0);
    }
    let back = yaw - out.yaw;
    assert!(back < 0.95, "a second and a half after the reading went 2 degrees back, the face still, the view went {back:.2} back");
}

#[test]
fn a_view_that_went_after_an_unseen_reading_comes_back_with_it() {
    // The reading goes 2 degrees for a second and a half and comes back, the face still: the
    // way back is not held against the view.
    let params = HeadlockParams::new(0.5, 0.0);
    let mut headlock = Headlock::default();
    let still = Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) };
    let mut out = Pose::ZERO;
    for frame in 0..165 {
        let yaw = if (30..75).contains(&frame) { 2.0 } else { 0.0 };
        out = headlock.filter(&pose(yaw, 0.0, frame), &still, &params);
        if frame == 90 {
            assert!(out.yaw.abs() < 0.45, "half a second after the reading came back the view is at {:.2}", out.yaw);
        }
    }
    assert!(out.yaw.abs() < 0.4, "three seconds after the reading came back the view is at {:.2}", out.yaw);
}

#[test]
fn a_fast_move_that_blurs_the_face_is_followed_at_once() {
    // The face does not register, but the picture's change shows the move.
    let params = HeadlockParams::new(1.0, 0.0);
    let mut headlock = Headlock::default();
    for frame in 0..10 {
        headlock.filter(&pose(0.0, 0.0, frame), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    }
    let out = headlock.filter(&pose(20.0, 0.0, 10), &Signals { motion: MOVING, flow: None, distance_cm: Some(80.0) }, &params);
    assert_eq!(out.yaw, 20.0, "on the frame of a jump the face did not register through, the view is at {:.2}", out.yaw);
}

#[test]
fn a_still_face_that_does_not_register_is_still_held() {
    // A crop too small or dim to register: the picture's change alone says the head is still.
    let params = HeadlockParams::new(0.75, 0.0);
    let mut headlock = Headlock::default();
    let mut noise = Noise(11);
    let mut last: Option<f64> = None;
    let mut steps = Vec::new();
    for frame in 0..300 {
        let out = headlock.filter(&pose(10.0 + 0.3 * noise.next(), 0.0, frame), &Signals { motion: STILL, flow: None, distance_cm: Some(80.0) }, &params);
        if let Some(l) = last {
            steps.push((out.yaw - l).abs());
        }
        last = Some(out.yaw);
    }
    let rms = (steps.iter().map(|s| s * s).sum::<f64>() / steps.len() as f64).sqrt();
    assert!(rms < 0.02, "a still head whose face did not register moved the view {rms:.3} degrees a frame");
}

#[test]
fn a_slower_camera_moves_the_view_at_the_same_speed() {
    // Past the band a still output closes on the pose at a rate set in time, not in frames.
    let params = HeadlockParams::new(0.0, 0.0);
    let at = |frame_ns: i64| {
        let mut headlock = Headlock::default();
        let still = Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) };
        headlock.filter(&Pose { capture_ns: frame_ns, ..Pose::ZERO }, &still, &params);
        let mut out = Pose::ZERO;
        let frames = 500_000_000 / frame_ns;
        for k in 1..=frames {
            let p = Pose { yaw: 5.0, quat: from_euler_yxz(5.0, 0.0, 0.0), capture_ns: (k + 1) * frame_ns, ..Pose::ZERO };
            out = headlock.filter(&p, &still, &params);
        }
        out.yaw
    };
    let (fast, slow) = (at(FRAME_NS), at(2 * FRAME_NS));
    assert!((fast - slow).abs() < 0.1, "half a second into a 5 degree step the view is at {fast:.2} at 30 fps and {slow:.2} at 15");
}

#[test]
fn after_a_gap_the_view_starts_at_the_pose() {
    let params = HeadlockParams::new(1.0, 0.0);
    let mut headlock = Headlock::default();
    headlock.filter(&pose(0.0, 0.0, 0), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    let out = headlock.filter(&pose(25.0, 3.0, 30), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    assert_eq!((out.yaw, out.x), (25.0, 3.0), "a head found again a second later is shown where it is");
}

#[test]
fn a_slow_turn_of_one_axis_alone_is_not_held_back() {
    // A turn at 4 degrees a second the picture shows, under the speed that makes yaw the pose
    // by itself, with nothing else moving: at the most move smoothing it is still the pose.
    let params = HeadlockParams::new(1.0, 1.0);
    let mut headlock = Headlock::default();
    for frame in 0..10 {
        headlock.filter(&pose(0.0, 0.0, frame), &Signals { motion: STILL, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
    }
    let per_frame = 4.0 / 30.0;
    for k in 1..=60 {
        let yaw = per_frame * k as f64;
        let out = headlock.filter(&pose(yaw, 0.0, 10 + k), &Signals { motion: MOVING, flow: turned(per_frame), distance_cm: Some(80.0) }, &params);
        if k >= 10 {
            assert!((out.yaw - yaw).abs() < 0.2 * per_frame, "frame {k} of the turn: the view is at {:.3}, the head at {yaw:.3}", out.yaw);
        }
    }
}

/// A head tilting 40 degrees either way every 4 seconds at 30 frames a second (about as the owner
/// did in the slow tilts of 12 December), as the net reads it with `nod` and `shake` degrees at 2.5 times a second on its pitch and roll. Returns, for
/// each frame from the second second on, how far the view's pitch and roll moved in it, and how
/// far the tilt did.
fn tilts(moves: f64, nod: f64, shake: f64, registers: bool) -> Vec<(f64, f64, f64)> {
    let params = HeadlockParams::new(0.5, moves);
    let mut headlock = Headlock::default();
    let tilt = |frame: i64| 40.0 * (std::f64::consts::TAU * frame as f64 / 120.0).sin();
    let mut last = Pose::ZERO;
    let mut steps = Vec::new();
    for frame in 0..360 {
        let wave = (std::f64::consts::TAU * frame as f64 / 12.0).sin();
        let (pitch, roll) = (nod * wave, tilt(frame) + shake * wave);
        let read = Pose { pitch, roll, quat: from_euler_yxz(0.0, pitch, roll), capture_ns: (frame + 1) * FRAME_NS, ..Pose::ZERO };
        let turned = tilt(frame) - tilt(frame - 1);
        let flow = registers.then_some(Flow { dx: 0.0, dy: 0.0, log_scale: 0.0, turn: turned.to_radians() });
        let out = headlock.filter(&read, &Signals { motion: MOVING, flow, distance_cm: Some(80.0) }, &params);
        if frame >= 60 {
            steps.push((out.pitch - last.pitch, out.roll - last.roll, turned));
        }
        last = out;
    }
    steps
}

#[test]
fn a_nod_the_net_reads_into_a_tilt_is_mostly_not_shown() {
    let read = rms(&tilts(0.0, 1.0, 0.0, true).iter().map(|s| s.0).collect::<Vec<_>>());
    let shown = rms(&tilts(0.25, 1.0, 0.0, true).iter().map(|s| s.0).collect::<Vec<_>>());
    assert!(shown < 0.4 * read, "the view's pitch moved {shown:.3} degrees a frame in a tilt, against {read:.3} read");
}

#[test]
fn roll_the_net_shakes_in_a_tilt_is_mostly_not_shown() {
    let off = |shake: f64| rms(&tilts(0.25, 0.0, shake, true).iter().map(|s| s.1 - s.2).collect::<Vec<_>>());
    assert!(off(0.0) < 1e-3, "a tilt read cleanly moved the view {:.4} degrees a frame off it", off(0.0));
    let read = 0.5 * 2.0 * (std::f64::consts::PI / 12.0).sin() / 2f64.sqrt();
    assert!(off(0.5) < 0.6 * read, "the view's roll shook {:.3} degrees a frame in a tilt, against {read:.3} read", off(0.5));
}

#[test]
fn a_tilt_that_does_not_register_is_shown_as_read() {
    for (pitch, roll, tilted) in tilts(0.0, 0.0, 0.0, false) {
        assert!(pitch.abs() < 1e-9 && (roll - tilted).abs() < 1e-6, "the view's roll moved {roll:.4} where the head's moved {tilted:.4}");
    }
    let registered = rms(&tilts(0.25, 1.0, 0.0, true).iter().map(|s| s.0).collect::<Vec<_>>());
    let unregistered = rms(&tilts(0.25, 1.0, 0.0, false).iter().map(|s| s.0).collect::<Vec<_>>());
    assert!(unregistered > 1.8 * registered, "pitch moved {unregistered:.3} degrees a frame with no picture, {registered:.3} with one");
}

#[test]
fn a_nod_made_while_tilting_is_shown() {
    // 60 degrees a second of pitch and of roll together.
    let params = HeadlockParams::new(0.5, 0.25);
    let mut headlock = Headlock::default();
    for frame in 0..=25i64 {
        let at = 2.0 * (frame - 10).max(0) as f64;
        let step = if frame > 10 { 2.0f64 } else { 0.0 };
        let read = Pose { pitch: at, roll: at, quat: from_euler_yxz(0.0, at, at), capture_ns: (frame + 1) * FRAME_NS, ..Pose::ZERO };
        let out = headlock.filter(&read, &Signals { motion: MOVING, flow: Some(Flow { dx: 0.0, dy: -step / 70.0, log_scale: 0.0, turn: step.to_radians() }), distance_cm: Some(80.0) }, &params);
        assert!((out.pitch - at).abs() < 1.0, "frame {frame}: the view's pitch is at {:.2}, the head's at {at}", out.pitch);
    }
}

#[test]
fn a_camera_that_turns_itself_moves_the_views_roll_little() {
    // The picture turns 3 degrees a frame while the head's roll, read level, stays put.
    let params = HeadlockParams::new(0.5, 0.25);
    let mut headlock = Headlock::default();
    for frame in 0..40 {
        let turn = if (10..20).contains(&frame) { 3.0f64.to_radians() } else { 0.0 };
        let out = headlock.filter(&pose(0.0, 0.0, frame), &Signals { motion: MOVING, flow: Some(Flow { dx: 0.0, dy: 0.0, log_scale: 0.0, turn }), distance_cm: Some(80.0) }, &params);
        assert!(out.roll.abs() <= 1.5 + 1e-9, "frame {frame}: the view rolled {:.2} degrees with the camera", out.roll);
        assert!(frame < 39 || out.roll.abs() < 0.5, "the view's roll is still {:.2} degrees off", out.roll);
    }
}

#[test]
fn a_nod_the_face_shows_begun_inside_a_tilt_is_followed() {
    // 30 degrees a second of pitch for half a second, inside a tilt of 60.
    let params = HeadlockParams::new(0.5, 0.25);
    let furthest = |lifts: bool| {
        let mut headlock = Headlock::default();
        let mut furthest = 0.0f64;
        for frame in 0..50i64 {
            let (pitch, roll) = ((frame - 20).clamp(0, 15) as f64, 2.0 * frame as f64);
            let nods = (21..=35).contains(&frame) && lifts;
            let read = Pose { pitch, roll, quat: from_euler_yxz(0.0, pitch, roll), capture_ns: (frame + 1) * FRAME_NS, ..Pose::ZERO };
            let flow = Some(Flow { dx: 0.0, dy: if nods { -1.0 / 70.0 } else { 0.0 }, log_scale: 0.0, turn: 2f64.to_radians() });
            let out = headlock.filter(&read, &Signals { motion: MOVING, flow, distance_cm: Some(80.0) }, &params);
            furthest = furthest.max((out.pitch - pitch).abs());
        }
        furthest
    };
    let (seen, unseen) = (furthest(true), furthest(false));
    assert!(seen < 5.0 && seen < 0.7 * unseen, "the view's pitch fell {seen:.2} degrees behind a nod the face showed, {unseen:.2} behind one it did not");
}

#[test]
fn a_turn_seen_by_a_camera_off_square_does_not_roll_the_view() {
    for speed in [10.0, 50.0] {
        // A turn whose face turns 0.2 degrees in the picture for each degree of it, and no roll
        // in the pose.
        let params = HeadlockParams::new(0.5, 0.25);
        let mut headlock = Headlock::default();
        for frame in 0..40i64 {
            let yaw = speed / 30.0 * (frame - 10).clamp(0, 24) as f64;
            let step = if (11..=34).contains(&frame) { speed / 30.0 } else { 0.0 };
            let flow = Some(Flow { dx: -step / 69.0, dy: 0.0, log_scale: 0.0, turn: (0.2 * step).to_radians() });
            let out = headlock.filter(&pose(yaw, 0.0, frame), &Signals { motion: MOVING, flow, distance_cm: Some(80.0) }, &params);
            assert!(out.roll.abs() < 0.6, "frame {frame}: the view rolled {:.2} degrees in a turn with no roll", out.roll);
            assert!(!(20..=34).contains(&frame) || out.roll.abs() < 0.05, "frame {frame}: the view is still {:.2} degrees rolled", out.roll);
        }
    }
}

#[test]
fn a_jump_shows_its_pitch_at_once_from_a_still_head_and_out_of_a_tilt() {
    for tilt in [0.0, 1.0, 4.0] {
        let params = HeadlockParams::new(0.5, 0.25);
        let mut headlock = Headlock::default();
        for frame in 0..32i64 {
            // Held where it was for three frames, as the tracker's gate holds a jump until it is sure.
            let before = tilt * frame.min(20) as f64;
            let (pitch, roll) = if frame < 24 { (0.0, before) } else { (25.0, before + 40.0) };
            let read = Pose { pitch, roll, quat: from_euler_yxz(0.0, pitch, roll), capture_ns: (frame + 1) * FRAME_NS, ..Pose::ZERO };
            let out = headlock.filter(&read, &Signals { motion: MOVING, flow: turned(0.0), distance_cm: Some(80.0) }, &params);
            assert!(frame != 24 || (out.pitch - pitch).abs() < 1e-9, "a tilt of {tilt} a frame: the view's pitch jumped to {:.2}, the head's to {pitch}", out.pitch);
        }
    }
}

#[test]
fn roll_off_the_reading_when_the_face_stops_registering_goes_back_to_it() {
    let params = HeadlockParams::new(0.5, 0.25);
    let mut headlock = Headlock::default();
    let mut step = |frame: i64, flow: Option<Flow>| headlock.filter(&pose(0.0, 0.0, frame), &Signals { motion: MOVING, flow, distance_cm: Some(80.0) }, &params).roll;
    for frame in 0..10 {
        step(frame, Some(Flow { dx: 0.0, dy: 0.0, log_scale: 0.0, turn: 3f64.to_radians() }));
    }
    let lost = step(10, None);
    let later = (11..18).map(|f| step(f, None)).last().unwrap();
    assert!(lost.abs() > 0.3 && later.abs() < 0.02, "the view's roll was {lost:.2} off as the face stopped registering and {later:.3} off 7 frames later");
}
