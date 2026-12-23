// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::arkit::{face_pose, ArkitOutput, SPIKE_TAU_S};
use headshot::guided::{Reason, Taken};
use headshot::pose::Pose;
use headshot::quat::{from_euler_yxz, Quat};
use headshot::output::{PoseFilter, Smoothing, WEBCAM_SMOOTHING};
use headshot::smoothing::{Engine, Smoother, SmoothingParams, ARKIT_ONE_EURO_LEAD_S};

/// The knob Accela and One Euro are tried at alone.
const KNOB: f64 = 0.33;
const FRAME_NS: i64 = 16_666_667;
/// Frames start well off zero, which the filters take for "no frame yet".
const START_NS: i64 = 5_000_000_000;

fn near(got: f64, want: f64, within: f64, what: &str) {
    assert!((got - want).abs() <= within, "{what}: got {got}, want {want}");
}

fn head(yaw: f64, [x, y, z]: [f64; 3], frame: i64) -> Pose {
    Pose { x, y, z, quat: from_euler_yxz(yaw, 0.0, 0.0), capture_ns: START_NS + frame * FRAME_NS, ..Pose::ZERO }
}

/// One frame to `out`, at its capture time.
fn step(out: &mut ArkitOutput, raw: &Pose) -> (Taken, Pose) {
    out.step(raw, raw.capture_ns)
}

#[test]
fn a_rotation_matrix_and_its_quaternion_go_round() {
    for (yaw, pitch, roll) in [(0.0, 0.0, 0.0), (35.0, -20.0, 10.0), (170.0, 5.0, -3.0), (-90.0, 80.0, 175.0), (0.0, 0.0, 180.0), (180.0, 0.0, 0.0), (0.0, 179.0, 0.0)] {
        let q = from_euler_yxz(yaw, pitch, roll);
        let back = Quat::from_rotation_matrix(q.to_rotation_matrix());
        assert!(q.dot(back).abs() > 0.99999, "{yaw} {pitch} {roll}: {q:?} came back {back:?}");
    }
}

#[test]
fn a_face_anchor_is_put_on_opentracks_axes() {
    // Ten centimetres to ARKit's +x (the player's left), twenty up, half a metre toward the
    // player, and unturned.
    let mut t = [0.0f32; 16];
    (t[0], t[5], t[10], t[15]) = (1.0, 1.0, 1.0, 1.0);
    (t[12], t[13], t[14]) = (0.1, 0.2, 0.5);
    let p = face_pose(&t, 7);
    near(p.x, -10.0, 1e-4, "x");
    near(p.y, 20.0, 1e-4, "y");
    near(p.z, -50.0, 1e-4, "z");
    assert_eq!(p.quat, Quat::IDENTITY);
    assert_eq!(p.capture_ns, 7);

    // A turn about the vertical is the same turn; one about ARKit's x is the other way about
    // OpenTrack's.
    let (s, c) = 0.3f32.sin_cos();
    let about_y = [c, 0.0, -s, 0.0, 0.0, 1.0, 0.0, 0.0, s, 0.0, c, 0.0, 0.0, 0.0, 0.0, 1.0];
    let q = face_pose(&about_y, 0).quat;
    assert!(q.dot(Quat::from_axis_angle(0.3, 0.0, 1.0, 0.0)).abs() > 0.99999, "{q:?}");
    let about_x = [1.0, 0.0, 0.0, 0.0, 0.0, c, s, 0.0, 0.0, -s, c, 0.0, 0.0, 0.0, 0.0, 1.0];
    let q = face_pose(&about_x, 0).quat;
    assert!(q.dot(Quat::from_axis_angle(-0.3, 1.0, 0.0, 0.0)).abs() > 0.99999, "{q:?}");
}

#[test]
fn the_knob_at_a_half_gives_the_tuned_arkit_numbers() {
    let mid = SmoothingParams::arkit(0.5);
    near(mid.accela_rotation_smoothing, 1.4, 1e-12, "accela rotation smoothing");
    near(mid.accela_position_smoothing, 1.6, 1e-12, "accela position smoothing");
    near(mid.accela_rotation_deadzone, 0.03, 1e-12, "accela rotation deadzone");
    near(mid.accela_position_deadzone, 0.02, 1e-12, "accela position deadzone");
    near(mid.one_euro_rot_min_cutoff, 1.2, 1e-12, "one euro rotation cutoff");
    near(mid.one_euro_rot_beta, 0.10, 1e-12, "one euro rotation beta");
    near(mid.one_euro_pos_min_cutoff, 1.0, 1e-12, "one euro position cutoff");
    near(mid.one_euro_pos_beta, 0.02, 1e-12, "one euro position beta");

    let (light, heavy) = (SmoothingParams::arkit(0.0), SmoothingParams::arkit(1.0));
    near(light.accela_rotation_smoothing, 0.3, 1e-12, "lightest accela rotation smoothing");
    near(heavy.accela_rotation_smoothing, 4.0, 1e-12, "heaviest accela rotation smoothing");
    near(light.one_euro_rot_min_cutoff, 3.0, 1e-12, "lightest one euro rotation cutoff");
    near(heavy.one_euro_rot_min_cutoff, 0.35, 1e-12, "heaviest one euro rotation cutoff");
    near(heavy.accela_rotation_deadzone, 0.3, 1e-12, "heaviest accela rotation deadzone");
}

#[test]
fn a_sessions_first_frame_is_its_centre() {
    let mut out = ArkitOutput::new(Engine::Accela, KNOB).unwrap();
    let first = head(25.0, [4.0, -3.0, 45.0], 0);
    let (taken, pose) = step(&mut out, &first);
    assert_eq!(taken, Taken::Silently);
    for (v, what) in [(pose.x, "x"), (pose.y, "y"), (pose.z, "z"), (pose.yaw, "yaw"), (pose.pitch, "pitch"), (pose.roll, "roll")] {
        near(v, 0.0, 1e-3, what);
    }
    let (taken, _) = step(&mut out, &head(25.0, [4.0, -3.0, 45.0], 1));
    assert_eq!(taken, Taken::No);
}

#[test]
fn at_no_smoothing_the_pose_is_as_read() {
    let mut out = ArkitOutput::new(Engine::Accela, 0.0).unwrap();
    step(&mut out, &head(0.0, [0.0; 3], 0));
    let (_, pose) = step(&mut out, &head(20.0, [10.0, 10.0, 10.0], 1));
    near(pose.x, 10.0, 1e-4, "x");
    near(pose.z, 10.0, 1e-4, "z");
    near(pose.yaw, 20.0, 1e-3, "yaw");
}

#[test]
fn the_knob_turned_up_from_nothing_goes_on_from_where_the_head_is() {
    for engine in [Engine::Accela, Engine::OneEuro] {
        let mut out = ArkitOutput::new(engine, KNOB).unwrap();
        out.centre.set_session_start_recenter(false);
        step(&mut out, &head(0.0, [0.0; 3], 0));
        step(&mut out, &head(0.0, [0.0; 3], 1));
        out.set_smoothing(engine, 0.0).unwrap();
        for frame in 2..20 {
            step(&mut out, &head(20.0, [20.0, 0.0, 0.0], frame));
        }
        out.set_smoothing(engine, KNOB).unwrap();
        for frame in 20..23 {
            let (_, pose) = step(&mut out, &head(20.0, [20.0, 0.0, 0.0], frame));
            near(pose.yaw, 20.0, 1e-3, "yaw with the knob back up");
            near(pose.x, 20.0, 1e-3, "x with the knob back up");
        }
    }
}

#[test]
fn a_step_is_followed_smoothly_and_reached() {
    for engine in [Engine::Accela, Engine::OneEuro] {
        let mut out = ArkitOutput::new(engine, KNOB).unwrap();
        out.centre.set_session_start_recenter(false);
        step(&mut out, &head(0.0, [0.0; 3], 0));
        step(&mut out, &head(0.0, [0.0; 3], 1));
        let (_, just_after) = step(&mut out, &head(10.0, [5.0, 0.0, 0.0], 2));
        assert!(just_after.yaw > 0.0 && just_after.yaw < 10.0, "{engine:?}: yaw a frame after the step, {}", just_after.yaw);
        assert!(just_after.x > 0.0 && just_after.x < 5.0, "{engine:?}: x a frame after the step, {}", just_after.x);
        let mut last = just_after;
        for frame in 3..180 {
            (_, last) = step(&mut out, &head(10.0, [5.0, 0.0, 0.0], frame));
        }
        near(last.yaw, 10.0, 0.5, "yaw three seconds on");
        near(last.x, 5.0, 0.5, "x three seconds on");
    }
}

#[test]
fn the_average_after_the_filter_weighs_by_the_time_between_frames() {
    // The same poses through the filter alone give what the average is taken of.
    let params = SmoothingParams::arkit(KNOB);
    let mut alone = Smoother::arkit(&params, ARKIT_ONE_EURO_LEAD_S);
    let mut out = ArkitOutput::new(Engine::Accela, KNOB).unwrap();
    let frames = [head(0.0, [0.0; 3], 0), head(0.0, [0.0; 3], 1), head(0.0, [8.0, 0.0, 0.0], 2)];
    let mut averaged = 0.0;
    let a = 1.0 - (-(FRAME_NS as f64 / 1e9) / SPIKE_TAU_S).exp();
    for (i, raw) in frames.iter().enumerate() {
        let filtered = alone.filter(raw, raw.capture_ns as f64 / 1e9, Engine::Accela).x;
        averaged = if i == 0 { filtered } else { a * filtered + (1.0 - a) * averaged };
        let (_, pose) = step(&mut out, raw);
        near(pose.x, averaged, 1e-9, "x");
    }
    assert!(averaged > 0.0, "the step had begun to show, {averaged}");
}

#[test]
fn one_euro_on_arkits_poses_runs_ahead_by_its_lead() {
    let params = SmoothingParams::arkit(KNOB);
    let (mut led, mut unled) = (Smoother::arkit(&params, ARKIT_ONE_EURO_LEAD_S), Smoother::arkit(&params, 0.0));
    let (mut ahead, mut behind) = (Pose::ZERO, Pose::ZERO);
    // 30 degrees a second.
    for frame in 0..60 {
        let raw = head(frame as f64 * 0.5, [0.0; 3], frame);
        let time = raw.capture_ns as f64 / 1e9;
        ahead = led.filter(&raw.with_euler_from_quat(), time, Engine::OneEuro);
        behind = unled.filter(&raw.with_euler_from_quat(), time, Engine::OneEuro);
    }
    // The speed the filter holds is read against its own last output, which trails the head,
    // so it is over the head's 30 degrees a second: 20 ms of it is 0.6 degrees and up.
    let lead = ahead.yaw - behind.yaw;
    assert!((0.6..2.0).contains(&lead), "{lead}");
}

#[test]
fn accela_holds_arkits_depth_to_no_least_gain() {
    let params = SmoothingParams::arkit(KNOB);
    let (mut arkit, mut headshot) = (Smoother::arkit(&params, 0.0), Smoother::new(&params));
    let (mut slow, mut fast) = (0.0, 0.0);
    for frame in 0..4 {
        let raw = head(0.0, [0.0, 0.0, if frame == 0 { 0.0 } else { 0.3 }], frame);
        let time = raw.capture_ns as f64 / 1e9;
        slow = arkit.filter(&raw, time, Engine::Accela).z;
        fast = headshot.filter(&raw, time, Engine::Accela).z;
    }
    assert!(slow > 0.0 && slow < fast, "a small depth step moves, and less than with the Headshot models' floor: {slow} against {fast}");
}

#[test]
fn headlock_accela_and_one_euro_smooth_arkits_poses() {
    assert!(ArkitOutput::new(Engine::Steady, 0.5).is_err());
    assert!(ArkitOutput::new(Engine::Off, 0.5).is_err());
    let mut out = ArkitOutput::new(Engine::Accela, 0.5).unwrap();
    assert!(out.set_smoothing(Engine::Steady, 0.5).is_err());
    assert!(out.set_smoothing(Engine::Headlock, 0.5).is_ok());
    assert!(out.set_smoothing(Engine::OneEuro, 0.2).is_ok());
    assert!(out.set_all_smoothing(&Smoothing { after_engine: Engine::Headlock, ..WEBCAM_SMOOTHING }).is_err());
}

/// A head that turns, stops and sits with a little noise on it, for 3 s.
fn moving_then_still(frame: i64) -> Pose {
    let wobble = if frame % 2 == 0 { 0.05 } else { -0.05 };
    let yaw = if frame < 60 { frame as f64 * 0.25 } else { 15.0 + wobble };
    head(yaw, [yaw * 0.2 + wobble, 0.0, 0.0], frame)
}

fn run(out: &mut ArkitOutput) -> Vec<Pose> {
    out.centre.set_session_start_recenter(false);
    (0..180).map(|frame| step(out, &moving_then_still(frame)).1).collect()
}

#[test]
fn nothing_asked_and_the_runtime_default_asked_smooth_alike() {
    let untouched = run(&mut ArkitOutput::new(Engine::Headlock, WEBCAM_SMOOTHING.knob).unwrap());
    assert_eq!(untouched, run(&mut ArkitOutput::with(&WEBCAM_SMOOTHING).unwrap()));
    let mut set = ArkitOutput::new(Engine::Headlock, WEBCAM_SMOOTHING.knob).unwrap();
    set.set_all_smoothing(&WEBCAM_SMOOTHING).unwrap();
    assert_eq!(untouched, run(&mut set));
}

/// Poses from `out` over the moving head's frames, smoothed by Accela for the first half second.
fn run_after_accela(out: &mut ArkitOutput, ask: impl FnOnce(&mut ArkitOutput)) -> Vec<Pose> {
    out.centre.set_session_start_recenter(false);
    let mut poses: Vec<Pose> = (0..30).map(|frame| step(out, &moving_then_still(frame)).1).collect();
    ask(out);
    poses.extend((30..180).map(|frame| step(out, &moving_then_still(frame)).1));
    poses
}

#[test]
fn headlock_asked_by_engine_and_knob_and_the_runtime_default_asked_smooth_alike_after_another_filter() {
    let by_knob = run_after_accela(&mut ArkitOutput::new(Engine::Accela, 0.9).unwrap(), |o| o.set_smoothing(Engine::Headlock, WEBCAM_SMOOTHING.knob).unwrap());
    let whole = run_after_accela(&mut ArkitOutput::new(Engine::Accela, 0.9).unwrap(), |o| o.set_all_smoothing(&WEBCAM_SMOOTHING).unwrap());
    assert_eq!(by_knob, whole);
    assert_ne!(by_knob[..30], by_knob[30..60], "the head moved");
}

#[test]
fn a_smoothing_refused_changes_nothing() {
    let untouched = run_after_accela(&mut ArkitOutput::with(&WEBCAM_SMOOTHING).unwrap(), |_| ());
    for refuse in [
        (|o: &mut ArkitOutput| o.set_all_smoothing(&Smoothing { after_engine: Engine::Headlock, knob: 0.9, ..WEBCAM_SMOOTHING })) as fn(&mut ArkitOutput) -> Result<(), String>,
        |o| o.set_all_smoothing(&Smoothing { engine: Engine::Steady, ..WEBCAM_SMOOTHING }),
        |o| o.set_smoothing(Engine::Off, 0.9),
        |o| o.set_smoothing(Engine::Headlock, f64::NAN),
        |o| o.set_filters(Engine::Headlock, 0.9, SmoothingParams::arkit(0.9), 0.0),
    ] {
        let got = run_after_accela(&mut ArkitOutput::with(&WEBCAM_SMOOTHING).unwrap(), |o| assert!(refuse(o).is_err()));
        assert_eq!(untouched, got);
    }
}

#[test]
fn headlock_smooths_arkits_poses_as_a_pose_filter_does() {
    // After the first frame's centre, with the head turned no further, the centred pose is the
    // pose as read.
    let mut out = ArkitOutput::with(&WEBCAM_SMOOTHING).unwrap();
    let mut filter = PoseFilter::new();
    out.centre.set_session_start_recenter(false);
    step(&mut out, &head(0.0, [0.0; 3], 0));
    filter.filter(&head(0.0, [0.0; 3], 0).with_euler_from_quat());
    for frame in 1..180 {
        let raw = moving_then_still(frame);
        let (_, got) = step(&mut out, &raw);
        let want = filter.filter(&raw.with_euler_from_quat());
        for (g, w, what) in [(got.x, want.x, "x"), (got.y, want.y, "y"), (got.z, want.z, "z"), (got.yaw, want.yaw, "yaw"), (got.pitch, want.pitch, "pitch"), (got.roll, want.roll, "roll")] {
            near(g, w, 1e-4, what);
        }
        assert!(got.quat.dot(want.quat).abs() > 0.999_999, "{:?} against {:?}", got.quat, want.quat);
    }
}

#[test]
fn headlock_holds_a_still_head_through_its_noise() {
    let poses = run(&mut ArkitOutput::with(&WEBCAM_SMOOTHING).unwrap());
    let last_second = &poses[120..];
    let steps = last_second.windows(2).map(|w| (w[1].yaw - w[0].yaw).abs()).fold(0.0, f64::max);
    // Accela at 1 after Headlock steps 0.011 at most here.
    assert!(steps < 0.02, "a still head's yaw stepped {steps} degrees a frame under noise of 0.1");
}

#[test]
fn a_knob_that_is_not_finite_is_refused() {
    assert!(ArkitOutput::new(Engine::Accela, f64::NAN).is_err());
    let mut out = ArkitOutput::new(Engine::Accela, 0.5).unwrap();
    assert!(out.set_smoothing(Engine::Accela, f64::NAN).is_err());
    assert!(out.set_smoothing(Engine::Accela, f64::INFINITY).is_err());
}

#[test]
fn the_screen_turned_asks_for_a_recenter() {
    let mut out = ArkitOutput::new(Engine::Accela, KNOB).unwrap();
    step(&mut out, &head(0.0, [0.0; 3], 0));
    assert_eq!(out.centre.pending(), None);
    out.turned(START_NS + FRAME_NS);
    assert_eq!(out.centre.pending(), Some(Reason::Rotation));
    out.recenter(Reason::Manual, START_NS + 2 * FRAME_NS);
    assert_eq!(out.centre.pending(), Some(Reason::Manual));
}

#[test]
fn a_recenter_taken_starts_the_smoothing_again_from_the_head() {
    let mut out = ArkitOutput::new(Engine::Accela, 1.0).unwrap();
    out.centre.set_session_start_recenter(false);
    step(&mut out, &head(0.0, [0.0; 3], 0));
    out.recenter(Reason::Manual, START_NS);
    // The head goes to 30 degrees at once and stays: at the heaviest smoothing the pose is
    // still on its way there when the centre is taken, two seconds on.
    let mut frame = 1;
    let taken_at = loop {
        let (taken, pose) = step(&mut out, &head(30.0, [0.0; 3], frame));
        if taken == Taken::For(Reason::Manual) {
            break pose;
        }
        assert!(frame < 600, "the centre was never taken");
        frame += 1;
    };
    near(taken_at.yaw, 0.0, 1e-3, "the pose on the frame the centre is taken");
}

#[test]
fn a_pose_filter_starts_on_the_runtime_default() {
    let mut set = PoseFilter::new();
    set.set_smoothing(&WEBCAM_SMOOTHING).unwrap();
    let mut untouched = PoseFilter::new();
    for frame in 0..180 {
        let raw = moving_then_still(frame).with_euler_from_quat();
        assert_eq!(untouched.filter(&raw), set.filter(&raw), "frame {frame}");
    }
}

#[test]
fn a_pose_filter_refuses_steady() {
    assert!(PoseFilter::new().set_smoothing(&Smoothing { engine: Engine::Steady, ..WEBCAM_SMOOTHING }).is_err());
}
