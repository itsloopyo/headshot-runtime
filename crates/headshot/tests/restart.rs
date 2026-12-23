// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Tracker::restart, for a host whose frames turn over at the same size: the head is let go,
//! and a lane answer for a job taken before it is dropped rather than placed in the new frame.

use std::cell::Cell;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use headshot::nets::{Error, Landmarks, LocalizerNets, PoseNets, PoseRead, LANDMARKS};
use headshot::tracker::{Frame, Lane, Tracker};

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the fake nets answer at once"),
    }
}

/// Nets that see a face filling the middle of every frame.
struct Face;

impl Landmarks for Face {
    async fn landmark_visibility(&mut self, _: &[f32]) -> Result<[f32; LANDMARKS], Error> {
        Ok([1.0; LANDMARKS])
    }
}

impl PoseNets for Face {
    async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, Error> {
        Ok(inputs.iter().map(|_| PoseRead { pos_size: [0.0, 0.0, 0.5], quat: [0.0, 0.0, 0.0, 1.0] }).collect())
    }
}

impl LocalizerNets for Face {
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

#[test]
fn a_restart_lets_the_head_go_and_drops_a_lane_answer_from_before_it() {
    let mut tracker = Tracker::new(Face, now, 70.0);
    let mut lane = Lane::new(Face, now);
    let mut t = 0;
    let mut frame = |tracker: &mut Tracker<Face>, i: usize| {
        t += 33_333_333;
        NOW.with(|n| n.set(t));
        let luma: Vec<u8> = (0..W * H).map(|p| ((p * 7 + i * 13) % 251) as u8).collect();
        assert!(tracker.admit(&Frame { luma: &luma, width: W, height: H, capture_ns: t }).unwrap());
        let job = tracker.take_lane_job();
        let pose = block_on(tracker.track()).unwrap();
        (job, pose)
    };

    let mut i = 0;
    while !tracker.tracking() {
        assert!(i < 60, "the fakes never tracked");
        if let (Some(job), _) = frame(&mut tracker, i) {
            tracker.lane_answer(block_on(lane.run(job)));
        }
        i += 1;
    }
    // The next job is held back, to be answered after the restart.
    let held = loop {
        assert!(i < 120, "no lane job while tracking");
        let (job, _) = frame(&mut tracker, i);
        i += 1;
        if let Some(job) = job {
            break job;
        }
    };
    assert!(tracker.status().roi.is_some());

    tracker.restart();
    assert!(!tracker.tracking());
    assert!(tracker.status().roi.is_none());
    assert!(tracker.diagnostics().localizer.is_none());

    tracker.lane_answer(block_on(lane.run(held)));
    assert!(tracker.diagnostics().localizer.is_none(), "an answer from before the restart was placed");

    // Tracking comes back from frames after it.
    let mut posed = false;
    for i in i..i + 60 {
        let (job, pose) = frame(&mut tracker, i);
        if let Some(job) = job {
            tracker.lane_answer(block_on(lane.run(job)));
        }
        posed |= pose.is_some();
    }
    assert!(posed, "no pose after the restart");
}
