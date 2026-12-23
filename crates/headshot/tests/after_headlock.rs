// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::flow::Flow;
use headshot::headlock::Signals;
use headshot::output::{Output, Smoothing, WEBCAM_SMOOTHING};
use headshot::pose::Pose;
use headshot::quat::from_euler_yxz;
use headshot::smoothing::Engine;

const FRAME_NS: i64 = 66_666_667;
const MOVING: Signals = Signals { motion: 0.03, flow: Some(Flow { dx: 0.02, dy: 0.0, log_scale: 0.0, turn: 0.0 }), distance_cm: Some(80.0) };

const STILL: Signals = Signals { motion: 0.003, flow: Some(Flow { dx: 0.0, dy: 0.0, log_scale: 0.0, turn: 0.0 }), distance_cm: Some(80.0) };

fn pose(yaw: f64, ns: i64) -> Pose {
    Pose { yaw, z: 60.0, quat: from_euler_yxz(yaw, 0.0, 0.0), capture_ns: ns, ..Pose::ZERO }
}

fn yaw(o: &mut Output, p: &Pose) -> f64 {
    o.step(Some(p), Some(&MOVING), p.capture_ns).1.expect("a tracked pose gives a pose").yaw
}

/// A turn of `deg` a frame for `frames` frames from frame `from`.
fn turn(o: &mut Output, from: i64, frames: i64, deg: f64) {
    for k in 0..frames {
        yaw(o, &pose((from + k) as f64 * deg, (from + k) * FRAME_NS));
    }
}

#[test]
fn a_head_found_again_is_not_glided_to() {
    for after in [Engine::OneEuro, Engine::Accela] {
        let mut smoothed = Output::new(None, Engine::Headlock, 0.75, 0.0, 0.5);
        smoothed.set_after_engine(after).unwrap();
        let mut held = Output::new(None, Engine::Headlock, 0.75, 0.0, 0.0);
        turn(&mut smoothed, 0, 20, 1.0);
        turn(&mut held, 0, 20, 1.0);
        // Lost for a second, found 30 degrees on: Headlock starts again from the pose, and so does
        // the filter after it, rather than reading the gap as a fast move.
        let found = pose(50.0, 35 * FRAME_NS);
        assert_eq!(yaw(&mut smoothed, &found), yaw(&mut held, &found));
    }
}

#[test]
fn smoothing_turned_back_on_starts_from_the_head() {
    for after in [Engine::OneEuro, Engine::Accela] {
        let mut smoothed = Output::new(None, Engine::Headlock, 0.75, 0.0, 0.5);
        smoothed.set_after_engine(after).unwrap();
        let mut held = Output::new(None, Engine::Headlock, 0.75, 0.0, 0.0);
        turn(&mut smoothed, 0, 10, 1.0);
        smoothed.set_knobs(0.75, 0.0, 0.0);
        turn(&mut smoothed, 10, 20, 1.0);
        turn(&mut held, 0, 30, 1.0);
        smoothed.set_knobs(0.75, 0.0, 0.5);
        let next = pose(30.0, 30 * FRAME_NS);
        assert_eq!(yaw(&mut smoothed, &next), yaw(&mut held, &next));
    }
}

#[test]
fn one_euro_after_headlock_smooths_a_moving_head() {
    // A steady turn read with half a degree of noise either way, alternate frames.
    let mut out = [Output::new(None, Engine::Headlock, 0.75, 0.0, 0.5), Output::new(None, Engine::Headlock, 0.75, 0.0, 0.0)];
    let mut seen = [vec![], vec![]];
    for k in 0..60 {
        let p = pose(k as f64 + if k % 2 == 0 { 0.5 } else { -0.5 }, k * FRAME_NS);
        for i in 0..2 {
            seen[i].push(yaw(&mut out[i], &p));
        }
    }
    // Shake, as the second difference frame to frame, past the first second.
    let shake = seen.map(|s| s[15..].windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).powi(2)).sum::<f64>());
    assert!(shake[0] < 0.25 * shake[1], "shake with One Euro {} against {} without", shake[0], shake[1]);
}

#[test]
fn accela_after_headlock_smooths_a_noisy_still_head_and_follows_a_step() {
    // Headlock passes the reads through (the picture says the head moves), so what smooths them is
    // the filter after it.
    let mut out = Output::new(None, Engine::Headlock, 0.75, 0.0, 0.75);
    out.set_after_engine(Engine::Accela).expect("Accela runs after Headlock");
    assert_eq!(out.after_engine(), Engine::Accela);
    let mut held = Output::new(None, Engine::Headlock, 0.75, 0.0, 0.0);
    let mut seen = [vec![], vec![]];
    // Still at 10 degrees, read with half a degree of noise either way, alternate frames.
    // (The centre is taken on the way, at the same frame for both.)
    for k in 0..60 {
        let p = pose(10.0 + if k % 2 == 0 { 0.5 } else { -0.5 }, k * FRAME_NS);
        seen[0].push(yaw(&mut out, &p));
        seen[1].push(yaw(&mut held, &p));
    }
    let shake = seen.clone().map(|s| s[40..].windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>());
    // (Measured: about a quarter, at the knob of 0.75.)
    assert!(shake[0] < 0.4 * shake[1], "shake with Accela {} against {} without", shake[0], shake[1]);
    let head = (seen[1][58] + seen[1][59]) / 2.0;
    assert!(seen[0][40..].iter().all(|y| (y - head).abs() < 1.0), "it stays by the head at {head}: {:?}", &seen[0][40..]);
    // A step of 20 degrees: within a second it is most of the way there.
    let (mut last, mut want) = (0.0, 0.0);
    for k in 60..75 {
        let p = pose(30.0, k * FRAME_NS);
        last = yaw(&mut out, &p);
        want = yaw(&mut held, &p);
    }
    assert!((want - last).abs() < 2.0, "a second after a step of 20 degrees it is at {last}, the head at {want}");
}

fn leaning(yaw: f64, x: f64, ns: i64) -> Pose {
    Pose { x, ..pose(yaw, ns) }
}

/// `o` and Headlock alone through a glance: a turn of 2 degrees a frame to 40 degrees with a lean of
/// 4 cm, a settle back to 34 degrees and 3.4 cm over the next four frames, then a second and a
/// half still (short of the 1.5 s of stillness a centre is taken after). The distance in yaw
/// and in x between the two at each still frame.
fn a_glance_and_a_stop(mut o: Output) -> Vec<(f64, f64)> {
    let mut held = Output::new(None, Engine::Headlock, 0.1, 0.0, 0.0);
    // Until a centre is taken the position is held at zero.
    o.calibration.press(0);
    held.calibration.press(0);
    let mut both = |yaw_deg: f64, k: i64, signals: &Signals| {
        let p = leaning(yaw_deg, yaw_deg / 10.0, k * FRAME_NS);
        let step = |o: &mut Output| o.step(Some(&p), Some(signals), p.capture_ns).1.expect("a tracked pose gives a pose");
        let (a, b) = (step(&mut o), step(&mut held));
        ((a.yaw - b.yaw).abs(), (a.x - b.x).abs())
    };
    for k in 0..=20 {
        both(k as f64 * 2.0, k, &MOVING);
    }
    for k in 21..25 {
        both(40.0 - (k - 20) as f64 * 1.5, k, &MOVING);
    }
    (25..47).map(|k| both(34.0, k, &STILL)).collect()
}

/// Headlock at 0.1 with Accela at 1 after it, as the webcam default was until 2026-11-30.
const ACCELA_AFTER: Smoothing = Smoothing { engine: Engine::Headlock, knob: 0.1, moves: 0.0, after_engine: Engine::Accela, after_headlock: 1.0 };

#[test]
fn accela_after_headlock_closes_on_a_head_that_has_stopped() {
    let off = a_glance_and_a_stop(Output::with(None, &ACCELA_AFTER).expect("Accela runs after Headlock"));
    // Accela trails the turn and the settle back, so the stop finds it off the head.
    assert!(off[0].0 > 1.5 && off[0].1 > 1.0, "at the stop Accela is {:?} off the head", off[0]);
    // The speed the face registered at is averaged over five frames, so the head counts as
    // still a third of a second after the stop; half a second on it is within the band.
    assert!(off[13..].iter().all(|(yaw, x)| *yaw < 0.7 && *x < 0.35), "0.9 s after the stop and on: {:?}", &off[13..]);
}

#[test]
fn an_output_told_not_to_leaves_the_stopped_head_to_the_filter() {
    let mut out = Output::with(None, &ACCELA_AFTER).expect("Accela runs after Headlock");
    out.set_closes_on_a_still_head(false);
    let off = a_glance_and_a_stop(out);
    assert!(off[13].0 > 1.0, "Accela alone is {} degrees off the head 0.9 s after the stop", off[13].0);
}

#[test]
fn the_filter_after_headlock_steps_no_further_than_headlock_on_a_still_head_that_wanders() {
    let mut out = Output::with(None, &WEBCAM_SMOOTHING).expect("the default runs");
    let mut held = Output::new(None, Engine::Headlock, 0.1, 0.0, 0.0);
    let mut seen = [vec![], vec![]];
    // Still by the picture, with a reading that wanders 1.5 degrees either way over two seconds
    // and a third of a degree of noise on alternate frames: past the band, so the filter after
    // Headlock is moved. The face does not register, so Headlock follows the wander past the band as
    // far as the reading goes.
    let still = Signals { flow: None, ..STILL };
    for k in 0..20 {
        let wander = 1.5 * (k as f64 * std::f64::consts::TAU / 30.0).sin();
        let p = pose(10.0 + wander + if k % 2 == 0 { 0.33 } else { -0.33 }, k * FRAME_NS);
        for (o, s) in [&mut out, &mut held].into_iter().zip(&mut seen) {
            s.push(o.step(Some(&p), Some(&still), p.capture_ns).1.expect("a tracked pose gives a pose").yaw);
        }
    }
    let moved = seen.iter().map(|s| s.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>()).collect::<Vec<_>>();
    assert!(moved[1] > 1.0, "Headlock follows the wander: {}", moved[1]);
    assert!(moved[0] <= moved[1], "the view moved {} with the filter after Headlock against {} with Headlock alone", moved[0], moved[1]);
}

#[test]
fn a_filter_turned_on_over_a_still_head_starts_from_the_head() {
    for after in [Engine::OneEuro, Engine::Accela] {
        let mut out = Output::new(None, Engine::Headlock, 0.1, 0.0, 0.0);
        out.set_after_engine(after).unwrap();
        let still = |o: &mut Output, k: i64| {
            let p = pose(20.0, k * FRAME_NS);
            o.step(Some(&p), Some(&STILL), p.capture_ns).1.expect("a tracked pose gives a pose").yaw
        };
        for k in 0..10 {
            still(&mut out, k);
        }
        out.set_knobs(0.1, 0.0, 1.0);
        for k in 10..14 {
            let yaw = still(&mut out, k);
            assert!((yaw - 20.0).abs() < 0.01, "frame {k} after the filter came on: {yaw}");
        }
    }
}

#[test]
fn the_filter_after_headlock_is_one_euro_or_accela() {
    let mut out = Output::new(None, Engine::Headlock, 0.75, 0.0, 0.5);
    assert_eq!(out.after_engine(), Engine::OneEuro, "One Euro until set");
    assert!(out.set_after_engine(Engine::Headlock).is_err());
    assert!(out.set_after_engine(Engine::Off).is_err());
    assert_eq!(out.after_engine(), Engine::OneEuro);
    // Switched, the new filter starts from the head rather than from the other's state.
    turn(&mut out, 0, 10, 1.0);
    out.set_after_engine(Engine::Accela).unwrap();
    let mut fresh = Output::new(None, Engine::Headlock, 0.75, 0.0, 0.0);
    turn(&mut fresh, 0, 10, 1.0);
    let next = pose(10.0, 10 * FRAME_NS);
    assert!((yaw(&mut out, &next) - yaw(&mut fresh, &next)).abs() < 1.0);
}

#[test]
fn the_webcam_default_is_headlock_at_a_half_with_a_lighter_accela_after() {
    assert_eq!(WEBCAM_SMOOTHING, Smoothing { engine: Engine::Headlock, knob: 0.5, moves: 0.25, after_engine: Engine::Accela, after_headlock: 0.35 });
    let mut default = Output::webcam_default();
    let mut spelled = Output::new(None, Engine::Headlock, 0.5, 0.25, 0.35);
    spelled.set_after_engine(Engine::Accela).unwrap();
    assert_eq!((default.engine(), default.after_engine()), (Engine::Headlock, Engine::Accela));
    for k in 0..30 {
        let p = pose(k as f64 * 1.5, k * FRAME_NS);
        assert_eq!(yaw(&mut default, &p), yaw(&mut spelled, &p));
    }
}

#[test]
fn every_smoothing_setting_at_once_is_each_set_in_turn() {
    let mut at_once = Output::new(None, Engine::Headlock, 0.75, 0.0, 0.5);
    let mut in_turn = Output::new(None, Engine::Headlock, 0.75, 0.0, 0.5);
    at_once.set_smoothing(Engine::Headlock, Engine::Accela, 0.4, 0.5, 0.3).unwrap();
    in_turn.set_engine(Engine::Headlock);
    in_turn.set_after_engine(Engine::Accela).unwrap();
    in_turn.set_knobs(0.4, 0.5, 0.3);
    for k in 0..30 {
        let p = pose(k as f64 * 1.5, k * FRAME_NS);
        assert_eq!(yaw(&mut at_once, &p), yaw(&mut in_turn, &p));
    }
    assert!(at_once.set_smoothing(Engine::Off, Engine::Headlock, 0.4, 0.5, 0.3).unwrap_err().contains("Headlock"));
}

#[test]
fn an_output_with_a_smoothing_runs_it_and_refuses_a_filter_after_headlock_it_cannot_run() {
    // (Accela: an output starts with One Euro after Headlock, so asking for it would show nothing.)
    let asked = Smoothing { engine: Engine::Headlock, knob: 0.4, moves: 0.5, after_engine: Engine::Accela, after_headlock: 0.3 };
    let mut with = Output::with(None, &asked).unwrap();
    let mut spelled = Output::new(None, Engine::Headlock, 0.4, 0.5, 0.3);
    spelled.set_after_engine(Engine::Accela).unwrap();
    assert_eq!(with.after_engine(), Engine::Accela);
    for k in 0..30 {
        let p = pose(k as f64 * 1.5, k * FRAME_NS);
        assert_eq!(yaw(&mut with, &p), yaw(&mut spelled, &p));
    }
    assert!(Output::with(None, &Smoothing { after_engine: Engine::Headlock, ..asked }).is_err());
}

#[test]
fn a_smoothing_refused_leaves_the_engine_as_it_was() {
    let mut output = Output::new(None, Engine::Headlock, 0.4, 0.5, 0.3);
    assert!(output.set_smoothing(Engine::Off, Engine::Headlock, 0.4, 0.5, 0.3).is_err());
    assert_eq!(output.engine(), Engine::Headlock);
}
