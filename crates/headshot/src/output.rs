// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! What a tracked pose goes through after the tracker: anchored
//! at the eyes, taken relative to the centre ([`crate::calibration`]), then smoothed.

use crate::calibration::{Calibration, Centre, Tick};
use crate::headlock::{Headlock, HeadlockParams, Signals};
use crate::pose::Pose;
use crate::smoothing::{Engine, Smoother, SmoothingParams};

/// The head-centre to eye offset the pose is anchored to, centimetres.
pub const EYE_UP_CM: f64 = 3.5;
pub const EYE_FORWARD_CM: f64 = 2.5;
/// Every smoothing setting an [`Output`] runs with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Smoothing {
    pub engine: Engine,
    /// 0 lightest to 1 heaviest.
    pub knob: f64,
    /// How firmly Headlock holds an axis the head is not moving while it moves another, 0 not at
    /// all to 1 most.
    pub moves: f64,
    /// The filter run on what Headlock gives: One Euro or Accela.
    pub after_engine: Engine,
    /// That filter's knob, 0 for none.
    pub after_headlock: f64,
}

/// The smoothing the Headshot trackers start with, and a host's unless it sets its own: Headlock
/// at 0.5, holding an axis the head is not moving at 0.25 while it moves another, with
/// Accela at 0.35 after it. The owner set this for the runtime and every consumer of it. The
/// numbers are from a sweep, with [`crate::fill`]'s, for the least lag and judder together
/// with One Euro after Headlock (2026-12-08); Accela took One Euro's place at the same numbers
/// (2026-12-09), and the fill's numbers were set again for it (2026-12-12).
pub const WEBCAM_SMOOTHING: Smoothing = Smoothing { engine: Engine::Headlock, knob: 0.5, moves: 0.25, after_engine: Engine::Accela, after_headlock: 0.35 };

/// How far the filter after Headlock may be from Headlock's pose on a still head before it is moved
/// towards it: degrees of rotation, and centimetres on each axis of position. Inside it the
/// filter is left to hide what is left of the pose net's noise. (With no band a still head's
/// view stepped twice as far a frame on owner1.hcr.)
pub const STOPPED_BAND_DEG: f64 = 0.5;
pub const STOPPED_BAND_CM: f64 = 0.25;

pub struct Output {
    pub calibration: Calibration,
    engine: Engine,
    params: SmoothingParams,
    smoother: Smoother,
    headlock_params: HeadlockParams,
    headlock: Headlock,
    after_headlock: f64,
    /// The filter run on what Headlock gives: One Euro or Accela.
    after_engine: Engine,
    after_params: SmoothingParams,
    after: Smoother,
    closes_on_a_still_head: bool,
}

impl Output {
    /// `knob` is the smoothing, 0 lightest to 1 heaviest; `moves` how firmly Headlock holds an
    /// axis the head is not moving while it moves another, 0 not at all to 1 most;
    /// `after_headlock` the knob of the filter run on what Headlock gives (One Euro, unless
    /// [`Output::set_after_engine`] makes it Accela; [`Output::with`] takes it whole), 0 for
    /// none. Headlock
    /// passes a moving head through as read, and with it the net's noise.
    pub fn new(centre: Option<Centre>, engine: Engine, knob: f64, moves: f64, after_headlock: f64) -> Output {
        let params = SmoothingParams::from_knob(knob);
        let after_params = SmoothingParams::from_knob(after_headlock);
        Output {
            calibration: Calibration::new(centre),
            engine,
            smoother: Smoother::new(&params),
            params,
            headlock_params: HeadlockParams::new(knob, moves),
            headlock: Headlock::default(),
            after_headlock,
            after_engine: Engine::OneEuro,
            after: Smoother::new(&after_params),
            after_params,
            closes_on_a_still_head: true,
        }
    }

    /// An output running `smoothing`. Refuses a filter after Headlock other than One Euro or Accela.
    pub fn with(centre: Option<Centre>, smoothing: &Smoothing) -> Result<Output, String> {
        let mut output = Output::new(centre, smoothing.engine, smoothing.knob, smoothing.moves, smoothing.after_headlock);
        output.set_after_engine(smoothing.after_engine)?;
        Ok(output)
    }

    /// An output running [`WEBCAM_SMOOTHING`].
    pub fn webcam_default() -> Output {
        Output::with(None, &WEBCAM_SMOOTHING).expect("the default's filter after Headlock is one Headlock takes")
    }

    pub fn engine(&self) -> Engine {
        self.engine
    }

    pub fn set_knobs(&mut self, knob: f64, moves: f64, after_headlock: f64) {
        self.params = SmoothingParams::from_knob(knob);
        self.smoother.set(&self.params);
        self.headlock_params = HeadlockParams::new(knob, moves);
        let was_off = self.after_headlock == 0.0;
        self.after_headlock = after_headlock;
        self.after_params = SmoothingParams::from_knob(after_headlock);
        // Off, it was fed nothing: its state is from wherever the head was when it went off.
        if was_off {
            self.after.reset(&self.after_params);
        } else {
            self.after.set(&self.after_params);
        }
    }

    /// Every smoothing setting at once, as a host asks for them: the engine, the filter after
    /// Headlock ([`Output::set_after_engine`]) and the knobs ([`Output::set_knobs`]).
    pub fn set_smoothing(&mut self, engine: Engine, after_engine: Engine, knob: f64, moves: f64, after_headlock: f64) -> Result<(), String> {
        // (First, as it is the one that refuses: nothing is changed by a smoothing refused.)
        self.set_after_engine(after_engine)?;
        self.set_engine(engine);
        self.set_knobs(knob, moves, after_headlock);
        Ok(())
    }

    /// Accela's and One Euro's parameters one by one, in place of those the knob set, and how far
    /// One Euro's output is led, in seconds: for a host whose user sets each. Headlock and the
    /// filter after it keep the knob's. A later [`Output::set_knobs`] puts the knob's parameters
    /// back, and leaves the lead.
    pub fn set_filter_params(&mut self, params: SmoothingParams, lead_s: f64) {
        self.params = params;
        self.smoother.set(&self.params);
        self.smoother.set_lead(lead_s);
    }

    pub fn after_engine(&self) -> Engine {
        self.after_engine
    }

    /// Whether the filter after Headlock is brought to Headlock's pose once the head is still (see
    /// [`Output::smooth`]); on unless turned off. Off suits poses whose stillness is told from
    /// their own speed and not from a picture (ARKit's in a hand-held iPad): there a slow sway
    /// counts as still, and the filter after Headlock is what keeps it off the view.
    pub fn set_closes_on_a_still_head(&mut self, on: bool) {
        self.closes_on_a_still_head = on;
    }

    /// The filter run after Headlock: One Euro or Accela. Changed, it starts again, as its state is
    /// the other filter's. None other is taken.
    pub fn set_after_engine(&mut self, engine: Engine) -> Result<(), String> {
        if !matches!(engine, Engine::OneEuro | Engine::Accela) {
            return Err(format!("the filter after Headlock is one-euro or accela, not {engine:?}"));
        }
        if engine != self.after_engine {
            self.after_engine = engine;
            self.after.reset(&self.after_params);
        }
        Ok(())
    }

    /// The filter picked last ran on poses from before it was put aside, so both start again.
    pub fn set_engine(&mut self, engine: Engine) {
        if engine != self.engine {
            self.engine = engine;
            self.restart_filters();
        }
    }

    /// Poses on another scale, such as at a new field of view: the centre goes and the
    /// filters start again. A press not yet applied stands ([`Calibration::forget_centre`]).
    pub fn restart(&mut self) {
        self.calibration.forget_centre();
        self.restart_filters();
    }

    /// Goes on from a centre kept from another session, in place of this one's: the filters
    /// start again from it, as at a centre taken.
    pub fn restore(&mut self, centre: Centre) {
        self.calibration.restore(centre);
        self.restart_filters();
    }

    /// The smoothing starts again, as at a centre taken: for poses centred elsewhere (ARKit's).
    pub fn restart_filters(&mut self) {
        self.smoother.reset(&self.params);
        self.headlock.reset();
        self.after.reset(&self.after_params);
    }

    /// One pass at `now_ns`, with the tracker's pose if the frame was tracked and what the
    /// tracker saw of the face's motion on it ([`crate::tracker::Tracker::signals`]). Returns
    /// what happened to the centre and the pose to use, when there is one.
    pub fn step(&mut self, tracked: Option<&Pose>, signals: Option<&Signals>, now_ns: i64) -> (Tick, Option<Pose>) {
        let raw = tracked.map(|p| p.eye_anchored(EYE_UP_CM, EYE_FORWARD_CM));
        let tick = self.calibration.tick(raw.as_ref(), now_ns);
        if tick == Tick::Recentered {
            self.restart_filters();
        }
        let out = raw.map(|raw| {
            let calibrated = self.calibration.apply(&raw);
            self.smooth(&calibrated, signals.expect("a tracked pose comes with its signals"))
        });
        (tick, out)
    }

    /// The smoothing alone, on a pose already centred, with what was seen of the face's motion
    /// on its frame. (For a tracker that centres poses itself, as ARKit's does.)
    ///
    /// The filter after Headlock smooths a moving head. Accela closes a small distance slowly, which
    /// is how it hides noise: on the owner's seated recording (owner1.hcr) at its knob of 1 the
    /// pose sent was over a degree from Headlock's for 24 s of the 45 s the picture was still, and
    /// took up to 2.8 s to come within a degree after a move ended. So once Headlock takes the head
    /// as still, what the filter gives is moved towards Headlock's pose past
    /// [`STOPPED_BAND_DEG`] and [`STOPPED_BAND_CM`], by the share of its own distance Headlock
    /// closed that frame: 5.5 s and 0.7 s on that recording, with the moving head and the still
    /// one's steps as they were.
    pub fn smooth(&mut self, calibrated: &Pose, signals: &Signals) -> Pose {
        match self.engine {
            Engine::Headlock => {
                let held = self.headlock.filter(calibrated, signals, &self.headlock_params);
                let time = held.capture_ns as f64 / 1e9;
                if self.after_headlock == 0.0 {
                    held
                } else if self.headlock.started_afresh() {
                    // Headlock starts again from the pose after a gap, which the filter after it
                    // would read as a fast move and glide across; near the pitch pole Headlock
                    // passes the pose through whole, which smoothing each angle would undo.
                    self.after.reset(&self.after_params);
                    self.after.filter(&held, time, self.after_engine);
                    held
                } else {
                    let smoothed = self.after.filter(&held, time, self.after_engine);
                    match self.headlock.still_follow() {
                        share if share > 0.0 && self.closes_on_a_still_head => self.after.close(&held, share, STOPPED_BAND_DEG, STOPPED_BAND_CM, self.after_engine),
                        _ => smoothed,
                    }
                }
            }
            // The tracker has steadied the pose already (Tracker::set_steadying).
            Engine::Steady => *calibrated,
            engine => self.smoother.filter(calibrated, calibrated.capture_ns as f64 / 1e9, engine),
        }
    }
}

/// Seconds a [`PoseFilter`]'s pose speed is averaged over, so that the noise of a still head does not read as a move:
/// at 60 poses a second, half a millimetre or a tenth of a degree a frame is already 3 cm or 6 degrees a second, over
/// where Headlock takes the head to be still. (0.05 s let it through, and Headlock seldom held.)
pub const POSE_SPEED_S: f64 = 0.15;

/// The smoothing for poses read and centred elsewhere, as ARKit's are: an [`Output`]'s, with
/// still told from moving by the pose's own speed ([`Signals::from_pose_speed`]), since there is
/// no picture to tell it by. It starts on [`WEBCAM_SMOOTHING`].
pub struct PoseFilter {
    output: Output,
    last: Option<(i64, [f64; 6])>,
    /// The fastest axis's speed, degrees (or centimetres) a second, averaged over [`POSE_SPEED_S`].
    speed: f64,
}

impl PoseFilter {
    pub fn new() -> PoseFilter {
        let mut output = Output::webcam_default();
        // A hand-held device's slow sway counts as still here, and the filter after Headlock is
        // what keeps it off the view.
        output.set_closes_on_a_still_head(false);
        PoseFilter { output, last: None, speed: 0.0 }
    }

    /// As [`Output::set_smoothing`]. Steady reads the Headshot tracker's picture, which these
    /// poses do not come with, so it is refused.
    pub fn set_smoothing(&mut self, smoothing: &Smoothing) -> Result<(), String> {
        if smoothing.engine == Engine::Steady {
            return Err("steady smooths the Headshot tracker's poses only: a pose filter takes off, accela, one-euro or headlock".into());
        }
        self.output.set_smoothing(smoothing.engine, smoothing.after_engine, smoothing.knob, smoothing.moves, smoothing.after_headlock)
    }

    /// Starts again from the next pose, as at a new centre.
    pub fn reset(&mut self) {
        self.output.restart_filters();
        self.last = None;
        self.speed = 0.0;
    }

    /// One pose, already centred, with its yaw, pitch and roll set.
    pub fn filter(&mut self, pose: &Pose) -> Pose {
        let axes = [pose.x, pose.y, pose.z, pose.yaw, pose.pitch, pose.roll];
        if let Some((then, was)) = self.last {
            let dt = (pose.capture_ns - then) as f64 * 1e-9;
            if dt > 0.0 {
                let fastest = (0..6).map(|i| if i >= 3 { crate::quat::wrap_deg(axes[i] - was[i]) } else { axes[i] - was[i] }.abs() / dt).fold(0.0, f64::max);
                self.speed += (1.0 - (-dt / POSE_SPEED_S).exp()) * (fastest - self.speed);
            }
        }
        self.last = Some((pose.capture_ns, axes));
        self.output.smooth(pose, &Signals::from_pose_speed(self.speed))
    }
}

impl Default for PoseFilter {
    fn default() -> Self {
        Self::new()
    }
}
