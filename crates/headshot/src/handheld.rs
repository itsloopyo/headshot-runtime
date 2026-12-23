// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The centre for ARKit's face tracking on a tablet or phone held in the hands, where
//! [`crate::guided`] is for one on a stand: the head is read in the frame of the screen, so
//! that the device moving with the hands does not move the centre, and nothing asks the
//! player to hold still.
//!
//! The head comes in as ARKit's face anchor seen through the camera's view matrix for the
//! window's orientation: x to the right of whoever faces the screen, y up, z from them toward
//! the screen, in metres. With no centre, one is taken once the head has held still for
//! [`STILL_S`]. After that a recenter makes the next frame with a face the centre, unless a
//! frame without one comes more than [`RECENTER_S`] after it was asked for, and the screen turned to another orientation asks for one,
//! since the head is then seen through another view. If that one is dropped, the centre goes too, and a new one is
//! taken once the head holds still.
//!
//! The pose is measured from the head as it was at the centre and not from the camera, so
//! that a head looking down at a tablet held low turns and leans as itself. The camera is
//! taken as level, and the head's roll at the centre is turned back out of the leans, unless
//! the camera's up is given ([`Handheld::set_camera_up`]): then the head's turn since the centre
//! and its leans are read in the head's frame at the centre swung level (the levelling of
//! [`crate::calibration::Centre::levelled`]), so a turn about the vertical reads as yaw alone.
//! ARKit's turn and the leans are levelled by the up given last, as the head is read in the
//! view's frame now.
//!
//! Headphones that track the head give its turn in place of ARKit's while their readings are
//! fresh. Their gyros answer sooner than a camera, and do not lose a head turned far away.
//! Position is ARKit's still, so a pose waits for the face all the same. They are lined up
//! with ARKit's turn once, when the centre is taken or when they come after it
//! ([`crate::headphones::Alignment::seed`]), and their turn is read about the world from then
//! on, so it is levelled by the up given when they were lined up: the device tipped after that
//! does not lean their turn. Headphones lined up with no up given are read unlevelled.

use std::collections::VecDeque;

use crate::calibration::level_head;
use crate::headphones::Alignment;
use crate::pose::Pose;
use crate::quat::{from_euler_yxz, geodesic_deg, Quat};

/// How long the head holds still before a session with no centre takes one, and how still:
/// its travel and its turn over the last [`STILL_WINDOW_S`], a second. Looser than the
/// webcam's ([`crate::calibration`]), as a tablet in the hands wobbles and the head with it
/// as the camera sees it.
pub const STILL_S: f64 = 1.2;
pub const STILL_WINDOW_S: f64 = 0.3;
pub const STILL_CM_PER_S: f64 = 4.0;
pub const STILL_DEG_PER_S: f64 = 10.0;
/// How long a recenter waits for a frame with a face.
pub const RECENTER_S: f64 = 0.25;

/// A head in the view's frame: its rotation by rows, and where it is in metres.
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    r: [[f64; 3]; 3],
    t: [f64; 3],
    quat: Quat,
    /// As it came, for a centre to be kept as.
    transform: [f32; 16],
}

type Mat = [[f64; 3]; 3];

fn mul(a: &Mat, b: &Mat) -> Mat {
    let mut m = [[0.0; 3]; 3];
    for (i, row) in m.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    m
}

fn transpose(a: &Mat) -> Mat {
    [[a[0][0], a[1][0], a[2][0]], [a[0][1], a[1][1], a[2][1]], [a[0][2], a[1][2], a[2][2]]]
}

fn apply(a: &Mat, v: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| a[i][0] * v[0] + a[i][1] * v[1] + a[i][2] * v[2])
}

fn matrix(q: Quat) -> Mat {
    let m = q.to_rotation_matrix().map(f64::from);
    [[m[0], m[3], m[6]], [m[1], m[4], m[7]], [m[2], m[5], m[8]]]
}

impl View {
    /// From a transform by columns, as simd_float4x4 holds it.
    fn new(transform: &[f32; 16]) -> View {
        let t = transform;
        let at = |row: usize, col: usize| f64::from(t[col * 4 + row]);
        View {
            r: [[at(0, 0), at(0, 1), at(0, 2)], [at(1, 0), at(1, 1), at(1, 2)], [at(2, 0), at(2, 1), at(2, 2)]],
            t: [at(0, 3), at(1, 3), at(2, 3)],
            quat: Quat::from_rotation_matrix([t[0], t[1], t[2], t[4], t[5], t[6], t[8], t[9], t[10]]),
            transform: *transform,
        }
    }

    /// How far this head is from another: in centimetres, and the angle between them in degrees.
    fn apart(&self, other: &View) -> (f64, f64) {
        let d = [0, 1, 2].map(|i| self.t[i] - other.t[i]);
        ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() * 100.0, geodesic_deg(self.quat, other.quat))
    }

    /// This head's turn since `centre`, in the head's frame there.
    fn turn_since(&self, centre: &View) -> Mat {
        mul(&transpose(&centre.r), &self.r)
    }
}

/// Yaw, pitch and roll in degrees of a turn since the centre, in the head's frame at the
/// centre (ARKit's face axes: x the head's left, y up, z out of the face): the turn is
/// Ry(a) Rx(b) Rz(c), with a about the vertical, b about the line between the ears and c about
/// the line of the look. Which way each goes was found by turning, nodding and tilting before
/// an iPad.
fn angles(r: &Mat) -> (f64, f64, f64) {
    let b = (-r[1][2].clamp(-1.0, 1.0)).asin();
    let (a, c) = (r[0][2].atan2(r[2][2]), r[1][0].atan2(r[1][1]));
    (a.to_degrees(), -b.to_degrees(), c.to_degrees())
}

/// What became of the centre on a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Centred {
    Kept,
    /// This frame is the centre now.
    Taken,
    /// A recenter found no face in time and was dropped.
    Missed,
}

/// The head on a frame, relative to the centre: on OpenTrack's axes as the Headshot tracker
/// gives them, x positive to the head's left, y up, z back from the screen, in centimetres;
/// yaw positive turning right, pitch up, roll the top of the head to its left, in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub pose: Pose,
    /// The first pose since a centre was taken or restored: the smoothing starts again.
    pub recentered: bool,
    /// The turn is the headphones'.
    pub from_headphones: bool,
}

pub struct Handheld {
    centre: Option<View>,
    centred_afresh: bool,
    recenter_asked: Option<f64>,
    /// The recenter asked for is the screen's turn: the centre was seen through the old view.
    turned_since_centre: bool,
    /// The head over the last [`STILL_WINDOW_S`], and since when it has been still, while
    /// there is no centre.
    recent: VecDeque<(f64, View)>,
    still_since: Option<f64>,
    /// The headphones' attitude now, how they are lined up with ARKit's turn, and the camera's
    /// up when they were.
    heard: Option<Quat>,
    headphones: Alignment,
    headphones_up: Option<[f64; 3]>,
    /// The camera's up in the view's frame, when known.
    up: Option<[f64; 3]>,
}

impl Default for Handheld {
    fn default() -> Handheld {
        Handheld::new()
    }
}

const KEPT_PREFIX: &str = "arkit:";

impl Handheld {
    /// A session with no centre yet.
    pub fn new() -> Handheld {
        Handheld { centre: None, centred_afresh: false, recenter_asked: None, turned_since_centre: false, recent: VecDeque::new(), still_since: None, heard: None, headphones: Alignment::face(), headphones_up: None, up: None }
    }

    /// The centre as a string for the app to keep, for [`Handheld::restore`].
    pub fn kept(&self) -> Option<String> {
        let centre = self.centre?;
        Some(format!("{KEPT_PREFIX}{}", centre.transform.map(|v| v.to_string()).join(",")))
    }

    /// How near the first centre is, as [`crate::calibration::Calibration::lock_on`] gives it: 1 once
    /// there is one, and before that how much of the still hold has gone by.
    pub fn lock_on(&self) -> f64 {
        match (self.centre, self.still_since, self.recent.back()) {
            (Some(_), _, _) => 1.0,
            (None, Some(since), Some((last, _))) => ((last - since) / STILL_S).clamp(0.0, crate::calibration::NEARLY_LOCKED),
            _ => 0.0,
        }
    }

    /// Goes on from a centre kept from another session. False, with nothing changed, for a
    /// string that is not one: not `arkit:` and 16 finite numbers, or whose rotation part is not
    /// a rotation, or that is more than 100 m from the camera.
    pub fn restore(&mut self, kept: &str) -> bool {
        let Some(numbers) = kept.strip_prefix(KEPT_PREFIX) else { return false };
        let Ok(values) = numbers.split(',').map(str::parse).collect::<Result<Vec<f32>, _>>() else { return false };
        let Ok(transform) = <[f32; 16]>::try_from(values) else { return false };
        if !transform.iter().all(|v| v.is_finite()) || transform[12..15].iter().any(|v| v.abs() > 100.0) {
            return false;
        }
        let view = View::new(&transform);
        // (ARKit's transforms are rigid: one whose rotation part is not a rotation, a mirror image among them, was
        // changed in storage, and its angles would be nonsense on every pose.)
        let (r, rtr) = (&view.r, mul(&transpose(&view.r), &view.r));
        let det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1]) - r[0][1] * (r[1][0] * r[2][2] - r[1][2] * r[2][0]) + r[0][2] * (r[1][0] * r[2][1] - r[1][1] * r[2][0]);
        if det < 0.0 || !(0..3).all(|i| (0..3).all(|j| (rtr[i][j] - if i == j { 1.0 } else { 0.0 }).abs() <= 1e-2)) {
            return false;
        }
        self.take(view);
        // The head is not at a restored centre now, so the headphones are lined up with ARKit's
        // turn from it on the next face, as for headphones put in after a centre.
        self.headphones.reset();
        true
    }

    /// Asks for the next frame with a face to be the centre.
    pub fn recenter(&mut self, now_ns: i64) {
        self.recenter_asked = Some(now_ns as f64 / 1e9);
    }

    /// The window turned to another orientation.
    pub fn turned(&mut self, now_ns: i64) {
        if self.centre.is_some() {
            self.recenter(now_ns);
            self.turned_since_centre = true;
        }
        self.recent.clear();
        self.still_since = None;
    }

    /// The camera's up in the view's frame the head is given in (unit), or None for a camera
    /// taken as level. ARKit's turn and the leans are read by it from the next frame on, with the
    /// centre held; headphones' turn by the up given when they were lined up.
    pub fn set_camera_up(&mut self, up: Option<[f64; 3]>) {
        self.up = up;
    }

    /// The headphones' attitude now (Core Motion's quaternion), or that they are gone. Gone
    /// and back, their frame may be another, so they are centred afresh.
    pub fn set_headphones(&mut self, attitude: Option<Quat>) {
        self.heard = attitude;
        if attitude.is_none() {
            self.headphones.reset();
        }
    }

    fn take(&mut self, head: View) {
        self.centre = Some(head);
        self.centred_afresh = true;
        self.turned_since_centre = false;
        match self.heard {
            Some(heard) => self.headphones.seed_identity(heard),
            None => self.headphones.reset(),
        }
        self.headphones_up = self.up;
    }

    /// One frame, captured at `capture_ns` and read at `now_ns` (two clocks, each steady),
    /// with the head if a face was tracked on it. `headphones_fresh` says the attitude last
    /// given is new enough to take the head's turn from.
    pub fn tick(&mut self, head: Option<&[f32; 16]>, capture_ns: i64, now_ns: i64, headphones_fresh: bool) -> (Centred, Option<Reading>) {
        let (captured, now) = (capture_ns as f64 / 1e9, now_ns as f64 / 1e9);
        let head = head.map(View::new);
        let mut centred = Centred::Kept;

        if let Some(asked) = self.recenter_asked {
            if let Some(head) = head {
                self.recenter_asked = None;
                self.take(head);
                centred = Centred::Taken;
            } else if now - asked > RECENTER_S {
                self.recenter_asked = None;
                centred = Centred::Missed;
                if std::mem::take(&mut self.turned_since_centre) {
                    self.centre = None;
                }
            }
        } else if self.centre.is_none() {
            match head {
                Some(head) if self.held_still(head, captured) => {
                    self.take(head);
                    centred = Centred::Taken;
                }
                Some(_) => {}
                None => {
                    self.recent.clear();
                    self.still_since = None;
                }
            }
        }

        let (Some(head), Some(centre)) = (head, self.centre) else { return (centred, None) };
        let turn = head.turn_since(&centre);
        // Headphones put in once the centre is held are centred so that their turn from it is
        // the one ARKit reads now, and not as though the head were at the centre.
        if let (false, Some(heard)) = (self.headphones.is_lined_up(), self.heard) {
            let face = Quat::from_rotation_matrix([turn[0][0], turn[1][0], turn[2][0], turn[0][1], turn[1][1], turn[2][1], turn[0][2], turn[1][2], turn[2][2]].map(|v| v as f32));
            self.headphones.seed(face, heard);
            self.headphones_up = self.up;
        }

        let to_head = transpose(&centre.r);
        let offset = apply(&to_head, [0, 1, 2].map(|i| head.t[i] - centre.t[i]));
        // The head's frame at the centre swung level, from the head's frame there: a turn in the
        // head's frame is read in the level one as swing^T * turn * swing.
        let swing_by = |up: Option<[f64; 3]>| up.map(|up| mul(&to_head, &matrix(level_head(centre.quat, up))));
        let swing = swing_by(self.up);
        let d = match &swing {
            Some(swing) => apply(&transpose(swing), offset),
            None => {
                // Where the camera's level lands in the head's frame is the head's roll at the centre.
                let roll0 = -to_head[1][0].atan2(to_head[0][0]);
                let (s, c) = roll0.sin_cos();
                let unroll = [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]];
                apply(&unroll, offset)
            }
        };

        let from_headphones = headphones_fresh && self.heard.is_some() && self.headphones.is_lined_up();
        let (turned, swing) = match self.heard {
            Some(heard) if from_headphones => (matrix(self.headphones.correct(heard)), swing_by(self.headphones_up)),
            _ => (turn, swing),
        };
        let (yaw, pitch, roll) = match &swing {
            Some(swing) => angles(&mul(&transpose(swing), &mul(&turned, swing))),
            None => angles(&turned),
        };
        let pose = Pose { x: -d[0] * 100.0, y: d[1] * 100.0, z: -d[2] * 100.0, yaw, pitch, roll, quat: from_euler_yxz(yaw, pitch, roll), capture_ns };
        let recentered = std::mem::take(&mut self.centred_afresh);
        (centred, Some(Reading { pose, recentered, from_headphones }))
    }

    /// Takes one head with no centre held, and says whether it has now been still long enough.
    fn held_still(&mut self, head: View, at: f64) -> bool {
        self.recent.push_back((at, head));
        while self.recent.len() > 1 && at - self.recent[1].0 >= STILL_WINDOW_S {
            self.recent.pop_front();
        }
        let (first_at, first) = self.recent[0];
        let span = at - first_at;
        if span < STILL_WINDOW_S * 0.8 {
            return false;
        }
        let (cm, deg) = first.apart(&head);
        if cm / span < STILL_CM_PER_S && deg / span < STILL_DEG_PER_S {
            at - *self.still_since.get_or_insert(at) >= STILL_S
        } else {
            self.still_since = None;
            false
        }
    }
}
