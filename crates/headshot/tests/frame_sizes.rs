// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Frames of any size a host can hand over (the browser takes whatever a video gives) are
//! read without a panic: a panic in the browser's WebAssembly leaves its tracker borrowed, and
//! every later frame refused.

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

/// One tracker through every size in turn, as a video that changes its resolution part way: each change resets the
/// tracker (an answer from before a reset is dropped: see restart.rs). The smallest give a localizer box too small to crop, so they
/// stop there; a pose is asserted only at a webcam's size, to show the fakes do reach the pose path.
#[test]
fn frames_of_any_size_are_read_without_a_panic() {
    let sizes = [(1, 1), (2, 1), (1, 2), (3, 7), (16, 9), (4000, 1), (1, 3000), (64, 48), (130, 130), (200, 150), (640, 480)];
    let mut tracker = Tracker::new(Face, now, 70.0);
    let mut lane = Lane::new(Face, now);
    let mut t = 0;
    for (w, h) in sizes.into_iter().chain(sizes.into_iter().rev()) {
        let mut posed = 0;
        for i in 0..40usize {
            t += 33_333_333;
            NOW.with(|n| n.set(t));
            let luma: Vec<u8> = (0..w * h).map(|p| ((p * 7 + i * 13) % 251) as u8).collect();
            if !tracker.admit(&Frame { luma: &luma, width: w, height: h, capture_ns: t }).unwrap() {
                continue;
            }
            // (The answer is applied after the frame's own reads, as the hosts apply it.)
            let job = tracker.take_lane_job();
            posed += usize::from(block_on(tracker.track()).unwrap().is_some());
            if let Some(job) = job {
                tracker.lane_answer(block_on(lane.run(job)));
            }
        }
        if (w, h) == (640, 480) {
            assert!(posed > 0, "no pose at {w}x{h}");
        }
    }
}
