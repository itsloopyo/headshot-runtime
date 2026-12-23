// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! What a host of the tracker keeps for its app between frames, and how a frame's pose becomes
//! what the app is sent: a recenter asked for, a field of view asked for, a kept centre given,
//! and the first pose from a new centre marked. The browser's tracker (crates/headshot-wasm),
//! the native tracker (crates/headshot-native) and the Vision pipeline (crates/headshot-ffi)
//! each run their frames through a [`Publisher`].

use serde_json::{json, Value};

use crate::calibration::{Centre, Tick, PRESS_GIVE_UP_NS};
use crate::camera_fov::{fov_from_measured, listed_fov, DEFAULT_FOV_DEG};
use crate::camera_tilt::CameraTilt;
use crate::headlock::Signals;
use crate::kept::{read_kept, read_kept_at_any_fov, write_kept};
use crate::output::Output;
use crate::pose::Pose;
use crate::smoothing::Engine;

/// Older than this, a frame or pose is let go while fresher ones are coming: the head it shows is gone. (A frame is read
/// in some 15 to 60 ms; a camera that hands over a frame later than this, or a tracker held up for longer, would put a
/// head on the screen that is no longer there.) The view holds the last fresh pose instead, and the frames and poses
/// let go are counted in the status (`late_frames`, `late_poses`). But when none has been fresh for as long (the
/// machine held up: a camera late for seconds on a Mac short of memory was measured), each is used however old: a view
/// that follows the head late is better than one that stops. (As the page does: packages/headshot/src/fresh.ts.)
pub const STALE_NS: i64 = 300_000_000;

/// When the last fresh frame or pose came, before any has: long enough ago that nothing is let go.
pub const NEVER_FRESH: i64 = i64::MIN / 2;

/// Whether what is `age_ns` old is let go, the last fresh one having come at `fresh_ns` (see [`STALE_NS`];
/// [`NEVER_FRESH`] before any).
pub fn let_go(age_ns: i64, now: i64, fresh_ns: i64) -> bool {
    age_ns > STALE_NS && now - fresh_ns < STALE_NS
}

/// Fails for a field of view a line asks for that is not over 0 and under 180 degrees.
pub fn check_fov(fov_deg: f64) -> Result<(), String> {
    if fov_deg.is_finite() && fov_deg > 0.0 && fov_deg < 180.0 {
        Ok(())
    } else {
        Err(format!("a field of view of {fov_deg} degrees: it is between 0 and 180"))
    }
}

/// Fails for a smoothing amount, headlockMoves or afterHeadlock a host asks for that is not from 0 to 1 (NaN among them).
pub fn check_smoothing(amount: f64, headlock_moves: f64, after_headlock: f64) -> Result<(), String> {
    if [amount, headlock_moves, after_headlock].iter().all(|v| (0.0..=1.0).contains(v)) {
        Ok(())
    } else {
        Err(String::from("a smoothing amount, headlockMoves or afterHeadlock that is not from 0 to 1"))
    }
}

/// A pose as a frame line carries it.
pub fn pose_json(p: &Pose, recentered: bool) -> Value {
    json!({
        "x": p.x, "y": p.y, "z": p.z, "yaw": p.yaw, "pitch": p.pitch, "roll": p.roll,
        "qw": p.quat.w, "qx": p.quat.x, "qy": p.quat.y, "qz": p.quat.z,
        "captureMs": p.capture_ns as f64 / 1e6, "recentered": recentered,
    })
}

/// The `camera-tilt` line to the app, as the native tracker and the Vision pipeline write it: the camera measured, or why
/// it was not (never an `error` line, at which the app stops tracking: tracking goes on unlevelled).
pub fn camera_tilt_line(measured: Result<&CameraTilt, &str>) -> Value {
    match measured {
        Ok(tilt) => json!({
            "type": "camera-tilt",
            "rollDeg": tilt.roll_deg,
            "pitchDeg": tilt.pitch_deg,
            "fovDeg": tilt.fov_deg,
            "rollSdDeg": tilt.roll_sd_deg,
            "pitchSdDeg": tilt.pitch_sd_deg,
            "logFocalSd": tilt.log_focal_sd,
        }),
        Err(why) => json!({ "type": "camera-tilt", "error": why }),
    }
}

/// A frame's line to the app, as the native tracker and the Vision pipeline write it: `read`, whether the frame was read
/// and its pose sent; `status`, the host's status object; `sent_ms`, the moment of writing on the host's clock, which the
/// app puts on its own. `sentWallMs` is the same moment on the wall clock, which the app shares: by it the app knows how
/// long the line took to come.
pub fn frame_line(published: &Published, read: bool, tracking: bool, status: Value, sent_ms: f64) -> Value {
    let pose = published.pose.map(|p| pose_json(&p, published.recentered));
    let wall_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("the wall clock is after 1970").as_secs_f64() * 1000.0;
    json!({ "type": "frame", "read": read, "pose": pose, "centre": published.centre(), "kept": published.kept, "lockOn": published.lock_on, "tracking": tracking, "status": status, "sentMs": sent_ms, "sentWallMs": wall_ms })
}

/// What a frame came to for the app.
pub struct Published {
    pub tick: Tick,
    /// The pose to send, centred and smoothed.
    pub pose: Option<Pose>,
    /// The centre taken at this frame, written to be given back in a later session.
    pub kept: Option<String>,
    /// The field of view in use was asked for, or is found again, since `kept` was last given, and the centre stood: an
    /// app that keeps centres by the field of view it asks for has none under this one.
    pub kept_for_fov: bool,
    /// The pose is the first from a centre taken or given.
    pub recentered: bool,
    /// How near the tracker is to its first centre, 1 once there is one ([`crate::calibration::Calibration::lock_on`]).
    pub lock_on: f64,
}

impl Published {
    /// What happened to the centre, as the app is told: "taken", "missed" or nothing.
    pub fn centre(&self) -> Option<&'static str> {
        match self.tick {
            Tick::Nothing => None,
            Tick::Recentered => Some("taken"),
            Tick::Missed => Some("missed"),
        }
    }
}

/// Where the field of view the poses are read at is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FovSource {
    /// The app asked for it ([`Publisher::new`], [`Publisher::ask_fov`]).
    Asked,
    /// The camera's maker lists it.
    Listed,
    /// Measured from the camera's picture, in this session or an earlier one ([`Publisher::give_measured_fov`]).
    Measured,
    /// Nothing is known of the camera: [`DEFAULT_FOV_DEG`].
    Default,
}

/// The camera's field of view, as the app is told of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FovState {
    /// The diagonal field of view the next frame's pose is read at, in degrees.
    pub fov_deg: f64,
    pub source: FovSource,
    /// What was measured for this camera, in this session or handed over from an earlier one, for the
    /// app to keep and hand over next time. Also given while one asked for or listed is in use.
    pub measured_fov_deg: Option<f64>,
}

/// A host's state between frames for its app, around the [`Output`] its poses go through.
pub struct Publisher {
    pub output: Output,
    /// When a recenter was asked for, until a frame takes it.
    press: Option<i64>,
    /// The field of view the next frame is to be read at, when it is another, and whether the
    /// centre stands through the change.
    fov: Option<(f64, Centres)>,
    /// The field of view the tracker is at, and the one it will be once `fov` is taken up.
    fov_now: f64,
    fov_next: f64,
    /// The field of view is found from the camera, and not the app's.
    finds_fov: bool,
    /// The camera open, and the best that is known of its field of view.
    camera: Option<String>,
    camera_fov: f64,
    /// Its maker lists its field of view, so no measurement takes its place.
    listed: bool,
    /// Its field of view has been measured in this session.
    fov_measured: bool,
    /// The one measured for it, or handed over from an earlier session (`measured_given`).
    measured: Option<f64>,
    measured_given: bool,
    /// A kept centre given and the field of view it is on, taken up by the next frame, and whether the first pose from a new
    /// centre (given, or taken with its pose let go as too old) is yet to be published.
    restore: Option<(Centre, f64)>,
    restored: bool,
    /// The centre was levelled anew, moved to a field of view found, or stood as the field of view in use was asked for
    /// or found, since it was last written out: the next pose's line carries it to keep.
    rekeep: bool,
    /// It stood as the field of view was asked for or found ([`Published::kept_for_fov`]).
    rekeep_for_fov: bool,
    /// Poses let go as too old by the time they were read.
    late_poses: u64,
    /// When the last fresh pose was read, or [`NEVER_FRESH`] before any.
    fresh_pose_ns: i64,
}

/// What a new field of view does to the centre.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Centres {
    Go,
    Stand,
}

impl Publisher {
    /// For a tracker at [`DEFAULT_FOV_DEG`], with the webcam trackers' smoothing, that finds the
    /// camera's field of view: the one its maker lists ([`Publisher::camera_opened`]), or else the
    /// one measured with its tilt ([`Publisher::set_camera_tilt`]). The centre stands as it is
    /// found, and a kept centre may be of any field of view. [`Publisher::ask_fov`] ends that, and
    /// [`Publisher::find_fov`] goes back to it.
    pub fn finding_fov() -> Publisher {
        Publisher { finds_fov: true, ..Publisher::new(DEFAULT_FOV_DEG) }
    }

    /// For a tracker at `fov_deg`, with the webcam trackers' smoothing.
    pub fn new(fov_deg: f64) -> Publisher {
        Publisher {
            output: Output::webcam_default(),
            press: None,
            fov: None,
            fov_now: fov_deg,
            fov_next: fov_deg,
            finds_fov: false,
            camera: None,
            camera_fov: DEFAULT_FOV_DEG,
            listed: false,
            fov_measured: false,
            measured: None,
            measured_given: false,
            restore: None,
            restored: false,
            rekeep: false,
            rekeep_for_fov: false,
            late_poses: 0,
            fresh_pose_ns: NEVER_FRESH,
        }
    }

    /// Makes the next tracked frame the centre, if one comes within a quarter of a second of `at_ns`.
    pub fn recenter(&mut self, at_ns: i64) {
        self.press = Some(at_ns);
    }

    /// When a recenter not yet answered is given up ([`PRESS_GIVE_UP_NS`] after it was asked for), if
    /// one is waiting: a host whose frames may stop wakes then for [`Publisher::recenter_missed`].
    pub fn recenter_deadline_ns(&self) -> Option<i64> {
        self.press.or(self.output.calibration.pressed_ns()).map(|at| at + PRESS_GIVE_UP_NS)
    }

    /// With no frame to publish at `now_ns`: drops a recenter past its deadline and returns when it
    /// was asked for. No later frame answers it. Where frames come, [`Publisher::publish`] says a
    /// recenter was missed ([`Tick::Missed`]), and this has none left to say.
    pub fn recenter_missed(&mut self, now_ns: i64) -> Option<i64> {
        if let Some(at) = self.press.take() {
            self.output.calibration.press(at);
        }
        self.output.calibration.give_up_press(now_ns)
    }

    /// A field of view for the next frame on. The pose is then on a new scale, so the centre goes;
    /// one already in use changes no scale, and the centre stands. It is then written out again with
    /// the next pose where the field of view was found until now, for an app that keeps centres by
    /// the field of view it asks for.
    pub fn ask_fov(&mut self, fov_deg: f64) {
        self.set_fov(fov_deg, false);
    }

    fn set_fov(&mut self, fov_deg: f64, found: bool) {
        let other = std::mem::replace(&mut self.finds_fov, found) != found;
        if fov_deg == self.fov_next {
            if other && (self.restore.is_some() || self.output.calibration.centre().is_some()) {
                (self.rekeep, self.rekeep_for_fov) = (true, true);
            }
            return;
        }
        self.change_fov(fov_deg, Centres::Go);
        // A kept centre is on the old scale: one not yet taken up is dropped, and the restart drops one that was.
        self.restore = None;
        self.restored = false;
        (self.rekeep, self.rekeep_for_fov) = (false, false);
    }

    /// Finds the camera's field of view again, after one asked for. The centre goes, unless the one
    /// found is the one asked for: it stands then, and is written out again as by [`Publisher::ask_fov`].
    pub fn find_fov(&mut self) {
        self.set_fov(self.camera_fov, true);
    }

    /// The camera with this id (or label, where that is what carries its USB ids) is open: a
    /// field of view found is the one its maker lists, or the last camera's if it is the same.
    pub fn camera_opened(&mut self, camera: &str) {
        if self.camera.as_deref() != Some(camera) {
            let first = self.camera.replace(String::from(camera)).is_none();
            let listed = listed_fov(camera);
            self.listed = listed.is_some();
            self.fov_measured = false;
            if !(first && self.measured_given) {
                (self.measured, self.measured_given) = (None, false);
            }
            self.found_fov(listed.map(|l| l.fov_deg).or(self.measured).unwrap_or(DEFAULT_FOV_DEG));
        }
    }

    /// A field of view measured for this camera in an earlier session
    /// ([`FovState::measured_fov_deg`]): used where it is to be found and the camera's maker lists
    /// none, with the centre moved to it. This session's first measurement takes its place, and one
    /// already made stands. One given before any camera is named is for the first.
    pub fn give_measured_fov(&mut self, fov_deg: f64) {
        if self.measured.is_none() || self.measured_given {
            self.measured_given = true;
            self.measured_fov(fov_deg);
        }
    }

    fn measured_fov(&mut self, fov_deg: f64) {
        self.measured = Some(fov_deg);
        if !self.listed {
            self.found_fov(fov_deg);
        }
    }

    /// The field of view from the next frame on, where it is from, and what was measured.
    pub fn fov(&self) -> FovState {
        let source = if !self.finds_fov {
            FovSource::Asked
        } else if self.listed {
            FovSource::Listed
        } else if self.measured.is_some() {
            FovSource::Measured
        } else {
            FovSource::Default
        };
        FovState { fov_deg: self.fov_next, source, measured_fov_deg: self.measured }
    }

    fn found_fov(&mut self, fov_deg: f64) {
        self.camera_fov = fov_deg;
        if self.finds_fov && fov_deg != self.fov_next {
            self.change_fov(fov_deg, Centres::Stand);
        }
    }

    fn change_fov(&mut self, fov_deg: f64, centres: Centres) {
        // (One asked for and not yet taken up still drops the centre.)
        let centres = if matches!(self.fov, Some((_, Centres::Go))) { Centres::Go } else { centres };
        self.fov = Some((fov_deg, centres));
        self.fov_next = fov_deg;
    }

    /// The poses come from another camera, which a centre taken on the last does not fit: it goes, and one given and not
    /// yet taken up with it.
    pub fn drop_centre(&mut self) {
        self.output.restart();
        self.restore = None;
        self.restored = false;
        (self.rekeep, self.rekeep_for_fov) = (false, false);
    }

    /// A centre kept from an earlier session, taken up by the next frame in place of this
    /// session's. It must have been taken at the field of view last asked for; while the field of
    /// view is found from the camera, one of any other is moved to it.
    pub fn give_centre(&mut self, kept: &str) -> Result<(), String> {
        self.restore = Some(if self.finds_fov { read_kept_at_any_fov(kept)? } else { (read_kept(kept, self.fov_next)?, self.fov_next) });
        Ok(())
    }

    /// The camera as measured from a frame of it ([`crate::camera_tilt::measure`]), or None to
    /// take it as level again. The centre there is levelled by it, and each one taken later;
    /// a centre changed so is written out again with the next pose, for the app to keep. The
    /// field of view measured with it is taken up from the next frame, where it is to be found
    /// and the camera's maker lists none. Only the first measurement of a camera gives it:
    /// measured again, as at a recenter, the camera may have been moved but not its lens, and
    /// the poses' depth would change a little each time. It stands through the camera being taken as
    /// level, until another is opened ([`Publisher::camera_opened`]) or
    /// [`Publisher::measure_fov_anew`].
    pub fn set_camera_tilt(&mut self, tilt: Option<&CameraTilt>) {
        self.set_camera_up(tilt.map(|t| t.up));
        if let Some(measured) = tilt.filter(|_| !self.fov_measured) {
            (self.fov_measured, self.measured_given) = (true, false);
            self.measured_fov(fov_from_measured(measured));
        }
    }

    /// A camera was started that the host has no id for, so it may be another than the last: the next
    /// tilt measured gives its field of view.
    pub fn measure_fov_anew(&mut self) {
        self.fov_measured = false;
    }

    /// As [`Publisher::set_camera_tilt`], from the camera's up in its own axes (x right, y down,
    /// z forward) however it is known: measured, from a device's gravity
    /// ([`crate::camera_tilt::up_from_device_gravity`]), or turned with its frames.
    pub fn set_camera_up(&mut self, up: Option<[f64; 3]>) {
        if self.output.calibration.set_camera_up(up.map(crate::camera_tilt::up_in_tracker)) {
            // (The pose moves for a head off the centre: the filters start from it, as at a centre taken.)
            self.output.restart_filters();
            self.rekeep = true;
        }
    }

    /// The smoothing a line asks for by its names, each amount from 0 to 1.
    pub fn set_line_smoothing(&mut self, filter: &str, amount: f64, headlock_moves: f64, after_headlock: f64, after_headlock_filter: Option<&str>) -> Result<(), String> {
        let (engine, after) = (Engine::from_name(filter)?, Engine::after_headlock_from_name(after_headlock_filter)?);
        check_smoothing(amount, headlock_moves, after_headlock)?;
        self.output.set_smoothing(engine, after, amount, headlock_moves, after_headlock).expect("after_headlock_from_name gives only filters that run after Headlock");
        Ok(())
    }

    /// Before a frame is read: takes up a kept centre given, and returns the field of view
    /// asked for or found since the last frame, which the host puts its tracker at (the filters
    /// have restarted for it, and the centre has gone, or moved for one found).
    pub fn begin_frame(&mut self) -> Option<f64> {
        let fov = self.fov.take().map(|(fov_deg, centres)| {
            match centres {
                Centres::Go => self.output.restart(),
                Centres::Stand => {
                    self.rekeep |= self.output.calibration.move_to_fov(self.fov_now, fov_deg);
                    self.output.restart_filters();
                }
            }
            self.fov_now = fov_deg;
            fov_deg
        });
        if let Some((centre, kept_deg)) = self.restore.take() {
            let moved = kept_deg != self.fov_now;
            let centre = if moved { centre.at_fov(kept_deg, self.fov_now) } else { centre };
            self.output.restore(centre.clone());
            self.restored = true;
            // Levelled as it was taken up: the app is given the levelled one to keep.
            self.rekeep |= moved || self.output.calibration.centre() != Some(&centre);
        }
        fov
    }

    /// After the tracker has read a frame: the recenter asked for meanwhile is pressed, and the
    /// tracked pose, with what the tracker saw of the face's motion, is centred and smoothed at
    /// `now_ns`. `fov_deg` is the tracker's, which a centre taken is kept at.
    pub fn publish(&mut self, tracked: Option<&Pose>, signals: Option<&Signals>, fov_deg: f64, now_ns: i64) -> Published {
        if let Some(at) = self.press.take() {
            self.output.calibration.press(at);
        }
        let pressed = self.output.calibration.pressed_ns();
        let (mut tick, pose) = self.output.step(tracked, signals, now_ns);
        // (The centre goes at the next frame, with the field of view asked for since this one began: a recenter waits
        // for it, and an app is not told to keep a centre about to go.)
        let goes = tick == Tick::Recentered && matches!(self.fov, Some((_, Centres::Go)));
        if goes {
            self.press = pressed;
            tick = Tick::Nothing;
        }
        let kept = match (tick, self.output.calibration.centre()) {
            (Tick::Recentered, Some(centre)) => Some(write_kept(centre, fov_deg)),
            // (A field of view changed since this frame began is the centre's from the next.)
            (_, Some(centre)) if self.rekeep && self.fov.is_none() && pose.is_some() => Some(write_kept(centre, fov_deg)),
            _ => None,
        };
        let kept_for_fov = kept.is_some() && self.fov.is_none() && self.rekeep_for_fov;
        if kept.is_some() && self.fov.is_none() {
            (self.rekeep, self.rekeep_for_fov) = (false, false);
        }
        // A centre taken supersedes one given and not yet drawn from.
        let recentered = goes || tick == Tick::Recentered || (pose.is_some() && self.restored);
        if recentered && pose.is_some() {
            self.restored = false;
        }
        Published { tick, pose, kept, kept_for_fov, recentered, lock_on: self.output.calibration.lock_on() }
    }

    /// Lets the pose go, and counts it, when it is older than [`STALE_NS`] at `now_ns` while
    /// fresher ones are coming (see [`let_go`]): the view holds the last one. Returns whether
    /// it was let go.
    pub fn let_go_late(&mut self, published: &mut Published, now_ns: i64) -> bool {
        let Some(p) = &published.pose else { return false };
        let age = now_ns - p.capture_ns;
        if age <= STALE_NS {
            self.fresh_pose_ns = now_ns;
        }
        if !let_go(age, now_ns, self.fresh_pose_ns) {
            return false;
        }
        self.late_poses += 1;
        // (The first pose from a new centre, let go: the next one sent is marked in its place. A field of view asked
        // for meanwhile drops the centre at the next frame.)
        self.restored |= published.recentered && !matches!(self.fov, Some((_, Centres::Go)));
        published.pose = None;
        true
    }

    /// Poses let go by [`Publisher::let_go_late`].
    pub fn late_poses(&self) -> u64 {
        self.late_poses
    }
}
