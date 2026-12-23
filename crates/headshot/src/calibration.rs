// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The webcam's centre, for a camera that does not move. A phone tracker's device-motion compensation and its device-moved
//! triggers read the phone's orientation sensor; a webcam has none, so they are left out.
//!
//! Without that sensor the camera's angle is taken from the head at the centre: the position
//! offset from the neutral is turned by the yaw and pitch between the camera and the head,
//! so a camera above or below eye level reads a lean toward the screen as a lean toward the
//! screen. Roll is left out: the camera is taken as level, and a head's roll at the centre
//! would otherwise tip every lean. A head pitched at the centre tilts leans by that pitch,
//! which is why the prompt asks for a level head.
//!
//! The head's turn since the centre is read in the head's own frame at the centre, so a turn
//! about the neck reads as yaw however the camera (a laptop's lid leant back, a webcam on a
//! monitor looking down) and the head were tipped there: both are in the head's rotation at
//! the centre and come out with it. A neck turns about the head's own up, not about gravity:
//! on an ARKit session of 408 s, on turns past 12 degrees from a still centre with the head
//! tipped past 12 degrees from upright there (looking down at the screen), reading the turn
//! about gravity gave a median of 14.3 degrees of pitch and 12.1 of roll with it, and about
//! the head's own up 9.7 and 7.3; every mix of the two between read worse than the head's own.
//! That holds for a head lifted from a centre looking down and then turned too (roll at the
//! median 4.8 degrees in the head's frame, 11.9 levelled, over 221 such frames): Euler angles of
//! one rotation favour one order of nod and turn, and heads are read best in their own.
//!
//! When the camera's up is known ([`crate::camera_tilt`], or a device's gravity sensor), the
//! centre is levelled for position: the head's rotation there is swung, the least it can be,
//! until its up is the world's, and a lean is turned into that level frame, so a lean toward
//! the screen reads as forward however the head was pitched. The rotation does not use it.
//!
//! A session with no centre takes one by itself once the head has held still for
//! [`STILL_HOLD_NS`], so a player who looks at the screen gets position without a press.
//! After that nothing recenters by itself: a press makes the next tracked frame the
//! centre, if one captured within [`PRESS_WINDOW_NS`] of it comes (however late: a camera
//! handing frames over late still recenters on the head as it was at the press).

use serde::{Deserialize, Serialize};

use crate::camera_fov::pose_at_fov;
use crate::output::{EYE_FORWARD_CM, EYE_UP_CM};
use crate::pose::Pose;
use crate::quat::{self, Quat};

/// A press takes a pose captured within this of it, and is dropped once a tracked pose
/// captured later than that comes, so a press made while the face is lost does not land
/// later, mid-turn.
pub const PRESS_WINDOW_NS: i64 = 250_000_000;

/// A press is dropped this long after it however late the frames come, if none captured
/// in its window has come by then. (Frames were measured coming 1.6 s late on a Mac short
/// of memory: the press waits for them rather than missing while they are on the way.)
pub const PRESS_GIVE_UP_NS: i64 = 2_500_000_000;

/// How long the head holds still before a session with no centre takes one.
pub const STILL_HOLD_NS: i64 = 1_500_000_000;
/// The head counts as still under this rate, net rotation over [`STILL_RATE_WINDOW_NS`]:
/// frame to frame jitter alone reads as about 10 degrees a second.
const STILL_MAX_DPS: f64 = 5.0;
const STILL_RATE_WINDOW_NS: i64 = 300_000_000;
/// A longer wait between tracked frames is a loss, and the hold starts again.
const MAX_FRAME_GAP_NS: i64 = 500_000_000;

/// A neutral pose, kept by the app with the camera it was taken on so a new session on that
/// camera starts from it. Its position is on the scale of the field of view it was taken at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Centre {
    mounting: Quat,
    position: [f64; 3],
    /// By rows: takes a position offset in the camera's frame into the frame of the head at
    /// the press, less the head's roll; or, levelled, into the level frame.
    turn: [[f64; 3]; 3],
    /// The head's rotation at the press swung level, when the camera's up was known: the frame
    /// leans are read in (the turn is read in the head's own frame, levelled or not).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    level: Option<Quat>,
}

/// The head's rotation swung, the least it can be, until its up is `up` (unit, in the frame the
/// head is given in), keeping its sense, so a head facing the screen keeps its heading. A turn
/// read in this frame is read about the vertical.
pub(crate) fn level_head(head: Quat, up: [f64; 3]) -> Quat {
    let m = head.to_rotation_matrix().map(f64::from);
    let y = [m[3], m[4], m[5]];
    let s = if y[0] * up[0] + y[1] * up[1] + y[2] * up[2] >= 0.0 { 1.0 } else { -1.0 };
    let target = up.map(|v| (s * v) as f32);
    (quat::rotation_from_two_vectors(y.map(|v| v as f32), target) * head).normalize()
}

fn det(m: &[[f64; 3]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

impl Centre {
    fn at(raw: &Pose) -> Centre {
        let mounting = raw.quat.inverse();
        let m = mounting.to_rotation_matrix().map(f64::from);
        // The camera is taken as level, so its x axis should land level in the head's frame;
        // the angle it lands at is the head's roll, turned back out. A YXZ decomposition of
        // the mounting would drop the camera's roll instead, which for a turned camera
        // leaves the head's roll in.
        let (sr, cr) = m[1].atan2(m[0]).sin_cos();
        let row = |i: usize| [m[i], m[3 + i], m[6 + i]];
        let (r0, r1, r2) = (row(0), row(1), row(2));
        let turn = [
            [cr * r0[0] + sr * r1[0], cr * r0[1] + sr * r1[1], cr * r0[2] + sr * r1[2]],
            [-sr * r0[0] + cr * r1[0], -sr * r0[1] + cr * r1[1], -sr * r0[2] + cr * r1[2]],
            r2,
        ];
        Centre { mounting, position: [raw.x, raw.y, raw.z], turn, level: None }
    }

    /// This centre read in a level frame, for a camera whose up in the tracker's raw frame is
    /// `up` (unit). The head's up at the press is swung onto the vertical the shortest way,
    /// keeping its sense, so a head facing the screen keeps its heading.
    pub fn levelled(&self, up: [f64; 3]) -> Centre {
        let level = level_head(self.mounting.inverse(), up);
        let l = level.inverse().to_rotation_matrix().map(f64::from);
        let turn = [[l[0], l[3], l[6]], [l[1], l[4], l[7]], [l[2], l[5], l[8]]];
        Centre { turn, level: Some(level), ..self.clone() }
    }

    /// The same centre as [`Centre::at`] took it, not levelled.
    fn unlevelled(&self) -> Centre {
        if self.level.is_none() {
            return self.clone();
        }
        let at = Centre::at(&Pose { quat: self.mounting.inverse(), ..Pose::ZERO });
        Centre { turn: at.turn, level: None, ..self.clone() }
    }

    pub fn is_level(&self) -> bool {
        self.level.is_some()
    }

    /// This centre as it would have been taken with the camera's diagonal field of view at `to_deg`
    /// and not `from_deg`, not levelled.
    pub fn at_fov(&self, from_deg: f64, to_deg: f64) -> Centre {
        let quat = self.mounting.inverse();
        let [ex, ey, ez] = self.position;
        let eyes = Pose { quat, ..Pose::ZERO }.eye_anchored(EYE_UP_CM, EYE_FORWARD_CM);
        let head = Pose { x: ex - eyes.x, y: ey - eyes.y, z: ez - eyes.z, quat, ..Pose::ZERO };
        Centre::at(&pose_at_fov(&head, from_deg, to_deg).eye_anchored(EYE_UP_CM, EYE_FORWARD_CM))
    }

    /// Why a centre read back from an app's storage is not one [`Centre::at`] could have
    /// taken: a mounting that is not a unit quaternion, or a turn that is not a rotation (a mirror
    /// image passes the orthonormal test, so its determinant is checked too). Either
    /// would put nonsense on every pose from it, as would a position no head in front of a camera has (one near
    /// f64's range makes every pose's position infinite). (Its numbers are finite: JSON has no NaN or infinity, and
    /// serde_json refuses one out of an f32's range.)
    pub(crate) fn unsound(&self) -> Option<String> {
        const OFF: f64 = 1e-3;
        const FARTHEST_CM: f64 = 10_000.0;
        if self.position.iter().any(|v| v.abs() > FARTHEST_CM) {
            return Some(format!("its position {:?} is more than {FARTHEST_CM} cm from the camera", self.position));
        }
        let q = self.mounting;
        if (f64::from(q.length()) - 1.0).abs() > OFF {
            return Some(format!("its mounting has a length of {}, not 1", q.length()));
        }
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        for i in 0..3 {
            for j in 0..3 {
                let want = if i == j { 1.0 } else { 0.0 };
                if (dot(self.turn[i], self.turn[j]) - want).abs() > OFF {
                    return Some(String::from("its turn is not a rotation"));
                }
            }
        }
        if det(&self.turn) < 0.0 {
            return Some(String::from("its turn is not a rotation"));
        }
        if let Some(l) = self.level {
            if (f64::from(l.length()) - 1.0).abs() > OFF {
                return Some(format!("its level has a length of {}, not 1", l.length()));
            }
        }
        None
    }

    fn apply(&self, raw: &Pose) -> Pose {
        let d = [raw.x - self.position[0], raw.y - self.position[1], raw.z - self.position[2]];
        let [x, y, z] = self.turn.map(|row| row[0] * d[0] + row[1] * d[1] + row[2] * d[2]);
        // The turn since the centre read in the head's own frame there, levelled or not: a
        // turn about the neck is yaw alone however the head and the camera were tipped.
        let quat = self.mounting * raw.quat;
        Pose { x, y, z, quat, ..*raw }.with_euler_from_quat()
    }
}

/// What [`Calibration::tick`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    Nothing,
    /// The frame became the centre: the smoothing restarts and the game is told.
    Recentered,
    /// A press found no tracked frame in time and was dropped.
    Missed,
}

/// The most [`Calibration::lock_on`] gives with no centre: 1 is for a centre alone, however the number is rounded.
pub const NEARLY_LOCKED: f64 = 0.99;

/// Whether the head has held still, from tracked frames' rotations and capture times.
#[derive(Default)]
struct Stillness {
    /// The rotation the rate is read against, and the one before it, about a window apart.
    anchor: Option<(Quat, i64)>,
    before: Option<(Quat, i64)>,
    last_ns: Option<i64>,
    still_since: Option<i64>,
}

impl Stillness {
    /// Takes one tracked frame, and says whether the head has now been still long enough.
    fn held(&mut self, q: Quat, at_ns: i64) -> bool {
        if self.last_ns.is_none_or(|last| at_ns - last > MAX_FRAME_GAP_NS) {
            *self = Stillness { anchor: Some((q, at_ns)), before: Some((q, at_ns)), last_ns: Some(at_ns), still_since: Some(at_ns) };
            return false;
        }
        self.last_ns = Some(at_ns);
        let (_, anchor_ns) = self.anchor.expect("set with last_ns");
        if at_ns - anchor_ns >= STILL_RATE_WINDOW_NS {
            self.before = self.anchor;
            self.anchor = Some((q, at_ns));
        }
        let (before, before_ns) = self.before.expect("set with last_ns");
        let degrees = (2.0 * f64::from(q.dot(before).abs().min(1.0)).acos()).to_degrees();
        let dps = degrees / ((at_ns - before_ns).max(1) as f64 / 1e9);
        if dps > STILL_MAX_DPS {
            self.still_since = Some(at_ns);
        }
        at_ns - self.still_since.expect("set with last_ns") >= STILL_HOLD_NS
    }

    /// How much of the hold has gone by, 0 to [`NEARLY_LOCKED`].
    fn progress(&self) -> f64 {
        let (Some(last), Some(since)) = (self.last_ns, self.still_since) else { return 0.0 };
        ((last - since) as f64 / STILL_HOLD_NS as f64).min(NEARLY_LOCKED)
    }
}

pub struct Calibration {
    centre: Option<Centre>,
    press: Option<i64>,
    stillness: Stillness,
    /// With no centre: when a head was last tracked, on the session's clock, and whether it is gone
    /// now (not tracked for [`MAX_FRAME_GAP_NS`]).
    seen_ns: Option<i64>,
    gone: bool,
    /// The camera's up in the tracker's raw frame, when known: every centre is levelled by it.
    up: Option<[f64; 3]>,
}

impl Calibration {
    pub fn new(centre: Option<Centre>) -> Calibration {
        Calibration { centre, press: None, stillness: Stillness::default(), seen_ns: None, gone: false, up: None }
    }

    pub fn centre(&self) -> Option<&Centre> {
        self.centre.as_ref()
    }

    /// How near the tracker is to its first centre, for an app to draw: 1 once there is a centre, and
    /// before that how much of the still hold has gone by, from 0 (no head, or one moving) to
    /// [`NEARLY_LOCKED`].
    pub fn lock_on(&self) -> f64 {
        match self.centre {
            Some(_) => 1.0,
            None if self.gone => 0.0,
            None => self.stillness.progress(),
        }
    }

    /// Goes on from a centre kept from another session. A press not yet applied stands. With
    /// the camera's up known, the centre is levelled by it.
    pub fn restore(&mut self, centre: Centre) {
        self.centre = Some(self.level(centre));
        self.stillness = Stillness::default();
    }

    /// The camera's up in the tracker's raw frame (unit), or None for a camera taken as level.
    /// The centre there is levelled again by it (or unlevelled), and each one taken later.
    /// Returns whether the centre there changed.
    pub fn set_camera_up(&mut self, up: Option<[f64; 3]>) -> bool {
        self.up = up;
        let Some(c) = self.centre.take() else { return false };
        let next = self.level(c.unlevelled());
        let changed = next != c;
        self.centre = Some(next);
        changed
    }

    /// The camera's field of view is now taken as `to_deg` degrees and not `from_deg`: the centre
    /// there stands, moved to where it would have been taken ([`Centre::at_fov`]). Returns whether
    /// there is one.
    pub fn move_to_fov(&mut self, from_deg: f64, to_deg: f64) -> bool {
        self.centre = self.centre.take().map(|c| self.level(c.at_fov(from_deg, to_deg)));
        self.centre.is_some()
    }

    pub fn camera_up(&self) -> Option<[f64; 3]> {
        self.up
    }

    /// A centre levelled by the up known now, or unlevelled with none known, so a centre kept
    /// in another session reads the head as a centre taken in this one would.
    fn level(&self, centre: Centre) -> Centre {
        match self.up {
            Some(up) => centre.levelled(up),
            None => centre.unlevelled(),
        }
    }

    /// Poses on another scale, such as at a new field of view: the centre goes and the head
    /// must hold still again for one. A press not yet applied stands, and takes the first
    /// tracked frame at the new scale.
    pub fn forget_centre(&mut self) {
        self.centre = None;
        self.stillness = Stillness::default();
    }

    /// A recenter press at `at_ns` on the tracker's [`crate::tracker::Clock`], replacing an
    /// earlier one not yet applied.
    pub fn press(&mut self, at_ns: i64) {
        self.press = Some(at_ns);
    }

    /// When the press not yet applied was made, if there is one.
    pub fn pressed_ns(&self) -> Option<i64> {
        self.press
    }

    /// Drops a press that no frame has answered by [`PRESS_GIVE_UP_NS`] after it, as
    /// [`Calibration::tick`] does where frames come, and returns when it was made: for a host
    /// whose frames have stopped.
    pub fn give_up_press(&mut self, now_ns: i64) -> Option<i64> {
        self.press.take_if(|pressed| now_ns - *pressed > PRESS_GIVE_UP_NS)
    }

    /// One pass of the session loop at `now_ns`, with the raw (eye-anchored) pose if the
    /// frame was tracked. A pose becomes the centre if it was captured within the window
    /// after the press, however long the tracker took over it, or with no centre yet, once
    /// the head has held still.
    pub fn tick(&mut self, raw: Option<&Pose>, now_ns: i64) -> Tick {
        if raw.is_some() {
            (self.seen_ns, self.gone) = (Some(now_ns), false);
        } else if self.seen_ns.is_some_and(|seen| now_ns - seen > MAX_FRAME_GAP_NS) {
            self.gone = true;
        }
        let Some(pressed) = self.press else {
            if let Some(raw) = raw.filter(|_| self.centre.is_none()) {
                if self.stillness.held(raw.quat, raw.capture_ns) {
                    self.centre = Some(self.level(Centre::at(raw)));
                    return Tick::Recentered;
                }
            }
            return Tick::Nothing;
        };
        if let Some(raw) = raw.filter(|r| (pressed..=pressed + PRESS_WINDOW_NS).contains(&r.capture_ns)) {
            self.press = None;
            self.centre = Some(self.level(Centre::at(raw)));
            return Tick::Recentered;
        }
        let past = raw.is_some_and(|r| r.capture_ns > pressed + PRESS_WINDOW_NS);
        if past {
            self.press = None;
            return Tick::Missed;
        }
        self.give_up_press(now_ns).map_or(Tick::Nothing, |_| Tick::Missed)
    }

    /// The raw pose relative to the centre, with position turned into the player's facing
    /// frame. Before any centre the rotation is the camera's view of the head and the
    /// position is held at zero, since the raw position is the distance from the camera.
    pub fn apply(&self, raw: &Pose) -> Pose {
        match &self.centre {
            Some(c) => c.apply(raw),
            None => Pose { x: 0.0, y: 0.0, z: 0.0, ..*raw }.with_euler_from_quat(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quat::from_euler_yxz;

    const MS: i64 = 1_000_000;

    /// A still head looking at the screen, ticked every 33 ms from `from_ms` until `to_ms`.
    fn hold_still(c: &mut Calibration, from_ms: i64, to_ms: i64) -> Tick {
        let mut tick = Tick::Nothing;
        for ms in (from_ms..to_ms).step_by(33) {
            tick = c.tick(Some(&pose(Quat::IDENTITY, [0.0, 0.0, 60.0], ms)), ms * MS);
            assert_eq!(c.lock_on() == 1.0, c.centre().is_some(), "1 means a centre, at {ms} ms");
        }
        tick
    }

    #[test]
    fn the_lock_fills_while_the_head_is_still_and_is_one_once_there_is_a_centre() {
        let mut c = Calibration::new(None);
        assert_eq!(c.lock_on(), 0.0);
        hold_still(&mut c, 0, 760);
        assert_near(c.lock_on(), 759.0 / 1500.0, "half way");
        hold_still(&mut c, 759, 1500);
        assert_eq!(c.centre(), None);
        assert_eq!(c.lock_on(), 1485.0f64.min(1500.0 * NEARLY_LOCKED) / 1500.0);
        hold_still(&mut c, 1518, 1519);
        assert_eq!(c.lock_on(), 1.0);
        c.tick(None, 60_000 * MS);
        assert_eq!(c.lock_on(), 1.0, "a centre stays with the head gone");
        c.forget_centre();
        assert_eq!(c.lock_on(), 0.0);
        c.restore(Centre::at(&pose(Quat::IDENTITY, [0.0, 0.0, 60.0], 0)));
        assert_eq!(c.lock_on(), 1.0, "a kept centre needs no lock");
    }

    #[test]
    fn a_moving_head_starts_the_lock_again() {
        let mut c = Calibration::new(None);
        hold_still(&mut c, 0, 1000);
        assert!(c.lock_on() > 0.6);
        for i in 0..20 {
            let ms = 1000 + i * 33;
            c.tick(Some(&pose(from_euler_yxz(i as f64, 0.0, 0.0), [0.0, 0.0, 60.0], ms)), ms * MS);
        }
        assert_eq!(c.lock_on(), 0.0);
    }

    #[test]
    fn a_frame_without_the_head_leaves_the_lock_and_a_head_gone_empties_it() {
        let mut c = Calibration::new(None);
        hold_still(&mut c, 0, 1000);
        let was = c.lock_on();
        c.tick(None, 1030 * MS);
        assert_eq!(c.lock_on(), was, "one frame missed");
        c.tick(None, 1600 * MS);
        assert_eq!(c.lock_on(), 0.0, "the head gone");
        c.tick(Some(&pose(Quat::IDENTITY, [0.0, 0.0, 60.0], 1700)), 1700 * MS);
        assert_eq!(c.lock_on(), 0.0, "back, and starting again");
    }

    #[test]
    fn a_press_locks_at_once() {
        let mut c = Calibration::new(None);
        c.press(0);
        c.tick(Some(&pose(Quat::IDENTITY, [0.0, 0.0, 60.0], 10)), 10 * MS);
        assert_eq!(c.lock_on(), 1.0);
    }

    /// A tracked pose captured at `at_ms`.
    fn pose(quat: Quat, [x, y, z]: [f64; 3], at_ms: i64) -> Pose {
        Pose { x, y, z, quat, capture_ns: at_ms * MS, ..Pose::ZERO }.with_euler_from_quat()
    }

    fn assert_near(got: f64, want: f64, what: &str) {
        assert!((got - want).abs() < 1e-3, "{what}: got {got}, want {want}");
    }

    fn assert_zero(p: &Pose) {
        for (v, what) in [(p.x, "x"), (p.y, "y"), (p.z, "z"), (p.yaw, "yaw"), (p.pitch, "pitch"), (p.roll, "roll")] {
            assert_near(v, 0.0, what);
        }
    }

    /// A camera turned 40 degrees and pitched 30 sees a level head facing the screen as
    /// this rotation.
    fn camera_view() -> Quat {
        from_euler_yxz(40.0, 30.0, 0.0).inverse()
    }

    #[test]
    fn a_press_makes_the_next_tracked_frame_the_centre() {
        let mut c = Calibration::new(None);
        assert_eq!(c.tick(Some(&pose(Quat::IDENTITY, [0.0, 0.0, 60.0], 990)), 1000 * MS), Tick::Nothing);
        c.press(1000 * MS);
        let raw = pose(camera_view(), [4.0, -9.0, 55.0], 1020);
        assert_eq!(c.tick(Some(&raw), 1030 * MS), Tick::Recentered);
        assert_zero(&c.apply(&raw));
        assert_eq!(c.tick(Some(&pose(Quat::IDENTITY, [0.0; 3], 1050)), 1060 * MS), Tick::Nothing, "the press was used up");
        assert_eq!(c.centre(), Some(&Centre::at(&raw)));
    }

    #[test]
    fn a_pose_captured_before_the_press_is_not_its_centre() {
        let mut c = Calibration::new(None);
        c.press(1000 * MS);
        assert_eq!(c.tick(Some(&pose(Quat::IDENTITY, [0.0, 0.0, 60.0], 980)), 1010 * MS), Tick::Nothing);
        assert_eq!(c.centre(), None);
        let raw = pose(camera_view(), [4.0, -9.0, 55.0], 1015);
        assert_eq!(c.tick(Some(&raw), 1040 * MS), Tick::Recentered);
        assert_eq!(c.centre(), Some(&Centre::at(&raw)));
    }

    #[test]
    fn a_press_waiting_through_a_restart_takes_the_first_frame_after_it() {
        let still = crate::headlock::Signals { motion: 0.0, flow: None, distance_cm: Some(60.0) };
        let mut output = crate::output::Output::webcam_default();
        output.calibration.press(1000 * MS);
        let early = pose(Quat::IDENTITY, [0.0, 0.0, 60.0], 990);
        assert_eq!(output.step(Some(&early), Some(&still), 1010 * MS).0, Tick::Nothing, "captured before the press");
        output.restart();
        let raw = pose(camera_view(), [4.0, -9.0, 55.0], 1040);
        assert_eq!(output.step(Some(&raw), Some(&still), 1050 * MS).0, Tick::Recentered);
        assert_eq!(output.calibration.centre(), Some(&Centre::at(&raw.eye_anchored(crate::output::EYE_UP_CM, crate::output::EYE_FORWARD_CM))));
    }

    #[test]
    fn a_press_with_no_tracked_frame_in_time_is_dropped() {
        let mut c = Calibration::new(None);
        c.press(1000 * MS);
        assert_eq!(c.tick(None, 1100 * MS), Tick::Nothing);
        assert_eq!(c.tick(None, 3500 * MS), Tick::Nothing);
        assert_eq!(c.tick(None, 3501 * MS), Tick::Missed);
        let raw = pose(camera_view(), [4.0, -9.0, 55.0], 1290);
        assert_eq!(c.tick(Some(&raw), 1300 * MS), Tick::Nothing, "a press made while the face was lost is not applied later");
        assert_eq!(c.centre(), None);
    }

    #[test]
    fn a_frame_captured_in_the_window_counts_even_if_the_tracker_finishes_late() {
        let mut c = Calibration::new(None);
        c.press(1000 * MS);
        let raw = pose(camera_view(), [4.0, -9.0, 55.0], 1060);
        assert_eq!(c.tick(Some(&raw), 1300 * MS), Tick::Recentered);
        assert_eq!(c.centre(), Some(&Centre::at(&raw)));
    }

    #[test]
    fn a_press_waits_for_frames_that_come_late() {
        let mut c = Calibration::new(None);
        c.press(1000 * MS);
        // Frames a second and more late: one captured before the press, then one in its window.
        assert_eq!(c.tick(Some(&pose(camera_view(), [4.0, -9.0, 55.0], 300)), 1300 * MS), Tick::Nothing);
        assert_eq!(c.tick(Some(&pose(camera_view(), [4.0, -9.0, 55.0], 1100)), 2400 * MS), Tick::Recentered);
    }

    #[test]
    fn a_tracked_frame_after_the_window_does_not_take_the_press() {
        let mut c = Calibration::new(None);
        c.press(1000 * MS);
        assert_eq!(c.tick(Some(&pose(camera_view(), [4.0, -9.0, 55.0], 1380)), 1400 * MS), Tick::Missed);
        assert_eq!(c.centre(), None);
    }

    /// Ticks `c` with a frame every 33 ms from `t` ms for `ms` ms, the head at `quat_at(t)`,
    /// and returns the time after the last one with each tick's result.
    fn frames(c: &mut Calibration, mut t: i64, ms: i64, quat_at: impl Fn(i64) -> Quat) -> (i64, Vec<(i64, Tick)>) {
        let end = t + ms;
        let mut ticks = Vec::new();
        while t < end {
            ticks.push((t, c.tick(Some(&pose(quat_at(t), [0.0, 0.0, 60.0], t)), t * MS)));
            t += 33;
        }
        (t, ticks)
    }

    fn recentered_at(ticks: &[(i64, Tick)]) -> Vec<i64> {
        ticks.iter().filter(|(_, tick)| *tick == Tick::Recentered).map(|(t, _)| *t).collect()
    }

    #[test]
    fn with_no_centre_a_head_held_still_for_the_hold_becomes_the_centre_once() {
        let mut c = Calibration::new(None);
        let (_, ticks) = frames(&mut c, 0, 5000, |_| camera_view());
        let at = recentered_at(&ticks);
        assert_eq!(at.len(), 1, "one centre, taken once: {at:?}");
        assert!((1500..1540).contains(&at[0]), "taken after the hold, at {}", at[0]);
        let still = pose(camera_view(), [0.0, 0.0, 60.0], 0);
        assert_eq!(c.centre(), Some(&Centre::at(&still)));
    }

    #[test]
    fn a_head_turning_takes_no_centre_and_the_hold_starts_when_it_stops() {
        let mut c = Calibration::new(None);
        // 20 degrees a second, well over the still rate.
        let turning = |t: i64| camera_view() * from_euler_yxz(t as f64 * 0.02, 0.0, 0.0);
        let (t, ticks) = frames(&mut c, 0, 4000, turning);
        assert!(recentered_at(&ticks).is_empty(), "a turning head is not still");
        let stopped = turning(t);
        let (_, ticks) = frames(&mut c, t, 3000, |_| stopped);
        let at = recentered_at(&ticks);
        assert_eq!(at.len(), 1);
        assert!(at[0] - t >= 1500, "the hold counts from the stop: {} ms after it", at[0] - t);
    }

    #[test]
    fn a_lost_face_starts_the_hold_again() {
        let mut c = Calibration::new(None);
        let (t, ticks) = frames(&mut c, 0, 1200, |_| camera_view());
        assert!(recentered_at(&ticks).is_empty());
        let back = t + 2000;
        let (_, ticks) = frames(&mut c, back, 2000, |_| camera_view());
        let at = recentered_at(&ticks);
        assert_eq!(at.len(), 1);
        assert!(at[0] - back >= 1500, "the time before the loss did not count: {} ms after it", at[0] - back);
    }

    #[test]
    fn with_a_centre_a_still_head_or_a_face_found_again_recenters_nothing() {
        let mut c = Calibration::new(None);
        c.press(0);
        assert_eq!(c.tick(Some(&pose(camera_view(), [0.0, 0.0, 60.0], 0)), 0), Tick::Recentered);
        let centre = c.centre().cloned();
        let (t, ticks) = frames(&mut c, 33, 5000, |_| Quat::IDENTITY);
        assert!(recentered_at(&ticks).is_empty());
        let (_, ticks) = frames(&mut c, t + 12_000, 5000, |_| from_euler_yxz(10.0, 5.0, 0.0));
        assert!(recentered_at(&ticks).is_empty());
        assert_eq!(c.centre().cloned(), centre, "the centre stayed");

        let mut kept = Calibration::new(centre.clone());
        let (_, ticks) = frames(&mut kept, 0, 5000, |_| Quat::IDENTITY);
        assert!(recentered_at(&ticks).is_empty(), "a centre handed over is kept, not retaken");
    }

    #[test]
    fn a_restored_centre_stands_and_a_press_made_before_it_still_lands() {
        let kept = Centre::at(&pose(camera_view(), [4.0, -9.0, 55.0], 0));
        let mut c = Calibration::new(None);
        c.restore(kept.clone());
        let (_, ticks) = frames(&mut c, 0, 3000, |_| Quat::IDENTITY);
        assert!(recentered_at(&ticks).is_empty(), "a restored centre is not retaken when the head holds still");
        assert_eq!(c.centre(), Some(&kept));

        let mut c = Calibration::new(None);
        c.press(1000 * MS);
        c.restore(kept.clone());
        let raw = pose(Quat::IDENTITY, [1.0, 2.0, 60.0], 1020);
        assert_eq!(c.tick(Some(&raw), 1030 * MS), Tick::Recentered);
        assert_eq!(c.centre(), Some(&Centre::at(&raw)));
    }

    #[test]
    fn a_centre_written_out_and_read_back_places_the_head_as_before() {
        let taken = Centre::at(&pose(camera_view(), [4.0, -9.0, 55.0], 0));
        let back: Centre = serde_json::from_str(&serde_json::to_string(&taken).unwrap()).unwrap();
        assert_eq!(back, taken);
        let later = pose(from_euler_yxz(52.0, 21.0, 4.0), [7.0, -3.0, 49.0], 900);
        assert_eq!(Calibration::new(Some(back)).apply(&later), Calibration::new(Some(taken)).apply(&later));
    }

    #[test]
    fn before_the_first_centre_position_is_zero_and_rotation_is_the_cameras_view() {
        let c = Calibration::new(None);
        let view = from_euler_yxz(12.0, -7.0, 3.0);
        let out = c.apply(&pose(view, [4.0, -9.0, 55.0], 0));
        assert_eq!((out.x, out.y, out.z), (0.0, 0.0, 0.0));
        let (yaw, pitch, roll) = crate::quat::to_euler_yxz(view);
        assert_near(out.yaw, yaw, "yaw");
        assert_near(out.pitch, pitch, "pitch");
        assert_near(out.roll, roll, "roll");
        assert_eq!(out.quat, view);
    }

    /// A centre taken with the camera turned 40 degrees and pitched 30, and a level head.
    fn centred_on_a_level_head() -> Calibration {
        let mut c = Calibration::new(None);
        c.press(0);
        assert_eq!(c.tick(Some(&pose(camera_view(), [3.0, -12.0, 60.0], 0)), 0), Tick::Recentered);
        c
    }

    #[test]
    fn a_head_turning_from_the_centre_reads_as_pure_yaw() {
        let c = centred_on_a_level_head();
        let turned = camera_view() * from_euler_yxz(20.0, 0.0, 0.0);
        let out = c.apply(&pose(turned, [3.0, -12.0, 60.0], 100));
        assert_near(out.yaw, 20.0, "yaw");
        assert_near(out.pitch, 0.0, "pitch");
        assert_near(out.roll, 0.0, "roll");
    }

    /// The head's own axes in the camera's frame: columns of its rotation.
    fn axis(q: Quat, column: usize) -> [f64; 3] {
        let m = q.to_rotation_matrix().map(f64::from);
        [m[column * 3], m[column * 3 + 1], m[column * 3 + 2]]
    }

    fn moved(p: [f64; 3], along: [f64; 3], by: f64) -> [f64; 3] {
        [p[0] + along[0] * by, p[1] + along[1] * by, p[2] + along[2] * by]
    }

    #[test]
    fn with_a_pitched_and_turned_camera_a_lean_along_the_screen_stays_on_its_axis() {
        let c = centred_on_a_level_head();
        let forward = c.apply(&pose(camera_view(), moved([3.0, -12.0, 60.0], axis(camera_view(), 2), -10.0), 100));
        assert_near(forward.x, 0.0, "forward lean, x");
        assert_near(forward.y, 0.0, "forward lean, y");
        assert_near(forward.z, -10.0, "forward lean, z");
        let side = c.apply(&pose(camera_view(), moved([3.0, -12.0, 60.0], axis(camera_view(), 0), 6.0), 100));
        assert_near(side.x, 6.0, "side lean, x");
        assert_near(side.y, 0.0, "side lean, y");
        assert_near(side.z, 0.0, "side lean, z");
    }

    #[test]
    fn a_head_tipped_down_at_the_press_turns_a_quarter_of_a_forward_lean_into_up() {
        let mut c = Calibration::new(None);
        c.press(0);
        let tipped = from_euler_yxz(0.0, -15.0, 0.0);
        assert_eq!(c.tick(Some(&pose(tipped, [0.0, 0.0, 60.0], 0)), 0), Tick::Recentered);
        let out = c.apply(&pose(tipped, [0.0, 0.0, 50.0], 100));
        assert_near(out.x, 0.0, "x");
        assert_near(out.y, 10.0 * 15f64.to_radians().sin(), "up");
        assert_near(out.z, -10.0 * 15f64.to_radians().cos(), "forward");
    }

    #[test]
    fn a_head_rolled_at_the_press_does_not_tip_a_lean_with_a_turned_camera() {
        let mut c = Calibration::new(None);
        c.press(0);
        let rolled = camera_view() * from_euler_yxz(0.0, 0.0, 10.0);
        assert_eq!(c.tick(Some(&pose(rolled, [3.0, -12.0, 60.0], 0)), 0), Tick::Recentered);
        let forward = c.apply(&pose(rolled, moved([3.0, -12.0, 60.0], axis(camera_view(), 2), -10.0), 100));
        assert_near(forward.x, 0.0, "forward lean, x");
        assert_near(forward.y, 0.0, "forward lean, y");
        assert_near(forward.z, -10.0, "forward lean, z");
        let side = c.apply(&pose(rolled, moved([3.0, -12.0, 60.0], axis(camera_view(), 0), 6.0), 100));
        assert_near(side.x, 6.0, "side lean, x");
        assert_near(side.y, 0.0, "side lean, y");
    }

    #[test]
    fn a_turning_head_moves_its_eyes_level_with_a_pitched_camera() {
        let c = {
            let mut c = Calibration::new(None);
            c.press(0);
            let neutral = pose(camera_view(), [3.0, -12.0, 60.0], 0).eye_anchored(3.5, 2.5);
            assert_eq!(c.tick(Some(&neutral), 0), Tick::Recentered);
            c
        };
        let turned = pose(camera_view() * from_euler_yxz(20.0, 0.0, 0.0), [3.0, -12.0, 60.0], 100).eye_anchored(3.5, 2.5);
        let out = c.apply(&turned);
        assert_near(out.yaw, 20.0, "yaw");
        assert_near(out.y, 0.0, "the eyes' height");
        assert!(out.x.abs() > 0.5, "the eyes moved sideways, {}", out.x);
    }

    #[test]
    fn a_centre_handed_to_a_new_calibration_is_used_from_its_first_frame() {
        let neutral = pose(camera_view(), [4.0, -9.0, 55.0], 0);
        let mut first = Calibration::new(None);
        first.press(0);
        assert_eq!(first.tick(Some(&neutral), 0), Tick::Recentered);
        let kept = first.centre().cloned();
        assert!(kept.is_some());

        let mut next = Calibration::new(kept.clone());
        assert_eq!(next.tick(Some(&neutral), 0), Tick::Nothing);
        assert_zero(&next.apply(&neutral));
        assert_eq!(next.centre().cloned(), kept);

        let none = Calibration::new(None);
        assert_eq!(none.centre(), None);
        let out = none.apply(&neutral);
        assert_eq!((out.x, out.y, out.z), (0.0, 0.0, 0.0));
        assert_near(out.pitch, neutral.pitch, "pitch");
    }

    /// The camera's up in its own frame, for a camera that sees a level head as `view`.
    fn up_of(view: Quat) -> [f64; 3] {
        let m = view.to_rotation_matrix().map(f64::from);
        [m[3], m[4], m[5]]
    }

    /// A centre taken with the camera of [`camera_view`], its up known, on a head pitched
    /// `head_pitch` degrees in the world.
    fn levelled_on(head_pitch: f64) -> (Calibration, Quat) {
        let mut c = Calibration::new(None);
        c.set_camera_up(Some(up_of(camera_view())));
        c.press(0);
        let head = from_euler_yxz(0.0, head_pitch, 0.0);
        assert_eq!(c.tick(Some(&pose(camera_view() * head, [3.0, -12.0, 60.0], 0)), 0), Tick::Recentered);
        (c, head)
    }

    #[test]
    fn levelled_or_not_a_head_tipped_down_at_the_centre_turning_about_its_own_up_reads_as_pure_yaw() {
        let (c, head) = levelled_on(-20.0);
        let mut plain = Calibration::new(None);
        plain.press(0);
        plain.tick(Some(&pose(camera_view() * head, [3.0, -12.0, 60.0], 0)), 0);
        let turned = head * from_euler_yxz(30.0, 0.0, 0.0);
        for (c, what) in [(&c, "levelled"), (&plain, "not levelled")] {
            let out = c.apply(&pose(camera_view() * turned, [3.0, -12.0, 60.0], 100));
            assert_near(out.yaw, 30.0, &format!("{what}: yaw"));
            assert_near(out.pitch, 0.0, &format!("{what}: pitch"));
            assert_near(out.roll, 0.0, &format!("{what}: roll"));
        }
    }

    #[test]
    fn the_cameras_tilt_measured_well_badly_or_not_at_all_does_not_reach_the_rotation() {
        let head = from_euler_yxz(0.0, -20.0, 0.0);
        let read = |up: Option<[f64; 3]>| {
            let mut c = Calibration::new(None);
            c.set_camera_up(up);
            c.press(0);
            c.tick(Some(&pose(camera_view() * head, [3.0, -12.0, 60.0], 0)), 0);
            [(40.0, 0.0, 0.0), (0.0, -15.0, 0.0), (-30.0, 10.0, 5.0)].map(|(y, p, r)| c.apply(&pose(camera_view() * head * from_euler_yxz(y, p, r), [3.0, -12.0, 60.0], 100)))
        };
        let measured = read(Some(up_of(camera_view())));
        let off_by_12 = read(Some(up_of(camera_view() * from_euler_yxz(0.0, 12.0, 0.0))));
        for other in [read(None), off_by_12] {
            for (a, b) in measured.iter().zip(other.iter()) {
                assert_near(a.yaw, b.yaw, "yaw");
                assert_near(a.pitch, b.pitch, "pitch");
                assert_near(a.roll, b.roll, "roll");
            }
        }
    }

    #[test]
    fn levelled_a_nod_from_the_centre_reads_as_pure_pitch_and_a_turn_then_nod_as_both() {
        let (c, head) = levelled_on(-20.0);
        let nodded = head * from_euler_yxz(0.0, -15.0, 0.0);
        let out = c.apply(&pose(camera_view() * nodded, [3.0, -12.0, 60.0], 100));
        assert_near(out.yaw, 0.0, "yaw");
        assert_near(out.pitch, -15.0, "pitch");
        assert_near(out.roll, 0.0, "roll");
        let both = head * from_euler_yxz(25.0, -15.0, 0.0);
        let out = c.apply(&pose(camera_view() * both, [3.0, -12.0, 60.0], 100));
        assert_near(out.yaw, 25.0, "yaw");
        assert_near(out.pitch, -15.0, "pitch");
        assert_near(out.roll, 0.0, "roll");
    }

    #[test]
    fn levelled_the_centre_itself_reads_zero_and_a_lean_toward_the_screen_is_forward() {
        let (c, head) = levelled_on(-20.0);
        let at = c.apply(&pose(camera_view() * head, [3.0, -12.0, 60.0], 100));
        assert_zero(&at);
        // Forward along the level frame: the world's -z, seen by the camera.
        let fwd = {
            let m = camera_view().to_rotation_matrix().map(f64::from);
            [m[6], m[7], m[8]]
        };
        let out = c.apply(&pose(camera_view() * head, moved([3.0, -12.0, 60.0], fwd, -10.0), 100));
        assert_near(out.x, 0.0, "x");
        assert_near(out.y, 0.0, "y");
        assert_near(out.z, -10.0, "z");
    }

    #[test]
    fn an_up_given_after_the_centre_levels_it_and_none_puts_it_back() {
        let mut c = centred_on_a_level_head();
        let plain = c.centre().cloned().unwrap();
        assert!(!plain.is_level());
        assert!(c.set_camera_up(Some(up_of(camera_view()))), "the centre changed");
        assert!(c.centre().unwrap().is_level());
        assert_eq!(c.centre(), Some(&plain.levelled(up_of(camera_view()))));
        assert!(c.set_camera_up(None));
        assert_eq!(c.centre(), Some(&plain), "unlevelled, the centre is the one taken");
        assert!(!Calibration::new(None).set_camera_up(Some([0.0, 1.0, 0.0])), "no centre, nothing changed");
    }

    #[test]
    fn levelled_on_a_level_head_the_output_is_as_before() {
        let c = centred_on_a_level_head();
        let mut l = centred_on_a_level_head();
        l.set_camera_up(Some(up_of(camera_view())));
        let later = pose(camera_view() * from_euler_yxz(25.0, -10.0, 4.0), [5.0, -9.0, 52.0], 100);
        let (a, b) = (c.apply(&later), l.apply(&later));
        for (u, v, what) in [(a.yaw, b.yaw, "yaw"), (a.pitch, b.pitch, "pitch"), (a.roll, b.roll, "roll"), (a.x, b.x, "x"), (a.y, b.y, "y"), (a.z, b.z, "z")] {
            assert_near(v, u, what);
        }
    }

    #[test]
    fn a_kept_centre_restored_with_the_up_known_is_levelled() {
        let kept = Centre::at(&pose(camera_view(), [4.0, -9.0, 55.0], 0));
        let mut c = Calibration::new(None);
        c.set_camera_up(Some(up_of(camera_view())));
        c.restore(kept.clone());
        assert_eq!(c.centre(), Some(&kept.levelled(up_of(camera_view()))));
    }

    #[test]
    fn a_levelled_centre_restored_with_no_up_known_reads_as_one_taken_here() {
        let plain = Centre::at(&pose(camera_view(), [4.0, -9.0, 55.0], 0));
        let n = (0.2f64 * 0.2 + 0.81 + 0.35 * 0.35).sqrt();
        let tipped = [0.2 / n, 0.9 / n, -0.35 / n];
        let mut c = Calibration::new(None);
        c.restore(plain.levelled(tipped));
        assert!(!c.centre().unwrap().is_level());
        let later = pose(camera_view() * from_euler_yxz(25.0, -10.0, 4.0), [5.0, -9.0, 52.0], 100);
        let (a, b) = (Calibration::new(Some(plain)).apply(&later), c.apply(&later));
        for (u, v, what) in [(a.yaw, b.yaw, "yaw"), (a.pitch, b.pitch, "pitch"), (a.roll, b.roll, "roll"), (a.x, b.x, "x"), (a.y, b.y, "y"), (a.z, b.z, "z")] {
            assert_near(v, u, what);
        }
    }
}
