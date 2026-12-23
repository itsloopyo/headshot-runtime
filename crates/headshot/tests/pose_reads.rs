// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! PoseReads: how many reads of the pose net a tracked frame takes.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use headshot::nets::{Error, Landmarks, LocalizerNets, PoseNets, PoseRead, LANDMARKS};
use headshot::pose::Pose;
use headshot::tracker::{Frame, Lane, PoseReads, Tracker, POSE_READS_PER_FRAME};

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the fake nets answer at once"),
    }
}

thread_local!(static BATCHES: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) });

/// Nets that see a face filling the middle of every frame, turned a little, and note the size
/// of every batch of pose reads.
struct Face;

impl Landmarks for Face {
    async fn landmark_visibility(&mut self, _: &[f32]) -> Result<[f32; LANDMARKS], Error> {
        Ok([1.0; LANDMARKS])
    }
}

impl PoseNets for Face {
    async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, Error> {
        BATCHES.with(|b| b.borrow_mut().push(inputs.len()));
        Ok(inputs.iter().map(|_| PoseRead { pos_size: [0.0, 0.0, 0.5], quat: [0.0, 0.0871557, 0.0, 0.9961947] }).collect())
    }
}

impl LocalizerNets for Face {
    async fn localizer(&mut self, _: &[f32]) -> Result<[f32; 5], Error> {
        Ok([8.0, -0.3, -0.4, 0.3, 0.4])
    }
}

/// Nets like [`Face`] whose rotation windows disagree: in a batch of reads the windows are read
/// 0, 12 and -12 degrees of yaw in turn, the same every frame, so their average holds still
/// and only the spread between them tells the crop is not a face.
struct Disagreeing;

impl Landmarks for Disagreeing {
    async fn landmark_visibility(&mut self, _: &[f32]) -> Result<[f32; LANDMARKS], Error> {
        Ok([1.0; LANDMARKS])
    }
}

impl PoseNets for Disagreeing {
    async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, Error> {
        BATCHES.with(|b| b.borrow_mut().push(inputs.len()));
        let yaw_deg = |k: usize| if k == 0 { 5.0f32 } else { [0.0f32, 12.0, -12.0][(k - 1) % 3] + 5.0 };
        Ok((0..inputs.len())
            .map(|k| {
                let half = yaw_deg(k).to_radians() / 2.0;
                PoseRead { pos_size: [0.0, 0.0, 0.5], quat: [0.0, half.sin(), 0.0, half.cos()] }
            })
            .collect())
    }
}

thread_local!(static NOW: Cell<i64> = const { Cell::new(0) });
fn now() -> i64 {
    NOW.with(Cell::get)
}

const FRAME_NS: i64 = 33_333_333;

thread_local!(static TURNED: Cell<(i64, i64)> = const { Cell::new((0, 0)) });
thread_local!(static APART_DEG: Cell<f32> = const { Cell::new(12.0) });

fn in_turned_frames() -> bool {
    let (from, to) = TURNED.with(Cell::get);
    (from..to).contains(&(now() / FRAME_NS - 1))
}

/// A read of a face in the middle of the crop for each input, input `k` turned `yaw_deg(k)`.
fn reads_at(inputs: usize, yaw_deg: impl Fn(usize) -> f32) -> Vec<PoseRead> {
    (0..inputs)
        .map(|k| {
            let half = yaw_deg(k).to_radians() / 2.0;
            PoseRead { pos_size: [0.0, 0.0, 0.5], quat: [0.0, half.sin(), 0.0, half.cos()] }
        })
        .collect()
}

/// Nets like [`Face`], but on the frames from `TURNED.0` up to `TURNED.1` the rotation windows
/// read a head turned 15 degrees further.
struct Turned;

impl Landmarks for Turned {
    async fn landmark_visibility(&mut self, _: &[f32]) -> Result<[f32; LANDMARKS], Error> {
        Ok([1.0; LANDMARKS])
    }
}

impl PoseNets for Turned {
    async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, Error> {
        let turned = in_turned_frames();
        Ok(reads_at(inputs.len(), |k| if turned && k > 0 { 20.0 } else { 5.0 }))
    }
}

/// Nets like [`Turned`] whose windows disagree on those frames: they read 20 degrees, then
/// `APART_DEG` to either side of it, in turn.
struct Guessing;

impl Landmarks for Guessing {
    async fn landmark_visibility(&mut self, _: &[f32]) -> Result<[f32; LANDMARKS], Error> {
        Ok([1.0; LANDMARKS])
    }
}

impl PoseNets for Guessing {
    async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, Error> {
        let turned = in_turned_frames();
        let apart = APART_DEG.with(Cell::get);
        Ok(reads_at(inputs.len(), |k| if turned && k > 0 { 20.0 + [0.0, -apart, apart][(k - 1) % 3] } else { 5.0 }))
    }
}

/// Nets like [`Face`] whose contract crop shimmers, 20 degrees of yaw to one side and then the
/// other on alternate frames, while the windows hold still.
struct Shimmering;

impl Landmarks for Shimmering {
    async fn landmark_visibility(&mut self, _: &[f32]) -> Result<[f32; LANDMARKS], Error> {
        Ok([1.0; LANDMARKS])
    }
}

impl PoseNets for Shimmering {
    async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, Error> {
        let side = if (now() / FRAME_NS) % 2 == 0 { 20.0 } else { -20.0 };
        Ok(reads_at(inputs.len(), |k| if k == 0 { 5.0 + side } else { 5.0 }))
    }
}

const W: usize = 640;
const H: usize = 480;

/// The batch sizes the tracker asked for over 60 frames.
fn track(reads: Option<PoseReads>) -> Vec<usize> {
    BATCHES.with(|b| b.borrow_mut().clear());
    let published = published(Face, reads);
    assert!(published > 0, "the fakes never gave a pose");
    BATCHES.with(|b| b.borrow().clone())
}

/// The poses published over 60 frames of a face filling the middle of the picture.
fn published<N: PoseNets + Landmarks>(nets: N, reads: Option<PoseReads>) -> usize {
    published_switching(nets, reads, None)
}

/// As [`published`], with the reads set to `then.1` before frame `then.0`.
fn published_switching<N: PoseNets + Landmarks>(nets: N, reads: Option<PoseReads>, then: Option<(i64, PoseReads)>) -> usize {
    poses(nets, reads, then).iter().flatten().count()
}

/// Each frame's pose before the steady filter, over 60 frames of a face filling the middle of
/// the picture, with the reads set to `then.1` before frame `then.0`.
fn poses<N: PoseNets + Landmarks>(nets: N, reads: Option<PoseReads>, then: Option<(i64, PoseReads)>) -> Vec<Option<Pose>> {
    let mut tracker = Tracker::new(nets, now, 70.0);
    if let Some(reads) = reads {
        tracker.set_pose_reads(reads);
    }
    let mut lane = Lane::new(Face, now);
    let mut poses = Vec::new();
    for i in 0..60 {
        if let Some((_, reads)) = then.filter(|&(at, _)| at == i) {
            tracker.set_pose_reads(reads);
        }
        let t = (i + 1) * FRAME_NS;
        NOW.with(|n| n.set(t));
        let luma: Vec<u8> = (0..W * H).map(|p| ((p * 7 + i as usize * 13) % 251) as u8).collect();
        assert!(tracker.admit(&Frame { luma: &luma, width: W, height: H, capture_ns: t }).unwrap());
        let job = tracker.take_lane_job();
        let pose = block_on(tracker.track()).unwrap();
        assert!(pose.is_none_or(|p| p.is_finite()), "{pose:?}");
        poses.push(pose.map(|_| tracker.diagnostics().unsteadied.unwrap()));
        if let Some(job) = job {
            tracker.lane_answer(block_on(lane.run(job)));
        }
    }
    poses
}

/// `pose` without the time it was captured at.
fn placed(pose: Pose) -> Pose {
    Pose { capture_ns: 0, ..pose }
}

#[test]
fn four_and_spread_read_the_narrow_crop_and_three_or_five_windows_and_all_reads_every_window_twice() {
    assert_eq!(PoseReads::All.per_frame(), POSE_READS_PER_FRAME);
    assert_eq!(PoseReads::All.per_frame(), 19);
    assert_eq!(PoseReads::Spread.per_frame(), 6);
    assert_eq!(PoseReads::Four.per_frame(), 4);
    for reads in [PoseReads::All, PoseReads::Spread, PoseReads::Four] {
        let batches = track(Some(reads));
        let tracked: Vec<_> = batches.iter().filter(|&&n| n > 1).collect();
        assert!(!tracked.is_empty(), "{reads:?} read no windows");
        assert!(tracked.iter().all(|&&n| n == reads.per_frame()), "{reads:?}: {batches:?}");
    }
}

#[test]
fn one_reads_the_contract_crop_alone() {
    assert_eq!(PoseReads::One.per_frame(), 1);
    assert_eq!(PoseReads::from_name("one"), Some(PoseReads::One));
    let batches = track(Some(PoseReads::One));
    assert!(batches.iter().all(|&n| n == 1), "{batches:?}");
}

#[test]
fn two_reads_the_contract_crop_and_the_centre_window() {
    assert_eq!(PoseReads::Two.per_frame(), 2);
    let batches = track(Some(PoseReads::Two));
    let tracked: Vec<_> = batches.iter().filter(|&&n| n > 1).collect();
    assert!(!tracked.is_empty() && tracked.iter().all(|&&n| n == 2), "{batches:?}");
}

#[test]
fn two_takes_the_mean_of_the_contract_crops_rotation_and_the_windows() {
    // The contract crop reads 5 degrees of yaw and every window 20 throughout.
    TURNED.with(|t| t.set((0, 60)));
    let last_yaw = |reads| poses(Turned, Some(reads), None).iter().rev().flatten().next().expect("a pose was published").yaw;
    let (one, two, four) = (last_yaw(PoseReads::One), last_yaw(PoseReads::Two), last_yaw(PoseReads::Four));
    assert!((four - one).abs() > 10.0, "one {one}, four {four}");
    assert!((two - (one + four) / 2.0).abs() < 0.5, "one {one}, two {two}, four {four}");
}

#[test]
fn two_judges_a_lock_on_the_contract_crop_as_one_does() {
    assert!(published(Shimmering, Some(PoseReads::Four)) > 0, "four, judged on the windows, never took the crop for a head");
    assert_eq!(published(Shimmering, Some(PoseReads::One)), 0);
    assert_eq!(published(Shimmering, Some(PoseReads::Two)), 0);
}

#[test]
fn a_tracker_takes_four_reads_unless_told_otherwise() {
    assert_eq!(PoseReads::default(), PoseReads::Four);
    let batches = track(None);
    let tracked: Vec<_> = batches.iter().filter(|&&n| n > 1).collect();
    assert!(!tracked.is_empty() && tracked.iter().all(|&&n| n == 4), "{batches:?}");
}

#[test]
fn a_crop_whose_windows_disagree_is_never_taken_for_a_head_with_any_reads() {
    for reads in [None, Some(PoseReads::All), Some(PoseReads::Spread), Some(PoseReads::Four)] {
        BATCHES.with(|b| b.borrow_mut().clear());
        assert_eq!(published(Disagreeing, reads), 0, "{reads:?}");
        let windows = BATCHES.with(|b| b.borrow().iter().filter(|&&n| n > 1).count());
        assert!(windows > 0, "{reads:?}: the crop was never locked and its windows never read");
    }
}

#[test]
fn a_judged_heads_frames_whose_windows_disagree_repeat_the_last_pose() {
    APART_DEG.with(|a| a.set(12.0));
    for reads in [None, Some(PoseReads::Spread)] {
        TURNED.with(|t| t.set((40, 45)));
        let agreed = poses(Turned, reads, None);
        let before = agreed[39].expect("the face was published before the turn");
        assert!((agreed[40].unwrap().yaw - before.yaw).abs() > 10.0, "{reads:?}: a turn the windows agree on is published as read");

        let guessed = poses(Guessing, reads, None);
        assert_eq!(guessed[39], agreed[39]);
        for (frame, pose) in (40..45).zip(&guessed[40..45]) {
            let pose = pose.unwrap_or_else(|| panic!("{reads:?}: frame {frame} gave no pose"));
            assert_eq!(placed(pose), placed(before), "{reads:?}: frame {frame}");
            assert_eq!(pose.capture_ns, (frame as i64 + 1) * FRAME_NS);
        }
        assert_eq!(guessed[45].unwrap().quat, agreed[45].unwrap().quat, "{reads:?}: the face is read again once its windows agree");
    }
}

#[test]
fn a_pose_is_repeated_for_fifteen_frames_at_most() {
    // Windows 4.7 degrees apart on average: past the line a frame is held at, and under the one
    // a lock whose picture moves is dropped at.
    APART_DEG.with(|a| a.set(7.0));
    TURNED.with(|t| t.set((35, 60)));
    let guessed = poses(Guessing, None, None);
    let before = guessed[34].expect("the face was published before the turn");
    for (frame, pose) in (35..50).zip(&guessed[35..50]) {
        assert_eq!(placed(pose.unwrap()), placed(before), "frame {frame}");
    }
    for (frame, pose) in (50..60).zip(&guessed[50..60]) {
        assert!((pose.unwrap().yaw - before.yaw).abs() > 10.0, "frame {frame} is published as read");
    }
}

#[test]
fn a_lock_whose_first_frame_as_a_head_has_disagreeing_windows_publishes_from_the_next() {
    APART_DEG.with(|a| a.set(12.0));
    TURNED.with(|t| t.set((0, 0)));
    let first = poses(Turned, None, None).iter().position(Option::is_some).expect("the face was published");
    TURNED.with(|t| t.set((first as i64, first as i64 + 1)));
    assert!(poses(Turned, None, None)[first].is_some(), "a first frame the windows agree on is published");
    let guessed = poses(Guessing, None, None);
    assert_eq!(guessed.iter().position(Option::is_some), Some(first + 1), "{guessed:?}");
}

#[test]
fn the_names_a_host_gives() {
    assert_eq!(PoseReads::from_name("all"), Some(PoseReads::All));
    assert_eq!(PoseReads::from_name("spread"), Some(PoseReads::Spread));
    assert_eq!(PoseReads::from_name("four"), Some(PoseReads::Four));
    assert_eq!(PoseReads::from_name("two"), Some(PoseReads::Two));
    assert_eq!(PoseReads::from_name("some"), None);
}

#[test]
fn spreads_read_before_a_change_to_one_or_two_reads_are_not_judged_after_it() {
    // Through Disagreeing's windows the crop is never a head; read through one, or through the
    // contract crop and the centre window, which agree, it is a still head, and the spreads from
    // before must not keep it from being taken for one.
    for then in [PoseReads::One, PoseReads::Two] {
        BATCHES.with(|b| b.borrow_mut().clear());
        let switched = published_switching(Disagreeing, Some(PoseReads::Four), Some((20, then)));
        assert!(switched > 0, "{then:?}: the crop read after the change was never taken for a head");
    }
}
