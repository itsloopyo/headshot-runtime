// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Headshot's output smoothing: a still head held still, a moving one followed at once.
//!
//! Accela, the filter the phone ships, slows every move to hide the pose net's noise: on the
//! owner's recordings at its middle setting a slow 5 degree turn over 2 s arrived 467 ms late
//! and a slow 2 cm lean 1.35 s late. Here the picture says when the head moves, so the noise is
//! held back only while it does not:
//!
//! - The picture's change in the face box ([`crate::motion::image_change`]) is over 0.009 the
//!   frame a head moves faster than about 5 to 10 degrees a second, and under 0.0065 while it is
//!   still. The face's registered motion ([`crate::flow`]) shows slower moves, from about 3
//!   degrees a second, through the noise of a still face (about 1 degree a second).
//! - While still, the output stays put: it closes the part of its distance from the pose past
//!   a band at [`FOLLOW`] a frame and the rest over seconds ([`HeadlockParams::settle_s`]), so the
//!   net's wander does not move the view while a lean that ends off the old place is still
//!   reached.
//! - While still and the face registers, the output's still steps over the last [`WALK_S`] go no
//!   further than the face's registered motion while still over that time, either way, and
//!   [`WALK_SLACK`] more; the rest of its distance past the band it closes over
//!   [`UNSEEN_SETTLE_S`]. A move just made is no reach: the net's reading slides 1 to 4 degrees
//!   back after a turn stops while the face is registered where it stopped (the swivel takes of
//!   3 December), and with the turn counted the view went back with it, 0.84 degrees at the
//!   median of those stops against 0.60 without. A reach
//!   that held to the motion's own side kept the view 0.72 degrees off the reading a second after
//!   a stop on the held-back takes, against 0.52 for this one and 0.44 for none. The net reads more than the head into a
//!   still face: on swivel-20261201-1934.hcr lowered eyes that opened moved its pitch 2 degrees
//!   in two thirds of a second and held it there a second more, while the face's registered
//!   place moved 0.04 px up or down where a nod of that size moves it 8, and the view went 1.7
//!   degrees after it and back.
//! - While moving, an axis the head moves is the pose: at once when the picture shows the move,
//!   and closing [`SLOW_SHARE`] of the distance a frame and more as it speeds up when only the
//!   registration does, so a slow drift does not carry the net's noise with it.
//! - While moving, an axis the head is not moving is held, by as much as move smoothing asks
//!   ([`HeadlockParams::held_share`]). The net reads every axis worse on a moving face: on
//!   owner1.hcr a turn left the tracker's roll wobbling 0.18 degrees and a nod its yaw 0.31
//!   (still, 0.012 and 0.016). Each axis's speed is read from the pose's own change, averaged
//!   over [`VELOCITY_SHARE`], and from the face's registered motion along it; pitch's, while the
//!   face turns, from its motion alone, since the net reads a nod into a turn. An axis slower
//!   than the start of its [`AXIS_SPEEDS`] is held, unless it is as fast for its scale as the
//!   fastest axis or nearly ([`LEAD_SHARES`]), so a slow move of one axis alone is not held
//!   back. A held axis is carried at its averaged speed (pitch, while the face registers, at the
//!   speed it moves up or down), never past the pose, and closes [`HeadlockParams::held_share`] of
//!   what is left a frame, pitch less the faster the face moves sideways; past the end of its speeds it is the
//!   pose. Depth's registered speed is the change of the face's scale times the head's distance
//!   from the camera ([`Signals::distance_cm`]), not the centred depth Headlock is given, which is
//!   near nothing at the centre. Depth moves with a turn or a nod (on owner1.hcr the net's
//!   readings of it swung 16 cm over a nod), so its speed counts only past that of the faster of
//!   yaw and pitch, a degree a second taken as a centimetre a second; roll's only past
//!   [`ROLL_PER_YAW`] of yaw's.
//!
//! - Two readings are put right before any of that, while the face registers. While roll leads, roll
//!   is what the face has turned in the picture, drawn back to the net's reading at [`ROLL_SHARE`] a
//!   frame and never over [`ROLL_REACH`] from it: the net's roll shakes more than the picture's does
//!   in a slow tilt. And while the head tilts without nodding, pitch closes on its reading slowly
//!   ([`TILT_HELD_SHARE`]): the net reads nods into a tilting head that it did not make. On the
//!   owner's take of 12 December, against MediaPipe's pose of the same frames, the net's pitch was
//!   2.2 degrees off over small tilts whose true pitch moved 1.35, and did not follow it at all (a
//!   correlation of -0.02). A nod made inside a tilt is shown late for it: one of 30 degrees a second
//!   in a tilt of 60 is 4.7 degrees behind at the furthest, one of 45 in a tilt of 90 6.9.
//!
//! The face's registered motion tells moving from still and how fast each axis may be moving:
//! a sideways shift counts towards both yaw and x, since it is a turn or a lean and only the
//! pose net tells which. A held step follows it for roll, whose step is the face's own turn in
//! the picture (on owner1.hcr, a degree of that turn read as 0.93 degrees of roll), and for
//! pitch, whose step is the face's move up or down.
//!
//! On the owner's recordings, after [`crate::steady`] and at the firmest setting: a still head
//! moves 0.006 degrees a frame (still1.hcr; Accela 0.009 at 0.5 and 0.007 at 1), and a move is
//! 0 to 10 ms behind the pose (Accela 23 to 107 ms at 0.5 and 40 to 113 ms at 1).
//! On owner1.hcr (tests/wobble_bench.rs) at 25% and move smoothing 25%, a turn's roll wobbles
//! 0.15 degrees against the tracker's 0.18 and a nod's 0.19 against 0.24, and each moved axis
//! is within 2 ms of where it is with no move smoothing behind a zero-lag pose.

use crate::flow::Flow;
use crate::jump_gate::JUMP_DEG;
use crate::pose::Pose;
use crate::quat::{self, Quat};

/// The picture change under which the head is still, and over which it moves.
const IMAGE_STILL: f32 = 0.0065;
const IMAGE_MOVING: f32 = 0.009;
/// The face's registered speed, degrees a second, under which it is still and over which it
/// moves. A still face reads about 1, under 2 nine frames in ten.
const FLOW_STILL: f64 = 2.0;
const FLOW_MOVING: f64 = 4.0;
/// Frames the registered speed is averaged over.
const FLOW_FRAMES: usize = 5;
/// The face's speed in degrees a second from its registered motion: degrees of yaw for a
/// shift of the whole crop (the least squares fit of the smoothed pose's change on the shift,
/// owner1.hcr), and degrees for a step of log scale, kept low since the registered scale is
/// four times noisier than the shift.
const SPEED_PER_SHIFT: f64 = 69.0;
const SPEED_PER_LOG_SCALE: f64 = 10.0;
/// The share of the distance past the band closed a frame at 30 frames a second while still.
const FOLLOW: f64 = 0.15;
/// The share of the distance to the pose closed a frame at 30 frames a second on a move only
/// the registration shows, at [`SLOW_SPEEDS`]`.0` degrees a second, rising to all of it at `.1`.
const SLOW_SHARE: f64 = 0.3;
const SLOW_SPEEDS: (f64, f64) = (3.0, 15.0);
/// Seconds over which the face's registered motion, and what a still output has gone, are each
/// summed, an older frame's part fading over them.
const WALK_S: f64 = 2.0;
/// How far past the band a still output goes at [`FOLLOW`] beyond what the face's registered
/// motion shows, degrees; half of it in centimetres for x and y. A still face's registered
/// motion sums over [`WALK_S`] to 0.18 degrees of yaw, 0.09 of pitch and 0.08 of roll at the
/// median by itself (the owner's webcam takes of 1 December).
const WALK_SLACK: f64 = 0.1;
/// Seconds over which a still output closes the distance past the band that the face's
/// registered motion does not show. On the owner's webcam takes of 1 December the view's travel
/// on a still head fell by 26% in yaw, 39% in pitch and 27% in roll with it at 4, by 24%, 37%
/// and 25% at 3 and by 28%, 42% and 29% at 6.
const UNSEEN_SETTLE_S: f64 = 4.0;
/// A gap after which the output starts again from the pose.
const GAP_S: f64 = 0.25;
/// The share of the pose's speed, per axis, taken into its average a frame at 30 frames a
/// second. Faster lets a held axis's noise through as speed; slower carries a held axis past
/// the end of its moves (on owner1.hcr 0.3 kept 20% more of the moving head's wobble, and 0.1
/// put the moved axes 10 to 30 ms further behind).
const VELOCITY_SHARE: f64 = 0.2;
/// Per axis, the speed under which it is held while the head moves and over which it is the
/// pose: yaw, pitch and roll in degrees a second, x, y and z in centimetres a second. Roll and
/// depth, whose readings wobble most on a moving face, start higher.
const AXIS_SPEEDS: [(f64, f64); 6] = [(2.0, 20.0), (2.0, 20.0), (10.0, 60.0), (5.0, 30.0), (5.0, 30.0), (10.0, 60.0)];
/// The pose's change per shift of the face across the crop, for an axis's registered speed:
/// degrees of yaw and pitch, centimetres of x and y (least squares fits of the smoothed pose's
/// change on the shift over owner1.hcr's turns, nods and leans).
const YAW_PER_SHIFT: f64 = 120.0;
const PITCH_PER_SHIFT: f64 = 70.0;
const CM_PER_SHIFT: f64 = 18.0;
/// The share of yaw's speed past which roll's speed counts. A camera above or below the face
/// reads about 0.2 degrees of roll into each degree of a turn (owner1.hcr, its slow turns);
/// counting roll only past half of yaw's put a shaken head's roll 41 ms behind (shake1.hcr).
const ROLL_PER_YAW: f64 = 0.15;
/// The share of the distance to the pose a held axis closes a frame at 30 frames a second, at
/// the most move smoothing.
const HELD_SHARE_MIN: f64 = 0.15;
/// An axis whose speed, as a share of the end of its [`AXIS_SPEEDS`], is this share of the
/// fastest axis's or more is moving however slow: from the first not at all, from the second
/// fully. The fastest axis counts as at least [`LEAD_FLOOR`] of the end of its speeds, so a
/// still head's noise does not make its noisiest axis the lead. Without them a slow yaw drift
/// on its own was held, 379 ms behind at the half way rather than 252 (moves at 100%).
const LEAD_SHARES: (f64, f64) = (0.3, 0.6);
const LEAD_FLOOR: f64 = 0.25;
/// The share of its distance from the net's roll that the roll carried by the face's turn in the
/// picture closes a frame at 30 frames a second, and how far from it, degrees, it may be. The
/// second bounds what a camera that itself turns, a frame that gave no pose, or a registration gone
/// wrong can do. With no registration the distance closes at [`ROLL_LOST_SHARE`] of itself a frame.
const ROLL_SHARE: f64 = 0.15;
const ROLL_REACH: f64 = 1.5;
const ROLL_LOST_SHARE: f64 = 0.5;
/// The speed of the faster of yaw and pitch, as a share of roll's (taken as at least the start of
/// [`TILT_SPEEDS`]), from which roll goes back to the net's and at which it is the net's: a turn or
/// a nod seen by a camera that is not square to the head turns the face in the picture too.
const OTHER_PER_ROLL: (f64, f64) = (0.5, 1.0);
/// Roll's speed, degrees a second, from which the head counts as tilting and at which it does fully.
const TILT_SPEEDS: (f64, f64) = (8.0, 25.0);
/// Pitch's speed as a share of roll's from which a tilting head counts as nodding too and at which
/// it does fully: by the net's reading alone, and by the lesser of that and of what the face's move
/// up or down shows, when the two go the same way.
const NOD_PER_ROLL: (f64, f64) = (0.5, 1.0);
const SEEN_NOD_PER_ROLL: (f64, f64) = (0.25, 0.5);
/// The share of the distance to its reading that pitch closes a frame at 30 frames a second while
/// the head tilts, at [`TILT_FULL_MOVES`] of move smoothing and more; at none it is as read.
const TILT_HELD_SHARE: f64 = 0.1;
const TILT_FULL_MOVES: f64 = 0.25;
/// Seconds over which that hold comes on as a tilt starts or goes as a nod does, and over which it
/// goes as a tilt ends. Let go faster at the end, the view slides the rest of the way to the reading
/// once the head has stopped.
const TILT_ON_S: f64 = 0.05;
const TILT_OFF_S: f64 = 0.5;

/// What the tracker saw of the face's motion on the frame a pose came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Signals {
    /// [`crate::motion::image_change`] in the face box, NaN when unknown.
    pub motion: f32,
    /// None when the face did not register (a fast move blurs it, the crop is too small or dim
    /// to read) or there was no frame before.
    pub flow: Option<Flow>,
    /// The head's distance from the camera on that frame, centimetres, which a registered
    /// change of the face's scale is a change of. The pose [`Headlock::filter`] is given is centred,
    /// so its own depth is the distance from the centre, near nothing at the centre itself.
    pub distance_cm: Option<f64>,
}

/// The pose speeds, degrees a second (centimetres a second taken as degrees), that stand for
/// [`IMAGE_STILL`] and [`IMAGE_MOVING`] for a tracker that gives no picture (ARKit's): a head
/// moving faster than about 5 to 10 degrees a second changes the picture past the second.
const POSE_STILL: f64 = 5.0;
const POSE_MOVING: f64 = 10.0;

impl Signals {
    /// For a tracker that gives only poses: the picture's change as a head moving at
    /// `speed` degrees a second (its fastest axis, centimetres a second taken as degrees)
    /// would give it, and no registered motion.
    pub fn from_pose_speed(speed: f64) -> Signals {
        let t = (speed - POSE_STILL) / (POSE_MOVING - POSE_STILL);
        Signals { motion: (IMAGE_STILL as f64 + (IMAGE_MOVING - IMAGE_STILL) as f64 * t).max(0.0) as f32, flow: None, distance_cm: None }
    }
}

/// How firmly a still head is held, and how firmly an axis the head is not moving is held while
/// it moves another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadlockParams {
    /// The distance from the pose a still output ignores, degrees for rotation; half of it in
    /// centimetres for x and y, and all of it for z, whose noise is larger.
    pub band: f64,
    /// Seconds over which a still output settles onto the pose inside the band.
    pub settle_s: f64,
    /// The share of the distance to the pose closed a frame at 30 frames a second by an axis
    /// the head is not moving while it moves another.
    pub held_share: f64,
}

impl HeadlockParams {
    /// `knob`, 0 lightest to 1 firmest, sets how a still head is held: the band from 0.15 to
    /// 0.6 degrees and the settling from 1 to 8 seconds. `moves`, 0 to 1, sets how firmly an
    /// axis the head is not moving is held while it moves another: from not at all to closing
    /// [`HELD_SHARE_MIN`] of its distance a frame, on a log scale.
    pub fn new(knob: f64, moves: f64) -> HeadlockParams {
        let t = knob.clamp(0.0, 1.0);
        HeadlockParams { band: 0.15 + 0.45 * t, settle_s: (1.0f64.ln() + (8.0f64.ln() - 1.0f64.ln()) * t).exp(), held_share: HELD_SHARE_MIN.powf(moves.clamp(0.0, 1.0)) }
    }
}

#[derive(Default)]
pub struct Headlock {
    out: Option<[f64; 6]>,
    last_ns: i64,
    speeds: [f64; FLOW_FRAMES],
    speed_count: usize,
    last_input: [f64; 6],
    last_quat: Option<Quat>,
    /// How far the roll carried by the picture is from the net's, degrees.
    roll_offset: f64,
    /// How much the head counts as tilting without nodding, 0 to 1, and the pitch held through it.
    tilting: f64,
    /// How fast the face's move up or down says pitch moves, averaged as `velocity` is.
    lift: f64,
    tilt_pitch: f64,
    /// Each axis's averaged speed, per second.
    velocity: [f64; 6],
    afresh: bool,
    still_follow: f64,
    /// Per axis, the face's registered motion while still summed over [`WALK_S`], in the axis's
    /// own unit.
    seen: [f64; 6],
    /// Per axis, the steps the output took for a still head (within the band and past it),
    /// summed over [`WALK_S`].
    walked: [f64; 6],
}

fn ramp(v: f64, lo: f64, hi: f64) -> f64 {
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// The share closed over `dt` seconds that closes `share_at_30` of the distance over a frame at
/// 30 frames a second, so a camera at another rate moves the view at the same speed.
fn per_frame(share_at_30: f64, dt: f64) -> f64 {
    1.0 - (1.0 - share_at_30).powf(dt * 30.0)
}

impl Headlock {
    pub fn reset(&mut self) {
        *self = Headlock::default();
    }

    /// Whether the last pose filtered started the output again from the pose: the first, one
    /// after a gap, or one near the pitch pole, which is passed through as read.
    pub fn started_afresh(&self) -> bool {
        self.afresh
    }

    /// The share of its distance past the band the output closes at most at the last pose
    /// filtered for the head being still: [`FOLLOW`] a frame at 30 frames a second on a still
    /// head (less of it where the face's registered motion does not reach that far), none on
    /// one the picture shows moving, and none at a pose the output started again from.
    pub(crate) fn still_follow(&self) -> f64 {
        self.still_follow
    }

    pub fn filter(&mut self, pose: &Pose, signals: &Signals, p: &HeadlockParams) -> Pose {
        let input = [pose.yaw, pose.pitch, pose.roll, pose.x, pose.y, pose.z];
        let dt = (pose.capture_ns - self.last_ns) as f64 * 1e-9;
        let jumped = self.last_quat.replace(pose.quat).is_some_and(|last| quat::geodesic_deg(pose.quat, last) > JUMP_DEG);
        let fresh = self.out.is_none() || !(dt > 0.0 && dt <= GAP_S) || quat::yxz_pole_fade(pose.quat) < 1.0;
        self.last_ns = pose.capture_ns;
        self.afresh = fresh;
        self.still_follow = 0.0;
        if fresh {
            self.out = Some(input);
            self.speed_count = 0;
            self.last_input = input;
            self.roll_offset = 0.0;
            self.tilting = 0.0;
            self.lift = 0.0;
            self.tilt_pitch = input[1];
            self.velocity = [0.0; 6];
            self.seen = [0.0; 6];
            self.walked = [0.0; 6];
            return *pose;
        }
        let averaged = per_frame(VELOCITY_SHARE, dt);
        for (i, v) in self.velocity.iter_mut().enumerate() {
            let change = if i == 0 || i == 2 { quat::wrap_deg(input[i] - self.last_input[i]) } else { input[i] - self.last_input[i] };
            *v += averaged * (change / dt - *v);
        }
        let net_rolled = quat::wrap_deg(input[2] - self.last_input[2]);
        self.last_input = input;
        // Move smoothing, 0 to 1, as HeadlockParams::new took it.
        let moves = p.held_share.ln() / HELD_SHARE_MIN.ln();
        let roll_speed = self.velocity[2].abs();
        let others = self.velocity[0].abs().max(self.velocity[1].abs());
        let reach = ROLL_REACH * (1.0 - ramp(others / roll_speed.max(TILT_SPEEDS.0), OTHER_PER_ROLL.0, OTHER_PER_ROLL.1));
        self.roll_offset = match signals.flow {
            Some(f) => ((1.0 - per_frame(ROLL_SHARE, dt)) * (self.roll_offset + f.turn.to_degrees() - net_rolled)).clamp(-reach, reach),
            None => self.roll_offset * (1.0 - per_frame(ROLL_LOST_SHARE, dt)),
        };
        self.lift += averaged * (signals.flow.map_or(0.0, |f| -f.dy * PITCH_PER_SHIFT / dt) - self.lift);
        let seen_nod = if self.lift * self.velocity[1] > 0.0 { self.lift.abs().min(self.velocity[1].abs()) } else { 0.0 };
        let tilt_speed = roll_speed.max(TILT_SPEEDS.0);
        let nodding = ramp(self.velocity[1].abs() / tilt_speed, NOD_PER_ROLL.0, NOD_PER_ROLL.1).max(ramp(seen_nod / tilt_speed, SEEN_NOD_PER_ROLL.0, SEEN_NOD_PER_ROLL.1));
        // A jump the tracker's gate let through is shown as read, not eased to. (The hold is as of
        // the frame before, so the jump's own roll does not bring it on.)
        if jumped {
            self.tilting = 0.0;
        }
        let tilt_held = TILT_HELD_SHARE.powf(self.tilting * (moves / TILT_FULL_MOVES).min(1.0));
        let tilting = if signals.flow.is_some() { ramp(roll_speed, TILT_SPEEDS.0, TILT_SPEEDS.1) * (1.0 - nodding) } else { 0.0 };
        let over = if tilting > self.tilting { TILT_ON_S } else { TILT_OFF_S + (TILT_ON_S - TILT_OFF_S) * nodding };
        self.tilting += (1.0 - (-dt / over).exp()) * (tilting - self.tilting);
        self.tilt_pitch += per_frame(tilt_held, dt) * (input[1] - self.tilt_pitch);
        let input = [input[0], self.tilt_pitch, quat::wrap_deg(input[2] + self.roll_offset), input[3], input[4], input[5]];
        // Without the picture's change nothing is known of how the head moved: the pose is
        // shown as read.
        let image_w = if signals.motion.is_nan() { 1.0 } else { ramp(signals.motion as f64, IMAGE_STILL as f64, IMAGE_MOVING as f64) };
        let (w, share) = match signals.flow {
            Some(f) => {
                let speed = ((f.dx * SPEED_PER_SHIFT).powi(2) + (f.dy * SPEED_PER_SHIFT).powi(2) + (f.log_scale * SPEED_PER_LOG_SCALE).powi(2) + f.turn.to_degrees().powi(2)).sqrt() / dt;
                self.speeds[self.speed_count % FLOW_FRAMES] = speed;
                self.speed_count += 1;
                let n = self.speed_count.min(FLOW_FRAMES);
                let mean_speed = self.speeds[..n].iter().sum::<f64>() / n as f64;
                (image_w.max(ramp(mean_speed, FLOW_STILL, FLOW_MOVING)), SLOW_SHARE + (1.0 - SLOW_SHARE) * ramp(mean_speed, SLOW_SPEEDS.0, SLOW_SPEEDS.1))
            }
            // A face that does not register (blurred by a fast move, a small or dim crop) leaves
            // the picture's change alone to tell moving from still; a fast move shows in it.
            None => {
                self.speed_count = 0;
                (image_w, SLOW_SHARE)
            }
        };
        let share = per_frame(if image_w >= 1.0 { 1.0 } else { share }, dt);
        let follow = per_frame(FOLLOW, dt);
        let settle = 1.0 - (-dt / p.settle_s).exp();
        self.still_follow = (1.0 - w) * follow;
        let held = per_frame(p.held_share, dt);
        let band = [p.band, p.band, p.band, 0.5 * p.band, 0.5 * p.band, p.band];
        let mut speed = self.velocity.map(f64::abs);
        if let Some(f) = signals.flow {
            let along = [f.dx.abs() * YAW_PER_SHIFT, f.dy.abs() * PITCH_PER_SHIFT, f.turn.to_degrees().abs(), f.dx.abs() * CM_PER_SHIFT, f.dy.abs() * CM_PER_SHIFT, f.log_scale.abs() * signals.distance_cm.expect("a registered motion comes with the head's distance")];
            for i in 0..6 {
                speed[i] = speed[i].max(along[i] / dt);
            }
        }
        // The net reads a nod into a turn of the head (a 30 to 60 degree turn moved its pitch 3
        // to 5 degrees on the owner's takes of 3 December), which the pose's own speed would take
        // for a nod: while the face turns, how fast it moves up or down says how fast pitch does.
        let turning = ramp(speed[0], AXIS_SPEEDS[0].0, AXIS_SPEEDS[0].1);
        if let Some(f) = signals.flow {
            let registered = f.dy.abs() * PITCH_PER_SHIFT / dt;
            speed[1] += turning * (registered - speed[1]);
        }
        let held_through_a_turn = per_frame(p.held_share * (1.0 - moves * turning), dt);
        speed[5] -= self.velocity[0].abs().max(self.velocity[1].abs());
        speed[2] -= ROLL_PER_YAW * self.velocity[0].abs();
        // How far each axis may be from where it rested, by what the face was seen to do. A face
        // that does not register shows nothing either way, and the output goes as it did.
        let fade = (-dt / WALK_S).exp();
        let reach: [f64; 6] = match signals.flow {
            Some(f) => {
                let moved = [f.dx * YAW_PER_SHIFT, f.dy * PITCH_PER_SHIFT, f.turn.to_degrees(), f.dx * CM_PER_SHIFT, f.dy * CM_PER_SHIFT, f.log_scale * signals.distance_cm.expect("a registered motion comes with the head's distance")];
                let slack = [WALK_SLACK, WALK_SLACK, WALK_SLACK, 0.5 * WALK_SLACK, 0.5 * WALK_SLACK, WALK_SLACK];
                std::array::from_fn(|i| {
                    self.seen[i] = self.seen[i] * fade + (1.0 - w) * moved[i];
                    self.seen[i].abs() + slack[i]
                })
            }
            None => {
                self.seen = [0.0; 6];
                self.walked = [0.0; 6];
                [f64::INFINITY; 6]
            }
        };
        let unseen = 1.0 - (-dt / UNSEEN_SETTLE_S).exp();
        let lead = (0..6).map(|i| speed[i] / AXIS_SPEEDS[i].1).fold(LEAD_FLOOR, f64::max);
        let out = self.out.as_mut().expect("checked above");
        for i in 0..6 {
            let o = out[i];
            // Yaw and roll can cross +-180 between frames; the distance is taken the short way.
            let e = if i == 0 || i == 2 { quat::wrap_deg(input[i] - o) } else { input[i] - o };
            let excess = (e.abs() - band[i]).max(0.0).copysign(e);
            // What is left of the reach after the way already gone, counted against it only on
            // the side the output went to.
            let room = if excess * self.walked[i] >= 0.0 { (reach[i] - self.walked[i].abs()).max(0.0) } else { reach[i] + self.walked[i].abs() };
            let shown = excess.abs().min(room).copysign(e);
            let still = shown * follow + (excess - shown) * unseen + (e - excess) * settle;
            self.walked[i] = self.walked[i] * fade + (1.0 - w) * still;
            let carried = match (i, signals.flow) {
                (2, Some(f)) => f.turn.to_degrees(),
                (1, Some(f)) => -f.dy * PITCH_PER_SHIFT,
                _ => self.velocity[i] * dt,
            }
            .clamp(e.min(0.0), e.max(0.0));
            let led = ramp(speed[i] / AXIS_SPEEDS[i].1 / lead, LEAD_SHARES.0, LEAD_SHARES.1);
            let moving = ramp(speed[i], AXIS_SPEEDS[i].0, AXIS_SPEEDS[i].1).max(led);
            // Held pitch closes on the pose less the faster the face moves sideways (a turn, or a
            // lean, which the registration cannot tell apart), and at the most move smoothing not
            // at all: what the net reads into a turn is not shown, and a nod still is, from the
            // face's registered motion.
            let held = match (i, signals.flow) {
                (1, Some(_)) => held_through_a_turn,
                _ => held,
            };
            let step = moving * e + (1.0 - moving) * (carried + held * (e - carried));
            out[i] = o + (1.0 - w) * still + w * share * step;
            if i == 0 || i == 2 {
                out[i] = quat::wrap_deg(out[i]);
            }
        }
        let [x, y, z, yaw, pitch, roll] = [out[3], out[4], out[5], out[0], out[1], out[2]];
        Pose { x, y, z, yaw, pitch, roll, quat: quat::from_euler_yxz(yaw, pitch, roll), capture_ns: pose.capture_ns }
    }
}
