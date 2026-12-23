// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Tracker::set_steadying: the published pose goes through crate::steady only while it is on,
//! and each engine says whether it wants it.

use std::cell::Cell;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use headshot::headlock::Signals;
use headshot::nets::{Error, Landmarks, LocalizerNets, PoseNets, PoseRead, LANDMARKS};
use headshot::output::Output;
use headshot::pose::Pose;
use headshot::quat::from_euler_yxz;
use headshot::smoothing::Engine;
use headshot::tracker::{Frame, Lane, Tracker};

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the fake nets answer at once"),
    }
}

/// Nets that see a face filling the middle of every frame, its pitch read a little differently
/// each time, as the pose net reads a still head. (Pitch: a mirrored window's yaw comes back
/// negated, and the tracker's windows would cancel a yaw noise out.)
#[derive(Default)]
struct NoisyFace {
    reads: Cell<u32>,
}

impl Landmarks for NoisyFace {
    async fn landmark_visibility(&mut self, _: &[f32]) -> Result<[f32; LANDMARKS], Error> {
        Ok([1.0; LANDMARKS])
    }
}

impl PoseNets for NoisyFace {
    async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, Error> {
        let n = self.reads.get();
        self.reads.set(n + 1);
        let half = (if n % 2 == 0 { 0.6f32 } else { -0.6 }).to_radians() / 2.0;
        Ok(inputs.iter().map(|_| PoseRead { pos_size: [0.0, 0.0, 1.0], quat: [half.sin(), 0.0, 0.0, half.cos()] }).collect())
    }
}

impl LocalizerNets for NoisyFace {
    async fn localizer(&mut self, _: &[f32]) -> Result<[f32; 5], Error> {
        Ok([8.0, -0.3, -0.4, 0.3, 0.4])
    }
}

thread_local!(static NOW: Cell<i64> = const { Cell::new(0) });
fn now() -> i64 {
    NOW.with(Cell::get)
}

const W: usize = 640;
const H: usize = 480;

/// The pitch published and the pitch before crate::steady, for each of 40 frames once tracking.
fn published_and_unsteadied(steadying: bool) -> Vec<(f64, f64)> {
    let mut tracker = Tracker::new(NoisyFace::default(), now, 70.0);
    // Off and on again, so the test sees the switch work both ways.
    tracker.set_steadying(!steadying);
    tracker.set_steadying(steadying);
    let mut lane = Lane::new(NoisyFace::default(), now);
    // A still picture, one pixel changed a frame so the tracker does not shed it as a repeat:
    // crate::steady takes the head to be still and averages the noise.
    let mut luma: Vec<u8> = (0..W * H).map(|p| ((p * 7) % 251) as u8).collect();
    let mut out = Vec::new();
    for i in 1..400i64 {
        luma[0] = luma[0].wrapping_add(1);
        let t = i * 33_333_333;
        NOW.with(|n| n.set(t));
        assert!(tracker.admit(&Frame { luma: &luma, width: W, height: H, capture_ns: t }).unwrap());
        let job = tracker.take_lane_job();
        let pose = block_on(tracker.track()).unwrap();
        if let Some(job) = job {
            tracker.lane_answer(block_on(lane.run(job)));
        }
        if let Some(pose) = pose {
            out.push((pose.pitch, tracker.diagnostics().unsteadied.expect("a published pose").pitch));
            if out.len() == 40 {
                return out;
            }
        }
    }
    panic!("the fakes tracked {} frames", out.len());
}

#[test]
fn with_steadying_off_the_pose_is_published_as_read() {
    let poses = published_and_unsteadied(false);
    assert!(poses.iter().all(|(published, read)| published == read));
    // The fakes' noise reaches the pose, so the test below means something.
    let spread = poses.iter().map(|p| p.1).fold(f64::MIN, f64::max) - poses.iter().map(|p| p.1).fold(f64::MAX, f64::min);
    assert!(spread > 0.3, "the read pitch spread {spread} degrees");
}

#[test]
fn with_steadying_on_a_still_head_s_noise_is_averaged_out() {
    let poses = published_and_unsteadied(true);
    let swing = |f: fn(&(f64, f64)) -> f64| {
        let late = &poses[20..];
        late.iter().map(f).fold(f64::MIN, f64::max) - late.iter().map(f).fold(f64::MAX, f64::min)
    };
    let (published, read) = (swing(|p| p.0), swing(|p| p.1));
    assert!(published < read / 3.0, "published pitch swung {published} degrees, the read {read}");
}

#[test]
fn steady_and_headlock_steady_the_pose_and_the_rest_take_it_as_read() {
    for (engine, steadies) in [(Engine::Off, false), (Engine::Accela, false), (Engine::OneEuro, false), (Engine::Steady, true), (Engine::Headlock, true)] {
        assert_eq!(engine.steadies(), steadies, "{engine:?}");
    }
}

#[test]
fn steady_is_named_steady() {
    assert_eq!(Engine::from_name("steady"), Ok(Engine::Steady));
    assert!(Engine::from_name("stedy").unwrap_err().contains("\"steady\""));
}

#[test]
fn the_output_passes_a_steadied_pose_through() {
    let mut output = Output::webcam_default();
    output.set_engine(Engine::Steady);
    let still = Signals { motion: 0.0, flow: None, distance_cm: Some(60.0) };
    for k in 0..10i64 {
        let yaw = if k % 2 == 0 { 1.0 } else { -1.0 };
        let p = Pose { yaw, z: 60.0, quat: from_euler_yxz(yaw, 0.0, 0.0), capture_ns: k * 33_333_333, ..Pose::ZERO };
        assert_eq!(output.smooth(&p, &still), p);
    }
}
