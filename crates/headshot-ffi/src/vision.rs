// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The Headshot tracker's pipeline after the pose, for a native program that reads the head
//! itself (the macOS Vision tracker, vision/main.swift), with a C ABI (include/headshot_ffi.h).
//!
//! The program hands each camera frame's luma in, with the face Vision found in it: its box,
//! its landmarks and Vision's own angles. From there it goes as the Headshot tracker's
//! own pose does (crates/headshot/src/tracker.rs, `publish`; crates/headshot-native, `frame`):
//! the picture's change in the face's box ([`motion::image_change`]) and the face's
//! registered motion ([`flow::Registrar`]) are measured; the pose passes the jump gate and is
//! steadied ([`Steady`]); and [`Output`] centres it (its still rule and recenter window) and
//! smooths it (Headlock with those signals, then One Euro or Accela), on the same commands. The raw
//! pose is the face's landmarks fitted to an average face ([`raw_pose`], [`pnp`]), its yaw half
//! Vision's near ahead ([`MIDDLE_DEG`]); a pose older
//! than [`STALE_NS`] by the time it is read is let go, as the native tracker lets its own go.
//!
//! The camera's tilt is measured as the native tracker measures it (crates/headshot-host, `watch_tilt`), the program
//! running the net itself: from each camera start ([`Pipeline::tilt_start`]) the pipeline says which frames to measure
//! and gives the net's input for each ([`Pipeline::tilt_frame`]), takes the net's fields back
//! ([`Pipeline::tilt_answer`]), fits the camera to them and levels the centre by the measurements taken together.

use crate::pnp;
use std::ffi::{c_char, CStr, CString};

use headshot::calibration::Tick;
use headshot::camera_tilt::{self, Fields, Schedule};
use headshot::flow::{Flow, Registrar};
use headshot::headlock::Signals;
use headshot::jump_gate::{Held, JumpGate};
use headshot::motion;
use headshot::pose::Pose;
pub use headshot::publisher::STALE_NS;
use headshot::publisher::{camera_tilt_line, check_fov, frame_line, Publisher};
use headshot::quat;
use headshot::smoothing::Engine;
use headshot::steady::Steady;
use headshot::tracker::DEFAULT_FOV_DEG;
use serde::Deserialize;
use serde_json::{json, Value};

/// A frame whose landmarks do not fit (or that has none) is read as the last one that did, for
/// up to this long, rather than from Vision's own angles, which disagree with the fit by
/// several degrees on a turned face: a frame or two of bad landmarks is then no jump.
const HOLD_FIT_NS: i64 = 200_000_000;
/// Landmarks spread over less than this share of the face's box (the larger of their width and
/// height) are Vision's landmarks fallen in on themselves, which happens for a frame or two on
/// a face turned far: they fit well, but as a face twice as far and rolled over. On a real face
/// they spread over 0.62 of the box at the least (turned 55 degrees), and fell in to 0.38.
const LEAST_SPREAD_SHARE: f64 = 0.5;
/// The width of a face as Vision's box takes it, centimetres: the distance guessed from the box when the landmarks do not fit.
const FACE_CM: f64 = 15.0;
/// A fit further than this from its points (root mean square), as a share of the face's box's width in the picture, is no fit.
const MOST_RMS_SHARE: f64 = 0.08;

/// The face Vision found in a frame, in the frame's pixels (y down).
#[repr(C)]
pub struct HsFace {
    /// The face's box: left, top, right, bottom.
    pub rect: [f32; 4],
    /// Its landmarks, x then y each, in [`pnp::MODEL`]'s order ([`pnp::POINTS`] of them, NaN
    /// where Vision gave none); null where it gave no landmarks.
    pub points: *const f32,
    /// How many floats `points` holds: twice [`pnp::POINTS`], or 0.
    pub n_points: usize,
    /// Vision's own yaw, pitch and roll of the face, radians (NaN where it gave none).
    pub angles: [f32; 3],
    /// Signs the raw yaw, pitch, roll and x are taken with (1 or -1 each).
    pub signs: [f32; 4],
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum Command {
    Recenter,
    Centre { centre: String },
    Fov {
        #[serde(rename = "fovDeg")]
        fov_deg: f64,
    },
    Smoothing {
        filter: String,
        amount: f64,
        #[serde(rename = "headlockMoves", alias = "holdMoves")]
        headlock_moves: f64,
        #[serde(rename = "afterHeadlock", alias = "afterHold")]
        after_headlock: f64,
        #[serde(rename = "afterHeadlockFilter", alias = "afterHoldFilter", default)]
        after_headlock_filter: Option<String>,
    },
}

/// How the raw pose of a frame was read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Read {
    /// The landmarks' fit.
    Landmarks,
    /// The last landmarks' fit again, this frame's landmarks not fitting (see [`HOLD_FIT_NS`]).
    Held,
    /// Vision's angles, the place fitted at them or from the box (no landmarks, or they did not fit).
    Angles,
}

/// A face's landmarks as [`raw_pose`] takes them: none where it has no points, and an error where it has other than
/// the model's count (the caller's table of points and [`pnp::POINTS`] gone apart), which would otherwise read every
/// frame from Vision's angles alone without a word.
///
/// # Safety
/// `face.points` is null or holds `face.n_points` floats.
unsafe fn landmarks(face: &HsFace) -> Result<Option<pnp::Points>, String> {
    if face.points.is_null() || face.n_points == 0 {
        return Ok(None);
    }
    if face.n_points != 2 * pnp::POINTS {
        return Err(format!("a face with {} landmark floats, not the {} of the pipeline's {} points", face.n_points, 2 * pnp::POINTS, pnp::POINTS));
    }
    let f = std::slice::from_raw_parts(face.points, face.n_points);
    Ok(Some(std::array::from_fn(|i| {
        let (x, y) = (f64::from(f[2 * i]), f64::from(f[2 * i + 1]));
        (x.is_finite() && y.is_finite()).then_some([x, y])
    })))
}

pub struct Pipeline {
    pub publisher: Publisher,
    steady: Steady,
    gate: JumpGate,
    registrar: Option<Registrar>,
    luma: Vec<u8>,
    prev: Vec<u8>,
    w: usize,
    h: usize,
    tracking: bool,
    fov_deg: f64,
    motion: f32,
    flow: Option<Flow>,
    /// The head's distance from the camera on the last frame published, before Steady (cm): what
    /// a registered change of the face's scale is a change of ([`Signals::distance_cm`]).
    distance_cm: Option<f64>,
    /// The last fit, to start the next from.
    fit: Option<pnp::Fit>,
    /// What Vision's share near ahead added to the last fitted yaw ([`Probe::middle`]).
    middle: Option<f64>,
    /// The pose given to the core when the centre was taken, after the jump gate and Steady, for
    /// the trace (None before a centre is taken in this session).
    centre_raw: Option<[f64; 6]>,
    /// The last raw pose read from the landmarks' fit, and when its frame was captured.
    last_fitted: Option<([f64; 6], i64)>,
    /// The camera's tilt being measured: from [`Pipeline::tilt_start`] until it is measured or the measuring fails.
    tilt: Option<TiltRun>,
    /// The tilt is measured: a camera was started with [`Pipeline::tilt_start`].
    measures_tilt: bool,
    /// The number the last frame sent to be measured was given: an answer names the frame it is for.
    tilt_sent: u64,
}

#[derive(Default)]
struct TiltRun {
    schedule: Schedule,
    /// The frame sent and not yet answered: its number, its size and its input's.
    out: Option<(u64, usize, usize, usize, usize)>,
    input: Vec<f32>,
}

impl Default for Pipeline {
    fn default() -> Self {
        Pipeline::new()
    }
}

/// What went into a frame's raw pose, for the trace: Vision's angles as OpenTrack's (before and
/// after the turn along the ray to the face), and the landmarks' free fit (its pose, its error
/// in pixels, whether it was good enough to use) and the place fitted at the turn used.
#[derive(Debug, Clone, Copy, Default)]
pub struct Probe {
    pub vision: Option<[f64; 3]>,
    pub vision_ray: Option<[f64; 3]>,
    pub fit: Option<[f64; 6]>,
    pub fit_rms: Option<f64>,
    pub fit_good: bool,
    pub placed: bool,
    pub from_last: bool,
    pub collapsed: bool,
    /// What Vision's share near ahead added to the fit's yaw ([`MIDDLE_DEG`]); given in, the last
    /// frame's, for a frame Vision gives no angles for.
    pub middle: Option<f64>,
}

/// The raw pose read from a face, before the pipeline: OpenTrack's angles, the head's centre
/// from the camera (cm), and how it was read; and the landmarks' fit, to start the next from.
///
/// The whole pose is the landmarks' fit ([`pnp`]) wherever it fits. Recorded on a real face
/// (a head turned slowly each way as far as was comfortable, then nodded and tilted), Vision's
/// own yaw read a turn to the face's left past about 30 degrees back down toward 10, the rest
/// of it read as up to 40 degrees of roll, and its pitch rose some 10 degrees with that turn; so
/// a turn taken from it went haywire, or arced up, on that side. The fit of all of the face's
/// landmarks read both turns alike (to about 50 degrees each way, and at 30 degrees either way
/// within 3 degrees of the pitch it had ahead), a nod up and down to some 40 and 30, and the
/// tilts to 43 either way. Vision's angles are left only to start the fit from, and for a face
/// whose landmarks do not fit (then the place is fitted at Vision's turn, or guessed from the
/// box).
///
/// Each frame the fit is started both from the last frame's and from Vision's angles, and the
/// closer kept, so that a fit gone wrong once is not carried on from frame to frame.
pub fn raw_pose(face: &HsFace, points: Option<&pnp::Points>, w: usize, h: usize, fov_deg: f64, last: Option<pnp::Fit>, probe: &mut Probe) -> Option<([f64; 6], Read, Option<pnp::Fit>)> {
    let s = face.signs.map(f64::from);
    let camera = pnp::Camera::new(w as f64, h as f64, fov_deg);
    let [l, t, r, b] = face.rect.map(f64::from);
    // Vision's angles are of the face as it looks from the camera, which a face off to one side
    // is seen turned by: turned along the ray to it, they are the head's own (as the Headshot
    // tracker's are, tracker.rs world_rotation).
    let seen = appearance(face).map(|[yaw, pitch, roll]| pnp::mul(&pnp::ray(&camera, (l + r) / 2.0, (t + b) / 2.0), &pnp::rotation_for(yaw, pitch, roll)));
    probe.vision = appearance(face);
    probe.vision_ray = seen.map(|m| {
        let (y, p, r) = pnp::to_angles(&pnp::mul(&pnp::FRONT, &m));
        [y, p, r]
    });
    let signed = |p: [f64; 6]| [s[0] * p[0], s[1] * p[1], s[2] * p[2], s[3] * p[3], p[4], p[5]];
    // (Landmarks fallen in on themselves are none.)
    let spread = |p: &pnp::Points| {
        let [x0, x1, y0, y1] = p.iter().flatten().fold([f64::MAX, f64::MIN, f64::MAX, f64::MIN], |[x0, x1, y0, y1], q| [x0.min(q[0]), x1.max(q[0]), y0.min(q[1]), y1.max(q[1])]);
        (x1 - x0).max(y1 - y0)
    };
    probe.collapsed = points.is_some_and(|p| pnp::given(p) > 0 && spread(p) < LEAST_SPREAD_SHARE * (r - l));
    let points = points.filter(|p| pnp::given(p) > 0 && !probe.collapsed);
    if let Some(points) = points {
        let begun = pnp::start(&camera, points);
        let fresh = pnp::fit(&camera, points, seen.unwrap_or(pnp::FRONT), begun);
        let warm = last.and_then(|f| pnp::fit(&camera, points, f.rotation, f.translation));
        probe.from_last = matches!((warm, fresh), (Some(a), Some(b)) if a.rms_px <= b.rms_px) || (warm.is_some() && fresh.is_none());
        let tried = if probe.from_last { warm } else { fresh };
        let good = |f: &pnp::Fit| f.rms_px <= MOST_RMS_SHARE * (r - l).max(1.0);
        probe.fit = tried.as_ref().map(pnp::pose);
        probe.fit_rms = tried.map(|f| f.rms_px);
        probe.fit_good = tried.as_ref().is_some_and(good);
        if let Some(fit) = tried.filter(good) {
            let mut pose = pnp::pose(&fit);
            // Near facing the camera the yaw is half Vision's (see MIDDLE_DEG); without Vision's
            // angles, what its share added last time.
            let facing = pose[0] - pnp::to_angles(&pnp::mul(&pnp::mul(&pnp::FRONT, &pnp::ray(&camera, (l + r) / 2.0, (t + b) / 2.0)), &pnp::FRONT)).0;
            let t = ((facing.abs() - MIDDLE_DEG) / MIDDLE_FADE_DEG).clamp(0.0, 1.0);
            let share = 0.5 * (1.0 - t * t * (3.0 - 2.0 * t));
            probe.middle = probe.vision_ray.map(|[vision_yaw, _, _]| share * (vision_yaw - pose[0])).or(probe.middle.map(|m| if share > 0.0 { m } else { 0.0 }));
            pose[0] += probe.middle.unwrap_or(0.0);
            return Some((signed(pose), Read::Landmarks, Some(fit)));
        }
        // The place at Vision's turn.
        if let Some(seen) = seen {
            if let Some(placed) = pnp::fit_place(&camera, points, seen, begun) {
                probe.placed = true;
                let [_, _, _, x, y, z] = pnp::pose(&placed);
                let (yaw, pitch, roll) = pnp::to_angles(&pnp::mul(&pnp::FRONT, &seen));
                return Some((signed([yaw, pitch, roll, x, y, z]), Read::Angles, None));
            }
        }
    }
    // Vision's angles, and the head's place from the box at the field of view.
    let seen = seen?;
    let (yaw, pitch, roll) = pnp::to_angles(&pnp::mul(&pnp::FRONT, &seen));
    let (wf, hf) = (w as f64, h as f64);
    let tan_h = (fov_deg.to_radians() / 2.0).tan() * wf / wf.hypot(hf);
    let tan_v = tan_h * hf / wf;
    let z = FACE_CM / (2.0 * tan_h * ((r - l) / wf).max(0.01));
    let x = (((l + r) / 2.0) / wf - 0.5) * 2.0 * tan_h * z;
    let y = (0.5 - ((t + b) / 2.0) / hf) * 2.0 * tan_v * z;
    Some((signed([yaw, pitch, roll, x, y, z]), Read::Angles, None))
}

/// Within this many degrees of yaw from facing the camera (of the fit, before any centre: a
/// face off to one side faces the camera turned along the ray to it) the yaw read is half the
/// fit's and half Vision's own, and the share of Vision's fades out over the next
/// [`MIDDLE_FADE_DEG`]. Recorded on a real face turned slowly through the middle, the landmarks
/// stuck near ahead (the nose's tip kept to the eyes' middle a third as fast as the head
/// moved, both ways), so a turn through the middle slowed and then caught up: a bump. Vision's
/// own yaw goes smoothly through the middle but sticks elsewhere (around 13 degrees to the
/// face's left), and past some 25 degrees that way it fails. Measured against the face box's
/// centre, which moves evenly with a turn through the middle, the half and half was the
/// evenest of the three in each of the four passes through the middle (its departure from a
/// straight line 0.5 to 0.8 degrees, against the fit's 0.7 to 1.1 and Vision's 0.9 to 1.3);
/// fading it out over a long way keeps the turn's speed from sagging where it fades (Vision
/// reads a turn to the face's left some 5 degrees further than the fit at 10).
const MIDDLE_DEG: f64 = 8.0;
const MIDDLE_FADE_DEG: f64 = 12.0;

/// Vision reads a turn of the face as this many degrees of its yaw and its pitch for each
/// degree, once the ray to the face is allowed for; and a face looking straight at the camera
/// as pitched this much (on ICT-FaceKit's average face: 20 to the right read as 26.8, -20 as
/// -25.6, 35 as 44.8, of which 3.9, 3.9 and 6.6 were the ray to the face; up 15 as 15.2 and
/// down 15 as 16.5, less 3 of ray; ahead as 6.2 down). Left in, the pitch put a still head's
/// centre 6 degrees down, at which a turn read as a roll as well (2 degrees at 20).
const VISION_YAW_PER_DEG: f64 = 1.1;
const VISION_PITCH_PER_DEG: f64 = 0.88;
const VISION_PITCH_AHEAD_DEG: f64 = 6.2;

/// Vision's angles as OpenTrack's, for the face as the camera sees it. Vision gives them for
/// the picture, not mirrored: its yaw is positive for a turn to the face's left, its pitch for
/// a turn down, its roll for the top of the head to its right (all three found by drawing a
/// face at known turns, `headshot-vision bench-face`).
fn appearance(face: &HsFace) -> Option<[f64; 3]> {
    let [y, p, r] = face.angles.map(f64::from);
    if !(y.is_finite() && r.is_finite()) {
        return None;
    }
    let pitch = if p.is_finite() { -(p.to_degrees() - VISION_PITCH_AHEAD_DEG) / VISION_PITCH_PER_DEG } else { 0.0 };
    Some([-y.to_degrees() / VISION_YAW_PER_DEG, pitch, -r.to_degrees()])
}

impl Pipeline {
    pub fn new() -> Pipeline {
        Pipeline {
            // (With the webcam trackers' default smoothing, output::WEBCAM_SMOOTHING, as the native tracker's.)
            publisher: Publisher::finding_fov(),
            steady: Steady::default(),
            gate: JumpGate::default(),
            registrar: None,
            luma: Vec::new(),
            prev: Vec::new(),
            w: 0,
            h: 0,
            tracking: false,
            fov_deg: DEFAULT_FOV_DEG,
            motion: f32::NAN,
            flow: None,
            distance_cm: None,
            fit: None,
            middle: None,
            centre_raw: None,
            last_fitted: None,
            tilt: None,
            measures_tilt: false,
            tilt_sent: 0,
        }
    }

    /// A camera started (not a resume): its tilt is measured from its next frames, and until it is the centre is the
    /// camera's own view of the head (a measurement still out is of the last camera's frame, and its answer is let go).
    pub fn tilt_start(&mut self) {
        self.publisher.set_camera_tilt(None);
        self.publisher.measure_fov_anew();
        self.tilt = Some(TiltRun::default());
        self.measures_tilt = true;
    }

    /// A recenter: the camera may have been moved, so its tilt is measured again from the next frames, the centre
    /// levelled as it is until then. The `camera-tilt-measuring` line, unless it was being measured already.
    fn measure_tilt_again(&mut self) -> Option<String> {
        if !self.measures_tilt {
            return None;
        }
        if let Some(run) = &mut self.tilt {
            run.schedule.restart();
            return None;
        }
        self.tilt = Some(TiltRun::default());
        Some(json!({ "type": "camera-tilt-measuring" }).to_string())
    }

    /// Whether to measure the camera's tilt on this frame (`stride` bytes a row), read at `now_ns`: when it is, the
    /// net's input for it ([`camera_tilt::input_from_luma`]: three planes of the width by the height given with it) and
    /// the number its answer names. A frame the tilt cannot be measured on gives up the measuring, with the
    /// `camera-tilt` line saying why.
    #[allow(clippy::type_complexity)]
    pub fn tilt_frame(&mut self, luma: &[u8], stride: usize, w: usize, h: usize, now_ns: i64) -> Result<Option<(&[f32], usize, usize, u64)>, String> {
        if !self.tilt.as_mut().is_some_and(|run| run.schedule.send_now(now_ns)) {
            return Ok(None);
        }
        if let Err(e) = camera_tilt::check_frame(w, h) {
            self.tilt = None;
            return Err(camera_tilt_line(Err(&e.to_string())).to_string());
        }
        let tight: Vec<u8> = (0..h).flat_map(|row| &luma[row * stride..row * stride + w]).copied().collect();
        let (input, iw, ih) = camera_tilt::input_from_luma(&tight, w, h);
        self.tilt_sent += 1;
        let run = self.tilt.as_mut().expect("a frame is sent only while the tilt is measured");
        run.input = input;
        run.out = Some((self.tilt_sent, w, h, iw, ih));
        Ok(Some((&run.input, iw, ih, self.tilt_sent)))
    }

    /// The net's fields for the frame numbered `sent`: the `camera-tilt` line once the camera is measured (and the
    /// centre levelled by it), or once a fit does not settle or the fields are not of the input's size (and the
    /// measuring is given up), else None. An answer for a frame from before a start or a recenter is let go.
    pub fn tilt_answer(&mut self, sent: u64, fields: &Fields) -> Option<String> {
        let run = self.tilt.as_mut()?;
        let (_, w, h, iw, ih) = run.out.filter(|out| out.0 == sent)?;
        run.out = None;
        let n = iw * ih;
        let read = if (fields.width, fields.height) != (iw, ih) || fields.up.len() != 2 * n || [fields.up_confidence, fields.latitude, fields.latitude_confidence].iter().any(|f| f.len() != n) {
            Err(format!("the tilt net gave fields of {}x{} for an input of {iw}x{ih}", fields.width, fields.height))
        } else {
            camera_tilt::settled(&camera_tilt::fit(fields), w, h).map_err(|e| e.to_string())
        };
        let read = match read {
            Ok(read) => read,
            Err(why) => {
                if !run.schedule.failed() {
                    return None;
                }
                self.tilt = None;
                return Some(camera_tilt_line(Err(&why)).to_string());
            }
        };
        let measured = run.schedule.answered(read)?;
        self.tilt = None;
        self.publisher.set_camera_tilt(Some(&measured));
        Some(camera_tilt_line(Ok(&measured)).to_string())
    }

    /// The net could not read the frame numbered `sent` (or could not be loaded for it), and why: the measuring is
    /// given up and tracking goes on with the centre as it was, and this is the `camera-tilt` line saying so. None for a
    /// frame from before a start or a recenter.
    pub fn tilt_failed(&mut self, sent: u64, why: &str) -> Option<String> {
        let run = self.tilt.as_mut()?;
        run.out.filter(|out| out.0 == sent)?;
        run.out = None;
        if !run.schedule.failed() {
            return None;
        }
        self.tilt = None;
        Some(camera_tilt_line(Err(why)).to_string())
    }

    /// A command the pipeline answers (recenter, centre, fov, smoothing), as the native
    /// tracker does: the line to send back, if any. `at_ns` is when it was read.
    pub fn command(&mut self, line: &str, at_ns: i64) -> Option<String> {
        let command = match serde_json::from_str::<Command>(line) {
            Ok(c) => c,
            Err(e) => return Some(json!({ "type": "error", "message": format!("a line that is no command: {e}") }).to_string()),
        };
        match command {
            Command::Recenter => {
                self.publisher.recenter(at_ns);
                self.measure_tilt_again()
            }
            Command::Centre { centre } => match self.publisher.give_centre(&centre) {
                Ok(()) => Some(json!({ "type": "centre-set" }).to_string()),
                Err(why) => Some(json!({ "type": "centre-refused", "message": why }).to_string()),
            },
            Command::Fov { fov_deg } => match check_fov(fov_deg) {
                Ok(()) => {
                    self.publisher.ask_fov(fov_deg);
                    None
                }
                Err(why) => Some(json!({ "type": "error", "message": why }).to_string()),
            },
            Command::Smoothing { filter, amount, headlock_moves, after_headlock, after_headlock_filter } => {
                let set = self.publisher.set_line_smoothing(&filter, amount, headlock_moves, after_headlock, after_headlock_filter.as_deref());
                set.err().map(|why| json!({ "type": "error", "message": why }).to_string())
            }
        }
    }

    fn lose(&mut self) {
        self.tracking = false;
        self.gate.reset();
        self.steady.reset();
        self.flow = None;
        self.fit = None;
    }

    /// One frame: its luma (`stride` bytes a row), when it was captured and when it is read
    /// (`now_ns`, on the same clock), and the face found in it. Returns the frame's line, with
    /// `status` (a JSON object, the program's own) carrying the pipeline's readings too, and
    /// `sent_ms` as its time of writing.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&mut self, luma: &[u8], stride: usize, w: usize, h: usize, capture_ns: i64, now_ns: i64, face: Option<(&HsFace, Option<&pnp::Points>)>, status: Value, sent_ms: f64) -> String {
        if let Some(deg) = self.publisher.begin_frame() {
            self.fov_deg = deg;
            self.last_fitted = None;
            self.lose();
        }
        if w != self.w || h != self.h {
            (self.w, self.h) = (w, h);
            self.prev.clear();
            self.luma.clear();
            self.last_fitted = None;
            self.lose();
        }
        std::mem::swap(&mut self.luma, &mut self.prev);
        self.luma.clear();
        for row in 0..h {
            self.luma.extend_from_slice(&luma[row * stride..row * stride + w]);
        }
        let registering = self.publisher.output.engine() == Engine::Headlock;
        if registering != self.registrar.is_some() {
            self.registrar = registering.then(Registrar::default);
            self.flow = None;
        }

        let mut probe = Probe { middle: self.middle, ..Probe::default() };
        let mut raw = face.and_then(|(f, points)| raw_pose(f, points, w, h, self.fov_deg, self.fit, &mut probe).map(|r| (f, r)));
        self.middle = probe.middle.filter(|_| matches!(raw, Some((_, (_, Read::Landmarks, _)))));
        if let Some((_, (p, Read::Landmarks, _))) = raw {
            self.last_fitted = Some((p, capture_ns));
        } else if let Some(f) = face.map(|(f, _)| f) {
            // (A face whose landmarks did not fit: the last fit again, if it is recent.)
            if let Some((last, _)) = self.last_fitted.filter(|(_, at)| (0..=HOLD_FIT_NS).contains(&(capture_ns - at))) {
                raw = Some((f, (last, Read::Held, None)));
            }
        } else {
            self.last_fitted = None;
        }
        let mut read = None;
        let tracked = match raw {
            None => {
                self.lose();
                None
            }
            Some((face, (p, how, fit))) => {
                self.fit = fit;
                read = Some(how);
                let [l, t, r, b] = face.rect;
                let side = (r - l).max(b - t);
                self.flow = self.registrar.as_mut().and_then(|reg| reg.register(&self.prev, &self.luma, w, h, (l + r) / 2.0, (t + b) / 2.0, side));
                self.motion = motion::image_change(&self.prev, &self.luma, w, h, face.rect);
                self.publish(p, capture_ns)
            }
        };
        let signals = tracked.map(|_| Signals { motion: self.motion, flow: self.flow, distance_cm: self.distance_cm });
        let mut published = self.publisher.publish(tracked.as_ref(), signals.as_ref(), self.fov_deg, now_ns);
        if published.tick == Tick::Recentered {
            self.centre_raw = tracked.as_ref().map(|p| [p.yaw, p.pitch, p.roll, p.x, p.y, p.z]);
        } else if self.publisher.output.calibration.centre().is_none() {
            self.centre_raw = None;
        }
        let mut status = if status.is_object() { status } else { json!({}) };
        status["tracking"] = json!(self.tracking);
        status["motion"] = json!(if self.motion.is_finite() { Some(self.motion) } else { None });
        status["flow"] = json!(self.flow.is_some());
        status["read"] = json!(match read {
            Some(Read::Landmarks) => Some("landmarks"),
            Some(Read::Angles) => Some("angles"),
            Some(Read::Held) => Some("held"),
            None => None,
        });
        status["fit_px"] = json!(self.fit.map(|f| f.rms_px));
        status["raw"] = json!(raw.map(|(_, (p, _, _))| p));
        // (For the trace: what went into the raw pose, the pose given to the core after the gate and Steady, and the centre.)
        status["vision_deg"] = json!(probe.vision);
        status["vision_ray_deg"] = json!(probe.vision_ray);
        status["fit"] = json!(probe.fit);
        status["fit_rms_px"] = json!(probe.fit_rms);
        status["fit_good"] = json!(probe.fit_good);
        status["fit_from_last"] = json!(probe.from_last);
        status["placed"] = json!(probe.placed);
        status["collapsed"] = json!(probe.collapsed);
        status["steadied"] = json!(tracked.as_ref().map(|p| [p.yaw, p.pitch, p.roll, p.x, p.y, p.z]));
        status["centred"] = json!(self.publisher.output.calibration.centre().is_some());
        status["centre_raw"] = json!(self.centre_raw);
        // A pose read from a frame older than STALE_NS (the program held up) is not sent while fresher ones are coming:
        // the view holds the last one.
        let sent = !self.publisher.let_go_late(&mut published, now_ns);
        status["late_poses"] = json!(self.publisher.late_poses());
        status["fov_deg"] = json!(self.fov_deg);
        frame_line(&published, sent, self.tracking, status, sent_ms).to_string()
    }

    /// The raw pose through the jump gate and steadied, as the Headshot tracker's `publish` takes its own.
    fn publish(&mut self, p: [f64; 6], capture_ns: i64) -> Option<Pose> {
        let [yaw, pitch, roll, x, y, z] = p;
        let q = quat::from_euler_yxz(yaw, pitch, roll);
        let admitted = self.gate.admits(q);
        let (tx, ty, tz) = if admitted {
            (x, y, z)
        } else {
            // While the gate weighs a jump the place is left alone.
            let held = self.gate.held();
            (held.x, held.y, held.z)
        };
        // A jump the gate held and has now confirmed is a real fast turn: it is published as read, not eased in.
        if self.gate.accept(Held { quat: q, yaw, pitch, roll, x: tx, y: ty, z: tz }) && !admitted {
            self.steady.reset();
        }
        let pose = self.gate.held().pose(capture_ns);
        if !pose.is_finite() {
            return None;
        }
        // A head published again after a loss starts the filter afresh.
        if !self.tracking {
            self.steady.reset();
        }
        self.tracking = true;
        self.distance_cm = Some(pose.z);
        // Steady runs for the engines that ask for it, as the Headshot tracker's does.
        if !self.publisher.output.engine().steadies() {
            self.steady.reset();
            return Some(pose);
        }
        Some(self.steady.filter(&pose, self.motion))
    }
}

// MARK: the C ABI

fn give(s: String) -> *mut c_char {
    CString::new(s).expect("a JSON line has no NUL").into_raw()
}

/// An error line for a call the caller got wrong, saying how.
fn refused(function: &str, why: &str) -> *mut c_char {
    give(json!({ "type": "error", "message": format!("{function}: {why}") }).to_string())
}

/// A frame's luma as the C caller gives it, or why it is refused.
///
/// # Safety
/// `luma` is null or holds `height` rows `stride` bytes apart of at least `width` bytes each.
unsafe fn luma_of<'a>(luma: *const u8, stride: usize, width: usize, height: usize) -> Result<&'a [u8], String> {
    if luma.is_null() {
        return Err(String::from("no luma"));
    }
    if width == 0 || height == 0 || stride < width {
        return Err(format!("a {width}x{height} frame with rows {stride} bytes apart"));
    }
    let Some(len) = stride.checked_mul(height - 1).and_then(|n| n.checked_add(width)) else {
        return Err(format!("a {width}x{height} frame with rows {stride} bytes apart is more bytes than an address holds"));
    };
    Ok(std::slice::from_raw_parts(luma, len))
}

/// A new pipeline, with the Headshot tracker's own smoothing. Freed with [`hs_pipeline_free`].
#[no_mangle]
pub extern "C" fn hs_pipeline_new() -> *mut Pipeline {
    Box::into_raw(Box::new(Pipeline::new()))
}

/// # Safety
/// `p` is one [`hs_pipeline_new`] gave, not freed before.
#[no_mangle]
pub unsafe extern "C" fn hs_pipeline_free(p: *mut Pipeline) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}

/// A command line for the pipeline (recenter, centre, fov, smoothing): the line to send back,
/// or null. Free it with [`hs_string_free`].
///
/// # Safety
/// `p` is a live pipeline and `line` a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn hs_pipeline_command(p: *mut Pipeline, line: *const c_char, at_ns: i64) -> *mut c_char {
    let (Some(p), false) = (p.as_mut(), line.is_null()) else { return std::ptr::null_mut() };
    let line = CStr::from_ptr(line).to_string_lossy();
    p.command(&line, at_ns).map_or(std::ptr::null_mut(), give)
}

/// One frame (see [`Pipeline::frame`]); `face` is null where none was found, and `status` a
/// JSON object or null. Returns the frame's line, or an error line saying what of the call it
/// refused, to be freed with [`hs_string_free`].
///
/// # Safety
/// `p` is a live pipeline; `luma` holds `height` rows `stride` bytes apart of at least `width`
/// bytes each; `face` is null or points to an `HsFace` whose `points` are null or hold
/// `n_points` floats; `status` is a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn hs_pipeline_frame(
    p: *mut Pipeline,
    luma: *const u8,
    stride: usize,
    width: usize,
    height: usize,
    capture_ns: i64,
    now_ns: i64,
    face: *const HsFace,
    status: *const c_char,
    sent_ms: f64,
) -> *mut c_char {
    const F: &str = "hs_pipeline_frame";
    let Some(p) = p.as_mut() else { return refused(F, "no pipeline") };
    let luma = match luma_of(luma, stride, width, height) {
        Ok(luma) => luma,
        Err(why) => return refused(F, &why),
    };
    let status = if status.is_null() {
        Value::Null
    } else {
        match serde_json::from_str(&CStr::from_ptr(status).to_string_lossy()) {
            Ok(v) => v,
            Err(e) => return refused(F, &format!("a status that is not JSON ({e})")),
        }
    };
    let face = face.as_ref();
    let points = match face.map(|f| landmarks(f)).transpose() {
        Ok(points) => points.flatten(),
        Err(why) => return refused(F, &why),
    };
    give(p.frame(luma, stride, width, height, capture_ns, now_ns, face.map(|f| (f, points.as_ref())), status, sent_ms))
}

/// A frame to measure the camera's tilt on, as [`hs_pipeline_tilt_frame`] gives it: `data` is null when the frame is not
/// to be measured; otherwise the net's input, three planes of `width` by `height` floats, the pipeline's until the next
/// call on it, and `sent` the number the frame's answer names.
#[repr(C)]
pub struct HsTiltInput {
    pub data: *const f32,
    pub width: usize,
    pub height: usize,
    pub sent: u64,
}

/// The tilt net's four outputs for an input, `width` by `height` (the input's): `up` two planes (x, then y), the rest
/// one each.
#[repr(C)]
pub struct HsTiltFields {
    pub width: usize,
    pub height: usize,
    pub up: *const f32,
    pub up_confidence: *const f32,
    pub latitude: *const f32,
    pub latitude_confidence: *const f32,
}

/// A camera started, not a resume (see [`Pipeline::tilt_start`]): its tilt is measured from its next frames.
///
/// # Safety
/// `p` is a live pipeline or null.
#[no_mangle]
pub unsafe extern "C" fn hs_pipeline_tilt_start(p: *mut Pipeline) {
    if let Some(p) = p.as_mut() {
        p.tilt_start();
    }
}

/// Whether to measure the camera's tilt on a frame (see [`Pipeline::tilt_frame`]), into `input`. Returns null, or a
/// line to send: the `camera-tilt` line of a frame the tilt cannot be measured on, or an error line for a call it
/// refused, to be freed with [`hs_string_free`].
///
/// # Safety
/// `p` is a live pipeline; `luma` holds `height` rows `stride` bytes apart of at least `width` bytes each; `input`
/// points to an `HsTiltInput`.
#[no_mangle]
pub unsafe extern "C" fn hs_pipeline_tilt_frame(p: *mut Pipeline, luma: *const u8, stride: usize, width: usize, height: usize, now_ns: i64, input: *mut HsTiltInput) -> *mut c_char {
    const F: &str = "hs_pipeline_tilt_frame";
    let Some(input) = input.as_mut() else { return refused(F, "no input to write") };
    *input = HsTiltInput { data: std::ptr::null(), width: 0, height: 0, sent: 0 };
    let Some(p) = p.as_mut() else { return refused(F, "no pipeline") };
    let luma = match luma_of(luma, stride, width, height) {
        Ok(luma) => luma,
        Err(why) => return refused(F, &why),
    };
    match p.tilt_frame(luma, stride, width, height, now_ns) {
        Ok(Some((data, iw, ih, sent))) => {
            *input = HsTiltInput { data: data.as_ptr(), width: iw, height: ih, sent };
            std::ptr::null_mut()
        }
        Ok(None) => std::ptr::null_mut(),
        Err(line) => give(line),
    }
}

/// The tilt net's fields for the frame numbered `sent` (see [`Pipeline::tilt_answer`]). Returns null, or a line to
/// send: the `camera-tilt` line, or an error line for a call it refused (no pipeline, a null field), to be freed with
/// [`hs_string_free`].
///
/// # Safety
/// `p` is a live pipeline; `fields` points to an `HsTiltFields` whose planes hold what its size says.
#[no_mangle]
pub unsafe extern "C" fn hs_pipeline_tilt_answer(p: *mut Pipeline, sent: u64, fields: *const HsTiltFields) -> *mut c_char {
    const F: &str = "hs_pipeline_tilt_answer";
    let Some(p) = p.as_mut() else { return refused(F, "no pipeline") };
    let Some(f) = fields.as_ref() else { return refused(F, "no fields") };
    if [f.up, f.up_confidence, f.latitude, f.latitude_confidence].iter().any(|v| v.is_null()) {
        return refused(F, "a field that is null");
    }
    let Some(n) = f.width.checked_mul(f.height).filter(|n| n.checked_mul(2).is_some()) else {
        return refused(F, &format!("fields of {}x{}, more than an address holds", f.width, f.height));
    };
    let fields = Fields {
        width: f.width,
        height: f.height,
        up: std::slice::from_raw_parts(f.up, 2 * n),
        up_confidence: std::slice::from_raw_parts(f.up_confidence, n),
        latitude: std::slice::from_raw_parts(f.latitude, n),
        latitude_confidence: std::slice::from_raw_parts(f.latitude_confidence, n),
    };
    p.tilt_answer(sent, &fields).map_or(std::ptr::null_mut(), give)
}

/// The tilt net could not read the frame numbered `sent`, and why (see [`Pipeline::tilt_failed`]). Returns null, or the
/// `camera-tilt` line to send, to be freed with [`hs_string_free`].
///
/// # Safety
/// `p` is a live pipeline; `why` is a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn hs_pipeline_tilt_failed(p: *mut Pipeline, sent: u64, why: *const c_char) -> *mut c_char {
    const F: &str = "hs_pipeline_tilt_failed";
    let Some(p) = p.as_mut() else { return refused(F, "no pipeline") };
    if why.is_null() {
        return refused(F, "no reason");
    }
    p.tilt_failed(sent, &CStr::from_ptr(why).to_string_lossy()).map_or(std::ptr::null_mut(), give)
}

/// # Safety
/// `s` is null or a string this library gave, not freed before.
#[no_mangle]
pub unsafe extern "C" fn hs_string_free(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 640;
    const H: usize = 480;

    /// A textured picture, shifted `dx` pixels.
    fn picture(dx: f64) -> Vec<u8> {
        (0..W * H)
            .map(|i| {
                let (x, y) = ((i % W) as f64 - dx, (i / W) as f64);
                (128.0 + 60.0 * (x * 0.21).sin() * (y * 0.17).cos() + 40.0 * ((x + y) * 0.05).sin()) as u8
            })
            .collect()
    }

    /// The face as Vision would give it for a head turned `yaw` degrees, its landmarks off by a
    /// pixel or so (`k` picks the noise).
    fn face(yaw: f64, k: usize) -> (HsFace, pnp::Points) {
        let camera = pnp::Camera::new(W as f64, H as f64, DEFAULT_FOV_DEG);
        let rotation = pnp::rotation_for(yaw, 0.0, 0.0);
        let t = [0.0, 0.0, 600.0];
        let points = std::array::from_fn(|i| {
            let p = pnp::apply(&rotation, pnp::MODEL[i]);
            let q = camera.project([p[0] + t[0], p[1] + t[1], p[2] + t[2]]);
            let n = ((k * 7 + i * 13) % 11) as f64 / 5.0 - 1.0;
            let m = ((k * 5 + i * 3) % 7) as f64 / 3.0 - 1.0;
            Some([q[0] + n, q[1] + m])
        });
        (HsFace { rect: [240.0, 160.0, 400.0, 340.0], points: std::ptr::null(), n_points: 0, angles: [f32::NAN; 3], signs: [1.0; 4] }, points)
    }

    fn line(p: &mut Pipeline, luma: &[u8], at: i64, face: &(HsFace, pnp::Points)) -> Value {
        serde_json::from_str(&p.frame(luma, W, W, H, at, at, Some((&face.0, Some(&face.1))), json!({}), 0.0)).unwrap()
    }

    /// A frame the C caller gets wrong is refused, not read: a panic here would abort the app.
    #[test]
    fn a_frame_with_no_width_or_a_size_past_the_address_space_is_refused() {
        let p = Box::into_raw(Box::new(Pipeline::new()));
        let luma = [0u8; 16];
        // SAFETY: a live pipeline; each call is refused before `luma` is read.
        unsafe {
            for line in [
                hs_pipeline_frame(p, luma.as_ptr(), 4, 0, 4, 0, 0, std::ptr::null(), std::ptr::null(), 0.0),
                hs_pipeline_frame(p, luma.as_ptr(), usize::MAX, 4, 3, 0, 0, std::ptr::null(), std::ptr::null(), 0.0),
                hs_pipeline_frame(p, std::ptr::null(), 4, 4, 4, 0, 0, std::ptr::null(), std::ptr::null(), 0.0),
                hs_pipeline_frame(p, luma.as_ptr(), 4, 4, 4, 0, 0, std::ptr::null(), c"{not json".as_ptr(), 0.0),
            ] {
                let said: Value = serde_json::from_str(&CStr::from_ptr(line).to_string_lossy()).unwrap();
                assert_eq!(said["type"], "error", "{said}");
                assert!(said["message"].as_str().unwrap().starts_with("hs_pipeline_frame: "), "{said}");
                hs_string_free(line);
            }
            hs_pipeline_free(p);
        }
    }

    /// A face box no camera gives (infinite, or far wider than the frame) is not registered: it would ask for the
    /// crop's side squared in memory, or overflow it.
    #[test]
    fn a_face_box_past_the_frame_does_not_abort_the_pipeline() {
        let still = picture(0.0);
        for rect in [[0.0, 0.0, f32::INFINITY, 200.0], [-1e6, -1e6, 1e6, 1e6], [f32::NEG_INFINITY, 0.0, 200.0, 200.0]] {
            let mut p = Pipeline::new();
            for k in 0..3 {
                // (With Vision's angles: its landmarks, all inside a box this size, read as fallen in, and the place
                // is then guessed from the box.)
                let (mut f, points) = face(0.0, k);
                (f.rect, f.angles) = (rect, [0.0; 3]);
                line(&mut p, &still, k as i64 * 33_333_333, &(f, points));
            }
        }
    }

    #[test]
    fn a_still_head_is_centred_and_held_and_a_turn_is_followed() {
        let mut p = Pipeline::new();
        // (Headlock, then One Euro at 0.5: a firmer filter after Headlock, as Accela at 1 was, held
        // this turn short half a second after it ended, at 17.8 of the 20 degrees, which is its tuning and not this
        // pipeline's.)
        assert!(p.command(r#"{"type":"smoothing","filter":"headlock","amount":0.75,"headlockMoves":0,"afterHeadlock":0.5,"afterHeadlockFilter":"one-euro"}"#, 0).is_none());
        let frame_ns = 33_333_333i64;
        let still = picture(0.0);
        let (mut raw, mut out) = (Vec::new(), Vec::new());
        let mut centred_at = None;
        for k in 0..120 {
            let l = line(&mut p, &still, k as i64 * frame_ns, &face(0.0, k));
            assert_eq!(l["status"]["read"], "landmarks");
            if l["centre"] == "taken" {
                centred_at.get_or_insert(k);
            }
            if centred_at.is_some_and(|c| k > c + 10) {
                out.push(l["pose"]["yaw"].as_f64().unwrap());
                raw.push(l["status"]["raw"][0].as_f64().unwrap());
            }
        }
        let centred_at = centred_at.expect("a still head is centred");
        assert!((40..=80).contains(&centred_at), "once the core's still rule (held 1.5 s) is met, at frame {centred_at}");
        let spread = |v: &[f64]| v.iter().cloned().fold(f64::MIN, f64::max) - v.iter().cloned().fold(f64::MAX, f64::min);
        let (raw_spread, out_spread) = (spread(&raw), spread(&out));
        assert!(out_spread < 0.25 * raw_spread, "a still head's yaw spread: raw {raw_spread}, out {out_spread}");
        // A 20 degree turn over half a second, the picture moving with it.
        let mut last = 0.0;
        for k in 0..30 {
            let yaw = (k as f64 / 15.0).min(1.0) * 20.0;
            let l = line(&mut p, &picture(k.min(15) as f64 * 4.0), (120 + k) as i64 * frame_ns, &face(yaw, k));
            last = l["pose"]["yaw"].as_f64().unwrap();
        }
        assert!((last - 20.0).abs() < 1.5, "a turn is followed: {last}");
    }

    /// The face with Vision's own angles as it gave them on a real face turned to its left (OpenTrack's negative yaw):
    /// past 20 degrees its yaw falls back as the turn goes on, the rest read as roll, and its pitch rises.
    fn seen(yaw: f64, k: usize) -> (HsFace, pnp::Points) {
        let mut f = face(yaw, k);
        let (vision_yaw, roll, up) = if yaw < -20.0 { (-20.0 - 0.5 * (yaw + 20.0), 1.2 * (yaw + 20.0), -0.4 * (yaw + 20.0)) } else { (yaw, 0.0, 0.0) };
        f.0.angles = [(-VISION_YAW_PER_DEG * vision_yaw).to_radians() as f32, (VISION_PITCH_AHEAD_DEG - up).to_radians() as f32, roll.to_radians() as f32];
        f
    }

    #[test]
    fn near_ahead_the_yaw_is_half_visions_fading_to_the_fits() {
        let camera_ok = |yaw: f64, off: f64| {
            let (mut f, points) = face(yaw, 0);
            f.angles = [(-VISION_YAW_PER_DEG * (yaw + off)).to_radians() as f32, VISION_PITCH_AHEAD_DEG.to_radians() as f32, 0.0];
            let mut probe = Probe::default();
            let (pose, read, _) = raw_pose(&f, Some(&points), W, H, DEFAULT_FOV_DEG, None, &mut probe).unwrap();
            assert!(matches!(read, Read::Landmarks));
            (pose[0] - probe.fit.unwrap()[0], probe)
        };
        for (yaw, share) in [(0.0, 0.5), (-8.0, 0.5), (14.0, 0.25), (-25.0, 0.0)] {
            let (added, _) = camera_ok(yaw, 6.0);
            assert!((added - 6.0 * share).abs() < 0.6, "at {yaw}: added {added}, not {}", 6.0 * share);
        }
        // Without Vision's angles, what its share added last time.
        let (mut f, points) = face(2.0, 1);
        let mut probe = Probe { middle: Some(2.5), ..Probe::default() };
        let (pose, _, _) = raw_pose(&f, Some(&points), W, H, DEFAULT_FOV_DEG, None, &mut probe).unwrap();
        assert!((pose[0] - probe.fit.unwrap()[0] - 2.5).abs() < 1e-9);
        f.angles = [f32::NAN; 3];
        let mut probe = Probe::default();
        let (pose, _, _) = raw_pose(&f, Some(&points), W, H, DEFAULT_FOV_DEG, None, &mut probe).unwrap();
        assert_eq!(pose[0], probe.fit.unwrap()[0]);
    }

    #[test]
    fn a_turn_either_way_is_the_landmarks_whatever_visions_angles_say() {
        let mut p = Pipeline::new();
        let frame_ns = 33_333_333i64;
        let mut k = 0usize;
        let mut step = |p: &mut Pipeline, yaw: f64, shift: f64| -> Value {
            let l = line(p, &picture(shift), k as i64 * frame_ns, &seen(yaw, k));
            k += 1;
            l
        };
        // Centred ahead.
        let mut centred = false;
        for _ in 0..120 {
            centred |= step(&mut p, 0.0, 0.0)["centre"] == "taken";
        }
        assert!(centred, "a still head is centred");
        for target in [45.0, -45.0, 15.0, -15.0, -30.0] {
            let mut last = Value::Null;
            for i in 0..40 {
                let yaw = target * (i as f64 / 10.0).min(1.0);
                last = step(&mut p, yaw, yaw * 2.0);
            }
            let (yaw, roll, pitch) = (last["pose"]["yaw"].as_f64().unwrap(), last["pose"]["roll"].as_f64().unwrap(), last["pose"]["pitch"].as_f64().unwrap());
            assert_eq!(last["status"]["read"], "landmarks");
            assert!((yaw - target).abs() < 2.0, "a turn to {target} reads {yaw}");
            assert!(roll.abs() < 1.0, "a turn to {target} is no roll: {roll}");
            assert!(pitch.abs() < 1.0, "a turn to {target} is no nod: {pitch}");
        }
    }

    #[test]
    fn commands_answer_as_the_native_trackers_do() {
        let mut p = Pipeline::new();
        assert_eq!(p.command(r#"{"type":"recenter"}"#, 5), None);
        assert_eq!(p.command(r#"{"type":"smoothing","filter":"headlock","amount":0.75,"headlockMoves":0,"afterHeadlock":0.5,"afterHeadlockFilter":"one-euro"}"#, 5), None);
        assert_eq!(p.publisher.output.after_engine(), Engine::OneEuro);
        assert!(p.command(r#"{"type":"smoothing","filter":"x","amount":0.75,"headlockMoves":0,"afterHeadlock":0.5}"#, 5).unwrap().contains("error"));
        assert!(p.command(r#"{"type":"centre","centre":"nope"}"#, 5).unwrap().contains("centre-refused"));
        assert!(p.command(r#"{"type":"fov","fovDeg":500}"#, 5).unwrap().contains("error"));
        assert_eq!(p.command(r#"{"type":"smoothing","filter":"headlock","amount":0.75,"headlockMoves":0,"afterHeadlock":0.9,"afterHeadlockFilter":"accela"}"#, 5), None);
        assert_eq!(p.publisher.output.after_engine(), Engine::Accela);
        assert!(p.command(r#"{"type":"smoothing","filter":"headlock","amount":0.75,"headlockMoves":0,"afterHeadlock":0.9,"afterHeadlockFilter":"x"}"#, 5).unwrap().contains("error"));
        assert_eq!(p.publisher.output.after_engine(), Engine::Accela, "a refused smoothing changes nothing");
    }

    #[test]
    fn the_landmarks_come_through_the_c_abi_as_given() {
        let floats: Vec<f32> = (0..2 * pnp::POINTS).map(|i| if i == 5 { f32::NAN } else { i as f32 }).collect();
        let mut f = face(0.0, 0).0;
        assert_eq!(unsafe { landmarks(&f) }, Ok(None), "no points");
        (f.points, f.n_points) = (floats.as_ptr(), floats.len() - 2);
        assert!(unsafe { landmarks(&f) }.is_err(), "too few floats for the model");
        f.n_points = floats.len();
        let got = unsafe { landmarks(&f) }.unwrap().unwrap();
        assert_eq!(got[0], Some([0.0, 1.0]));
        assert_eq!(got[2], None, "a NaN is a point not given");
        assert_eq!(got[pnp::POINTS - 1], Some([(2 * pnp::POINTS - 2) as f64, (2 * pnp::POINTS - 1) as f64]));
    }

    #[test]
    fn landmarks_fallen_in_on_themselves_are_read_as_the_last_fit() {
        let mut p = Pipeline::new();
        let frame_ns = 33_333_333i64;
        let still = picture(0.0);
        let mut last = Value::Null;
        for k in 0..60 {
            last = line(&mut p, &still, k as i64 * frame_ns, &face(10.0, k));
        }
        assert_eq!(last["status"]["read"], "landmarks");
        let before = last["status"]["raw"].clone();
        // The same face's points drawn in to a third of their spread about their middle.
        let (f, mut points) = face(10.0, 60);
        let (n, sx, sy) = points.iter().flatten().fold((0.0, 0.0, 0.0), |(n, x, y), q| (n + 1.0, x + q[0], y + q[1]));
        for q in points.iter_mut().flatten() {
            *q = [sx / n + (q[0] - sx / n) / 3.0, sy / n + (q[1] - sy / n) / 3.0];
        }
        let l = line(&mut p, &still, 60 * frame_ns, &(f, points));
        assert_eq!(l["status"]["collapsed"], true);
        assert_eq!(l["status"]["read"], "held");
        assert_eq!(l["status"]["raw"], before);
    }

    /// The fit made at another field of view or frame size is not the head's place at this one.
    #[test]
    fn a_new_field_of_view_or_frame_size_holds_no_fit_made_before_it() {
        let frame_ns = 33_333_333i64;
        let still = picture(0.0);
        let collapsed = |k: usize| {
            let (f, mut points) = face(10.0, k);
            let (n, sx, sy) = points.iter().flatten().fold((0.0, 0.0, 0.0), |(n, x, y), q| (n + 1.0, x + q[0], y + q[1]));
            for q in points.iter_mut().flatten() {
                *q = [sx / n + (q[0] - sx / n) / 3.0, sy / n + (q[1] - sy / n) / 3.0];
            }
            (f, points)
        };
        let mut p = Pipeline::new();
        for k in 0..10 {
            line(&mut p, &still, k as i64 * frame_ns, &face(10.0, k));
        }
        assert!(p.command(r#"{"type":"fov","fovDeg":80}"#, 10 * frame_ns).is_none());
        let l = line(&mut p, &still, 10 * frame_ns, &collapsed(10));
        assert_eq!(l["status"]["collapsed"], true);
        assert_ne!(l["status"]["read"], "held", "a fit from before the field of view changed was held: {l}");

        let mut p = Pipeline::new();
        for k in 0..10 {
            line(&mut p, &still, k as i64 * frame_ns, &face(10.0, k));
        }
        let (f, points) = collapsed(10);
        let small = vec![128u8; 320 * 240];
        let l: Value = serde_json::from_str(&p.frame(&small, 320, 320, 240, 10 * frame_ns, 10 * frame_ns, Some((&f, Some(&points))), json!({}), 0.0)).unwrap();
        assert_ne!(l["status"]["read"], "held", "a fit from a frame of another size was held: {l}");
    }

    #[test]
    fn a_pose_older_than_the_stale_bound_is_not_sent() {
        let mut p = Pipeline::new();
        let f = face(0.0, 0);
        let fresh: Value = serde_json::from_str(&p.frame(&picture(0.0), W, W, H, 0, 250_000_000, Some((&f.0, Some(&f.1))), json!({}), 0.0)).unwrap();
        assert!(fresh["pose"].is_object() && fresh["read"] == true && fresh["sentWallMs"].as_f64().is_some_and(|v| v > 0.0));
        let late: Value = serde_json::from_str(&p.frame(&picture(0.0), W, W, H, 33_333_333, 33_333_333 + STALE_NS + 1, Some((&f.0, Some(&f.1))), json!({}), 0.0)).unwrap();
        assert!(late["pose"].is_null() && late["read"] == false && late["status"]["late_poses"] == 1, "{late}");
    }

    #[test]
    fn poses_that_all_come_late_are_sent_all_the_same() {
        let mut p = Pipeline::new();
        let f = face(0.0, 0);
        for k in 0..20i64 {
            let captured = k * 33_333_333;
            let l: Value = serde_json::from_str(&p.frame(&picture(0.0), W, W, H, captured, captured + STALE_NS + 100_000_000, Some((&f.0, Some(&f.1))), json!({}), 0.0)).unwrap();
            assert!(l["pose"].is_object() && l["read"] == true && l["status"]["late_poses"] == 0, "frame {k}: {l}");
        }
    }
}
