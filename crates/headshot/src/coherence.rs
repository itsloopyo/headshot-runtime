// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Whether the pose net is reading a head. On a real head its rotation moves the way a
//! rigid body does: each frame's rotation is close to the one extrapolated from the three
//! before, carrying the turn rate and its change forward. On a face-like thing that is not
//! a head it guesses afresh every frame.
//!
//! Measured on a Microsoft LifeCam Studio at 1280x720, 2026-11-06, over a 90 s recording of
//! a seated person and 2 minutes of their empty gaming chair, whose headrest logo the
//! localizer scored 0.989 and the landmark net scored above that person's usual range: the
//! median miss over 60 frames reached 4.0 degrees seated and 13.5 while shaking the head,
//! and never fell below 17.4 on the logo. These figures are from the earlier fully INT8 pose
//! net. The full-precision model gave the logo a stable rotation and passed it as a head; the
//! tch_a pose net, INT8 in its convolutions only, still never locked on the logo when its
//! clips were replayed on 2026-11-10, nor, on 2026-11-21, did the pose net v0.0.3 ran.
//! A median tolerates the pose net's occasional single-frame flips on a real head.
//!
//! A fast shake misses the extrapolation by far more: 15 to 31 degrees median while the
//! same person shook their head hard in a dim room (2026-11-06), which dropped them and
//! kept them dropped until they stopped. What tells that apart from the logo is the
//! picture: inside a shaking head's box it changed by 0.03 to 0.18 a frame
//! ([`crate::motion::image_change`]), inside the logo's box never more than 0.012. So once a
//! lock has been judged a head, a frame's miss is excused in proportion to how much the
//! picture moved past [`MOTION_FLOOR`]; a still thing gets no allowance at all. A lock not
//! yet judged over [`FIRST_JUDGEMENT`] frames gets none either, so nothing that merely
//! moves (a fan, a video, a swivelling chair) is taken as a head: a head acquired while
//! shaking waits until it slows.
//!
//! The tracker reads each frame's rotation through several windows a few pixels apart, and
//! how far their rotations spread is a second test that needs no history. Over 3,548 frames of
//! a held-out recording with marker-measured head poses, turns past 45 degrees included, a head's spread had a median of 1.13 degrees and
//! a 99th percentile of 4.03 with the pose net v0.0.3 ran; over 4,171 frames of the chair logo its
//! median was 11.6 to 11.9. The median over [`SPREAD_FRAMES`] frames, under [`HEAD_SPREAD_DEG`]
//! on 90% of that head's frames (its 90th percentile was 1.91) and never under 6.93 on the logo,
//! lets a new lock publish in a quarter of a second instead of [`FIRST_JUDGEMENT`] frames, while
//! its misses are still held to the new lock's limit every frame; a new lock whose windows
//! disagree is not judged a head at all, and is let go after [`SPREAD_FRAMES`] of them. Over [`SPREAD_DROP_FRAMES`] frames the median reached
//! 3.76 on that head and 1.12 on the owner's motion recording, and never fell below 8.11 on the
//! logo. A judged head is dropped on its spread when its median miss over the same
//! frames, motion excused, is also past a new lock's limit on a still picture or the held
//! lock's on a moving one (over 30 frames it reached 4.6 on the owner seated and 10.4 while
//! they shook their head hard, with the earlier fully INT8 pose net), or, while the picture moves, when the spread passes
//! [`MOVING_NOT_A_HEAD_SPREAD_DEG`] or stays past [`NOT_A_HEAD_SPREAD_DEG`] for
//! [`MAX_DISAGREEING_FRAMES`]: a crop that drifted onto something moving, a torso or a fan,
//! has its misses excused by the motion, but not for long and not that far apart.
//!
//! Those figures are over the centre window and its four straight shifts. With
//! `PoseReads::Four` the spread is over the centre and the two sideways shifts, and on the
//! same frames it was a little lower on heads and on the logo alike: on the held-out recording a
//! median of 0.98 and a 99th percentile of 3.79, the 8-frame median's 90th percentile 1.73 and
//! the 30-frame median's highest 2.93; the owner's motion recording's highest 1.08; on the logo a median of
//! 11.6, never under 6.19 over 8 frames or 7.69 over 30. The same limits serve both.

use crate::quat::{geodesic_deg, Quat};

/// Frames whose misses are pooled. At 30 Hz, two seconds.
pub const WINDOW: usize = 60;
/// Frames of misses needed before a new lock is judged.
pub const FIRST_JUDGEMENT: usize = 24;
/// The median miss, degrees, above which the lock is not on a head.
pub const MAX_MEDIAN_MISS_DEG: f32 = 8.5;
/// Once a head is acquired, allow its turns without admitting an unstable new crop.
const HOLD_MAX_MEDIAN_MISS_DEG: f32 = 15.0;
/// Picture change below which a frame's miss is not excused: over twice the most the
/// chair logo's box ever changed.
pub const MOTION_FLOOR: f32 = 0.03;
/// Degrees of miss excused per unit of picture change past the floor. The recorded shake's
/// worst two-second median was then 4.7 degrees.
pub const MISS_PER_MOTION_DEG: f32 = 250.0;
/// The frame gap the allowance is scaled from. [`MISS_PER_MOTION_DEG`] held the owner's
/// recorded hard shake at 15 distinct frames a second (2026-11-07). Read at 7.5, its misses
/// reached 96 degrees while the picture inside the box changed by at most 0.32 a frame, and
/// the median miss over [`WINDOW`] frames reached 17.8, past the held lock's limit. A longer
/// gap scales the allowance up with it, at most [`MAX_EXCUSE_SCALE`] times: that median then
/// peaked at 3.7, and the shake was held at 7.5 and at 5 frames a second.
pub const EXCUSE_INTERVAL_S: f32 = 1.0 / 15.0;
/// 5 frames a second, the slowest the scaling was measured at.
pub const MAX_EXCUSE_SCALE: f32 = 3.0;
/// Frames of window spread an early acceptance is judged on, and the drop of a lock never judged a head.
pub const SPREAD_FRAMES: usize = 8;
/// Frames of window spread a judged head's drop is judged on.
pub const SPREAD_DROP_FRAMES: usize = 30;
/// A median spread under this, with coherent misses, lets a new lock publish early.
pub const HEAD_SPREAD_DEG: f32 = 2.0;
/// A median spread above this is not a face.
pub const NOT_A_HEAD_SPREAD_DEG: f32 = 4.4;
/// A judged head's frame whose own spread is above this is not published as read: the tracker
/// repeats the last frame's pose, or gives none when the last frame gave none. The medians
/// above are slow to turn, so a head the pose net lost for a few frames, bowed over a desk or
/// turned far, was published wherever the net guessed. Over three recordings of one person on
/// 2026-11-29 with the head's rotation measured by a sensor worn on it (pose-c3,
/// `PoseReads::Four`), 6,072 frames were published and 142 of them were over 30 degrees out.
/// Repeating the last pose on the frames above this, about one in fifty, left 85 over 30
/// degrees out and took the frames within 15 degrees from 5,577 to 5,616. No frame of the
/// owner's seated and motion recordings, 3,159 published frames, was above it.
pub const HELD_FRAME_SPREAD_DEG: f32 = 4.4;
/// Frames in a row a pose is repeated for. Past it the frames are published as read again: a
/// head held still at an extreme pose keeps its windows apart for as long as it is held, and
/// must not stay frozen at the pose it had on the way there. Half a second at 30 Hz, and the
/// longest run in those recordings.
pub const MAX_HELD_FRAMES: usize = 15;
/// A median spread over [`SPREAD_DROP_FRAMES`] above this drops a judged head whose picture
/// moves, however well its excused misses fit.
pub const MOVING_NOT_A_HEAD_SPREAD_DEG: f32 = 5.0;
/// Moving frames a judged head's median spread may stay above [`NOT_A_HEAD_SPREAD_DEG`]
/// for, with its misses excused. At 30 Hz, three seconds.
pub const MAX_DISAGREEING_FRAMES: usize = 90;
/// Misses needed beside the spread for an early acceptance.
const EARLY_MISSES: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Too few frames yet to tell.
    Undecided,
    Head,
    NotAHead,
}

/// A rotation as axis times angle, radians.
fn rotation_vector(q: Quat) -> [f32; 3] {
    let (a, [x, y, z]) = (q.angle(), q.axis());
    [x * a, y * a, z * a]
}

fn from_rotation_vector([x, y, z]: [f32; 3]) -> Quat {
    let a = (x * x + y * y + z * z).sqrt();
    if a == 0.0 {
        Quat::new(1.0, 0.0, 0.0, 0.0)
    } else {
        Quat::from_axis_angle(a, x / a, y / a, z / a)
    }
}

#[derive(Default)]
pub struct Coherence {
    /// The last three frames' rotations and capture times, newest first.
    seen: Vec<(Quat, i64)>,
    misses: Vec<f32>,
    next: usize,
    /// The last [`SPREAD_DROP_FRAMES`] misses.
    recent_misses: Vec<f32>,
    spreads: Vec<f32>,
    /// Judged a head over [`FIRST_JUDGEMENT`] frames or more.
    head: bool,
    /// Moving frames since the median spread over [`SPREAD_DROP_FRAMES`] went past
    /// [`NOT_A_HEAD_SPREAD_DEG`].
    disagreeing: usize,
    /// Frames in a row, up to the last, whose spread was above [`HELD_FRAME_SPREAD_DEG`].
    apart_frames: usize,
    /// Whether any frame of the lock has been judged a head.
    accepted: bool,
}

fn push_capped(v: &mut Vec<f32>, x: f32, cap: usize) {
    if v.len() == cap {
        v.remove(0);
    }
    v.push(x);
}

/// The median of at most [`WINDOW`] values, the longest history kept here.
fn median(v: &[f32]) -> f32 {
    let mut sorted = [0.0f32; WINDOW];
    let s = &mut sorted[..v.len()];
    s.copy_from_slice(v);
    s.sort_unstable_by(f32::total_cmp);
    s[s.len() / 2]
}

impl Coherence {
    /// Whether the lock has been judged a head over [`FIRST_JUDGEMENT`] frames or more and
    /// its windows agree as a face's do.
    pub fn judged_with_agreeing_windows(&self) -> bool {
        self.head && self.spreads.len() >= SPREAD_FRAMES && median(&self.spreads[self.spreads.len() - SPREAD_FRAMES..]) <= NOT_A_HEAD_SPREAD_DEG
    }

    /// Whether the last frame's windows were too far apart for its pose to be published as
    /// read, and have not been for more than [`MAX_HELD_FRAMES`] in a row.
    pub fn holds_last_frame(&self) -> bool {
        (1..=MAX_HELD_FRAMES).contains(&self.apart_frames)
    }

    pub fn reset(&mut self) {
        *self = Coherence::default();
    }

    /// Forgets the windows' spreads, for frames read through another set of windows, and
    /// keeps the judgement on the rotations.
    pub fn forget_spreads(&mut self) {
        self.spreads.clear();
        self.disagreeing = 0;
        self.apart_frames = 0;
    }

    /// Adds the rotation of a frame captured at `capture_ns`, whose picture inside the head's
    /// box changed by `motion` since the last frame (NaN when unknown, counted as still)
    /// and whose windows' rotations spread by `spread` degrees (NaN when it was read
    /// through one), and judges the lock on what has been seen so far.
    pub fn push(&mut self, q: Quat, capture_ns: i64, motion: f32, spread: f32) -> Verdict {
        let verdict = self.judge(q, capture_ns, motion, spread);
        self.accepted |= verdict == Verdict::Head;
        verdict
    }

    fn judge(&mut self, q: Quat, capture_ns: i64, motion: f32, spread: f32) -> Verdict {
        // (Only frames captured in order give turn rates: a repeated capture time divides by a
        // gap of 0, and the NaN miss that follows would be made a perfect 0 by `max` below.)
        let timed = match self.seen[..] {
            [a @ (_, t1), b @ (_, t2), c @ (_, t3)] if capture_ns > t1 && t1 > t2 && t2 > t3 => Some((a, b, c)),
            _ => None,
        };
        if let Some(((q1, t1), (q2, t2), (q3, t3))) = timed {
            // Turn rate and its change carried forward to this frame's time, as a head's
            // speed changes smoothly; the tracker's pace leaves uneven gaps between frames.
            let (dt0, dt1, dt2) = ((capture_ns - t1) as f32 * 1e-9, (t1 - t2) as f32 * 1e-9, (t2 - t3) as f32 * 1e-9);
            let w1 = rotation_vector(q1 * q2.inverse()).map(|v| v / dt1);
            let w2 = rotation_vector(q2 * q3.inverse()).map(|v| v / dt2);
            let accel_over = 0.5 * (dt0 + dt1) / (0.5 * (dt1 + dt2));
            let w0: [f32; 3] = std::array::from_fn(|k| w1[k] + (w1[k] - w2[k]) * accel_over);
            let predicted = from_rotation_vector(w0.map(|v| v * dt0)) * q1;
            let raw = geodesic_deg(predicted.normalize(), q) as f32;
            let excused = if self.head && motion > MOTION_FLOOR { MISS_PER_MOTION_DEG * (motion - MOTION_FLOOR) * (dt0 / EXCUSE_INTERVAL_S).clamp(1.0, MAX_EXCUSE_SCALE) } else { 0.0 };
            let miss = (raw - excused).max(0.0);
            if self.misses.len() < WINDOW {
                self.misses.push(miss);
            } else {
                self.misses[self.next] = miss;
            }
            self.next = (self.next + 1) % WINDOW;
            push_capped(&mut self.recent_misses, miss, SPREAD_DROP_FRAMES);
        }
        self.seen.insert(0, (q, capture_ns));
        self.seen.truncate(3);
        if spread.is_finite() {
            push_capped(&mut self.spreads, spread, SPREAD_DROP_FRAMES);
        }
        self.apart_frames = if spread > HELD_FRAME_SPREAD_DEG { self.apart_frames + 1 } else { 0 };
        let disagree = |n: usize| self.spreads.len() >= n && median(&self.spreads[self.spreads.len() - n..]) > NOT_A_HEAD_SPREAD_DEG;
        // `spreads` holds at most SPREAD_DROP_FRAMES, so this is all of it once full.
        let long_spread = (self.spreads.len() == SPREAD_DROP_FRAMES).then(|| median(&self.spreads));
        // Only a moving picture excuses misses, so only there can a thing that is not a head
        // pass them; a still one is left to its misses.
        let moving = motion > MOTION_FLOOR;
        self.disagreeing = match long_spread {
            Some(s) if s > NOT_A_HEAD_SPREAD_DEG => self.disagreeing + moving as usize,
            _ => 0,
        };
        let miss_limit = if moving { HOLD_MAX_MEDIAN_MISS_DEG } else { MAX_MEDIAN_MISS_DEG };
        let incoherent = self.recent_misses.len() >= EARLY_MISSES && median(&self.recent_misses) > miss_limit;
        let moving_phantom = (moving && long_spread.is_some_and(|s| s > MOVING_NOT_A_HEAD_SPREAD_DEG)) || self.disagreeing >= MAX_DISAGREEING_FRAMES;
        if long_spread.is_some_and(|s| s > NOT_A_HEAD_SPREAD_DEG) && (!self.head || incoherent || moving_phantom) {
            self.head = false;
            return Verdict::NotAHead;
        }
        // A webcam's first frames can be near black while its exposure settles, and a lock taken
        // on one can sit on the background. Held for SPREAD_DROP_FRAMES like a judged head, it
        // kept a seated person waiting 95 frames for a pose; let go here, 16 (owner1.hcr, pose-c5). Of
        // 360 starts in six recordings, 11 gave a pose 5 or more frames sooner for it and 1 later.
        if !self.accepted && disagree(SPREAD_FRAMES) {
            return Verdict::NotAHead;
        }
        if self.misses.len() < FIRST_JUDGEMENT {
            let early = self.spreads.len() >= SPREAD_FRAMES && median(&self.spreads[self.spreads.len() - SPREAD_FRAMES..]) < HEAD_SPREAD_DEG;
            return if early && self.misses.len() >= EARLY_MISSES && median(&self.misses) <= MAX_MEDIAN_MISS_DEG { Verdict::Head } else { Verdict::Undecided };
        }
        if !self.head && disagree(SPREAD_FRAMES) {
            return Verdict::Undecided;
        }
        let limit = if self.head { HOLD_MAX_MEDIAN_MISS_DEG } else { MAX_MEDIAN_MISS_DEG };
        if median(&self.misses) > limit {
            self.head = false;
            Verdict::NotAHead
        } else {
            self.head = true;
            Verdict::Head
        }
    }
}
