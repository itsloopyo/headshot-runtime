// SPDX-License-Identifier: LicenseRef-Headshot-Runtime AND ISC
// Copyright (c) 2026 itsloopyo
// Copyright (c) 2012-2016 Stanislaw Halik (the Accela filter, from opentrack's filter-accela;
// ISC, see THIRD-PARTY-NOTICES.md)

//! The output smoothing: the Accela filter (itself a port of
//! opentrack's filter-accela by Stanislaw Halik, ISC) with its quaternion form, the One-Euro
//! filter, and the one knob that tunes both for the Headshot models.

use serde::{Deserialize, Serialize};

use crate::pose::Pose;
use crate::quat::{self, slerp, Quat};

/// A long gap is integrated as at most this much time.
const ACCELA_MAX_DT: f64 = 0.066;
/// A dropped frame is integrated in steps; ordinary 30 Hz timestamp jitter is not split.
const ACCELA_STEP: f64 = 0.035;
const ACCELA_MIN_SMOOTHING: f64 = 0.001;

/// Piecewise-linear gain curve, flat past both ends.
pub struct Spline {
    points: Vec<(f64, f64)>,
}

impl Spline {
    pub fn new(mut points: Vec<(f64, f64)>) -> Spline {
        assert!(!points.is_empty(), "a gain curve needs at least one point");
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        Spline { points }
    }

    pub fn value(&self, input: f64) -> f64 {
        let x = input.abs();
        let (first, last) = (self.points[0], self.points[self.points.len() - 1]);
        if x < first.0 {
            return first.1;
        }
        if x > last.0 {
            return last.1;
        }
        for w in self.points.windows(2) {
            let (p0, p1) = (w[0], w[1]);
            if x >= p0.0 && x <= p1.0 {
                return p0.1 + (x - p0.0) / (p1.0 - p0.0) * (p1.1 - p0.1);
            }
        }
        last.1
    }
}

fn rotation_gain() -> Spline {
    Spline::new(vec![
        (0.0, 0.0),
        (0.2, 0.05),
        (0.4, 0.15),
        (0.7, 0.4),
        (1.0, 0.9),
        (1.5, 2.0),
        (2.2, 4.5),
        (3.0, 8.0),
        (4.0, 12.0),
        (5.0, 16.0),
        (6.5, 21.0),
        (8.0, 25.0),
    ])
}

fn position_gain() -> Spline {
    Spline::new(vec![
        (0.0, 0.0),
        (0.2, 0.05),
        (0.5, 0.2),
        (0.8, 0.5),
        (1.2, 1.2),
        (1.8, 3.0),
        (2.6, 6.0),
        (3.5, 10.0),
        (4.5, 14.0),
        (6.0, 19.0),
        (7.5, 24.0),
        (9.5, 30.0),
    ])
}

/// The part of `gap` past `band` either way.
fn past(gap: f64, band: f64) -> f64 {
    (gap.abs() - band).max(0.0).copysign(gap)
}

struct AccelaAxis {
    deadzone: f64,
    smoothing: f64,
    minimum_gain: f64,
    last_output: f64,
    last_input: f64,
    last_time: f64,
}

impl AccelaAxis {
    fn new(deadzone: f64, smoothing: f64, minimum_gain: f64) -> AccelaAxis {
        AccelaAxis { deadzone, smoothing, minimum_gain, last_output: 0.0, last_input: 0.0, last_time: 0.0 }
    }

    fn filter(&mut self, value: f64, time: f64, curve: &Spline) -> f64 {
        if self.last_time == 0.0 {
            self.last_output = value;
            self.last_input = value;
            self.last_time = time;
            return value;
        }
        let raw_dt = time - self.last_time;
        if raw_dt <= 0.0 {
            return self.last_output;
        }
        let dt = raw_dt.min(ACCELA_MAX_DT);
        let steps = (dt / ACCELA_STEP).ceil() as u32;
        let step_dt = dt / steps as f64;
        let input_delta = value - self.last_input;
        for step in 1..=steps {
            let sampled = if steps == 1 { value } else { self.last_input + input_delta * step as f64 / steps as f64 };
            let full = sampled - self.last_output;
            if full.abs() < self.deadzone {
                continue;
            }
            let delta = full - self.deadzone.copysign(full);
            let smoothing = self.smoothing.max(ACCELA_MIN_SMOOTHING);
            let normalized = delta / smoothing;
            let gain = self.minimum_gain.max(curve.value(normalized.abs()));
            let filtered = normalized.abs().copysign(delta) * gain;
            let raw_step = filtered * smoothing * step_dt;
            // Never step past the input.
            self.last_output += raw_step.abs().min(full.abs()).copysign(full);
        }
        self.last_input = value;
        self.last_time = time;
        self.last_output
    }
}

/// Accela on rotation, integrated as an axis-angle step towards the input.
struct AccelaQuat {
    deadzone: f64,
    smoothing: f64,
    last_output: Quat,
    last_input: Quat,
    last_time: f64,
}

impl AccelaQuat {
    fn filter(&mut self, q: Quat, time: f64, curve: &Spline) -> Quat {
        if self.last_time == 0.0 {
            self.last_output = q;
            self.last_input = q;
            self.last_time = time;
            return q;
        }
        let raw_dt = time - self.last_time;
        if raw_dt <= 0.0 {
            return self.last_output;
        }
        let dt = raw_dt.min(ACCELA_MAX_DT);
        let steps = (dt / ACCELA_STEP).ceil() as u32;
        let step_dt = dt / steps as f64;
        for step in 1..=steps {
            let sampled = if steps == 1 { q } else { slerp(self.last_input, q, step as f32 / steps as f32) };
            let input = if sampled.dot(self.last_output) < 0.0 { -sampled } else { sampled };
            let delta_q = input * self.last_output.inverse();
            let delta_angle = (delta_q.angle() as f64).to_degrees();
            let axis = delta_q.axis();
            if delta_angle.abs() < self.deadzone {
                continue;
            }
            let dz = delta_angle - self.deadzone.copysign(delta_angle);
            let smoothing = self.smoothing.max(ACCELA_MIN_SMOOTHING);
            let normalized = dz / smoothing;
            let gain = curve.value(normalized.abs());
            let filtered = normalized.abs().copysign(dz) * gain;
            let raw_angle = filtered * smoothing * step_dt;
            let angle = raw_angle.abs().min(delta_angle.abs()).to_radians() as f32;
            // delta_q is in the world frame, so the partial step pre-multiplies.
            self.last_output = (Quat::from_axis_angle(angle, axis[0], axis[1], axis[2]) * self.last_output).normalize();
        }
        self.last_input = q;
        self.last_time = time;
        self.last_output
    }
}

pub struct Accela {
    x: AccelaAxis,
    y: AccelaAxis,
    z: AccelaAxis,
    rotation: AccelaQuat,
    rotation_gain: Spline,
    position_gain: Spline,
}

impl Accela {
    fn new(p: &SmoothingParams, depth_gain_floor: f64) -> Accela {
        let (x, y, z, rotation) = Accela::fresh_axes(p, depth_gain_floor);
        Accela { x, y, z, rotation, rotation_gain: rotation_gain(), position_gain: position_gain() }
    }

    fn fresh_axes(p: &SmoothingParams, depth_gain_floor: f64) -> (AccelaAxis, AccelaAxis, AccelaAxis, AccelaQuat) {
        (
            AccelaAxis::new(p.accela_position_deadzone, p.accela_position_smoothing, 0.0),
            AccelaAxis::new(p.accela_position_deadzone, p.accela_position_smoothing, 0.0),
            AccelaAxis::new(p.accela_position_deadzone, p.accela_position_smoothing, depth_gain_floor),
            AccelaQuat {
                deadzone: p.accela_rotation_deadzone,
                smoothing: p.accela_rotation_smoothing,
                last_output: Quat::IDENTITY,
                last_input: Quat::IDENTITY,
                last_time: 0.0,
            },
        )
    }

    /// Back to [`Accela::new`]'s state, keeping the gain curves, which never change.
    fn reset(&mut self, p: &SmoothingParams, depth_gain_floor: f64) {
        (self.x, self.y, self.z, self.rotation) = Accela::fresh_axes(p, depth_gain_floor);
    }

    fn set(&mut self, p: &SmoothingParams) {
        for a in [&mut self.x, &mut self.y, &mut self.z] {
            a.deadzone = p.accela_position_deadzone;
            a.smoothing = p.accela_position_smoothing;
        }
        self.rotation.deadzone = p.accela_rotation_deadzone;
        self.rotation.smoothing = p.accela_rotation_smoothing;
    }

    fn close(&mut self, target: &Pose, share: f64, band_deg: f64, band_cm: f64) -> Pose {
        for (axis, to) in [(&mut self.x, target.x), (&mut self.y, target.y), (&mut self.z, target.z)] {
            axis.last_output += share * past(to - axis.last_output, band_cm);
        }
        let r = &mut self.rotation;
        let gap = ((target.quat * r.last_output.inverse()).angle() as f64).to_degrees();
        if gap > band_deg {
            r.last_output = slerp(r.last_output, target.quat, (share * (gap - band_deg) / gap) as f32).normalize();
        }
        let (yaw, pitch, roll) = quat::to_euler_yxz(r.last_output);
        Pose { x: self.x.last_output, y: self.y.last_output, z: self.z.last_output, yaw, pitch, roll, quat: r.last_output, capture_ns: target.capture_ns }
    }

    fn filter(&mut self, d: &Pose, time: f64) -> Pose {
        let q = self.rotation.filter(d.quat, time, &self.rotation_gain);
        let (yaw, pitch, roll) = quat::to_euler_yxz(q);
        Pose {
            x: self.x.filter(d.x, time, &self.position_gain),
            y: self.y.filter(d.y, time, &self.position_gain),
            z: self.z.filter(d.z, time, &self.position_gain),
            yaw,
            pitch,
            roll,
            quat: q,
            capture_ns: d.capture_ns,
        }
    }
}

struct OneEuroAxis {
    min_cutoff: f64,
    beta: f64,
    wrap: bool,
    prev_value: f64,
    prev_derivative: f64,
    initialized: bool,
}

const ONE_EURO_D_CUTOFF: f64 = 1.0;

fn smoothing_alpha(dt: f64, cutoff: f64) -> f64 {
    let tau = 1.0 / (2.0 * std::f64::consts::PI * cutoff);
    1.0 / (1.0 + tau / dt)
}

impl OneEuroAxis {
    fn new(min_cutoff: f64, beta: f64, wrap: bool) -> OneEuroAxis {
        OneEuroAxis { min_cutoff, beta, wrap, prev_value: 0.0, prev_derivative: 0.0, initialized: false }
    }

    /// The filtered value, run on by `lead_s` seconds at the speed the filter holds.
    fn filter(&mut self, value: f64, dt: f64, lead_s: f64) -> f64 {
        if dt <= 0.0 {
            return value;
        }
        if !self.initialized {
            self.initialized = true;
            self.prev_value = value;
            self.prev_derivative = 0.0;
            return value;
        }
        let wrap = |d: f64| if self.wrap { quat::wrap_deg(d) } else { d };
        let derivative = wrap(value - self.prev_value) / dt;
        let alpha_d = smoothing_alpha(dt, ONE_EURO_D_CUTOFF);
        let smoothed_d = alpha_d * derivative + (1.0 - alpha_d) * self.prev_derivative;
        let alpha = smoothing_alpha(dt, self.min_cutoff + self.beta * smoothed_d.abs());
        // Angles blend along the shortest path and stay wrapped, or a blend across the
        // +-180 seam goes the long way round.
        let result = if self.wrap {
            quat::wrap_deg(self.prev_value + alpha * quat::wrap_deg(value - self.prev_value))
        } else {
            alpha * value + (1.0 - alpha) * self.prev_value
        };
        self.prev_value = result;
        self.prev_derivative = smoothed_d;
        if lead_s > 0.0 {
            let led = result + smoothed_d * lead_s;
            return if self.wrap { quat::wrap_deg(led) } else { led };
        }
        result
    }
}

/// One-Euro on each axis. For the Headshot models nothing is led: on the phone a lead made
/// every hard stop bounce back. ARKit's poses are led ([`Smoother::arkit`]).
pub struct OneEuro {
    axes: [OneEuroAxis; 6],
    lead_s: f64,
}

impl OneEuro {
    fn new(p: &SmoothingParams, lead_s: f64) -> OneEuro {
        let pos = |_| OneEuroAxis::new(p.one_euro_pos_min_cutoff, p.one_euro_pos_beta, false);
        let rot = |_| OneEuroAxis::new(p.one_euro_rot_min_cutoff, p.one_euro_rot_beta, true);
        let [x, y, z] = [0, 1, 2].map(pos);
        let [a, b, c] = [0, 1, 2].map(rot);
        OneEuro { axes: [x, y, z, a, b, c], lead_s }
    }

    fn set(&mut self, p: &SmoothingParams) {
        for (i, a) in self.axes.iter_mut().enumerate() {
            if i < 3 {
                a.min_cutoff = p.one_euro_pos_min_cutoff;
                a.beta = p.one_euro_pos_beta;
            } else {
                a.min_cutoff = p.one_euro_rot_min_cutoff;
                a.beta = p.one_euro_rot_beta;
            }
        }
    }

    fn close(&mut self, target: &Pose, share: f64, band_deg: f64, band_cm: f64) -> Pose {
        // Started again and given no pose with a time step since, it keeps none to move.
        if !self.axes[0].initialized {
            return *target;
        }
        let to = [target.x, target.y, target.z, target.yaw, target.pitch, target.roll];
        for (axis, to) in self.axes.iter_mut().zip(to) {
            let gap = if axis.wrap { quat::wrap_deg(to - axis.prev_value) } else { to - axis.prev_value };
            axis.prev_value += share * past(gap, if axis.wrap { band_deg } else { band_cm });
            if axis.wrap {
                axis.prev_value = quat::wrap_deg(axis.prev_value);
            }
        }
        let [x, y, z, yaw, pitch, roll] = [0, 1, 2, 3, 4, 5].map(|i| self.axes[i].prev_value);
        Pose { x, y, z, yaw, pitch, roll, quat: quat::from_euler_yxz(yaw, pitch, roll), capture_ns: target.capture_ns }
    }

    fn filter(&mut self, d: &Pose, dt: f64) -> Pose {
        let lead = self.lead_s;
        let [x, y, z, yaw, pitch, roll] = &mut self.axes;
        let (yaw, pitch, roll) = (yaw.filter(d.yaw, dt, lead), pitch.filter(d.pitch, dt, lead), roll.filter(d.roll, dt, lead));
        Pose {
            x: x.filter(d.x, dt, lead),
            y: y.filter(d.y, dt, lead),
            z: z.filter(d.z, dt, lead),
            yaw,
            pitch,
            roll,
            quat: quat::from_euler_yxz(yaw, pitch, roll),
            capture_ns: d.capture_ns,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    Off,
    #[default]
    Accela,
    OneEuro,
    /// [`crate::steady`] alone, which reads whether the head is moving from the picture and so
    /// runs in the Headshot tracker ([`crate::tracker::Tracker::set_steadying`]) rather than here.
    Steady,
    /// [`crate::steady`], then [`crate::headlock`], which reads the face's motion from the Headshot
    /// tracker and so runs in the webcam session rather than here.
    #[serde(alias = "hold")]
    Headlock,
}

impl Engine {
    /// The old name of [`Engine::Headlock`].
    #[deprecated(note = "use Engine::Headlock")]
    #[allow(non_upper_case_globals)]
    pub const Hold: Engine = Engine::Headlock;

    /// The name an app shows its user.
    pub fn label(self) -> &'static str {
        match self {
            Engine::Off => "Off",
            Engine::Accela => "Accela",
            Engine::OneEuro => "One Euro",
            Engine::Steady => "Steady",
            Engine::Headlock => "Headlock",
        }
    }

    /// The filter a host names: "off", "accela", "one-euro", "steady" or "headlock".
    pub fn from_name(name: &str) -> Result<Engine, String> {
        match name {
            "off" => Ok(Engine::Off),
            "accela" => Ok(Engine::Accela),
            "one-euro" => Ok(Engine::OneEuro),
            "steady" => Ok(Engine::Steady),
            // ("hold" is its old name, which an app's kept settings may still give.)
            "headlock" | "hold" => Ok(Engine::Headlock),
            other => Err(format!("no smoothing called {other:?}: it is \"off\", \"accela\", \"one-euro\", \"steady\" or \"headlock\"")),
        }
    }

    /// Whether the Headshot tracker's pose goes through [`crate::steady`] for this engine.
    /// Accela and One Euro were tuned on the pose as read, and Off is the pose as read.
    pub fn steadies(self) -> bool {
        matches!(self, Engine::Steady | Engine::Headlock)
    }

    /// The filter after Headlock a host names: "one-euro" or "accela", or with none named the
    /// default's ([`crate::output::WEBCAM_SMOOTHING`]).
    pub fn after_headlock_from_name(name: Option<&str>) -> Result<Engine, String> {
        match name {
            None => Ok(crate::output::WEBCAM_SMOOTHING.after_engine),
            Some("one-euro") => Ok(Engine::OneEuro),
            Some("accela") => Ok(Engine::Accela),
            Some(other) => Err(format!("no filter after Headlock called {other:?}: it is \"one-euro\" or \"accela\"")),
        }
    }

    /// The old name of [`Engine::after_headlock_from_name`].
    #[deprecated(note = "use after_headlock_from_name")]
    pub fn after_hold_from_name(name: Option<&str>) -> Result<Engine, String> {
        Engine::after_headlock_from_name(name)
    }
}

/// Every filter parameter, all set from one knob by [`SmoothingParams::from_knob`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmoothingParams {
    pub accela_rotation_deadzone: f64,
    pub accela_position_deadzone: f64,
    pub accela_rotation_smoothing: f64,
    pub accela_position_smoothing: f64,
    pub one_euro_pos_min_cutoff: f64,
    pub one_euro_pos_beta: f64,
    pub one_euro_rot_min_cutoff: f64,
    pub one_euro_rot_beta: f64,
}

/// The knob the smoothing tests run the Headshot models' filters at.
pub const DEFAULT_KNOB: f64 = 0.75;

/// A parameter at `t` of the knob, on a log-linear ridge from `lo` at 0 through `mid` at
/// `pivot` to `hi` at 1.
fn ridge(t: f64, lo: f64, mid: f64, hi: f64, pivot: f64) -> f64 {
    if t <= pivot {
        (lo.ln() + (mid.ln() - lo.ln()) * (t / pivot)).exp()
    } else {
        (mid.ln() + (hi.ln() - mid.ln()) * ((t - pivot) / (1.0 - pivot))).exp()
    }
}

/// Accela's knob (as [`SmoothingParams::from_knob`] takes it) for poses from a tracker that is not
/// Headshot's own, such as a phone app or OpenTrack sending over UDP: light, as such a tracker
/// may smooth already. (Headstart's amount for them, 2026-12-02.)
pub const EXTERNAL_TRACKER_KNOB: f64 = 0.15;

/// Deprecated: ARKit's poses start on [`crate::output::WEBCAM_SMOOTHING`], as every tracker's do.
/// This was ARKit's own knob for Accela.
#[deprecated(note = "ARKit's poses start on output::WEBCAM_SMOOTHING")]
pub const ARKIT_DEFAULT_KNOB: f64 = 0.33;
/// How far One Euro's output is led on ARKit's poses, in seconds.
pub const ARKIT_ONE_EURO_LEAD_S: f64 = 0.020;

impl SmoothingParams {
    /// For ARKit's poses from a TrueDepth camera: 0 is
    /// lightest, 1 heaviest, each parameter on a ridge through its value at a half.
    pub fn arkit(knob: f64) -> SmoothingParams {
        let t = knob.clamp(0.0, 1.0);
        let ridge = |lo: f64, mid: f64, hi: f64| ridge(t, lo, mid, hi, 0.5);
        SmoothingParams {
            accela_rotation_deadzone: ridge(0.01, 0.03, 0.3),
            accela_position_deadzone: ridge(0.01, 0.02, 0.3),
            accela_rotation_smoothing: ridge(0.3, 1.4, 4.0),
            accela_position_smoothing: ridge(0.3, 1.6, 4.0),
            one_euro_rot_min_cutoff: ridge(3.0, 1.2, 0.35),
            one_euro_rot_beta: ridge(0.30, 0.10, 0.035),
            one_euro_pos_min_cutoff: ridge(2.0, 1.0, 0.3),
            one_euro_pos_beta: ridge(0.06, 0.02, 0.007),
        }
    }

    /// For Apple Vision's poses, on a device with no TrueDepth camera: as [`SmoothingParams::arkit`],
    /// with Accela's smoothing on ridges through 3.0 (rotation) and 3.4 (position) at a half, as
    /// Vision's poses are noisier. (headcam-ios's numbers, 2026-12-02.)
    pub fn vision(knob: f64) -> SmoothingParams {
        let t = knob.clamp(0.0, 1.0);
        let scaled = |mid: f64, truedepth_mid: f64| ridge(t, mid * 0.3 / truedepth_mid, mid, mid * 4.0 / truedepth_mid, 0.5);
        SmoothingParams { accela_rotation_smoothing: scaled(3.0, 1.4), accela_position_smoothing: scaled(3.4, 1.6), ..SmoothingParams::arkit(knob) }
    }

    /// For the Headshot models: 0 is
    /// lightest, 1 heaviest, each parameter on a log-linear ridge through its middle value.
    pub fn from_knob(knob: f64) -> SmoothingParams {
        let t = knob.clamp(0.0, 1.0);
        let ridge = |lo: f64, mid: f64, hi: f64, pivot: f64| ridge(t, lo, mid, hi, pivot);
        SmoothingParams {
            one_euro_rot_min_cutoff: ridge(3.0, 0.351327121257782, 0.35, 0.75),
            one_euro_rot_beta: ridge(0.30, 0.019368723034858704, 0.01, 0.75),
            one_euro_pos_min_cutoff: ridge(2.0, 0.548589506527675, 0.3, 0.75),
            one_euro_pos_beta: ridge(0.06, 0.011848488281361477, 0.007, 0.75),
            // A higher divisor is what buys heaviness; the deadzone is a jitter gate and
            // barely moves, since a large one freezes the output until the error clears it.
            accela_rotation_smoothing: ridge(0.3, 1.4, 2.4, 0.5),
            accela_position_smoothing: ridge(0.3, 1.6, 2.6, 0.5),
            accela_rotation_deadzone: ridge(0.01, 0.03, 0.06, 0.5),
            accela_position_deadzone: ridge(0.01, 0.02, 0.05, 0.5),
        }
    }
}

/// Both engines stay live, so switching engine or
/// moving the knob keeps filter state.
pub struct Smoother {
    accela: Accela,
    one_euro: OneEuro,
    last_time: f64,
    depth_gain_floor: f64,
    lead_s: f64,
}

/// Accela's least gain on depth for the Headshot models, which makes a small depth step settle
/// within a second at 15 to 60 Hz.
const HEADSHOT_DEPTH_GAIN_FLOOR: f64 = 4.0;

impl Smoother {
    pub fn new(p: &SmoothingParams) -> Smoother {
        Smoother::with(p, HEADSHOT_DEPTH_GAIN_FLOOR, 0.0)
    }

    /// For ARKit's poses: Accela with no least gain on depth, and
    /// One Euro's output led by `lead_s` seconds.
    pub fn arkit(p: &SmoothingParams, lead_s: f64) -> Smoother {
        Smoother::with(p, 0.0, lead_s)
    }

    fn with(p: &SmoothingParams, depth_gain_floor: f64, lead_s: f64) -> Smoother {
        Smoother { accela: Accela::new(p, depth_gain_floor), one_euro: OneEuro::new(p, lead_s), last_time: 0.0, depth_gain_floor, lead_s }
    }

    pub fn set(&mut self, p: &SmoothingParams) {
        self.accela.set(p);
        self.one_euro.set(p);
    }

    /// How far One Euro's output is led, in seconds, from the next pose on.
    pub fn set_lead(&mut self, lead_s: f64) {
        self.lead_s = lead_s;
        self.one_euro.lead_s = lead_s;
    }

    /// `time` in seconds on the capture clock.
    pub fn filter(&mut self, d: &Pose, time: f64, engine: Engine) -> Pose {
        match engine {
            Engine::Off => {
                self.last_time = time;
                *d
            }
            Engine::Accela => {
                self.last_time = time;
                self.accela.filter(d, time)
            }
            Engine::OneEuro => {
                let raw = if self.last_time == 0.0 { 0.0 } else { time - self.last_time };
                // Capped at about two frames, as Accela is: a long pause would otherwise be
                // a step the derivative term amplifies.
                let dt = if raw <= 0.0 { 0.0 } else { raw.min(ACCELA_MAX_DT) };
                self.last_time = time;
                self.one_euro.filter(d, dt)
            }
            Engine::Steady | Engine::Headlock => unreachable!("{engine:?} runs in the webcam session, which has the tracker's signals"),
        }
    }

    pub fn reset(&mut self, p: &SmoothingParams) {
        self.accela.reset(p, self.depth_gain_floor);
        self.one_euro = OneEuro::new(p, self.lead_s);
        self.last_time = 0.0;
    }

    /// Moves what `engine` (Accela or One Euro) last gave towards `target`, by `share` of its
    /// distance past `band_deg` of rotation and `band_cm` on each axis of position, and returns
    /// it there: the filter goes on from that pose. `engine` is the one that filtered last.
    /// (One Euro's pose is given as it keeps it, without its lead, and its band is on each
    /// angle.)
    pub(crate) fn close(&mut self, target: &Pose, share: f64, band_deg: f64, band_cm: f64, engine: Engine) -> Pose {
        match engine {
            Engine::Accela => self.accela.close(target, share, band_deg, band_cm),
            Engine::OneEuro => self.one_euro.close(target, share, band_deg, band_cm),
            Engine::Off | Engine::Steady | Engine::Headlock => unreachable!("{engine:?} keeps no pose to move"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(yaw: f64, x: f64, ns: i64) -> Pose {
        Pose { yaw, x, quat: quat::from_euler_yxz(yaw, 0.0, 0.0), capture_ns: ns, ..Pose::ZERO }
    }

    /// A smoother whose `engine` has settled at yaw 10, x 1.
    fn settled(engine: Engine) -> Smoother {
        let mut s = Smoother::new(&SmoothingParams::from_knob(1.0));
        for k in 1..=3 {
            s.filter(&pose(10.0, 1.0, k * 33_000_000), k as f64 * 0.033, engine);
        }
        s
    }

    #[test]
    fn close_leaves_a_pose_inside_the_band_where_it_is() {
        for engine in [Engine::Accela, Engine::OneEuro] {
            let p = settled(engine).close(&pose(10.4, 1.2, 0), 0.5, 0.5, 0.25, engine);
            assert!((p.yaw - 10.0).abs() < 1e-4 && (p.x - 1.0).abs() < 1e-9, "{engine:?}: {} {}", p.yaw, p.x);
        }
    }

    #[test]
    fn close_moves_a_share_of_the_distance_past_the_band_and_the_filter_goes_on_from_there() {
        for engine in [Engine::Accela, Engine::OneEuro] {
            let mut s = settled(engine);
            // 4 degrees and 2 cm off: half of the 3.5 degrees and of the 1.75 cm past the band.
            let p = s.close(&pose(14.0, 3.0, 0), 0.5, 0.5, 0.25, engine);
            assert!((p.yaw - 11.75).abs() < 1e-3 && (p.x - 1.875).abs() < 1e-9, "{engine:?}: {} {}", p.yaw, p.x);
            let next = s.filter(&pose(11.75, 1.875, 4 * 33_000_000), 4.0 * 0.033, engine);
            assert!((next.yaw - 11.75).abs() < 1e-3 && (next.x - 1.875).abs() < 1e-6, "{engine:?} went on from {} {}", next.yaw, next.x);
        }
    }

    #[test]
    fn close_takes_the_short_way_across_the_seam() {
        for engine in [Engine::Accela, Engine::OneEuro] {
            let mut s = Smoother::new(&SmoothingParams::from_knob(1.0));
            for k in 1..=3 {
                s.filter(&pose(179.0, 0.0, k * 33_000_000), k as f64 * 0.033, engine);
            }
            let p = s.close(&pose(-178.0, 0.0, 0), 0.5, 0.5, 0.25, engine);
            assert!((quat::wrap_deg(p.yaw - 179.0) - 1.25).abs() < 1e-3, "{engine:?}: {}", p.yaw);
        }
    }

    #[test]
    fn one_euro_started_again_has_no_pose_to_close_from() {
        let mut s = settled(Engine::OneEuro);
        s.reset(&SmoothingParams::from_knob(1.0));
        let head = pose(20.0, 2.0, 5 * 33_000_000);
        // Its first pose after starting again comes with no time step and is passed through.
        assert_eq!(s.filter(&head, 5.0 * 0.033, Engine::OneEuro).yaw, 20.0);
        assert_eq!(s.close(&head, 0.15, 0.5, 0.25, Engine::OneEuro).yaw, 20.0);
    }
}
