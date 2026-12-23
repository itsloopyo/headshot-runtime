// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::coherence::{Coherence, Verdict, FIRST_JUDGEMENT, HELD_FRAME_SPREAD_DEG, MAX_HELD_FRAMES, WINDOW};
use headshot::quat::Quat;

fn yaw_pitch(yaw_deg: f32, pitch_deg: f32) -> Quat {
    Quat::from_axis_angle(yaw_deg.to_radians(), 0.0, 1.0, 0.0) * Quat::from_axis_angle(pitch_deg.to_radians(), 1.0, 0.0, 0.0)
}

/// A small deterministic generator, so the tests need no crate.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

const FRAME_NS: i64 = 33_333_333;

/// Capture time, rotation and, where the recording has it, the picture's change.
fn recording(text: &str) -> Vec<(i64, Quat, f32)> {
    text.lines().map(|line| {
        let fields: Vec<_> = line.split(',').collect();
        let motion = fields.get(5).map_or(0.0, |m| m.parse().unwrap());
        (fields[0].parse().unwrap(), Quat::new(fields[1].parse().unwrap(), fields[2].parse().unwrap(), fields[3].parse().unwrap(), fields[4].parse().unwrap()), motion)
    }).collect()
}

#[test]
fn recorded_head_shaking_keeps_tracking_at_30_and_15_hz() {
    let frames = recording(include_str!("data/head-shake-rotations.csv"));
    for stride in [1, 2] {
        let mut c = Coherence::default();
        let mut last = Verdict::Undecided;
        for &(t, q, _) in frames.iter().step_by(stride) {
            last = c.push(q, t, 0.0, f32::NAN);
            assert_ne!(last, Verdict::NotAHead, "stride {stride}, capture {t}");
        }
        assert_eq!(last, Verdict::Head);
    }
}

#[test]
fn the_recorded_chair_logo_is_still_rejected() {
    let frames = recording(include_str!("data/chair-rotations.csv"));
    for stride in [1, 2] {
        let mut c = Coherence::default();
        let mut last = Verdict::Undecided;
        for &(t, q, _) in frames.iter().step_by(stride) {
            last = c.push(q, t, 0.0, f32::NAN);
            assert_ne!(last, Verdict::Head, "stride {stride}, capture {t}");
        }
        assert_eq!(last, Verdict::NotAHead);
    }
}

/// A head swinging 40 degrees at 1.5 Hz and nodding 10 at 0.7 Hz, with a degree of net
/// noise, read at the capture times `times`. Panics on a NotAHead verdict.
fn swing(times: impl Iterator<Item = i64>) -> Verdict {
    let mut c = Coherence::default();
    let mut verdict = Verdict::Undecided;
    let mut r = Lcg(1);
    for (i, t_ns) in times.enumerate() {
        let t = t_ns as f32 / 1e9;
        let yaw = 40.0 * (std::f32::consts::TAU * 1.5 * t).sin() + r.next();
        let pitch = 10.0 * (std::f32::consts::TAU * 0.7 * t).sin() + r.next();
        verdict = c.push(yaw_pitch(yaw, pitch), t_ns, 0.0, f32::NAN);
        assert_ne!(verdict, Verdict::NotAHead, "frame {i}");
    }
    verdict
}

#[test]
fn undecided_until_enough_frames() {
    let mut c = Coherence::default();
    // Three frames to start extrapolating, then one miss per frame.
    for i in 0..FIRST_JUDGEMENT as i64 + 2 {
        assert_eq!(c.push(yaw_pitch(0.0, 0.0), i * FRAME_NS, 0.0, f32::NAN), Verdict::Undecided);
    }
    assert_eq!(c.push(yaw_pitch(0.0, 0.0), (FIRST_JUDGEMENT as i64 + 2) * FRAME_NS, 0.0, f32::NAN), Verdict::Head);
}

#[test]
fn a_head_turning_fast_is_a_head_at_30_hz() {
    assert_eq!(swing((0..3 * WINDOW as i64).map(|i| i * FRAME_NS)), Verdict::Head);
}

#[test]
fn a_head_turning_fast_is_a_head_at_15_hz() {
    assert_eq!(swing((0..3 * WINDOW as i64).map(|i| i * 2 * FRAME_NS)), Verdict::Head);
}

#[test]
fn a_head_turning_fast_is_a_head_with_uneven_gaps() {
    // A 30 fps camera read at a pace between 15 and 30 Hz: gaps of one and two frames.
    let times = (0..3 * WINDOW as i64).scan(0, |t, i| {
        *t += if i % 3 == 0 { 2 * FRAME_NS } else { FRAME_NS };
        Some(*t)
    });
    assert_eq!(swing(times), Verdict::Head);
}

#[test]
fn a_one_frame_flip_on_a_still_head_keeps_it() {
    let mut c = Coherence::default();
    for i in 0..2 * WINDOW as i64 {
        let q = if i == WINDOW as i64 { yaw_pitch(150.0, 0.0) } else { yaw_pitch(0.0, 0.0) };
        assert_ne!(c.push(q, i * FRAME_NS, 0.0, f32::NAN), Verdict::NotAHead, "frame {i}");
    }
}

#[test]
fn a_rotation_guessed_afresh_each_frame_is_not_a_head() {
    let mut c = Coherence::default();
    let mut r = Lcg(7);
    let mut verdict = Verdict::Undecided;
    for i in 0..FIRST_JUDGEMENT as i64 + 3 {
        verdict = c.push(yaw_pitch(10.0 * r.next(), 6.0 * r.next()), i * FRAME_NS, 0.0, f32::NAN);
    }
    assert_eq!(verdict, Verdict::NotAHead);
}

#[test]
fn reset_forgets_the_history() {
    let mut c = Coherence::default();
    let mut r = Lcg(3);
    for i in 0..FIRST_JUDGEMENT as i64 + 3 {
        c.push(yaw_pitch(10.0 * r.next(), 6.0 * r.next()), i * FRAME_NS, 0.0, f32::NAN);
    }
    c.reset();
    assert_eq!(c.push(yaw_pitch(0.0, 0.0), 0, 0.0, f32::NAN), Verdict::Undecided);
}

/// A hard shake: yaw swinging 35 degrees at 3 Hz, the reversals snapping faster than the
/// extrapolation can follow, with the net's noise; after `still` frames of a still head when
/// `still` is not 0. The picture changes by `motion` while it shakes.
fn hard_shake(still: i64, motion: f32) -> Vec<Verdict> {
    hard_shake_every(still, motion, FRAME_NS)
}

fn hard_shake_every(still: i64, motion: f32, frame_ns: i64) -> Vec<Verdict> {
    let mut c = Coherence::default();
    let mut r = Lcg(5);
    (0..still + 3 * WINDOW as i64)
        .map(|i| {
            let t = ((i - still) * frame_ns) as f32 / 1e9;
            // A still head reads within half a degree from frame to frame.
            let (yaw, noise, m) = if i < still {
                (0.0, 0.5, 0.004)
            } else {
                let s = (std::f32::consts::TAU * 3.0 * t).sin();
                (35.0 * s.signum() * s.abs().sqrt(), 3.0, motion)
            };
            c.push(yaw_pitch(yaw + noise * r.next(), noise * r.next()), i * frame_ns, m, f32::NAN)
        })
        .collect()
}

/// The owner shaking their head hard, read at every other distinct frame, 7.5 a second
/// (2026-11-07): sampled two or three times a swing, the extrapolation misses by up to 96
/// degrees.
#[test]
fn recorded_hard_shake_at_7_5_hz_keeps_tracking_while_the_picture_moves() {
    let mut c = Coherence::default();
    let mut last = Verdict::Undecided;
    for (t, q, motion) in recording(include_str!("data/head-shake-7fps-rotations.csv")) {
        last = c.push(q, t, motion, f32::NAN);
        assert_ne!(last, Verdict::NotAHead, "capture {t}");
    }
    assert_eq!(last, Verdict::Head);
}

#[test]
fn a_held_head_shaking_hard_at_a_low_frame_rate_is_dropped_if_the_picture_does_not_move() {
    let v = hard_shake_every(WINDOW as i64, 0.0, 4 * FRAME_NS);
    assert_eq!(v[WINDOW - 1], Verdict::Head);
    assert_eq!(*v.last().unwrap(), Verdict::NotAHead);
}

#[test]
fn a_new_lock_gets_no_allowance_for_a_moving_picture_at_a_low_frame_rate() {
    assert_eq!(*hard_shake_every(0, 0.12, 4 * FRAME_NS).last().unwrap(), Verdict::NotAHead);
}

#[test]
fn a_held_head_shaking_hard_is_dropped_if_the_picture_does_not_move() {
    let v = hard_shake(WINDOW as i64, 0.0);
    assert_eq!(v[WINDOW - 1], Verdict::Head);
    assert_eq!(*v.last().unwrap(), Verdict::NotAHead);
}

#[test]
fn a_held_head_shaking_hard_while_the_picture_moves_is_kept_throughout() {
    let v = hard_shake(WINDOW as i64, 0.12);
    assert_eq!(v[WINDOW - 1], Verdict::Head);
    assert!(v[WINDOW..].iter().all(|v| *v == Verdict::Head));
}

#[test]
fn a_new_lock_gets_no_allowance_for_a_moving_picture() {
    // Whatever moves (a fan, a video) is not taken as a head on the strength of moving.
    assert_eq!(*hard_shake(0, 0.12).last().unwrap(), Verdict::NotAHead);
}

use headshot::coherence::{MAX_DISAGREEING_FRAMES, SPREAD_DROP_FRAMES, SPREAD_FRAMES};

#[test]
fn a_still_head_whose_windows_agree_is_accepted_early() {
    let mut c = Coherence::default();
    let verdicts: Vec<Verdict> = (0..SPREAD_FRAMES as i64).map(|i| c.push(yaw_pitch(0.0, 0.0), i * FRAME_NS, 0.004, 1.0)).collect();
    assert_eq!(*verdicts.last().unwrap(), Verdict::Head);
    assert!(verdicts[..SPREAD_FRAMES - 1].iter().all(|v| *v == Verdict::Undecided));
}

#[test]
fn windows_that_disagree_are_not_a_head_however_steady_the_rotation() {
    let mut c = Coherence::default();
    let last = (0..SPREAD_DROP_FRAMES as i64).map(|i| c.push(yaw_pitch(0.0, 0.0), i * FRAME_NS, 0.004, 8.0)).last().unwrap();
    assert_eq!(last, Verdict::NotAHead);
}

#[test]
fn a_held_lock_whose_windows_start_to_disagree_is_dropped() {
    // The crop slides off the face onto a shirt, and the net guesses the shirt's rotation
    // afresh each frame.
    let mut c = Coherence::default();
    for i in 0..2 * WINDOW as i64 {
        assert_ne!(c.push(yaw_pitch(0.0, 0.0), i * FRAME_NS, 0.004, 1.0), Verdict::NotAHead, "frame {i}");
    }
    let mut r = Lcg(11);
    let start = 2 * WINDOW as i64;
    let verdicts: Vec<Verdict> = (start..start + SPREAD_DROP_FRAMES as i64).map(|i| c.push(yaw_pitch(10.0 * r.next(), 6.0 * r.next()), i * FRAME_NS, 0.02, 7.0)).collect();
    assert_eq!(*verdicts.last().unwrap(), Verdict::NotAHead);
}

#[test]
fn a_frame_is_held_while_its_windows_are_apart_but_not_for_longer_than_the_cap() {
    let mut c = Coherence::default();
    let mut push = |spread: f32| {
        c.push(yaw_pitch(0.0, 0.0), 0, 0.004, spread);
        c.holds_last_frame()
    };
    assert!(!push(HELD_FRAME_SPREAD_DEG));
    for frame in 1..=MAX_HELD_FRAMES {
        assert!(push(HELD_FRAME_SPREAD_DEG + 0.1), "frame {frame} of the run");
    }
    assert!(!push(9.0), "a run past the cap is published as read");
    assert!(!push(9.0));
    assert!(!push(1.0));
    assert!(push(9.0), "windows that agreed in between start a new run");
    assert!(!push(f32::NAN), "a frame read through one window has no spread");
}

#[test]
fn forgetting_the_spreads_ends_a_run_of_held_frames() {
    let mut c = Coherence::default();
    c.push(yaw_pitch(0.0, 0.0), 0, 0.004, 9.0);
    assert!(c.holds_last_frame());
    c.forget_spreads();
    assert!(!c.holds_last_frame());
}

#[test]
fn a_held_head_at_an_extreme_pose_is_kept_however_long_it_is_held() {
    // Turned far enough that the windows spread past the not-a-head line, held still 10 s.
    let mut c = Coherence::default();
    let mut r = Lcg(13);
    for i in 0..WINDOW as i64 + 300 {
        let (q, spread) = if i < WINDOW as i64 { (yaw_pitch(0.0, 0.0), 1.0) } else { (yaw_pitch(60.0 + 0.5 * r.next(), 0.5 * r.next()), 4.8) };
        assert_ne!(c.push(q, i * FRAME_NS, 0.004, spread), Verdict::NotAHead, "frame {i}");
    }
}

#[test]
fn an_early_lock_whose_rotation_stops_holding_together_is_not_published() {
    let mut c = Coherence::default();
    for i in 0..SPREAD_FRAMES as i64 {
        c.push(yaw_pitch(0.0, 0.0), i * FRAME_NS, 0.004, 1.0);
    }
    assert_eq!(c.push(yaw_pitch(0.0, 0.0), SPREAD_FRAMES as i64 * FRAME_NS, 0.004, 1.0), Verdict::Head);
    let mut r = Lcg(17);
    // Moving pictures excuse nothing before the first full judgement.
    let verdicts: Vec<Verdict> = (SPREAD_FRAMES as i64 + 1..FIRST_JUDGEMENT as i64 + 3).map(|i| c.push(yaw_pitch(30.0 * r.next(), 20.0 * r.next()), i * FRAME_NS, 0.2, 1.0)).collect();
    assert_eq!(*verdicts.last().unwrap(), Verdict::NotAHead);
    assert!(verdicts.iter().rev().take(4).all(|v| *v != Verdict::Head));
}

#[test]
fn a_new_lock_whose_windows_disagree_is_never_judged_a_head() {
    // A steady rotation, as the full-precision model gave the chair logo.
    let mut c = Coherence::default();
    for i in 0..SPREAD_DROP_FRAMES as i64 {
        assert_ne!(c.push(yaw_pitch(0.0, 0.0), i * FRAME_NS, 0.004, 5.0), Verdict::Head, "frame {i}");
    }
}

#[test]
fn a_lock_never_judged_a_head_is_let_go_as_soon_as_its_windows_disagree() {
    let mut c = Coherence::default();
    let verdicts: Vec<Verdict> = (0..SPREAD_FRAMES as i64).map(|i| c.push(yaw_pitch(0.0, 0.0), i * FRAME_NS, 0.004, 8.0)).collect();
    assert_eq!(*verdicts.last().unwrap(), Verdict::NotAHead);
    assert!(verdicts[..SPREAD_FRAMES - 1].iter().all(|v| *v == Verdict::Undecided));
}

#[test]
fn a_lock_accepted_early_is_not_let_go_on_a_short_run_of_disagreeing_windows() {
    let mut c = Coherence::default();
    for i in 0..2 * SPREAD_FRAMES as i64 {
        let spread = if i < SPREAD_FRAMES as i64 { 1.0 } else { 8.0 };
        assert_ne!(c.push(yaw_pitch(0.0, 0.0), i * FRAME_NS, 0.004, spread), Verdict::NotAHead, "frame {i}");
    }
}

#[test]
fn a_held_head_at_an_extreme_pose_survives_a_burst_of_disagreeing_windows() {
    // The owner turned 60 degrees and rolled 45: the windows spread 4 to 6 for a few frames.
    let mut c = Coherence::default();
    for i in 0..2 * WINDOW as i64 {
        let spread = if (WINDOW as i64..WINDOW as i64 + 12).contains(&i) { 5.5 } else { 1.0 };
        assert_ne!(c.push(yaw_pitch(0.0, 0.0), i * FRAME_NS, 0.004, spread), Verdict::NotAHead, "frame {i}");
    }
}

#[test]
fn incoherent_misses_hold_back_an_early_acceptance() {
    let mut c = Coherence::default();
    let mut r = Lcg(9);
    let last = (0..SPREAD_FRAMES as i64).map(|i| c.push(yaw_pitch(15.0 * r.next(), 10.0 * r.next()), i * FRAME_NS, 0.004, 1.0)).last().unwrap();
    assert_eq!(last, Verdict::Undecided);
}

/// A judged head, then `frames` of a 35 degree 3 Hz shake with the picture moving by 0.12 a
/// frame, whose windows spread by `spread(frame)`.
fn shake_after_lock(frames: i64, spread: impl Fn(i64) -> f32) -> Vec<Verdict> {
    shake_after_lock_every(frames, FRAME_NS, spread)
}

fn shake_after_lock_every(frames: i64, frame_ns: i64, spread: impl Fn(i64) -> f32) -> Vec<Verdict> {
    let mut c = Coherence::default();
    let mut r = Lcg(19);
    (0..WINDOW as i64 + frames)
        .map(|i| {
            let t = (i * frame_ns) as f32 / 1e9;
            let (yaw, noise, motion, s) = if i < WINDOW as i64 { (0.0, 0.5, 0.004, 1.0) } else { (35.0 * (std::f32::consts::TAU * 3.0 * t).sin(), 3.0, 0.12, spread(i - WINDOW as i64)) };
            c.push(yaw_pitch(yaw + noise * r.next(), noise * r.next()), i * frame_ns, motion, s)
        })
        .collect()
}

#[test]
fn a_held_lock_on_something_moving_whose_windows_disagree_is_dropped_at_a_low_frame_rate() {
    // The larger allowance for misses between slow frames does not reach the spread tests.
    let wide = shake_after_lock_every(SPREAD_DROP_FRAMES as i64, 4 * FRAME_NS, |_| 7.0);
    assert_eq!(*wide.last().unwrap(), Verdict::NotAHead);
    let lasting = shake_after_lock_every((SPREAD_DROP_FRAMES + MAX_DISAGREEING_FRAMES) as i64, 4 * FRAME_NS, |_| 4.8);
    assert_eq!(*lasting.last().unwrap(), Verdict::NotAHead);
}

#[test]
fn a_held_head_shaking_hard_is_kept_through_bursts_of_disagreeing_windows() {
    // Motion blur spreads the windows for a second or two at a time.
    let v = shake_after_lock(600, |i| if (i / 60) % 2 == 0 { 4.8 } else { 1.5 });
    assert!(v.iter().all(|v| *v != Verdict::NotAHead));
}

#[test]
fn a_held_lock_on_something_moving_whose_windows_disagree_widely_is_dropped() {
    // The crop drifted from the head onto a swivelling chair or a torso.
    let v = shake_after_lock(SPREAD_DROP_FRAMES as i64, |_| 7.0);
    assert_eq!(*v.last().unwrap(), Verdict::NotAHead);
}

#[test]
fn a_held_lock_on_something_moving_whose_windows_keep_disagreeing_is_dropped() {
    let v = shake_after_lock((SPREAD_DROP_FRAMES + MAX_DISAGREEING_FRAMES) as i64, |_| 4.8);
    // The 30-frame median passes the line on the 15th frame, which is the first of the
    // MAX_DISAGREEING_FRAMES moving frames the lock is kept for.
    let first = v.iter().position(|v| *v == Verdict::NotAHead).expect("dropped");
    assert_eq!(first, WINDOW + SPREAD_DROP_FRAMES / 2 - 1 + MAX_DISAGREEING_FRAMES - 1);
}

#[test]
fn a_held_head_moving_at_an_extreme_pose_is_kept() {
    // The windows' 30-frame median reached 3.76 on a held-out recording's turning head.
    let v = shake_after_lock(600, |_| 3.7);
    assert!(v.iter().all(|v| *v != Verdict::NotAHead));
}

#[test]
fn spreads_forgotten_leave_the_head_judged_without_agreeing_windows() {
    let mut c = Coherence::default();
    for i in 0..2 * WINDOW as i64 {
        c.push(yaw_pitch(0.0, 0.0), i * FRAME_NS, 0.0, 1.0);
    }
    assert!(c.judged_with_agreeing_windows());
    c.forget_spreads();
    assert!(!c.judged_with_agreeing_windows(), "windows read through another set of reads still count");
    // Read through one window from here, as with PoseReads::One: no spread, and still a head.
    assert_eq!(c.push(yaw_pitch(0.0, 0.0), 2 * WINDOW as i64 * FRAME_NS, 0.0, f32::NAN), Verdict::Head);
    assert!(!c.judged_with_agreeing_windows());
}
