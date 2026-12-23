// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The poses drawn between camera frames, for a host that draws faster than the camera gives
//! poses: each pose carried on at the head's speed for a moment past its capture, and the view
//! eased toward it. The page's (packages/headshot/src/fill.ts, `poseAt`) in Rust, held to it by
//! tests/data/fill-cases.json.

use crate::pose::Pose;
use crate::quat::from_euler_yxz;

/// How far past its capture a pose is carried on at the head's speed. With output::WEBCAM_SMOOTHING as it is, this,
/// BRAKE_PER_S, RELEASE_MS and SPEED_MS were chosen together from some 30,000 combinations run on webcam recordings at
/// 15 and 30 Hz (2026-12-12), for the least shake about as quick as easing at 20 had been. The view was then eased by a
/// share of what was left, 18 per second. At 150 it swung 1.3 degrees past a stop in those recordings when poses came
/// 100 ms late, and at 90 it swung 0.5.
pub const PREDICT_MS: f64 = 90.0;
/// An axis that slowed by this much between two poses (degrees or centimetres a second) is not
/// carried on at all, and one that slowed less is in proportion, or a quick stop is drawn past and swung back. Carried
/// on all or nothing, a steady turn's noise switched it with every pose, and the view juddered.
pub const BRAKE_PER_S: f64 = 40.0;
/// The time constant over which an axis that slowed is carried on again.
pub const RELEASE_MS: f64 = 300.0;
/// The time constant the speed a pose is carried on at is averaged over. Two poses' difference has the noise of both,
/// and the further the pose is carried on the more of it is drawn.
pub const SPEED_MS: f64 = 40.0;
/// Two poses further apart than this say nothing of the head's speed (a dropped run of frames).
pub const SPEED_GAP_MS: f64 = 250.0;
/// How quickly the view eases toward the pose carried on (per second), as a critically damped spring: its speed changes
/// gradually. Eased by a share of what was left, the view changed speed at once with every pose, and a head rolling fast
/// was drawn in jerks, one a camera frame. On the webcam recordings at 30 Hz (2026-12-12) a roll's drawn speed shakes
/// 70% less over 10 Hz at 30 than it did with a share at 18 per second, and the view is 10 ms further behind. At 26 it
/// shakes 76% less and is 18 ms further behind. Accela heavier than WEBCAM_SMOOTHING's took as much lag for less.
pub const EASE_PER_S: f64 = 30.0;
/// A frame drawn this long after the last is drawn where the head is, not eased toward it.
pub const EASE_GAP_MS: f64 = 250.0;

/// x, y, z, then yaw, pitch and roll, which wrap at 180 degrees.
const AXES: usize = 6;
const FIRST_ANGLE: usize = 3;

/// JavaScript's Math.round (halves up), so a wrap agrees with the page's at exactly 180.
fn round(v: f64) -> f64 {
    (v + 0.5).floor()
}

fn wrap(deg: f64) -> f64 {
    deg - 360.0 * round(deg / 360.0)
}

fn axes(p: &Pose) -> [f64; AXES] {
    [p.x, p.y, p.z, p.yaw, p.pitch, p.roll]
}

/// A pose to draw, and whether it is the first drawn from a new centre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drawn {
    pub pose: Pose,
    pub recentered: bool,
}

#[derive(Debug, Clone)]
pub struct FrameFill {
    /// The latest pose given, and when it was captured (ns).
    latest: Option<([f64; AXES], i64)>,
    /// Whether the last camera frame read gave a pose.
    following: bool,
    /// Per millisecond, from the latest two poses; zero when they say nothing of it.
    speed: [f64; AXES],
    /// The speed averaged over SPEED_MS, which is what a pose is carried on at.
    steadied: [f64; AXES],
    /// How much of its speed each axis is carried on at, 0 to 1.
    carry: [f64; AXES],
    shown: Option<[f64; AXES]>,
    /// The speed the view is moving at, per millisecond.
    shown_speed: [f64; AXES],
    /// The capture of the pose the one shown was drawn from.
    shown_capture_ns: i64,
    shown_at_ms: f64,
    /// A new centre came, and is yet to be drawn.
    centred_afresh: bool,
    /// Poses still to come that are drawn as they are, without a speed or easing (see restart).
    unsettled: u32,
}

impl Default for FrameFill {
    fn default() -> FrameFill {
        FrameFill { latest: None, following: false, speed: [0.0; AXES], steadied: [0.0; AXES], carry: [1.0; AXES], shown: None, shown_speed: [0.0; AXES], shown_capture_ns: 0, shown_at_ms: f64::NEG_INFINITY, centred_afresh: false, unsettled: 0 }
    }
}

impl FrameFill {
    pub fn new() -> FrameFill {
        FrameFill::default()
    }

    /// A camera frame's pose, None when the frame was read and gave none (the head lost);
    /// `recentered` when it is the first from a new centre.
    pub fn take(&mut self, pose: Option<&Pose>, recentered: bool) {
        let ms = |p: &Pose| p.capture_ns as f64 / 1e6;
        let before = self.latest;
        let dt = match (pose, before) {
            (Some(p), Some((_, b))) => ms(p) - b as f64 / 1e6,
            _ => 0.0,
        };
        let settled = self.unsettled == 0;
        if pose.is_some() && !settled {
            self.unsettled -= 1;
            self.shown = None;
        }
        let now = pose.map(axes);
        let released = 1.0 - (-dt / RELEASE_MS).exp();
        let averaged = 1.0 - (-dt / SPEED_MS).exp();
        for a in 0..AXES {
            let speed_before = self.speed[a];
            self.speed[a] = match (now, before) {
                (Some(p), Some((b, _))) if settled && self.following && !recentered && dt > 0.0 && dt <= SPEED_GAP_MS => {
                    let speed = if a >= FIRST_ANGLE { wrap(p[a] - b[a]) / dt } else { (p[a] - b[a]) / dt };
                    let slowed_per_s = (speed_before.abs() - speed.abs()) * 1000.0;
                    let braked = (1.0 - slowed_per_s / BRAKE_PER_S).clamp(0.0, 1.0);
                    self.carry[a] = braked.min(self.carry[a] + (1.0 - self.carry[a]) * released);
                    self.steadied[a] += (speed - self.steadied[a]) * averaged;
                    speed
                }
                _ => {
                    self.carry[a] = 1.0;
                    self.steadied[a] = 0.0;
                    0.0
                }
            };
        }
        self.following = pose.is_some();
        let Some(pose) = pose else {
            self.shown_speed = [0.0; AXES];
            return;
        };
        // A new centre is a jump in every pose to come: drawn at once, not eased across.
        if recentered {
            self.shown = None;
            self.centred_afresh = true;
        }
        self.latest = Some((axes(pose), pose.capture_ns));
    }

    /// Poses on a new scale (a new field of view) from the next frame on. The frame being read
    /// when it is asked may still come on the old one, so two poses are drawn as they come.
    pub fn restart(&mut self) {
        self.unsettled = 2;
    }

    /// The pose to draw at `now_ns` (on the poses' capture clock); None while no head is followed.
    pub fn at(&mut self, now_ns: i64) -> Option<Drawn> {
        let now = now_ns as f64 / 1e6;
        let Some((p, capture_ns)) = self.latest.filter(|_| self.following) else {
            // (Kept, so a head found again is eased to from where the view was, not jumped to.)
            if self.shown.is_some() && now > self.shown_at_ms {
                self.shown_at_ms = now;
            }
            return None;
        };
        let gap = now - self.shown_at_ms;
        if self.shown.is_some() && gap <= 0.0 {
            return Some(self.draw(false, self.shown_capture_ns));
        }
        let ahead = (now - capture_ns as f64 / 1e6).clamp(0.0, PREDICT_MS);
        let mut target = p;
        for a in 0..AXES {
            target[a] = p[a] + self.steadied[a] * self.carry[a] * ahead;
        }
        let mut s = target;
        match self.shown.filter(|_| gap <= EASE_GAP_MS) {
            Some(shown) => {
                let rate = EASE_PER_S / 1000.0;
                let left = (-rate * gap).exp();
                for a in 0..AXES {
                    let off = if a >= FIRST_ANGLE { wrap(shown[a] - target[a]) } else { shown[a] - target[a] };
                    let pull = self.shown_speed[a] + rate * off;
                    s[a] = target[a] + (off + pull * gap) * left;
                    self.shown_speed[a] = (self.shown_speed[a] - rate * pull * gap) * left;
                }
            }
            None => self.shown_speed = [0.0; AXES],
        }
        for angle in &mut s[FIRST_ANGLE..] {
            *angle = wrap(*angle);
        }
        self.shown = Some(s);
        self.shown_capture_ns = capture_ns;
        self.shown_at_ms = now;
        Some(self.draw(true, capture_ns))
    }

    fn draw(&mut self, fresh: bool, capture_ns: i64) -> Drawn {
        let recentered = fresh && self.centred_afresh;
        if fresh {
            self.centred_afresh = false;
        }
        let [x, y, z, yaw, pitch, roll] = self.shown.expect("a pose is shown when one is drawn");
        Drawn { pose: Pose { x, y, z, yaw, pitch, roll, quat: from_euler_yxz(yaw, pitch, roll), capture_ns }, recentered }
    }

    /// The tracker stopped: nothing is drawn until a pose comes again.
    pub fn stop(&mut self) {
        self.latest = None;
        self.following = false;
        self.shown_speed = [0.0; AXES];
    }
}
