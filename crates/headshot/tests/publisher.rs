// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

use headshot::calibration::Tick;
use headshot::camera_fov::DEFAULT_FOV_DEG;
use headshot::camera_tilt::{self, CameraTilt};
use headshot::headlock::Signals;
use headshot::kept::read_kept;
use headshot::pose::Pose;
use headshot::publisher::{check_fov, check_smoothing, let_go, pose_json, Published, Publisher, NEVER_FRESH, STALE_NS};
use headshot::quat::from_euler_yxz;
use headshot::smoothing::Engine;

const FRAME_NS: i64 = 33_333_333;
const STILL: Signals = Signals { motion: 0.0, flow: None, distance_cm: Some(60.0) };

fn pose(yaw: f64, ns: i64) -> Pose {
    Pose { yaw, z: 60.0, quat: from_euler_yxz(yaw, 0.0, 0.0), capture_ns: ns, ..Pose::ZERO }
}

/// A frame read as the hosts read one: begun, then published at its capture time.
fn frame(p: &mut Publisher, tracked: Option<&Pose>, now_ns: i64) -> Published {
    p.begin_frame();
    p.publish(tracked, tracked.map(|_| &STILL), 56.0, now_ns)
}

/// A publisher with a centre taken at frame 1, and the kept string written for it.
fn centred() -> (Publisher, String) {
    let mut p = Publisher::new(56.0);
    p.recenter(FRAME_NS);
    let taken = frame(&mut p, Some(&pose(10.0, FRAME_NS)), FRAME_NS);
    (p, taken.kept.expect("a centre taken is kept"))
}

#[test]
fn a_recenter_takes_the_next_tracked_frame_marks_its_pose_and_keeps_the_centre() {
    let mut p = Publisher::new(56.0);
    let nothing = frame(&mut p, None, 0);
    assert_eq!((nothing.tick, nothing.centre(), nothing.pose.is_none(), nothing.recentered), (Tick::Nothing, None, true, false));
    p.recenter(FRAME_NS);
    let taken = frame(&mut p, Some(&pose(10.0, FRAME_NS)), FRAME_NS);
    assert_eq!((taken.tick, taken.centre(), taken.recentered), (Tick::Recentered, Some("taken"), true));
    assert!(taken.pose.expect("a pose").yaw.abs() < 1e-6, "the centre is the head at the press");
    read_kept(&taken.kept.expect("kept"), 56.0).expect("the kept centre reads back at its field of view");
    let next = frame(&mut p, Some(&pose(10.0, 2 * FRAME_NS)), 2 * FRAME_NS);
    assert_eq!((next.recentered, next.kept), (false, None));
}

#[test]
fn a_recenter_with_no_tracked_frame_in_its_window_is_missed() {
    let mut p = Publisher::new(56.0);
    p.recenter(0);
    let missed = frame(&mut p, Some(&pose(0.0, 300_000_000)), 300_000_000);
    assert_eq!((missed.tick, missed.centre(), missed.recentered), (Tick::Missed, Some("missed"), false));
}

#[test]
fn a_kept_centre_given_marks_the_first_pose_from_it_once() {
    let (_, kept) = centred();
    let mut p = Publisher::new(56.0);
    p.give_centre(&kept).unwrap();
    let lost = frame(&mut p, None, FRAME_NS);
    assert!(!lost.recentered, "no pose, no mark: it waits for the first pose");
    let first = frame(&mut p, Some(&pose(10.0, 2 * FRAME_NS)), 2 * FRAME_NS);
    assert!(first.recentered);
    assert!(first.pose.unwrap().yaw.abs() < 1e-6, "the given centre is the head at 10 degrees");
    assert_eq!(first.kept, None, "a centre given is not kept again");
    assert!(!frame(&mut p, Some(&pose(10.0, 3 * FRAME_NS)), 3 * FRAME_NS).recentered);
}

#[test]
fn a_field_of_view_asked_for_drops_a_centre_given_and_is_taken_up_once() {
    let (_, kept) = centred();
    let mut p = Publisher::new(56.0);
    p.give_centre(&kept).unwrap();
    p.ask_fov(70.0);
    assert_eq!(p.begin_frame(), Some(70.0));
    assert_eq!(p.begin_frame(), None);
    let first = p.publish(Some(&pose(10.0, FRAME_NS)), Some(&STILL), 70.0, FRAME_NS);
    assert!(!first.recentered, "the centre given was dropped with the old scale");
    assert!(p.give_centre(&kept).is_err(), "a centre kept at 56 degrees is refused at 70");
}

#[test]
fn a_field_of_view_asked_for_restarts_the_centre_taken() {
    let (mut p, _) = centred();
    p.ask_fov(56.0);
    p.begin_frame();
    assert!(p.output.calibration.centre().is_none());
}

#[test]
fn a_late_pose_is_let_go_while_fresh_ones_come_and_its_mark_goes_to_the_next() {
    let mut p = Publisher::new(56.0);
    let mut fresh = frame(&mut p, Some(&pose(0.0, FRAME_NS)), FRAME_NS);
    assert!(!p.let_go_late(&mut fresh, FRAME_NS));
    assert!(fresh.pose.is_some());
    assert_eq!(p.late_poses(), 0);

    // The fresh pose came at FRAME_NS, under STALE_NS before.
    let now = FRAME_NS + STALE_NS - 1;
    let mut late = Published { tick: Tick::Recentered, pose: Some(pose(0.0, now - STALE_NS - 1)), kept: None, recentered: true, lock_on: 1.0 };
    assert!(p.let_go_late(&mut late, now));
    assert!(late.pose.is_none());
    assert_eq!(p.late_poses(), 1);
    let next = frame(&mut p, Some(&pose(0.0, now)), now);
    assert!(next.recentered, "the next pose sent is marked in the let-go one's place");
    assert!(!frame(&mut p, Some(&pose(0.0, now + FRAME_NS)), now + FRAME_NS).recentered);
}

#[test]
fn a_late_first_pose_from_a_centre_does_not_pass_its_mark_on_past_a_field_of_view_asked_for() {
    let mut p = Publisher::new(56.0);
    let mut fresh = frame(&mut p, Some(&pose(0.0, FRAME_NS)), FRAME_NS);
    p.let_go_late(&mut fresh, FRAME_NS);
    p.ask_fov(70.0);
    let now = FRAME_NS + STALE_NS - 1;
    let mut late = Published { tick: Tick::Recentered, pose: Some(pose(0.0, now - STALE_NS - 1)), kept: None, recentered: true, lock_on: 1.0 };
    assert!(p.let_go_late(&mut late, now));
    assert!(!frame(&mut p, Some(&pose(0.0, now)), now).recentered);
}

#[test]
fn with_none_fresh_for_as_long_a_late_pose_is_sent() {
    let mut p = Publisher::new(56.0);
    let now = 10 * STALE_NS;
    let mut late = frame(&mut p, Some(&pose(0.0, now - 2 * STALE_NS)), now);
    assert!(!p.let_go_late(&mut late, now));
    assert!(late.pose.is_some());
    assert_eq!(p.late_poses(), 0);
    assert!(!let_go(STALE_NS + 1, 0, NEVER_FRESH));
}

#[test]
fn the_field_of_view_and_smoothing_a_line_asks_for_are_checked() {
    assert!(check_fov(56.0).is_ok());
    for bad in [0.0, 180.0, f64::NAN, -5.0] {
        assert_eq!(check_fov(bad).unwrap_err(), format!("a field of view of {bad} degrees: it is between 0 and 180"));
    }
    assert!(check_smoothing(0.0, 0.5, 1.0).is_ok());
    // (NaN is what a number left out comes as from JavaScript to the browser's tracker.)
    for bad in [-0.1, 1.5, f64::NAN, f64::INFINITY] {
        for (amount, headlock_moves, after_headlock) in [(bad, 0.0, 0.0), (0.0, bad, 0.0), (0.0, 0.0, bad)] {
            assert!(check_smoothing(amount, headlock_moves, after_headlock).is_err(), "{amount} {headlock_moves} {after_headlock}");
        }
    }
    let mut p = Publisher::new(56.0);
    assert_eq!(p.set_line_smoothing("headlock", 1.5, 0.0, 0.0, None).unwrap_err(), "a smoothing amount, headlockMoves or afterHeadlock that is not from 0 to 1");
    assert!(p.set_line_smoothing("no-such", 0.5, 0.0, 0.0, None).is_err());
    assert_eq!(p.output.engine(), Engine::Headlock, "a refused smoothing changes nothing");
    p.set_line_smoothing("accela", 0.5, 0.0, 0.0, None).unwrap();
    assert_eq!(p.output.engine(), Engine::Accela);
}

#[test]
fn a_pose_line_carries_the_angles_place_quaternion_capture_time_and_mark() {
    let p = Pose { x: 1.0, y: 2.0, z: 3.0, yaw: 4.0, pitch: 5.0, roll: 6.0, capture_ns: 7_500_000, ..Pose::ZERO };
    let line = pose_json(&p, true);
    assert_eq!(
        line,
        serde_json::json!({ "x": 1.0, "y": 2.0, "z": 3.0, "yaw": 4.0, "pitch": 5.0, "roll": 6.0, "qw": 1.0, "qx": 0.0, "qy": 0.0, "qz": 0.0, "captureMs": 7.5, "recentered": true })
    );
}

/// A centre taken at `fov_deg`, kept.
fn kept_at(fov_deg: f64) -> String {
    let mut p = Publisher::new(fov_deg);
    p.recenter(FRAME_NS);
    p.begin_frame();
    p.publish(Some(&pose(10.0, FRAME_NS)), Some(&STILL), fov_deg, FRAME_NS).kept.expect("a centre taken is kept")
}

#[test]
fn a_centre_is_kept_at_the_field_of_view_the_tracker_is_at() {
    let kept = kept_at(70.0);
    assert!(read_kept(&kept, 70.0).is_ok());
    assert!(read_kept(&kept, 56.0).is_err());
}

#[test]
fn a_centre_given_after_a_field_of_view_asked_for_is_taken_up_with_it() {
    let mut p = Publisher::new(56.0);
    p.ask_fov(70.0);
    p.give_centre(&kept_at(70.0)).expect("given at the field of view asked for");
    assert_eq!(p.begin_frame(), Some(70.0));
    let first = p.publish(Some(&pose(10.0, FRAME_NS)), Some(&STILL), 70.0, FRAME_NS);
    assert!(first.recentered, "the restart for the field of view comes before the centre given");
    assert!(first.pose.unwrap().yaw.abs() < 1e-6);
}

#[test]
fn a_centre_taken_supersedes_one_given_and_not_yet_drawn_from() {
    let (_, kept) = centred();
    let mut p = Publisher::new(56.0);
    p.give_centre(&kept).unwrap();
    p.recenter(FRAME_NS);
    let taken = frame(&mut p, Some(&pose(20.0, FRAME_NS)), FRAME_NS);
    assert_eq!((taken.tick, taken.recentered), (Tick::Recentered, true));
    assert!(taken.pose.unwrap().yaw.abs() < 1e-6, "the centre is the head at the press, not the one given");
    assert!(!frame(&mut p, Some(&pose(20.0, 2 * FRAME_NS)), 2 * FRAME_NS).recentered);
}

#[test]
fn the_first_pose_from_a_centre_given_let_go_as_late_passes_its_mark_on() {
    let (_, kept) = centred();
    let mut p = Publisher::new(56.0);
    let fresh_at = 10 * STALE_NS;
    let mut fresh = frame(&mut p, Some(&pose(10.0, fresh_at)), fresh_at);
    assert!(!p.let_go_late(&mut fresh, fresh_at));
    p.give_centre(&kept).unwrap();
    let now = fresh_at + STALE_NS - 1;
    let mut late = frame(&mut p, Some(&pose(10.0, now - STALE_NS - 1)), now);
    assert_eq!((late.tick, late.recentered), (Tick::Nothing, true));
    assert!(p.let_go_late(&mut late, now));
    assert!(late.pose.is_none());
    assert!(frame(&mut p, Some(&pose(10.0, now)), now).recentered, "the next pose sent carries the mark");
}

fn tilted() -> CameraTilt {
    let (roll, pitch) = (2f64.to_radians(), (-18f64).to_radians());
    CameraTilt { up: camera_tilt::up_from_roll_pitch(roll, pitch), roll_deg: 2.0, pitch_deg: -18.0, fov_deg: 70.0, roll_sd_deg: 1.0, pitch_sd_deg: 1.0, log_focal_sd: 0.1 }
}

#[test]
fn a_camera_tilt_after_the_centre_is_taken_levels_it_and_the_next_pose_carries_it_once() {
    let (mut p, kept) = centred();
    assert!(kept.starts_with("{\"version\":3,"));
    p.set_camera_tilt(Some(&tilted()));
    let lost = frame(&mut p, None, 2 * FRAME_NS);
    assert_eq!(lost.kept, None, "no pose, the levelled centre waits for one");
    let next = frame(&mut p, Some(&pose(10.0, 3 * FRAME_NS)), 3 * FRAME_NS);
    assert_eq!((next.tick, next.recentered), (Tick::Nothing, false), "levelling is no new centre");
    let levelled = next.kept.expect("the levelled centre to keep");
    assert!(levelled.starts_with("{\"version\":4,"), "{levelled}");
    assert!(next.pose.unwrap().yaw.abs() < 1e-3, "the head at the centre still reads zero");
    assert_eq!(frame(&mut p, Some(&pose(10.0, 4 * FRAME_NS)), 4 * FRAME_NS).kept, None, "carried once");
    p.set_camera_tilt(Some(&tilted()));
    assert_eq!(frame(&mut p, Some(&pose(10.0, 5 * FRAME_NS)), 5 * FRAME_NS).kept, None, "the same tilt again changes nothing");
}

#[test]
fn a_kept_centre_given_with_the_tilt_known_is_kept_again_levelled() {
    let (_, kept) = centred();
    let mut p = Publisher::new(56.0);
    p.set_camera_tilt(Some(&tilted()));
    p.give_centre(&kept).unwrap();
    let first = frame(&mut p, Some(&pose(10.0, FRAME_NS)), FRAME_NS);
    assert!(first.recentered);
    assert!(first.kept.expect("levelled, kept again").starts_with("{\"version\":4,"));
}

/// How far `fov_deg` puts the same head compared with `from_deg`.
fn deeper(from_deg: f64, fov_deg: f64) -> f64 {
    (from_deg.to_radians() / 2.0).tan() / (fov_deg.to_radians() / 2.0).tan()
}

#[test]
fn a_field_of_view_measured_is_taken_up_with_the_centre_moved_to_it_and_kept_again() {
    let mut p = Publisher::finding_fov();
    p.recenter(FRAME_NS);
    assert_eq!(p.begin_frame(), None, "the tracker starts at the default");
    p.publish(Some(&pose(0.0, FRAME_NS)), Some(&STILL), DEFAULT_FOV_DEG, FRAME_NS).kept.expect("a centre taken");
    p.set_camera_tilt(Some(&CameraTilt { fov_deg: 88.0, ..tilted() }));
    let fov = p.begin_frame().expect("the field of view found");
    assert!(fov > 80.0 && fov < 88.0, "{fov}");
    assert_eq!(p.begin_frame(), None, "taken up once");
    let head = pose(0.0, 2 * FRAME_NS);
    let next = p.publish(Some(&Pose { z: head.z * deeper(DEFAULT_FOV_DEG, fov), ..head }), Some(&STILL), fov, 2 * FRAME_NS);
    let at = next.pose.expect("a pose");
    assert!([at.x, at.y, at.z, at.yaw, at.pitch, at.roll].iter().all(|v| v.abs() < 1e-3), "the head at the centre still reads zero: {at:?}");
    assert_eq!((next.tick, next.recentered), (Tick::Nothing, false));
    read_kept(&next.kept.expect("the moved centre to keep"), fov).expect("kept at the field of view found");
}

#[test]
fn a_tilt_measured_again_levels_the_centre_by_it_and_leaves_the_field_of_view() {
    let mut p = Publisher::finding_fov();
    p.set_camera_tilt(Some(&CameraTilt { fov_deg: 88.0, ..tilted() }));
    let fov = p.begin_frame().expect("the field of view found");
    p.recenter(FRAME_NS);
    let before = p.publish(Some(&pose(0.0, FRAME_NS)), Some(&STILL), fov, FRAME_NS).kept.expect("a centre taken");
    let moved = CameraTilt { up: camera_tilt::up_from_roll_pitch(0.0, 10f64.to_radians()), roll_deg: 0.0, pitch_deg: 10.0, fov_deg: 60.0, ..tilted() };
    p.set_camera_tilt(Some(&moved));
    assert_eq!(p.begin_frame(), None, "the same camera's field of view stands");
    let after = p.publish(Some(&pose(0.0, 2 * FRAME_NS)), Some(&STILL), fov, 2 * FRAME_NS).kept.expect("the centre levelled anew, to keep");
    assert_ne!(after, before);
    p.set_camera_tilt(None);
    p.set_camera_tilt(Some(&moved));
    assert!(p.begin_frame().is_some_and(|again| again < fov), "a camera started again gives its own");
}

#[test]
fn a_field_of_view_the_app_gives_is_not_changed_by_one_measured_until_it_is_to_be_found_again() {
    let mut p = Publisher::new(60.0);
    p.camera_opened("Webcam (046d:082d)");
    p.camera_opened("Another");
    p.set_camera_tilt(Some(&tilted()));
    assert_eq!(p.begin_frame(), None);
    p.find_fov();
    let found = p.begin_frame().expect("the one measured");
    assert!((found - 70.0).abs() < 1.0, "{found}");
    p.ask_fov(60.0);
    p.set_camera_tilt(Some(&CameraTilt { fov_deg: 90.0, ..tilted() }));
    assert_eq!(p.begin_frame(), Some(60.0));
}

#[test]
fn a_camera_its_maker_lists_is_at_its_listed_field_of_view_and_another_is_not() {
    let mut p = Publisher::finding_fov();
    p.camera_opened("Webcam (046d:0843)");
    assert_eq!(p.begin_frame(), Some(90.0));
    p.set_camera_tilt(Some(&tilted()));
    assert_eq!(p.begin_frame(), None, "a measurement does not take a listed one's place");
    p.camera_opened("Webcam (046d:0843)");
    assert_eq!(p.begin_frame(), None);
    p.camera_opened("Another");
    assert_eq!(p.begin_frame(), Some(DEFAULT_FOV_DEG));
}

#[test]
fn a_kept_centre_of_any_field_of_view_is_moved_to_the_one_found() {
    let kept = kept_at(56.0);
    let mut p = Publisher::finding_fov();
    p.give_centre(&kept).expect("taken at another field of view");
    p.begin_frame();
    let head = pose(10.0, FRAME_NS);
    let first = p.publish(Some(&Pose { z: head.z * deeper(56.0, DEFAULT_FOV_DEG), ..head }), Some(&STILL), DEFAULT_FOV_DEG, FRAME_NS);
    let at = first.pose.expect("a pose");
    assert!(first.recentered && [at.x, at.y, at.z, at.yaw].iter().all(|v| v.abs() < 1e-3), "{at:?}");
    read_kept(&first.kept.expect("the moved centre to keep"), DEFAULT_FOV_DEG).unwrap();
}

#[test]
fn a_field_of_view_found_before_one_asked_for_is_taken_up_does_not_save_the_centre() {
    let (mut p, _) = centred();
    p.find_fov();
    p.camera_opened("Webcam (046d:0843)");
    assert_eq!(p.begin_frame(), Some(90.0));
    assert!(p.output.calibration.centre().is_none());
}
