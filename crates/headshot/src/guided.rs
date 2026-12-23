// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The centre for a tracker that gives the head in a world frame whose Y axis is the true
//! vertical, and knows where its own camera is in that frame: ARKit, on a phone or tablet
//! stood before the player.
//!
//! A recenter is asked for and then waited on. While one is pending the app shows a prompt to
//! hold still ([`Guided::pending`]), and the centre is taken once the head has been still for
//! [`STILL_HOLD_S`], or [`PENDING_MAX_WAIT_S`] after it was asked for whatever the head is
//! doing, so that a head which never reads as still cannot hang it. A centre taken mid-turn
//! has the turn in it.
//!
//! A session starts in two stages: its first tracked frame is taken as the centre at once and
//! without a word, so there are poses to use from the start, and [`SESSION_START_GRACE_S`]
//! later a recenter is asked for, which takes the real one.
//!
//! The device moving asks for one too. The centre is taken in the geometry the device had
//! then, so once the camera has been moved past [`DEVICE_MOVED_DEG`] or [`DEVICE_MOVED_M`]
//! from where it was, by motion that was seen and went on for [`DEVICE_MOVED_SUSTAIN_S`]
//! (ARKit's slow drift never is), a recenter is asked for when it settles. A phone that knows
//! its place from a rotation sensor asks by its own rule instead ([`DeviceTrigger::Tipped`]).
//!
//! Rotation is read about the world's vertical: with q_c the head at the centre and θ its
//! heading (its twist about Y), the pose is Ry(-θ) · q · q_c⁻¹ · Ry(θ). A centre taken with
//! the head tipped down at the device does not then bend the yaw axis, and a turn about the
//! vertical is yaw alone. Position is the offset from the centre, turned by Ry(-θ) into the
//! frame the player faces.
//!
//! A tracker whose frame is not levelled by gravity, as one in the camera's own frame, gives
//! its up ([`Guided::set_camera_up`]). The pose is then L⁻¹ · q · q_c⁻¹ · L, with L the head
//! at the centre swung the least it can be until its up is that up (the levelling of
//! [`crate::calibration::Centre::levelled`]), and position is turned by L⁻¹. With up the
//! frame's Y, and the head at the centre not turned past level onto its back or front, this
//! is the reading above, which the tracker keeps while no up is given.

use crate::calibration::level_head;
use crate::fmath;
use crate::pose::Pose;
use crate::quat::{geodesic_deg, Quat};

/// The head is still under this rate, in degrees a second.
pub const PLAYER_STILL_MAX_DPS: f64 = 5.0;
/// The rate is the furthest the head got from where it was at the start of this window, over
/// the window's length. Frame to frame, a fraction of a degree of jitter at 60 frames a second
/// reads as tens of degrees a second, which held every recenter until it timed out; over a
/// window the jitter cancels and a real move adds up.
pub const STILLNESS_WINDOW_S: f64 = 0.25;
/// While a recenter is pending the still rate rises to this over [`PLAYER_STILL_RAMP_S`], so
/// that a head with a tremor is taken at the steadiest it gets and not, blind, at the timeout.
/// It stays low enough that a head really moving never reads as still.
pub const PLAYER_STILL_RAMP_MAX_DPS: f64 = 10.0;
pub const PLAYER_STILL_RAMP_S: f64 = 7.0;
/// The head holds still this long and the centre is taken.
pub const STILL_HOLD_S: f64 = 1.0;
/// No stillness counts for this long after a recenter is asked for: a player already still is
/// given time to settle facing the screen.
pub const DETECTION_GRACE_S: f64 = 1.0;
/// The centre is taken this long after it was asked for, still or not.
pub const PENDING_MAX_WAIT_S: f64 = 10.0;
/// Ticks come on tracked frames only, so a longer wait between two is a face lost, with
/// nothing seen in it.
pub const MAX_TICK_GAP_S: f64 = 0.5;
/// A face lost this long is a player who left the seat: a recenter is asked for when it is
/// found again.
pub const FACE_LOSS_RECENTER_S: f64 = 10.0;
/// How long after a session's first tracked frame its recenter is asked for.
pub const SESSION_START_GRACE_S: f64 = 1.5;

pub const DEVICE_MOVED_DEG: f64 = 3.0;
pub const DEVICE_MOVED_M: f32 = 0.01;
/// The device is moving over these rates, read over a window as the head's is. Wide, to let a
/// desk's sway pass and catch only a hand moving the device.
pub const DEVICE_STILL_MAX_DPS: f64 = 10.0;
pub const DEVICE_STILL_MAX_MPS: f64 = 0.02;
/// The device's motion goes on this long before it counts as a move.
pub const DEVICE_MOVED_SUSTAIN_S: f64 = 0.3;
/// The device has been still this long, and the recenter its move called for is asked for.
pub const DEVICE_SETTLE_S: f64 = 0.5;

/// When the device moving asks for a recenter, once it has settled for [`DEVICE_SETTLE_S`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DeviceTrigger {
    /// Moved past [`DEVICE_MOVED_DEG`] or [`DEVICE_MOVED_M`] from where it was at the centre, by
    /// motion that went on for [`DEVICE_MOVED_SUSTAIN_S`]: ARKit's, and the default.
    Sustained,
    /// Tipped (its vertical, not its heading) past `tipped_deg` from where it was at the
    /// centre for `tipped_s` together, or swung past `swing_deg` from where it last rested for
    /// `swing_s`, even if it came back: a phone's rotation sensor, whose heading drifts and whose
    /// position is not known. Its motion, which holds the settle and a pending centre back, is
    /// read from the device as given: [`crate::phone::Phone`] gives the phone with its heading
    /// left out, so turning the phone is not motion.
    Tipped { tipped_deg: f64, tipped_s: f64, swing_deg: f64, swing_s: f64 },
}

/// A phone's rule: tipped 5 degrees for 1.5 s, or swung 15 degrees for 0.1 s.
pub const PHONE_TRIGGER: DeviceTrigger = DeviceTrigger::Tipped { tipped_deg: 5.0, tipped_s: 1.5, swing_deg: 15.0, swing_s: 0.1 };

/// The angle between two devices' verticals, in degrees: how far one is tipped from the other,
/// whatever their headings.
fn tipped_deg(a: Quat, b: Quat) -> f64 {
    let up = |q: Quat| {
        let m = q.to_rotation_matrix().map(f64::from);
        // The world's Y in the device's frame: the second row.
        [m[1], m[4], m[7]]
    };
    let (ua, ub) = (up(a), up(b));
    (ua[0] * ub[0] + ua[1] * ub[1] + ua[2] * ub[2]).clamp(-1.0, 1.0).acos().to_degrees()
}

/// Why a recenter was asked for, for the app to tell the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Manual,
    TrackingStart,
    AppForeground,
    Rotation,
    DeviceMoved,
    FaceReacquired,
    HeadphonesChanged,
}

/// Where the camera is in the world frame: its rotation, and its position in metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Device {
    pub quat: Quat,
    pub position_m: [f32; 3],
}

impl Device {
    fn moved_from(&self, other: &Device) -> (f64, f32) {
        let d = [0, 1, 2].map(|i| self.position_m[i] - other.position_m[i]);
        (geodesic_deg(self.quat, other.quat), (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
    }

    fn past_the_trigger(&self, centre: &Device) -> bool {
        let (deg, m) = self.moved_from(centre);
        deg > DEVICE_MOVED_DEG || m > DEVICE_MOVED_M
    }
}

/// Whether [`Guided::tick`] took a centre. Each one starts the smoothing again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    No,
    /// A session's first frame: the player is not told.
    Silently,
    /// The recenter that was pending: the player and the game are told.
    For(Reason),
}

/// The furthest the device got from where a window started.
struct DeviceWindow {
    start: Device,
    start_time: f64,
    max_deg: f64,
    max_m: f32,
}

pub struct Guided {
    /// The inverse of the head at the centre.
    mounting: Quat,
    position: [f64; 3],
    heading: f32,
    heading_turn: Quat,
    heading_sin: f64,
    heading_cos: f64,

    take_next_frame: bool,
    pending: Option<Reason>,
    /// When the hold may start from: moved on by a face lost, so that it only runs over frames
    /// that were seen.
    pending_since: f64,
    /// When the recenter was asked for, which the timeout counts from: not moved by a face
    /// lost, or tracking that flickers would put the timeout off for ever.
    pending_asked: f64,
    /// A recenter pending across a session reset takes both times from the next tick.
    pending_rearm: bool,

    last_tick: Option<f64>,
    window_start: Option<Quat>,
    window_start_time: f64,
    window_max_deg: f64,
    last_head_motion: f64,

    device: Option<Device>,
    device_window: Option<DeviceWindow>,
    last_device_motion: f64,
    device_run_start: Option<f64>,
    device_moved: bool,
    centre_device: Option<Device>,
    device_trigger: DeviceTrigger,
    /// [`DeviceTrigger::Tipped`]: where the device last rested, and since when it has been
    /// swung, and tipped from the centre, past the trigger.
    resting_device: Option<Device>,
    swung_since: Option<f64>,
    tipped_since: Option<f64>,

    centred: bool,
    first_frame: Option<f64>,
    session_start_done: bool,
    session_start_recenter: bool,

    last_raw: Pose,
    /// The camera's up in the raw frame, when it is not the frame's Y.
    up: Option<[f64; 3]>,
}

impl Default for Guided {
    fn default() -> Guided {
        Guided::new()
    }
}

/// The heading of a rotation: its twist about the world's Y axis, in radians from -π to π.
/// Zero for half a turn about a level axis, where there is none.
fn heading_twist(q: Quat) -> f32 {
    let flip = if q.w < 0.0 { -1.0 } else { 1.0 };
    let (w, y) = (flip * q.w, flip * q.y);
    if w > 1e-6 || y.abs() > 1e-6 {
        2.0 * fmath::atan2(y, w)
    } else {
        0.0
    }
}

fn seconds(at_ns: i64) -> f64 {
    at_ns as f64 / 1e9
}

impl Guided {
    /// With no centre and none asked for: [`Guided::session_reset`] starts a session.
    pub fn new() -> Guided {
        Guided {
            mounting: Quat::IDENTITY,
            position: [0.0; 3],
            heading: 0.0,
            heading_turn: Quat::IDENTITY,
            heading_sin: 0.0,
            heading_cos: 1.0,
            take_next_frame: false,
            pending: None,
            pending_since: 0.0,
            pending_asked: 0.0,
            pending_rearm: false,
            last_tick: None,
            window_start: None,
            window_start_time: 0.0,
            window_max_deg: 0.0,
            last_head_motion: 0.0,
            device: None,
            device_window: None,
            last_device_motion: 0.0,
            device_run_start: None,
            device_moved: false,
            centre_device: None,
            device_trigger: DeviceTrigger::Sustained,
            resting_device: None,
            swung_since: None,
            tipped_since: None,
            centred: false,
            first_frame: None,
            session_start_done: false,
            session_start_recenter: true,
            last_raw: Pose::ZERO,
            up: None,
        }
    }

    /// The camera's up in the frame of the raw poses (unit), for a tracker whose frame's Y is
    /// not the vertical; None for one whose Y is, as ARKit's world is. The centre held is read
    /// about it from the next pose on, and so is each centre taken later.
    pub fn set_camera_up(&mut self, up: Option<[f64; 3]>) {
        self.up = up;
    }

    /// The recenter waiting on a still head: while there is one the app shows its prompt.
    pub fn pending(&self) -> Option<Reason> {
        self.pending
    }

    /// How near the pending recenter is to being taken, for the app's prompt to show: how much of the
    /// still hold has gone by at the last tracked frame, from 0 to
    /// [`crate::calibration::NEARLY_LOCKED`]. 1 with none pending and a centre held, 0 with neither.
    /// (A head that never holds still is taken at the timeout, from wherever this stands.)
    pub fn lock_on(&self) -> f64 {
        let (Some(_), Some(now)) = (self.pending, self.last_tick) else { return if self.pending.is_none() && self.centred { 1.0 } else { 0.0 } };
        if self.pending_rearm {
            return 0.0;
        }
        ((now - self.still_since()) / STILL_HOLD_S).clamp(0.0, crate::calibration::NEARLY_LOCKED)
    }

    /// Whether a session asks for its own recenter [`SESSION_START_GRACE_S`] in. On unless
    /// turned off, as for screenshots, which the prompt would be in.
    pub fn set_session_start_recenter(&mut self, on: bool) {
        self.session_start_recenter = on;
    }

    /// When the device moving asks for a recenter: [`DeviceTrigger::Sustained`] unless set
    /// otherwise. Kept through [`Guided::session_reset`].
    pub fn set_device_trigger(&mut self, trigger: DeviceTrigger) {
        self.device_trigger = trigger;
    }

    /// Where the camera is now. A tracker with no camera pose never calls this, and the
    /// device's moves then ask for nothing.
    pub fn set_device(&mut self, device: Device) {
        self.device = Some(device);
    }

    /// The next tracked frame is taken as the centre without a word, with nothing else
    /// changed: for tracking started on a session already running, which
    /// [`Guided::session_reset`] would start over.
    pub fn take_next_frame(&mut self) {
        self.take_next_frame = true;
    }

    /// Asks for a recenter at `at_ns`, in place of any pending.
    pub fn request(&mut self, reason: Reason, at_ns: i64) {
        self.device_moved = false;
        self.set_pending(reason, seconds(at_ns));
    }

    /// Takes the pose of the last tick as the centre, whatever the head is doing.
    fn take_now(&mut self, reason: Option<Reason>) -> Taken {
        // The device's place first: its moves are measured from here.
        self.centre_device = self.device;
        self.device_moved = false;

        let head = self.last_raw.quat.normalize();
        self.mounting = head.inverse();
        self.heading = heading_twist(head);
        self.heading_turn = Quat::from_axis_angle(self.heading, 0.0, 1.0, 0.0);
        (self.heading_sin, self.heading_cos) = f64::from(self.heading).sin_cos();
        self.position = [self.last_raw.x, self.last_raw.y, self.last_raw.z];
        self.centred = true;
        reason.map_or(Taken::Silently, Taken::For)
    }

    /// The tracker's session started again and its world frame with it: the centre goes, the
    /// next tracked frame is taken as one without a word, and the session's own recenter is
    /// asked for after it. A recenter already pending stays, with its prompt, and its hold
    /// runs again from the next tick.
    pub fn session_reset(&mut self) {
        let pending = self.pending;
        let (session_start_recenter, last_raw, device_trigger, up, device) = (self.session_start_recenter, self.last_raw, self.device_trigger, self.up, self.device);
        *self = Guided {
            pending,
            pending_rearm: pending.is_some(),
            // A pending recenter does the session's own for it.
            session_start_done: pending.is_some(),
            session_start_recenter,
            device_trigger,
            take_next_frame: true,
            last_raw,
            up,
            device,
            ..Guided::new()
        };
    }

    /// One tracked frame at `at_ns`, with the head as the tracker gives it.
    pub fn tick(&mut self, raw: &Pose, at_ns: i64) -> Taken {
        let time = seconds(at_ns);
        self.last_raw = *raw;

        if self.pending_rearm {
            self.pending_rearm = false;
            self.pending_since = time;
            self.pending_asked = time;
        }

        // A face lost: a rate read across the gap would be wrong (a wide sweep over a long
        // time reads as slow), and a hold that came of age in it would take the first frame
        // back, with the head still on its way in.
        if let Some(gap) = self.last_tick.map(|last| time - last).filter(|gap| *gap > MAX_TICK_GAP_S) {
            self.after_gap(gap, time);
        }
        // A recenter asked for before any frame was seen has waited through no face at all, as
        // through one lost: its hold and its timeout's grace run from this frame.
        if self.last_tick.is_none() && self.pending.is_some() {
            self.pending_since = time;
        }
        self.last_tick = Some(time);

        self.head_tick(raw, time);

        if let Some(device) = self.device {
            self.device_tick(device, time);
            if let DeviceTrigger::Tipped { tipped_deg: tipped_trigger, swing_deg, swing_s, .. } = self.device_trigger {
                self.tipped_tick(device, time, tipped_trigger, swing_deg, swing_s);
            }
        }
        let tipped = match self.device_trigger {
            DeviceTrigger::Tipped { tipped_s, .. } => self.tipped_since.is_some_and(|since| time - since >= tipped_s),
            DeviceTrigger::Sustained => false,
        };
        if (self.device_moved || tipped) && self.pending.is_none() && time - self.last_device_motion >= DEVICE_SETTLE_S {
            self.device_moved = false;
            self.set_pending(Reason::DeviceMoved, time);
        }

        let first_frame = *self.first_frame.get_or_insert(time);
        if self.session_start_recenter && !self.session_start_done && self.pending.is_none() && time - first_frame > SESSION_START_GRACE_S {
            self.set_pending(Reason::TrackingStart, time);
        }

        let mut taken = Taken::No;
        if let Some(reason) = self.pending {
            if self.pending_due(time) {
                self.pending = None;
                taken = self.take_now(Some(reason));
            }
        }

        if self.take_next_frame {
            self.take_next_frame = false;
            let silently = self.take_now(None);
            if taken == Taken::No {
                taken = silently;
            }
        }
        taken
    }

    /// The first frame after a gap of `gap` seconds with no face.
    fn after_gap(&mut self, gap: f64, time: f64) {
        self.window_start = None;
        self.device_window = None;
        self.device_run_start = None;
        self.swung_since = None;
        self.tipped_since = None;
        if self.device_trigger != DeviceTrigger::Sustained {
            // The device may have moved unseen: its resting place is kept from before, and
            // this frame counts as motion, so a swing in the gap is measured from it.
            self.last_device_motion = time;
        }
        if self.pending.is_some() {
            self.pending_since = time;
        } else if self.centred && gap >= FACE_LOSS_RECENTER_S {
            self.set_pending(Reason::FaceReacquired, time);
        }
        // A hand moving the device most often hides the face first, so its motion was not
        // seen: where the device is now is held against where it was at the centre.
        if self.device_trigger == DeviceTrigger::Sustained && self.pending.is_none() && self.centred && self.device_past_the_trigger() {
            self.device_moved = true;
        }
    }

    /// The head's motion, read over windows of [`STILLNESS_WINDOW_S`].
    fn head_tick(&mut self, raw: &Pose, time: f64) {
        match self.window_start {
            Some(start) => {
                // The furthest from the start, not where the window ends: a shake that comes
                // back to where it began is still a move.
                self.window_max_deg = self.window_max_deg.max(geodesic_deg(raw.quat, start));
                let dt = time - self.window_start_time;
                if dt >= STILLNESS_WINDOW_S {
                    if self.window_max_deg / dt > self.player_still_max_dps(time) {
                        self.last_head_motion = time;
                    }
                    self.window_start = Some(raw.quat);
                    self.window_start_time = time;
                    self.window_max_deg = 0.0;
                }
            }
            None => {
                self.window_start = Some(raw.quat);
                self.window_start_time = time;
                self.window_max_deg = 0.0;
                self.last_head_motion = time;
            }
        }
    }

    /// When the pending recenter's hold runs from.
    fn still_since(&self) -> f64 {
        self.last_head_motion.max(self.last_device_motion).max(self.pending_since + DETECTION_GRACE_S)
    }

    /// Whether the pending recenter is taken at `time`: the head and device held still long
    /// enough, or the wait for that run out.
    fn pending_due(&self, time: f64) -> bool {
                // The windows still open count too. The hold comes of age off the windows' grid,
        // so without them up to a window of motion just before it would be in the centre.
        // Held against the rate over a whole window, as over part of one jitter reads high.
        let (device_deg, device_m) = self.device_window.as_ref().map_or((0.0, 0.0), |w| (w.max_deg, w.max_m));
        let open_windows_still = self.window_max_deg <= self.player_still_max_dps(time) * STILLNESS_WINDOW_S
            && device_deg <= DEVICE_STILL_MAX_DPS * STILLNESS_WINDOW_S
            && f64::from(device_m) <= DEVICE_STILL_MAX_MPS * STILLNESS_WINDOW_S;
        let held = open_windows_still && time - self.still_since() >= STILL_HOLD_S;
        // (Not on the first frames back from a face lost, which the grace keeps it off.)
        let timed_out = time - self.pending_asked > PENDING_MAX_WAIT_S && time - self.pending_since >= DETECTION_GRACE_S;
        held || timed_out
    }

    /// The device's motion, read over windows as the head's is, against both its turn and its
    /// travel. Motion that goes on past [`DEVICE_MOVED_SUSTAIN_S`] and leaves the device past
    /// the trigger from where it was at the centre is a move.
    fn device_tick(&mut self, device: Device, time: f64) {
        let Some(window) = &mut self.device_window else {
            self.device_window = Some(DeviceWindow { start: device, start_time: time, max_deg: 0.0, max_m: 0.0 });
            return;
        };
        let (deg, m) = device.moved_from(&window.start);
        window.max_deg = window.max_deg.max(deg);
        window.max_m = window.max_m.max(m);
        let dt = time - window.start_time;
        if dt < STILLNESS_WINDOW_S {
            return;
        }
        let moving = window.max_deg / dt > DEVICE_STILL_MAX_DPS || f64::from(window.max_m) / dt > DEVICE_STILL_MAX_MPS;
        let window_start_time = window.start_time;
        *window = DeviceWindow { start: device, start_time: time, max_deg: 0.0, max_m: 0.0 };
        if moving {
            self.last_device_motion = time;
            // From the window's start: motion is judged once a window, and counted from its
            // end a half second's adjustment would fall short of the sustain.
            self.device_run_start.get_or_insert(window_start_time);
        }
        // Judged while the run still counts, the window in which the motion stopped among
        // them, or the last leg of a move would never be measured.
        if self.device_trigger == DeviceTrigger::Sustained && self.centred && self.pending.is_none() && self.device_run_start.is_some_and(|start| time - start >= DEVICE_MOVED_SUSTAIN_S) && self.device_past_the_trigger() {
            self.device_moved = true;
        }
        if !moving {
            self.device_run_start = None;
        }
    }

    /// [`DeviceTrigger::Tipped`]'s watch, on each tick. The resting place follows the device
    /// while it is settled, taken where the open motion window started, so motion inside a
    /// window not yet judged does not move it and a swing is measured from where it began.
    fn tipped_tick(&mut self, device: Device, time: f64, tipped_trigger: f64, swing_deg: f64, swing_s: f64) {
        if time - self.last_device_motion >= DEVICE_SETTLE_S {
            self.resting_device = self.device_window.as_ref().map(|window| window.start);
        }
        let swung = self.centred && self.pending.is_none() && self.resting_device.is_some_and(|rest| tipped_deg(device.quat, rest.quat) > swing_deg);
        if swung {
            let since = *self.swung_since.get_or_insert(time);
            if time - since >= swing_s {
                self.device_moved = true;
            }
        } else {
            self.swung_since = None;
        }
        let tipped = self.centred && self.centre_device.is_some_and(|centre| tipped_deg(device.quat, centre.quat) > tipped_trigger);
        if !tipped {
            self.tipped_since = None;
        } else if self.tipped_since.is_none() {
            self.tipped_since = Some(time);
        }
    }

    fn device_past_the_trigger(&self) -> bool {
        match (&self.device, &self.centre_device) {
            (Some(device), Some(centre)) => device.past_the_trigger(centre),
            _ => false,
        }
    }

    fn player_still_max_dps(&self, time: f64) -> f64 {
        if self.pending.is_none() {
            return PLAYER_STILL_MAX_DPS;
        }
        let ramp = ((time - self.pending_since) / PLAYER_STILL_RAMP_S).clamp(0.0, 1.0);
        PLAYER_STILL_MAX_DPS + ramp * (PLAYER_STILL_RAMP_MAX_DPS - PLAYER_STILL_MAX_DPS)
    }

    fn set_pending(&mut self, reason: Reason, time: f64) {
        self.pending = Some(reason);
        self.pending_since = time;
        self.pending_asked = time;
        self.pending_rearm = false;
        self.session_start_done = true;
    }

    /// The head relative to the centre. Before any centre it is the head as the tracker gave it.
    pub fn apply(&self, raw: &Pose) -> Pose {
        if let Some(up) = self.up.filter(|_| self.centred) {
            let level = level_head(self.mounting.inverse(), up);
            let quat = (level.inverse() * raw.quat * self.mounting * level).normalize();
            let l = level.inverse().to_rotation_matrix().map(f64::from);
            let d = [raw.x - self.position[0], raw.y - self.position[1], raw.z - self.position[2]];
            let [x, y, z] = [0, 1, 2].map(|r| l[r] * d[0] + l[3 + r] * d[1] + l[6 + r] * d[2]);
            return Pose { x, y, z, quat, ..*raw }.with_euler_from_quat();
        }
        let quat = self.heading_turn.inverse() * (raw.quat * self.mounting) * self.heading_turn;
        let (dx, dy, dz) = (raw.x - self.position[0], raw.y - self.position[1], raw.z - self.position[2]);
        Pose { x: dx * self.heading_cos - dz * self.heading_sin, y: dy, z: dx * self.heading_sin + dz * self.heading_cos, quat, ..*raw }.with_euler_from_quat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quat::{from_euler_yxz, to_euler_yxz};

    fn ns(t: f64) -> i64 {
        (t * 1e9).round() as i64
    }

    fn about(angle_rad: f32, axis: [f32; 3]) -> Quat {
        Quat::from_axis_angle(angle_rad, axis[0], axis[1], axis[2])
    }

    const X: [f32; 3] = [1.0, 0.0, 0.0];
    const Y: [f32; 3] = [0.0, 1.0, 0.0];

    fn yaw(deg: f64) -> Quat {
        about(deg.to_radians() as f32, Y)
    }

    fn head(quat: Quat, [x, y, z]: [f64; 3]) -> Pose {
        Pose { x, y, z, quat, ..Pose::ZERO }
    }

    fn here() -> Device {
        Device { quat: Quat::IDENTITY, position_m: [0.0; 3] }
    }

    /// A centre and what it did, tick by tick.
    struct Rig {
        g: Guided,
        taken: Vec<Taken>,
        /// Each change of the prompt: up for a reason, or down.
        prompts: Vec<Option<Reason>>,
    }

    impl Rig {
        fn new() -> Rig {
            Rig { g: Guided::new(), taken: Vec::new(), prompts: Vec::new() }
        }

        /// With no recenter of the session's own.
        fn quiet() -> Rig {
            let mut rig = Rig::new();
            rig.g.set_session_start_recenter(false);
            rig
        }

        fn see(&mut self, before: Option<Reason>, taken: Taken) {
            if taken != Taken::No {
                self.taken.push(taken);
            }
            if self.g.pending() != before {
                self.prompts.push(self.g.pending());
            }
        }

        fn tick(&mut self, quat: Quat, t: f64) {
            let before = self.g.pending();
            let taken = self.g.tick(&head(quat, [0.0; 3]), ns(t));
            self.see(before, taken);
        }

        fn request(&mut self, reason: Reason, t: f64) {
            let before = self.g.pending();
            self.g.request(reason, ns(t));
            self.see(before, Taken::No);
        }

        fn reasons(&self) -> Vec<Reason> {
            self.taken.iter().filter_map(|t| if let Taken::For(r) = t { Some(*r) } else { None }).collect()
        }

        /// One tick, taken as the centre as a recenter asked for would be.
        fn centred_at(quat: Quat, position: [f64; 3]) -> Guided {
            let mut g = Guided::new();
            g.tick(&head(quat, position), ns(1000.0));
            assert_eq!(g.take_now(Some(Reason::Manual)), Taken::For(Reason::Manual));
            g
        }
    }

    fn assert_near(got: f64, want: f64, within: f64, what: &str) {
        assert!((got - want).abs() < within, "{what}: got {got}, want {want}");
    }

    fn assert_same_rotation(a: Quat, b: Quat, what: &str) {
        assert!((a.normalize().dot(b.normalize()).abs() - 1.0).abs() < 1e-5, "{what}: {a:?} against {b:?}");
    }

    #[test]
    fn a_frame_asked_for_is_taken_without_a_word_and_nothing_else_changes() {
        let mut rig = Rig::quiet();
        rig.g.take_next_frame();
        rig.tick(yaw(12.0), 1000.0);
        assert_eq!(rig.taken, [Taken::Silently]);
        assert!(rig.prompts.is_empty());
        assert_same_rotation(rig.g.mounting, yaw(12.0).inverse(), "the centre is that frame");
        rig.tick(yaw(12.0), 1000.033);
        assert_eq!(rig.taken.len(), 1, "once");
    }

    #[test]
    fn the_pose_at_the_centre_reads_as_zero() {
        let turned = about(std::f32::consts::FRAC_PI_4, Y);
        let g = Rig::centred_at(turned, [3.0, -2.0, 40.0]);
        let out = g.apply(&head(turned, [3.0, -2.0, 40.0]));
        for (v, what) in [(out.x, "x"), (out.y, "y"), (out.z, "z"), (out.yaw, "yaw"), (out.pitch, "pitch"), (out.roll, "roll")] {
            assert_near(v, 0.0, 0.01, what);
        }
    }

    #[test]
    fn a_session_reset_takes_its_first_frame_without_a_word() {
        let mut rig = Rig::quiet();
        rig.g.session_reset();
        rig.tick(yaw(30.0), 50.0);
        assert_eq!(rig.taken, [Taken::Silently]);
        assert!(rig.prompts.is_empty());
        assert_same_rotation(rig.g.mounting, yaw(30.0).inverse(), "the centre is the first frame after the reset");
        rig.tick(yaw(30.0), 50.033);
        assert_eq!(rig.taken.len(), 1, "once");
    }

    #[test]
    fn the_lock_fills_over_the_hold_and_is_one_with_none_pending() {
        let mut rig = Rig::quiet();
        assert_eq!(rig.g.lock_on(), 0.0, "no centre and none asked for");
        rig.request(Reason::Manual, 0.0);
        assert_eq!(rig.g.lock_on(), 0.0, "asked for, and no frame seen");
        let (mut t, mut last) = (0.0, 0.0);
        while rig.taken.is_empty() {
            assert!(rig.g.lock_on() >= last && rig.g.lock_on() < 1.0, "at {t}");
            last = rig.g.lock_on();
            if (0.5..1.0).contains(&t) {
                assert_eq!(last, 0.0, "in the grace, at {t}");
            }
            rig.tick(Quat::IDENTITY, t);
            t += 1.0 / 30.0;
        }
        assert!(last > 0.9, "nearly full before it was taken: {last}");
        assert_eq!(rig.g.lock_on(), 1.0);
        rig.request(Reason::Manual, t);
        assert_eq!(rig.g.lock_on(), 0.0, "another asked for");
    }

    #[test]
    fn a_recenter_asked_of_a_still_head_waits_out_the_grace_and_the_hold() {
        let mut rig = Rig::quiet();
        rig.request(Reason::Manual, 0.0);
        let mut t = 0.0;
        while t < 1.9 {
            rig.tick(Quat::IDENTITY, t);
            assert!(rig.taken.is_empty(), "taken before the grace and the hold, at {t}");
            t += 1.0 / 30.0;
        }
        while t < 2.3 {
            rig.tick(Quat::IDENTITY, t);
            t += 1.0 / 30.0;
        }
        assert_eq!(rig.taken, [Taken::For(Reason::Manual)]);
    }

    #[test]
    fn the_prompt_goes_up_when_asked_and_down_when_the_centre_is_taken() {
        let mut rig = Rig::quiet();
        rig.request(Reason::Rotation, 0.0);
        assert_eq!(rig.prompts, [Some(Reason::Rotation)]);
        let mut t = 0.0;
        while t < 3.0 && rig.taken.is_empty() {
            rig.tick(Quat::IDENTITY, t);
            t += 1.0 / 30.0;
        }
        assert_eq!(rig.reasons(), [Reason::Rotation]);
        assert_eq!(rig.prompts, [Some(Reason::Rotation), None]);
    }

    #[test]
    fn a_session_asks_for_its_own_recenter_after_the_grace() {
        let mut rig = Rig::new();
        let mut t = 0.0;
        while t < 1.4 {
            rig.tick(Quat::IDENTITY, t);
            assert!(rig.prompts.is_empty(), "asked before the grace, at {t}");
            t += 1.0 / 30.0;
        }
        while t < 5.0 && rig.taken.is_empty() {
            rig.tick(Quat::IDENTITY, t);
            t += 1.0 / 30.0;
        }
        assert_eq!(rig.prompts.first(), Some(&Some(Reason::TrackingStart)));
        assert_eq!(rig.reasons(), [Reason::TrackingStart]);
    }

    #[test]
    fn a_session_with_its_recenter_turned_off_asks_for_none() {
        let mut rig = Rig::quiet();
        let mut t = 0.0;
        while t < 4.0 {
            rig.tick(Quat::IDENTITY, t);
            t += 1.0 / 30.0;
        }
        assert!(rig.prompts.is_empty());
    }

    #[test]
    fn a_level_centre_gives_the_head_relative_to_it() {
        let level = about(35f32.to_radians(), Y);
        let g = Rig::centred_at(level, [0.0; 3]);
        let raw = from_euler_yxz(55.0, 12.0, -7.0);
        let out = g.apply(&head(raw, [0.0; 3]));
        let relative = level.inverse() * raw;
        assert_same_rotation(out.quat, relative, "the head from a level centre");
        let (yaw, pitch, roll) = to_euler_yxz(relative);
        assert_near(out.yaw, yaw, 0.01, "yaw");
        assert_near(out.pitch, pitch, 0.01, "pitch");
        assert_near(out.roll, roll, 0.01, "roll");
    }

    #[test]
    fn a_turn_about_the_vertical_from_a_centre_tipped_down_is_yaw_alone() {
        // The prompt is read off a phone below the screen, so the head at the centre is tipped
        // down some 23 degrees.
        let centre = about(0.3, Y) * about(-0.4, X);
        let g = Rig::centred_at(centre, [0.0; 3]);
        let raw = about(40f32.to_radians(), Y) * centre;
        let out = g.apply(&head(raw, [0.0; 3]));
        assert_near(out.yaw, 40.0, 0.05, "yaw");
        assert_near(out.pitch, 0.0, 0.05, "pitch");
        assert_near(out.roll, 0.0, 0.05, "roll");

        // Read in the frame of the head at the centre, the tip leaks into pitch and roll.
        let (_, pitch, roll) = to_euler_yxz(centre.inverse() * raw);
        assert!(pitch.abs() + roll.abs() > 5.0, "pitch {pitch}, roll {roll}");
    }

    #[test]
    fn a_nod_from_a_centre_tipped_and_turned_is_pitch_alone() {
        let centre = about(0.5, Y) * about(-0.35, X);
        let g = Rig::centred_at(centre, [0.0; 3]);
        let out = g.apply(&head(centre * about(15f32.to_radians(), X), [0.0; 3]));
        assert_near(out.pitch, 15.0, 0.05, "pitch");
        assert_near(out.yaw, 0.0, 0.05, "yaw");
        assert_near(out.roll, 0.0, 0.05, "roll");
    }

    #[test]
    fn position_is_turned_into_the_frame_the_player_faces() {
        let facing = about(std::f32::consts::FRAC_PI_2, Y);
        let g = Rig::centred_at(facing, [0.0; 3]);
        let sideways = g.apply(&head(facing, [1.0, 0.0, 0.0]));
        assert_near(sideways.x, 0.0, 0.01, "world +X, x");
        assert_near(sideways.z, 1.0, 0.01, "world +X, z");
        let forward = g.apply(&head(facing, [0.0, 0.0, 1.0]));
        assert_near(forward.x, -1.0, 0.01, "world +Z, x");
        assert_near(forward.z, 0.0, 0.01, "world +Z, z");
    }

    #[test]
    fn position_is_turned_rightly_past_a_quarter_turn_of_heading() {
        for deg in [120.0f64, -120.0] {
            let facing = yaw(deg);
            let g = Rig::centred_at(facing, [0.0; 3]);
            let moved = g.apply(&head(facing, [1.0, 0.0, 0.0]));
            assert_near(moved.x, deg.to_radians().cos(), 0.01, "x");
            assert_near(moved.z, deg.to_radians().sin(), 0.01, "z");
        }
    }

    #[test]
    fn a_moving_head_puts_the_centre_off_until_it_stops() {
        let mut rig = Rig::quiet();
        rig.request(Reason::Manual, 0.0);
        let (mut t, mut angle) = (0.0, 0.0);
        // 2 degrees a frame at 30 frames a second.
        while t < 4.0 {
            rig.tick(yaw(angle), t);
            assert!(rig.taken.is_empty(), "taken mid-sweep at {t}");
            t += 1.0 / 30.0;
            angle += 2.0;
        }
        let stopped = yaw(angle);
        while t < 5.5 {
            rig.tick(stopped, t);
            t += 1.0 / 30.0;
        }
        assert_eq!(rig.taken.len(), 1);
        assert_same_rotation(rig.g.mounting, stopped.inverse(), "the centre is where the head stopped");
    }

    #[test]
    fn jitter_reads_as_still() {
        // 0.15 degrees either way at 60 frames a second is 18 degrees a second frame to frame,
        // and never more than 0.3 degrees from where it was.
        let mut rig = Rig::quiet();
        rig.request(Reason::Manual, 0.0);
        let (mut t, mut frame) = (0.0, 0);
        let jitter = |frame: i32| yaw(10.0 + if frame % 2 == 0 { 0.15 } else { -0.15 });
        while t < 1.9 {
            rig.tick(jitter(frame), t);
            assert!(rig.taken.is_empty(), "taken before the grace and the hold, at {t}");
            t += 1.0 / 60.0;
            frame += 1;
        }
        while t < 2.5 {
            rig.tick(jitter(frame), t);
            t += 1.0 / 60.0;
            frame += 1;
        }
        assert_eq!(rig.taken.len(), 1, "jitter did not hold the centre off");
    }

    #[test]
    fn a_head_moving_over_the_raised_rate_is_taken_only_at_the_timeout() {
        let mut rig = Rig::quiet();
        rig.request(Reason::Manual, 0.0);
        let mut t = 0.0;
        while t < 9.9 {
            rig.tick(yaw(15.0 * t), t);
            assert!(rig.taken.is_empty(), "a moving head was taken at {t}");
            t += 1.0 / 30.0;
        }
        while t < 10.5 {
            rig.tick(yaw(15.0 * t), t);
            t += 1.0 / 30.0;
        }
        assert_eq!(rig.taken.len(), 1);
    }

    #[test]
    fn a_shake_that_comes_back_to_where_it_began_is_still_a_move() {
        // 10 degrees either way four times a second: once round in each window.
        let mut rig = Rig::quiet();
        rig.request(Reason::Manual, 0.0);
        let shake = |t: f64| yaw(10.0 * (2.0 * std::f64::consts::PI * 4.0 * t).sin());
        let mut t = 0.0;
        while t < 9.9 {
            rig.tick(shake(t), t);
            assert!(rig.taken.is_empty(), "a shake was taken at {t}");
            t += 1.0 / 60.0;
        }
        while t < 10.5 {
            rig.tick(shake(t), t);
            t += 1.0 / 60.0;
        }
        assert_eq!(rig.taken.len(), 1);
    }

    #[test]
    fn a_face_lost_starts_the_hold_again() {
        let mut rig = Rig::quiet();
        rig.request(Reason::Manual, 0.0);
        rig.tick(Quat::IDENTITY, 0.0);
        rig.tick(Quat::IDENTITY, 1.0 / 30.0);
        let mut t = 3.0;
        rig.tick(yaw(20.0), t);
        assert!(rig.taken.is_empty(), "the hold came of age while the face was lost");
        while t < 4.9 {
            t += 1.0 / 30.0;
            rig.tick(yaw(20.0), t);
            assert!(rig.taken.is_empty(), "taken before the hold ran again, at {t}");
        }
        while t < 5.4 {
            t += 1.0 / 30.0;
            rig.tick(yaw(20.0), t);
        }
        assert_eq!(rig.taken.len(), 1);
    }

    /// A session with a device, centred at 0 without a word.
    fn centred_and_quiet() -> Rig {
        let mut rig = Rig::quiet();
        rig.g.set_device(here());
        rig.tick(Quat::IDENTITY, 0.0);
        assert_eq!(rig.g.take_now(None), Taken::Silently);
        rig
    }

    #[test]
    fn a_face_lost_ten_seconds_asks_for_a_recenter_when_found() {
        let mut rig = centred_and_quiet();
        rig.tick(Quat::IDENTITY, 1.0 / 30.0);
        let mut t = 12.0;
        rig.tick(Quat::IDENTITY, t);
        while t < 15.0 && rig.taken.is_empty() {
            t += 1.0 / 30.0;
            rig.tick(Quat::IDENTITY, t);
        }
        assert_eq!(rig.reasons(), [Reason::FaceReacquired]);
    }

    #[test]
    fn a_face_lost_three_seconds_asks_for_nothing() {
        let mut rig = centred_and_quiet();
        rig.tick(Quat::IDENTITY, 1.0 / 30.0);
        let mut t = 3.0;
        while t < 6.0 {
            rig.tick(Quat::IDENTITY, t);
            t += 1.0 / 30.0;
        }
        assert!(rig.prompts.is_empty());
    }

    #[test]
    fn a_session_reset_lets_the_centre_go() {
        let mut g = Rig::centred_at(about(std::f32::consts::FRAC_PI_4, Y), [1.0, 2.0, 3.0]);
        g.session_reset();
        assert_eq!(g.mounting, Quat::IDENTITY);
        assert_eq!(g.position, [0.0; 3]);
        assert_eq!(g.heading, 0.0);
    }

    /// Ticks a still head at 60 frames a second from `t` until `until`, the device where
    /// `device_at` puts it, and returns the time after.
    fn device_frames(rig: &mut Rig, mut t: f64, until: f64, device_at: impl Fn(f64) -> Option<Device>) -> f64 {
        while t < until {
            t += 1.0 / 60.0;
            if let Some(device) = device_at(t) {
                rig.g.set_device(device);
            }
            rig.tick(Quat::IDENTITY, t);
        }
        t
    }

    fn until_taken(rig: &mut Rig, mut t: f64, until: f64, step: f64) {
        while t < until && rig.taken.is_empty() {
            t += step;
            rig.tick(Quat::IDENTITY, t);
        }
    }

    #[test]
    fn a_device_turned_asks_for_a_recenter_once_it_has_settled() {
        let mut rig = centred_and_quiet();
        let t = device_frames(&mut rig, 0.0, 1.0, |_| None);
        // 20 degrees a second for half a second.
        let mut t2 = t;
        while t2 < 1.5 {
            t2 += 1.0 / 60.0;
            rig.g.set_device(Device { quat: yaw((t2 - 1.0) * 20.0), position_m: [0.0; 3] });
            rig.tick(Quat::IDENTITY, t2);
            assert!(rig.prompts.is_empty(), "asked while the device was still moving, at {t2}");
        }
        until_taken(&mut rig, t2, 5.0, 1.0 / 60.0);
        assert_eq!(rig.reasons(), [Reason::DeviceMoved]);
    }

    #[test]
    fn a_device_slid_past_a_centimetre_asks_for_a_recenter() {
        let mut rig = centred_and_quiet();
        let t = device_frames(&mut rig, 0.0, 1.0, |_| None);
        let t = device_frames(&mut rig, t, 1.5, |t| Some(Device { quat: Quat::IDENTITY, position_m: [((t - 1.0) * 0.04) as f32, 0.0, 0.0] }));
        until_taken(&mut rig, t, 5.0, 1.0 / 60.0);
        assert_eq!(rig.reasons(), [Reason::DeviceMoved]);
    }

    #[test]
    fn slow_drift_of_the_device_asks_for_nothing() {
        // Half a degree a second: 10 degrees in the end, and never a move.
        let mut rig = centred_and_quiet();
        let mut t = 0.0;
        while t < 20.0 {
            t += 1.0 / 30.0;
            rig.g.set_device(Device { quat: yaw(t * 0.5), position_m: [0.0; 3] });
            rig.tick(Quat::IDENTITY, t);
        }
        assert!(rig.prompts.is_empty());
    }

    #[test]
    fn a_device_moved_while_the_face_was_lost_asks_for_a_recenter() {
        let mut rig = centred_and_quiet();
        rig.tick(Quat::IDENTITY, 1.0 / 30.0);
        rig.g.set_device(Device { quat: yaw(20.0), position_m: [0.0; 3] });
        rig.tick(Quat::IDENTITY, 3.0);
        until_taken(&mut rig, 3.0, 8.0, 1.0 / 30.0);
        assert_eq!(rig.reasons(), [Reason::DeviceMoved]);
    }

    fn tipped_rig() -> Rig {
        let mut rig = Rig::quiet();
        rig.g.set_device_trigger(PHONE_TRIGGER);
        rig.g.session_reset();
        rig.g.set_device(here());
        rig.tick(Quat::IDENTITY, 0.0);
        assert_eq!(rig.taken, [Taken::Silently], "a session reset keeps the trigger and takes the first frame");
        rig
    }

    fn tipped(deg: f64) -> Device {
        Device { quat: about(deg.to_radians() as f32, X), position_m: [0.0; 3] }
    }

    #[test]
    fn a_phone_tipped_while_the_face_was_lost_asks_soon_after_it_is_found() {
        let mut rig = tipped_rig();
        let t = device_frames(&mut rig, 0.0, 1.0, |_| None);
        rig.g.set_device(tipped(20.0));
        let back = t + 3.0;
        rig.tick(Quat::IDENTITY, back);
        let mut t = back;
        while t < back + 3.0 && rig.g.pending().is_none() {
            t += 1.0 / 30.0;
            rig.tick(Quat::IDENTITY, t);
        }
        assert_eq!(rig.g.pending(), Some(Reason::DeviceMoved));
        assert!(t - back < 0.8, "asked {} s after the face was found: by the swing, not 1.5 s of tip", t - back);
    }

    #[test]
    fn a_phone_tipped_4_degrees_or_turned_asks_for_nothing() {
        for (what, device) in [("tipped 4", tipped(4.0)), ("turned 40", Device { quat: yaw(40.0), position_m: [0.0; 3] })] {
            let mut rig = tipped_rig();
            let t = device_frames(&mut rig, 0.0, 1.0, |_| None);
            device_frames(&mut rig, t, 6.0, |_| Some(device));
            assert_eq!(rig.g.pending(), None, "{what}");
        }
    }

    #[test]
    fn a_quick_move_of_the_device_that_ends_inside_a_window_still_asks() {
        // 20 degrees a second for 0.35 seconds: 7 degrees, its last leg after the last window
        // that read as moving.
        let mut rig = centred_and_quiet();
        let t = device_frames(&mut rig, 0.0, 1.0, |_| None);
        let t = device_frames(&mut rig, t, 1.35, |t| Some(Device { quat: yaw((t - 1.0) * 20.0), position_m: [0.0; 3] }));
        until_taken(&mut rig, t, 6.0, 1.0 / 60.0);
        assert_eq!(rig.reasons(), [Reason::DeviceMoved]);
    }

    #[test]
    fn a_session_reset_asks_for_the_sessions_recenter_again() {
        let mut rig = Rig::new();
        let mut t = 0.0;
        while t < 5.0 && rig.taken.is_empty() {
            rig.tick(Quat::IDENTITY, t);
            t += 1.0 / 30.0;
        }
        assert_eq!(rig.reasons(), [Reason::TrackingStart]);

        rig.g.session_reset();
        let mut t = 100.0;
        while t < 105.0 && rig.reasons().len() < 2 {
            rig.tick(Quat::IDENTITY, t);
            t += 1.0 / 30.0;
        }
        assert_eq!(rig.reasons(), [Reason::TrackingStart, Reason::TrackingStart]);
    }

    #[test]
    fn a_recenter_asked_before_the_first_frame_is_not_taken_on_it() {
        let mut g = Guided::new();
        g.set_session_start_recenter(false);
        g.request(Reason::Manual, ns(0.0));
        // The face first shows 15 s on, past the timeout: the first frames back are not the centre.
        assert_eq!(g.tick(&head(yaw(30.0), [0.0; 3]), ns(15.0)), Taken::No);
        assert_eq!(g.pending(), Some(Reason::Manual));
        assert_eq!(g.tick(&head(yaw(20.0), [0.0; 3]), ns(15.5)), Taken::No);
        assert_eq!(g.tick(&head(yaw(10.0), [0.0; 3]), ns(16.0)), Taken::For(Reason::Manual));
    }

    #[test]
    fn a_recenter_pending_at_a_session_reset_stays_up_and_holds_again() {
        let mut rig = Rig::quiet();
        rig.request(Reason::AppForeground, 0.0);
        rig.g.session_reset();
        assert_eq!(rig.g.pending(), Some(Reason::AppForeground), "the reset left the prompt up");

        let mut t = 100.0;
        while t < 104.0 && rig.reasons().is_empty() {
            rig.tick(Quat::IDENTITY, t);
            assert!(t >= 101.9 || rig.reasons().is_empty(), "taken before the hold ran again, at {t}");
            t += 1.0 / 30.0;
        }
        assert_eq!(rig.reasons(), [Reason::AppForeground]);
        assert_eq!(rig.prompts, [Some(Reason::AppForeground), None]);
    }

    #[test]
    fn tracking_that_flickers_is_still_taken_by_the_timeout() {
        // Bursts too short for the grace and the hold, with a face lost between each.
        let mut rig = Rig::quiet();
        rig.request(Reason::Manual, 0.0);
        let mut t = 0.0;
        while t < 20.0 && rig.taken.is_empty() {
            let burst_end = t + 1.5;
            while t < burst_end && rig.taken.is_empty() {
                rig.tick(Quat::IDENTITY, t);
                t += 1.0 / 30.0;
            }
            t += 0.6;
        }
        assert_eq!(rig.taken.len(), 1);
        assert!(t < 13.0, "taken near the timeout, not at {t}");
    }

    /// A camera pitched back 25 degrees and rolled 8: its up in its own frame.
    fn tipped_up() -> [f64; 3] {
        let m = from_euler_yxz(0.0, -25.0, 8.0).inverse().to_rotation_matrix().map(f64::from);
        [m[3], m[4], m[5]]
    }

    fn about_up(deg: f64, up: [f64; 3]) -> Quat {
        about(deg.to_radians() as f32, up.map(|v| v as f32))
    }

    fn centred_with_up(quat: Quat, position: [f64; 3], up: Option<[f64; 3]>) -> Guided {
        let mut g = Guided::new();
        g.set_camera_up(up);
        g.tick(&head(quat, position), ns(1000.0));
        g.take_now(Some(Reason::Manual));
        g
    }

    #[test]
    fn the_frames_own_y_given_as_up_reads_as_no_up_given() {
        let y = [0.0, 1.0, 0.0];
        for (i, centre) in [about(0.3, Y) * about(-0.4, X), yaw(-140.0) * about(0.2, [0.0, 0.0, 1.0]), Quat::IDENTITY].into_iter().enumerate() {
            let (plain, levelled) = (centred_with_up(centre, [2.0, -1.0, 45.0], None), centred_with_up(centre, [2.0, -1.0, 45.0], Some(y)));
            for raw in [from_euler_yxz(55.0, 12.0, -7.0), about(0.7, Y) * centre, from_euler_yxz(-80.0, -30.0, 20.0)] {
                let at = head(raw, [5.0, 3.0, 38.0]);
                let (a, b) = (plain.apply(&at), levelled.apply(&at));
                assert!(geodesic_deg(a.quat, b.quat) < 1e-3, "centre {i}: {a:?} against {b:?}");
                for (p, q, what) in [(a.x, b.x, "x"), (a.y, b.y, "y"), (a.z, b.z, "z")] {
                    assert_near(p, q, 1e-4, what);
                }
            }
        }
    }

    #[test]
    fn a_turn_about_the_cameras_up_from_a_tipped_camera_is_yaw_alone() {
        let up = tipped_up();
        // A head level in the world, which the tipped camera sees tipped.
        let centre = crate::quat::rotation_from_two_vectors([0.0, 1.0, 0.0], up.map(|v| v as f32));
        let raw = about_up(30.0, up) * centre;

        let g = centred_with_up(centre, [0.0; 3], Some(up));
        let out = g.apply(&head(raw, [0.0; 3]));
        assert_near(out.yaw, 30.0, 0.05, "yaw");
        assert_near(out.pitch, 0.0, 0.05, "pitch");
        assert_near(out.roll, 0.0, 0.05, "roll");

        // Read about the camera's own y, the camera's tip leaks into pitch and roll.
        let plain = centred_with_up(centre, [0.0; 3], None).apply(&head(raw, [0.0; 3]));
        assert!(plain.pitch.abs() + plain.roll.abs() > 5.0, "pitch {}, roll {}", plain.pitch, plain.roll);
    }

    #[test]
    fn with_the_cameras_up_a_rise_reads_as_y_alone() {
        let up = tipped_up();
        let centre = crate::quat::rotation_from_two_vectors([0.0, 1.0, 0.0], up.map(|v| v as f32));
        let g = centred_with_up(centre, [1.0, 2.0, 50.0], Some(up));
        let out = g.apply(&head(centre, [1.0 + 3.0 * up[0], 2.0 + 3.0 * up[1], 50.0 + 3.0 * up[2]]));
        assert_near(out.x, 0.0, 1e-4, "x");
        assert_near(out.y, 3.0, 1e-4, "y");
        assert_near(out.z, 0.0, 1e-4, "z");
    }

    #[test]
    fn the_cameras_up_given_after_the_centre_levels_it_from_the_next_pose() {
        let up = tipped_up();
        let centre = crate::quat::rotation_from_two_vectors([0.0, 1.0, 0.0], up.map(|v| v as f32));
        let mut g = centred_with_up(centre, [0.0; 3], None);
        g.set_camera_up(Some(up));
        let out = g.apply(&head(about_up(30.0, up) * centre, [0.0; 3]));
        assert_near(out.yaw, 30.0, 0.05, "yaw");
        assert_near(out.pitch, 0.0, 0.05, "pitch");
    }

    #[test]
    fn a_session_reset_keeps_the_cameras_up() {
        let mut g = Guided::new();
        g.set_camera_up(Some(tipped_up()));
        g.session_reset();
        assert_eq!(g.up, Some(tipped_up()));
    }

    #[test]
    fn before_any_centre_the_head_is_as_given_with_an_up_or_without() {
        let mut g = Guided::new();
        g.set_camera_up(Some(tipped_up()));
        let raw = head(from_euler_yxz(20.0, 5.0, 3.0), [1.0, 2.0, 3.0]);
        assert_eq!(g.apply(&raw), Guided::new().apply(&raw));
    }

    #[test]
    fn a_turn_just_before_the_hold_comes_of_age_puts_the_centre_off() {
        let mut rig = Rig::quiet();
        let (mut t, mut angle, mut asked) = (0.0, 0.0, false);
        while t < 2.2 {
            // Asked off the windows' grid, so that the hold comes of age (at 2.05) inside a
            // window; the turn starts just after the last one judged (at 2.0).
            if !asked && t >= 0.05 {
                rig.request(Reason::Manual, t);
                asked = true;
            }
            if t > 2.0 {
                angle += 100.0 / 60.0;
            }
            rig.tick(yaw(angle), t);
            assert!(rig.taken.is_empty(), "taken mid-turn at {t}");
            t += 1.0 / 60.0;
        }
        let settled = yaw(angle);
        while t < 5.0 && rig.taken.is_empty() {
            rig.tick(settled, t);
            t += 1.0 / 60.0;
        }
        assert_eq!(rig.taken.len(), 1);
        assert_same_rotation(rig.g.mounting, settled.inverse(), "the centre is where the head settled");
    }
}
