// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::handheld::{Centred, Handheld, Reading, RECENTER_S, STILL_S};
use headshot::quat::Quat;

const FRAME_NS: i64 = 16_666_667;
const START_NS: i64 = 5_000_000_000;

fn at(frame: i64) -> i64 {
    START_NS + frame * FRAME_NS
}

/// A head turned by `quat` at `position` metres, as a transform by columns.
fn head(quat: Quat, [x, y, z]: [f32; 3]) -> [f32; 16] {
    let m = quat.to_rotation_matrix();
    [m[0], m[1], m[2], 0.0, m[3], m[4], m[5], 0.0, m[6], m[7], m[8], 0.0, x, y, z, 1.0]
}

fn about(deg: f32, axis: [f32; 3]) -> Quat {
    Quat::from_axis_angle(deg.to_radians(), axis[0], axis[1], axis[2])
}

const X: [f32; 3] = [1.0, 0.0, 0.0];
const Y: [f32; 3] = [0.0, 1.0, 0.0];
const Z: [f32; 3] = [0.0, 0.0, 1.0];
const HERE: [f32; 3] = [0.0, 0.0, -0.4];

fn near(got: f64, want: f64, within: f64, what: &str) {
    assert!((got - want).abs() <= within, "{what}: got {got}, want {want}");
}

fn tick(h: &mut Handheld, head: Option<&[f32; 16]>, frame: i64) -> (Centred, Option<Reading>) {
    h.tick(head, at(frame), at(frame), false)
}

/// A session centred by a press on `centre`, and the frame after.
fn centred_on(centre: &[f32; 16]) -> (Handheld, i64) {
    let mut h = Handheld::new();
    h.recenter(at(0));
    let (centred, reading) = tick(&mut h, Some(centre), 0);
    assert_eq!(centred, Centred::Taken);
    assert!(reading.unwrap().recentered);
    (h, 1)
}

#[test]
fn a_head_held_still_becomes_the_centre_once() {
    let mut h = Handheld::new();
    let still = head(about(8.0, Y), HERE);
    let mut taken = Vec::new();
    for frame in 0..300 {
        let (centred, reading) = tick(&mut h, Some(&still), frame);
        if centred == Centred::Taken {
            taken.push(frame);
            let reading = reading.unwrap();
            assert!(reading.recentered);
            for (v, what) in [(reading.pose.x, "x"), (reading.pose.y, "y"), (reading.pose.z, "z"), (reading.pose.yaw, "yaw"), (reading.pose.pitch, "pitch"), (reading.pose.roll, "roll")] {
                near(v, 0.0, 1e-3, what);
            }
        } else if taken.is_empty() {
            assert!(reading.is_none(), "no pose before a centre");
        } else {
            assert!(!reading.unwrap().recentered);
        }
    }
    assert_eq!(taken.len(), 1);
    // The head is judged over a window that takes most of 0.3 s to fill, then holds for 1.2.
    let seconds = taken[0] as f64 / 60.0;
    assert!((STILL_S + 0.24..STILL_S + 0.36).contains(&seconds), "taken {seconds} s in");
}

#[test]
fn the_lock_fills_while_the_head_is_still_and_empties_with_the_face_gone() {
    let mut h = Handheld::new();
    assert_eq!(h.lock_on(), 0.0);
    let still = head(Quat::IDENTITY, HERE);
    let (mut last, mut frame) = (0.0, 0);
    while h.lock_on() < 0.5 {
        assert_eq!(tick(&mut h, Some(&still), frame).0, Centred::Kept);
        assert!(h.lock_on() >= last, "frame {frame}");
        last = h.lock_on();
        frame += 1;
    }
    tick(&mut h, None, frame);
    assert_eq!(h.lock_on(), 0.0, "the face gone");
    let (h, _) = centred_on(&still);
    assert_eq!(h.lock_on(), 1.0);
}

#[test]
fn a_head_turning_or_travelling_takes_no_centre() {
    // 20 degrees a second, then 8 centimetres a second.
    let mut h = Handheld::new();
    for frame in 0..300 {
        let (centred, _) = tick(&mut h, Some(&head(about(frame as f32 / 3.0, Y), HERE)), frame);
        assert_eq!(centred, Centred::Kept, "a turning head, at frame {frame}");
    }
    let mut h = Handheld::new();
    for frame in 0..300 {
        let (centred, _) = tick(&mut h, Some(&head(Quat::IDENTITY, [frame as f32 * 0.08 / 60.0, 0.0, -0.4])), frame);
        assert_eq!(centred, Centred::Kept, "a travelling head, at frame {frame}");
    }
}

#[test]
fn a_face_lost_starts_the_hold_again() {
    let mut h = Handheld::new();
    let still = head(Quat::IDENTITY, HERE);
    for frame in 0..60 {
        assert_eq!(tick(&mut h, Some(&still), frame).0, Centred::Kept);
    }
    assert_eq!(tick(&mut h, None, 60).0, Centred::Kept);
    let mut taken = None;
    for frame in 61..300 {
        if tick(&mut h, Some(&still), frame).0 == Centred::Taken {
            taken = Some(frame);
            break;
        }
    }
    let since_back = (taken.unwrap() - 61) as f64 / 60.0;
    assert!(since_back >= STILL_S, "the time before the loss did not count: {since_back} s");
}

#[test]
fn a_recenter_takes_the_next_face_or_is_dropped() {
    let (mut h, next) = centred_on(&head(Quat::IDENTITY, HERE));
    let moved = head(about(15.0, Y), [0.05, 0.0, -0.4]);
    let (_, reading) = tick(&mut h, Some(&moved), next);
    near(reading.unwrap().pose.yaw, 15.0, 1e-3, "yaw before the recenter");

    h.recenter(at(next + 1));
    let (centred, reading) = tick(&mut h, Some(&moved), next + 1);
    assert_eq!(centred, Centred::Taken);
    near(reading.unwrap().pose.yaw, 0.0, 1e-3, "yaw at the new centre");

    // With no face: kept waiting through the window, then dropped, and the centre stays.
    h.recenter(at(100));
    let window = (RECENTER_S * 60.0) as i64;
    for frame in 100..100 + window {
        assert_eq!(tick(&mut h, None, frame).0, Centred::Kept);
    }
    assert_eq!(tick(&mut h, None, 100 + window + 1).0, Centred::Missed);
    let (centred, reading) = tick(&mut h, Some(&moved), 100 + window + 2);
    assert_eq!(centred, Centred::Kept);
    near(reading.unwrap().pose.yaw, 0.0, 1e-3, "the centre from before the dropped recenter");
}

#[test]
fn the_window_turned_takes_the_centre_afresh() {
    let (mut h, next) = centred_on(&head(Quat::IDENTITY, HERE));
    h.turned(at(next));
    let seen_anew = head(about(90.0, Z), [0.1, 0.2, -0.4]);
    let (centred, reading) = tick(&mut h, Some(&seen_anew), next);
    assert_eq!(centred, Centred::Taken);
    near(reading.unwrap().pose.roll, 0.0, 1e-3, "roll at the new centre");

    // With no centre yet there is none to take afresh: the head must hold still as before.
    let mut h = Handheld::new();
    h.turned(at(0));
    assert_eq!(tick(&mut h, Some(&seen_anew), 0).0, Centred::Kept);
}

#[test]
fn the_pose_is_on_opentracks_axes() {
    let (mut h, next) = centred_on(&head(Quat::IDENTITY, HERE));
    let pose = |h: &mut Handheld, quat: Quat, position: [f32; 3]| tick(h, Some(&head(quat, position)), next).1.unwrap().pose;

    // A centimetre along the view's +x, two up, three along its +z.
    let p = pose(&mut h, Quat::IDENTITY, [0.01, 0.02, -0.37]);
    near(p.x, -1.0, 1e-4, "x");
    near(p.y, 2.0, 1e-4, "y");
    near(p.z, -3.0, 1e-4, "z");

    let p = pose(&mut h, about(20.0, Y), HERE);
    near(p.yaw, 20.0, 1e-3, "a turn about the vertical, yaw");
    near(p.pitch.abs() + p.roll.abs(), 0.0, 1e-3, "a turn about the vertical, the rest");
    let p = pose(&mut h, about(20.0, X), HERE);
    near(p.pitch, -20.0, 1e-3, "a turn about the line between the ears, pitch");
    near(p.yaw.abs() + p.roll.abs(), 0.0, 1e-3, "a turn about the line between the ears, the rest");
    let p = pose(&mut h, about(20.0, Z), HERE);
    near(p.roll, 20.0, 1e-3, "a turn about the line of the look, roll");
    near(p.yaw.abs() + p.pitch.abs(), 0.0, 1e-3, "a turn about the line of the look, the rest");
}

#[test]
fn the_pose_is_measured_from_the_head_at_the_centre_less_its_roll() {
    // A tablet held low: the head at the centre looks down 30 degrees at it. A move along the
    // head's own forward is a lean on z alone, and a turn about the head's own vertical is yaw.
    let down = about(30.0, X);
    let (mut h, next) = centred_on(&head(down, HERE));
    let m = down.to_rotation_matrix();
    let forward = [m[6], m[7], m[8]];
    let leaned = [HERE[0] + forward[0] * 0.05, HERE[1] + forward[1] * 0.05, HERE[2] + forward[2] * 0.05];
    let p = tick(&mut h, Some(&head(down, leaned)), next).1.unwrap().pose;
    near(p.x, 0.0, 1e-3, "x");
    near(p.y, 0.0, 1e-3, "y");
    near(p.z, -5.0, 1e-3, "z");
    let p = tick(&mut h, Some(&head(down * about(25.0, Y), HERE)), next + 1).1.unwrap().pose;
    near(p.yaw, 25.0, 1e-3, "yaw");
    near(p.pitch.abs() + p.roll.abs(), 0.0, 1e-3, "the rest");

    // A head rolled at the centre: a move along the view's x is still a lean on x alone.
    let (mut h, next) = centred_on(&head(about(10.0, Z), HERE));
    let p = tick(&mut h, Some(&head(about(10.0, Z), [0.03, 0.0, -0.4])), next).1.unwrap().pose;
    near(p.x, -3.0, 1e-3, "x");
    near(p.y, 0.0, 1e-3, "y");
}

#[test]
fn the_window_turned_with_no_face_in_time_lets_the_old_centre_go() {
    let (mut h, next) = centred_on(&head(Quat::IDENTITY, HERE));
    h.turned(at(next));
    let window = (RECENTER_S * 60.0) as i64;
    for frame in next..next + window {
        assert_eq!(tick(&mut h, None, frame).0, Centred::Kept);
    }
    assert_eq!(tick(&mut h, None, next + window + 1).0, Centred::Missed);
    // The centre was seen through the old orientation's view: the head must hold still for a new one.
    let seen_anew = head(about(90.0, Z), HERE);
    let (centred, reading) = tick(&mut h, Some(&seen_anew), next + window + 2);
    assert_eq!(centred, Centred::Kept);
    assert!(reading.is_none(), "no pose measured from a centre seen through another view");
    assert_eq!(h.kept(), None);
}

#[test]
fn a_centre_kept_and_restored_places_the_head_as_before() {
    let (mut first, next) = centred_on(&head(about(12.0, Y) * about(-20.0, X), [0.03, -0.11, -0.52]));
    let kept = first.kept().unwrap();
    assert!(kept.starts_with("arkit:"), "{kept}");
    let later = head(about(40.0, Y) * about(5.0, Z), [-0.02, -0.08, -0.47]);
    let want = tick(&mut first, Some(&later), next).1.unwrap().pose;

    let mut second = Handheld::new();
    assert_eq!(second.kept(), None);
    assert!(second.restore(&kept));
    let (centred, reading) = tick(&mut second, Some(&later), 0);
    let reading = reading.unwrap();
    assert_eq!(centred, Centred::Kept);
    assert!(reading.recentered, "the first pose from a restored centre starts the smoothing again");
    assert_eq!(reading.pose, Pose { capture_ns: reading.pose.capture_ns, ..want });

    // What the plugin wrote before it called this: Swift prints 1.0 where Rust prints 1.
    let mut swift = Handheld::new();
    assert!(swift.restore("arkit:1.0,0.0,0.0,0.0,0.0,1.0,0.0,0.0,0.0,0.0,1.0,0.0,0.0,0.0,-0.4,1.0"));
    assert_eq!(swift.kept().unwrap(), "arkit:1,0,0,0,0,1,0,0,0,0,1,0,0,0,-0.4,1");

    let mut small = Handheld::new();
    assert!(small.restore("arkit:1.0,-4.371139e-08,0.0,0.0,4.371139e-08,1.0,0.0,0.0,0.0,0.0,1.0,0.0,0.0,0.0,-0.4,1.0"), "Swift writes a small number with an exponent");

    for bad in ["", "arkit:", "arkit:1,2,3", "arkit:1,0,0,0,0,1,0,0,0,0,1,0,0,0,-0.4,1,inf", "centre:1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1", "arkit:1,0,0,0,0,1,0,0,0,0,1,0,0,0,nan,1", "arkit:1,0,0,0,0,1,0,0,0,0,1,0,0,0,x,1", "arkit:1,0,0,0,0,1,0,0,0,0,1,0,0,0,-0.4,1,junk", "arkit:1,0,0,0,0,1,0,0,0,0,1,0,0,0,x,-0.4,1", "arkit:0,0,0,0,0,0,0,0,0,0,0,0,0,0,-0.4,1", "arkit:2,0,0,0,0,2,0,0,0,0,2,0,0,0,-0.4,1", "arkit:1,0,0,0,1,0,0,0,0,0,1,0,0,0,-0.4,1", "arkit:-1,0,0,0,0,1,0,0,0,0,1,0,0,0,-0.4,1", "arkit:1,0,0,0,0,1,0,0,0,0,1,0,3e38,0,-0.4,1", "arkit:1,0,0,0,0,1,0,0,0,0,1,0,0,0,-100.5,1"] {
        let mut h = Handheld::new();
        assert!(!h.restore(bad), "{bad:?} was taken for a centre");
        assert_eq!(h.kept(), None);
    }
}

use headshot::pose::Pose;

/// Core Motion's attitude for headphones on a head turned `deg` about the vertical: its z is up.
fn headphones(deg: f32) -> Quat {
    about(deg, Z)
}

#[test]
fn fresh_headphones_give_the_heads_turn_and_arkit_its_position() {
    let mut h = Handheld::new();
    h.set_headphones(Some(headphones(70.0)));
    h.recenter(at(0));
    h.tick(Some(&head(Quat::IDENTITY, HERE)), at(0), at(0), true);

    // The headphones read 30 degrees on from the centre; ARKit, lagging, reads 10.
    h.set_headphones(Some(headphones(100.0)));
    let seen = head(about(10.0, Y), [0.02, 0.0, -0.4]);
    let (_, reading) = h.tick(Some(&seen), at(1), at(1), true);
    let reading = reading.unwrap();
    assert!(reading.from_headphones);
    near(reading.pose.yaw, 30.0, 1e-3, "yaw");
    near(reading.pose.pitch.abs() + reading.pose.roll.abs(), 0.0, 1e-3, "the rest");
    near(reading.pose.x, -2.0, 1e-4, "x");

    // Stale, the turn is ARKit's again.
    let (_, reading) = h.tick(Some(&seen), at(2), at(2), false);
    let reading = reading.unwrap();
    assert!(!reading.from_headphones);
    near(reading.pose.yaw, 10.0, 1e-3, "yaw from ARKit");

    // With no face there is no pose, headphones or not.
    assert!(h.tick(None, at(3), at(3), true).1.is_none());
}

#[test]
fn headphones_put_in_after_the_centre_agree_with_arkit_then() {
    let (mut h, next) = centred_on(&head(Quat::IDENTITY, HERE));
    // Put in with the head already turned 20 degrees from the centre.
    h.set_headphones(Some(headphones(-45.0)));
    let turned = head(about(20.0, Y), HERE);
    let (_, reading) = h.tick(Some(&turned), at(next), at(next), true);
    near(reading.unwrap().pose.yaw, 20.0, 1e-3, "yaw as they go in");

    // Fifteen degrees further by the headphones.
    h.set_headphones(Some(headphones(-30.0)));
    let (_, reading) = h.tick(Some(&turned), at(next + 1), at(next + 1), true);
    near(reading.unwrap().pose.yaw, 35.0, 1e-3, "yaw");

    // Gone and back in another frame of their own: centred afresh, on ARKit's turn then.
    h.set_headphones(None);
    h.set_headphones(Some(headphones(160.0)));
    let (_, reading) = h.tick(Some(&turned), at(next + 2), at(next + 2), true);
    near(reading.unwrap().pose.yaw, 20.0, 1e-3, "yaw after they came back");
}

#[test]
fn headphones_heard_before_a_restore_agree_with_arkit_on_the_next_face() {
    let (first, _) = centred_on(&head(Quat::IDENTITY, HERE));
    let kept = first.kept().unwrap();

    let mut h = Handheld::new();
    h.set_headphones(Some(headphones(-45.0)));
    assert!(h.restore(&kept));
    // The head is 25 degrees round from the kept centre when the restore comes.
    let turned = head(about(25.0, Y), HERE);
    let (_, reading) = h.tick(Some(&turned), at(0), at(0), true);
    let reading = reading.unwrap();
    assert!(reading.from_headphones);
    near(reading.pose.yaw, 25.0, 1e-3, "yaw by the headphones");
    let (_, reading) = h.tick(Some(&turned), at(1), at(1), false);
    near(reading.unwrap().pose.yaw, 25.0, 1e-3, "yaw by ARKit once they are stale");
}

#[test]
fn stillness_runs_on_the_frames_clock_and_a_recenter_on_the_readers() {
    // The reader's clock stands still: the head is centred by the frames' times alone.
    let mut h = Handheld::new();
    let still = head(Quat::IDENTITY, HERE);
    let taken = (0..300).any(|frame| h.tick(Some(&still), at(frame), START_NS, false).0 == Centred::Taken);
    assert!(taken);

    // The frames' clock is a hundred seconds on: a recenter waits by the reader's all the same.
    h.recenter(START_NS);
    let far = 100_000_000_000;
    assert_eq!(h.tick(None, START_NS + far, START_NS + 100_000_000, false).0, Centred::Kept);
    assert_eq!(h.tick(None, START_NS + far, START_NS + 300_000_000, false).0, Centred::Missed);
}

#[test]
fn the_window_turned_with_no_centre_starts_the_hold_again() {
    let mut h = Handheld::new();
    let still = head(Quat::IDENTITY, HERE);
    for frame in 0..60 {
        assert_eq!(tick(&mut h, Some(&still), frame).0, Centred::Kept);
    }
    h.turned(at(60));
    let taken = (60..300).find(|&frame| tick(&mut h, Some(&still), frame).0 == Centred::Taken).unwrap();
    assert!((taken - 60) as f64 / 60.0 >= STILL_S, "the hold before the turn counted: taken at frame {taken}");
}

#[test]
fn headphones_nodding_and_tilting_are_pitch_and_roll_from_any_attitude_at_the_centre() {
    // Core Motion's axes for headphones: x toward the right ear, y forward, z up.
    let at_centre = about(70.0, Z) * about(15.0, X) * about(-8.0, Y);
    for (turn, want, what) in [(about(20.0, X), [0.0, 20.0, 0.0], "a nod up"), (about(20.0, Y), [0.0, 0.0, 20.0], "a tilt"), (about(20.0, Z), [20.0, 0.0, 0.0], "a turn")] {
        let mut h = Handheld::new();
        h.set_headphones(Some(at_centre));
        h.recenter(at(0));
        h.tick(Some(&head(Quat::IDENTITY, HERE)), at(0), at(0), true);
        h.set_headphones(Some(at_centre * turn));
        let p = h.tick(Some(&head(Quat::IDENTITY, HERE)), at(1), at(1), true).1.unwrap().pose;
        near(p.yaw, want[0], 5e-3, what);
        near(p.pitch, want[1], 5e-3, what);
        near(p.roll, want[2], 5e-3, what);
    }

    // Put in with the head 20 degrees round by ARKit, then a nod up of 15 by the headphones.
    let (mut h, next) = centred_on(&head(Quat::IDENTITY, HERE));
    let turned = head(about(20.0, Y), HERE);
    h.set_headphones(Some(at_centre));
    h.tick(Some(&turned), at(next), at(next), true);
    h.set_headphones(Some(at_centre * about(15.0, X)));
    let p = h.tick(Some(&turned), at(next + 1), at(next + 1), true).1.unwrap().pose;
    near(p.yaw, 20.0, 5e-3, "yaw");
    near(p.pitch, 15.0, 5e-3, "pitch");
    near(p.roll, 0.0, 5e-3, "roll");
}

/// A device pitched back 25 degrees and rolled 8: gravity's up in its view's frame.
fn tipped_up() -> [f64; 3] {
    let m = headshot::quat::from_euler_yxz(0.0, -25.0, 8.0).inverse().to_rotation_matrix().map(f64::from);
    [m[3], m[4], m[5]]
}

fn f32s(v: [f64; 3]) -> [f32; 3] {
    v.map(|x| x as f32)
}

/// A head level in the world, as the tipped device's view sees it.
fn level_head(up: [f64; 3]) -> Quat {
    headshot::quat::rotation_from_two_vectors(Y, f32s(up))
}

fn levelled_on(centre: &[f32; 16], up: [f64; 3]) -> (Handheld, i64) {
    let mut h = Handheld::new();
    h.set_camera_up(Some(up));
    h.recenter(at(0));
    assert_eq!(tick(&mut h, Some(centre), 0).0, Centred::Taken);
    (h, 1)
}

#[test]
fn the_views_own_up_given_reads_a_centre_turned_only_about_it_as_none_given() {
    // (A centre pitched or rolled reads otherwise: taken as level, the turn is read in the
    // head's own frame less its roll; levelled, about the vertical.)
    let centre = head(about(15.0, Y), HERE);
    let (mut plain, next) = centred_on(&centre);
    let (mut level, _) = levelled_on(&centre, [0.0, 1.0, 0.0]);
    for (i, later) in [head(about(40.0, Y) * about(5.0, Z), [0.03, -0.01, -0.45]), head(about(-20.0, X) * about(15.0, Z), [-0.02, 0.02, -0.38])].iter().enumerate() {
        let a = tick(&mut plain, Some(later), next + i as i64).1.unwrap().pose;
        let b = tick(&mut level, Some(later), next + i as i64).1.unwrap().pose;
        for (p, q, what) in [(a.x, b.x, "x"), (a.y, b.y, "y"), (a.z, b.z, "z"), (a.yaw, b.yaw, "yaw"), (a.pitch, b.pitch, "pitch"), (a.roll, b.roll, "roll")] {
            near(p, q, 1e-3, what);
        }
    }
}

#[test]
fn with_the_devices_up_a_turn_about_gravity_is_yaw_alone_and_a_rise_is_y_alone() {
    // The head looks down 20 degrees at the centre, past a device that is itself tipped.
    let up = tipped_up();
    let centre = level_head(up) * about(20.0, X);
    let (mut h, next) = levelled_on(&head(centre, HERE), up);
    let turned = Quat::from_axis_angle(30f32.to_radians(), up[0] as f32, up[1] as f32, up[2] as f32) * centre;
    let p = tick(&mut h, Some(&head(turned, HERE)), next).1.unwrap().pose;
    near(p.yaw, 30.0, 0.01, "yaw");
    near(p.pitch, 0.0, 0.01, "pitch");
    near(p.roll, 0.0, 0.01, "roll");

    let risen = [0, 1, 2].map(|i| HERE[i] + 0.03 * up[i] as f32);
    let p = tick(&mut h, Some(&head(centre, risen)), next + 1).1.unwrap().pose;
    near(p.x, 0.0, 1e-3, "x");
    near(p.y, 3.0, 1e-3, "y");
    near(p.z, 0.0, 1e-3, "z");

    // Read in the head's own frame, as with no up given, the head's tip leaks into pitch and roll.
    let (mut plain, next) = centred_on(&head(centre, HERE));
    let p = tick(&mut plain, Some(&head(turned, HERE)), next).1.unwrap().pose;
    assert!(p.pitch.abs() + p.roll.abs() > 5.0, "pitch {}, roll {}", p.pitch, p.roll);
}

#[test]
fn with_the_devices_up_the_headphones_turn_is_read_about_gravity_too() {
    // The head looks down 20 degrees at the centre; it then turns 30 about gravity, and the
    // headphones, centred with it, read that turn in their own frame.
    let up = tipped_up();
    let centre = level_head(up) * about(20.0, X);
    let mut h = Handheld::new();
    h.set_camera_up(Some(up));
    h.set_headphones(Some(Quat::IDENTITY));
    h.recenter(at(0));
    h.tick(Some(&head(centre, HERE)), at(0), at(0), true);

    let about_gravity = Quat::from_axis_angle(30f32.to_radians(), up[0] as f32, up[1] as f32, up[2] as f32);
    let in_the_head = centre.inverse() * about_gravity * centre;
    // Core Motion's axes from ARKit's face axes: the same swap both ways (handheld.rs swap_axes).
    h.set_headphones(Some(Quat::new(in_the_head.w, -in_the_head.x, in_the_head.z, in_the_head.y)));
    let (_, reading) = h.tick(Some(&head(centre, HERE)), at(1), at(1), true);
    let reading = reading.unwrap();
    assert!(reading.from_headphones);
    near(reading.pose.yaw, 30.0, 0.01, "yaw");
    near(reading.pose.pitch, 0.0, 0.01, "pitch");
    near(reading.pose.roll, 0.0, 0.01, "roll");
}

#[test]
fn the_headphones_turn_is_levelled_by_the_up_when_they_were_lined_up_not_the_up_now() {
    // Centred upright, the head looking down 20 degrees, with the headphones in; the tablet is
    // then tipped back 30 degrees, and the head turns 40 about gravity. The view's frame at the
    // centre is the world's here.
    let centre = about(20.0, X);
    let mut h = Handheld::new();
    h.set_camera_up(Some([0.0, 1.0, 0.0]));
    h.set_headphones(Some(Quat::IDENTITY));
    h.recenter(at(0));
    h.tick(Some(&head(centre, HERE)), at(0), at(0), true);

    let device = about(-30.0, X);
    let m = device.inverse().to_rotation_matrix().map(f64::from);
    h.set_camera_up(Some([m[3], m[4], m[5]]));
    let in_the_head = centre.inverse() * about(40.0, Y) * centre;
    // Core Motion's axes from ARKit's face axes: the same swap both ways.
    h.set_headphones(Some(Quat::new(in_the_head.w, -in_the_head.x, in_the_head.z, in_the_head.y)));
    let seen = head(device.inverse() * about(40.0, Y) * centre, HERE);
    let reading = h.tick(Some(&seen), at(1), at(1), true).1.unwrap();
    assert!(reading.from_headphones);
    near(reading.pose.yaw, 40.0, 0.01, "yaw");
    near(reading.pose.pitch, 0.0, 0.01, "pitch");
    near(reading.pose.roll, 0.0, 0.01, "roll");
}

#[test]
fn headphones_put_in_after_the_centre_are_levelled_by_the_up_then() {
    // Centred with no up known, the head looking down 20 degrees past a tipped device; the up
    // is then given, and the headphones come; the head then turns 30 about gravity.
    let up = tipped_up();
    let centre = level_head(up) * about(20.0, X);
    let mut h = Handheld::new();
    h.recenter(at(0));
    h.tick(Some(&head(centre, HERE)), at(0), at(0), true);
    h.set_camera_up(Some(up));
    h.set_headphones(Some(Quat::IDENTITY));
    let reading = h.tick(Some(&head(centre, HERE)), at(1), at(1), true).1.unwrap();
    assert!(reading.from_headphones);

    let about_gravity = Quat::from_axis_angle(30f32.to_radians(), up[0] as f32, up[1] as f32, up[2] as f32);
    let in_the_head = centre.inverse() * about_gravity * centre;
    h.set_headphones(Some(Quat::new(in_the_head.w, -in_the_head.x, in_the_head.z, in_the_head.y)));
    let reading = h.tick(Some(&head(centre, HERE)), at(2), at(2), true).1.unwrap();
    near(reading.pose.yaw, 30.0, 0.01, "yaw");
    near(reading.pose.pitch, 0.0, 0.01, "pitch");
    near(reading.pose.roll, 0.0, 0.01, "roll");
}
