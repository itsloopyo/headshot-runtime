// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! What a pose from ARKit's face tracking goes through: put on
//! OpenTrack's axes, taken relative to the centre ([`crate::guided`]), then smoothed: by Headlock
//! as a [`PoseFilter`] smooths a pose, which is how it starts ([`WEBCAM_SMOOTHING`]), or by
//! Accela or One Euro with a short average after to take up a spike on one frame. The app
//! scales the pose by its own sensitivities and sends it.

use crate::guided::{Guided, Reason, Taken};
use crate::output::{PoseFilter, Smoothing, WEBCAM_SMOOTHING};
use crate::pose::Pose;
use crate::quat::{slerp, Quat};
use crate::smoothing::{Engine, Smoother, SmoothingParams, ARKIT_ONE_EURO_LEAD_S};

/// The time constant of the average after the filter, in seconds. Its weight comes from the
/// time between frames, so 30 and 60 frames a second are smoothed alike.
pub const SPIKE_TAU_S: f64 = 0.016;

/// The time constant of a second average after the first, for poses from Apple's Vision face
/// landmarks ([`ArkitOutput::set_vision_average`]), in seconds. They come at about 30 frames a
/// second with jumps between detections; with the first average this lags them about as much
/// (about 45 ms) as a single 60 ms average did.
pub const VISION_TAU_S: f64 = 0.055;

/// A face anchor's transform in ARKit's world frame (column-major, as simd_float4x4 holds it)
/// as a head on OpenTrack's axes: position in centimetres with x and z turned about, since
/// ARKit has x to the player's left and z toward the player, and the rotation turned about
/// with them.
pub fn face_pose(transform: &[f32; 16], capture_ns: i64) -> Pose {
    let t = transform;
    let q = Quat::from_rotation_matrix([t[0], t[1], t[2], t[4], t[5], t[6], t[8], t[9], t[10]]);
    Pose {
        x: -f64::from(t[12]) * 100.0,
        y: f64::from(t[13]) * 100.0,
        z: -f64::from(t[14]) * 100.0,
        // diag(-1, 1, -1) R diag(-1, 1, -1): half a turn about Y either side of the rotation.
        quat: Quat::new(q.w, -q.x, q.y, -q.z),
        capture_ns,
        ..Pose::ZERO
    }
}

pub struct ArkitOutput {
    pub centre: Guided,
    engine: Engine,
    knob: f64,
    params: SmoothingParams,
    smoother: Smoother,
    /// Headlock, and the filter after it, when the engine is Headlock.
    held: PoseFilter,
    /// The pose given last, for the average, and the capture time of the frame before this one.
    last: Option<Pose>,
    last_time: f64,
    /// The second average, when on: the pose it gave last, and the time of the frame before.
    vision: Option<(Option<Pose>, f64)>,
}

fn checked_knob(knob: f64) -> Result<f64, String> {
    if knob.is_finite() {
        Ok(knob)
    } else {
        Err(format!("the smoothing is a finite number, not {knob}"))
    }
}

fn checked(engine: Engine) -> Result<Engine, String> {
    match engine {
        Engine::Accela | Engine::OneEuro | Engine::Headlock => Ok(engine),
        other => Err(format!("ARKit's poses are smoothed by headlock, accela or one-euro, not {other:?}")),
    }
}

/// `engine` at `knob`, Headlock with the rest of [`WEBCAM_SMOOTHING`].
fn smoothing(engine: Engine, knob: f64) -> Smoothing {
    Smoothing { engine, knob, ..WEBCAM_SMOOTHING }
}

impl ArkitOutput {
    /// A session about to start: its first tracked frame is the centre. `knob` is the
    /// smoothing, 0 for none at all to 1 heaviest, whatever the engine (where an [`crate::output::Output`]'s
    /// Headlock at 0 still holds lightly); one that is not finite is refused. Headlock holds an axis the
    /// head is not moving and runs a filter after it as [`WEBCAM_SMOOTHING`] does.
    pub fn new(engine: Engine, knob: f64) -> Result<ArkitOutput, String> {
        ArkitOutput::with(&smoothing(engine, knob))
    }

    /// As [`ArkitOutput::new`], with every smoothing setting given: [`WEBCAM_SMOOTHING`] for the
    /// runtime's own. Accela and One Euro take only the knob.
    pub fn with(smoothing: &Smoothing) -> Result<ArkitOutput, String> {
        let engine = checked(smoothing.engine)?;
        let knob = checked_knob(smoothing.knob)?;
        let params = SmoothingParams::arkit(knob);
        let mut held = PoseFilter::new();
        held.set_smoothing(smoothing)?;
        let mut centre = Guided::new();
        centre.session_reset();
        Ok(ArkitOutput { centre, engine, knob, smoother: Smoother::arkit(&params, ARKIT_ONE_EURO_LEAD_S), params, held, last: None, last_time: 0.0, vision: None })
    }

    /// The knob moved keeps the filters' state, so that the pose does not jump as a slider is
    /// dragged. Another filter starts from the next pose: its own state is from before it was
    /// put aside.
    pub fn set_smoothing(&mut self, engine: Engine, knob: f64) -> Result<(), String> {
        self.set_all_smoothing(&smoothing(engine, knob))
    }

    /// As [`ArkitOutput::set_smoothing`], with every smoothing setting given.
    pub fn set_all_smoothing(&mut self, smoothing: &Smoothing) -> Result<(), String> {
        // (First, as it is the one that refuses the filter after Headlock: nothing is changed by a
        // smoothing refused.)
        let engine = checked(smoothing.engine)?;
        let knob = checked_knob(smoothing.knob)?;
        self.held.set_smoothing(smoothing)?;
        self.apply(engine, knob, SmoothingParams::arkit(knob), ARKIT_ONE_EURO_LEAD_S);
        Ok(())
    }

    /// As [`ArkitOutput::set_smoothing`], with each filter's numbers as given and not as the
    /// knob would set them, for an app that lets each be set by hand after the knob. The knob
    /// still says whether there is any smoothing at all. `lead_s` is how far One Euro's output
    /// is led, in seconds. These are Accela's and One Euro's numbers, so Headlock is refused here.
    pub fn set_filters(&mut self, engine: Engine, knob: f64, params: SmoothingParams, lead_s: f64) -> Result<(), String> {
        if checked(engine)? == Engine::Headlock {
            return Err(String::from("each filter's numbers are accela's and one-euro's: headlock takes set_all_smoothing"));
        }
        let knob = checked_knob(knob)?;
        self.apply(engine, knob, params, lead_s);
        Ok(())
    }

    fn apply(&mut self, engine: Engine, knob: f64, params: SmoothingParams, lead_s: f64) {
        let was_off = self.knob <= 0.0;
        self.knob = knob;
        self.params = params;
        self.smoother.set_lead(lead_s);
        if engine != self.engine {
            self.engine = engine;
            self.restart_filters();
        } else if was_off {
            // Off, the filters were fed nothing: their state is from wherever the head was
            // when the knob went to nothing.
            self.smoother.reset(&self.params);
            self.held.reset();
        } else {
            self.smoother.set(&self.params);
        }
    }

    /// Whether the poses are Vision's, smoothed by a second average after the first
    /// ([`VISION_TAU_S`]). It starts again when a centre is taken or the screen turns, and is
    /// skipped with the knob at nothing.
    pub fn set_vision_average(&mut self, on: bool) {
        self.vision = on.then_some((None, 0.0));
    }

    fn restart_filters(&mut self) {
        self.smoother.reset(&self.params);
        self.held.reset();
        self.last = None;
    }

    /// ARKit's session was run again from nothing (at a start, after an interruption): see
    /// [`Guided::session_reset`].
    pub fn session_reset(&mut self) {
        self.centre.session_reset();
    }

    pub fn recenter(&mut self, reason: Reason, now_ns: i64) {
        self.centre.request(reason, now_ns);
    }

    /// The screen turned to another orientation: the head is seen another way up, so the
    /// filters start again and a recenter is asked for.
    pub fn turned(&mut self, now_ns: i64) {
        self.restart_filters();
        if let Some((last, _)) = &mut self.vision {
            *last = None;
        }
        self.centre.request(Reason::Rotation, now_ns);
    }

    /// One tracked frame at `now_ns`, the head as [`face_pose`] gives it. Returns whether a
    /// centre was taken on it, and the pose to use.
    pub fn step(&mut self, raw: &Pose, now_ns: i64) -> (Taken, Pose) {
        let taken = self.centre.tick(raw, now_ns);
        if taken != Taken::No {
            self.restart_filters();
        }
        let out = self.smooth(&self.centre.apply(raw));
        (taken, self.vision_average(out, taken != Taken::No))
    }

    fn vision_average(&mut self, pose: Pose, restart: bool) -> Pose {
        let knob = self.knob;
        let Some((last, last_time)) = &mut self.vision else { return pose };
        let time = pose.capture_ns as f64 / 1e9;
        let dt = time - std::mem::replace(last_time, time);
        let out = match *last {
            Some(last) if knob > 0.0 && !restart => {
                let a = if dt > 0.0 { 1.0 - (-dt / VISION_TAU_S).exp() } else { 1.0 };
                let b = 1.0 - a;
                Pose { x: a * pose.x + b * last.x, y: a * pose.y + b * last.y, z: a * pose.z + b * last.z, quat: slerp(last.quat, pose.quat, a as f32), ..pose }.with_euler_from_quat()
            }
            _ => pose,
        };
        *last = Some(out);
        out
    }

    fn smooth(&mut self, centred: &Pose) -> Pose {
        let time = centred.capture_ns as f64 / 1e9;
        let dt = time - std::mem::replace(&mut self.last_time, time);
        // At nothing the pose is as read, with no average either. It is still kept, so that
        // the knob turned up goes on from where the head is.
        if self.knob <= 0.0 {
            self.last = Some(*centred);
            return *centred;
        }
        if self.engine == Engine::Headlock {
            return self.held.filter(centred);
        }
        let mut out = self.smoother.filter(centred, time, self.engine);
        if let Some(last) = self.last {
            let a = if dt > 0.0 { 1.0 - (-dt / SPIKE_TAU_S).exp() } else { 1.0 };
            let mix = |new: f64, old: f64| a * new + (1.0 - a) * old;
            out = Pose { x: mix(out.x, last.x), y: mix(out.y, last.y), z: mix(out.z, last.z), quat: slerp(last.quat, out.quat, a as f32), ..out }.with_euler_from_quat();
        }
        self.last = Some(out);
        out
    }
}
