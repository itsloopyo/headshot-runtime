// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The Headshot tracker for JavaScript. The page runs the nets (onnxruntime-web) and hands
//! them in as two objects, one for the frame loop and one for the localizer lane, whose
//! methods each return a promise of the net's raw output:
//!
//! - `pose(inputs: Float32Array, count: number)`: `count` 129x129 inputs back to back in;
//!   `count` x [dx, dy, dsize, qx, qy, qz, qw] out.
//! - `landmarks(input: Float32Array)`: one 129x129 input in; 68 visibilities out.
//! - `localizer(input: Float32Array)`: one 288x224 input in; [logit, x0, y0, x1, y1] out.
//!
//! The lane's jobs run beside the frames: a job a frame makes is started as that frame is
//! read and its answer is applied on the first frame after it lands.
//!
//! The camera's tilt is measured off the tracker's thread: [`measure_camera_tilt`] runs the
//! tilt net the page hands in (`tiltFields(input: Float32Array, width, height)`: the net's
//! input from [`camera_tilt::input_from_luma`] in; its up field's two planes, up confidence,
//! latitude field and latitude confidence back to back out) on one frame, and the tracker's
//! [`Schedule`] says which frames to measure and levels the centre once it has enough.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use headshot::camera_tilt::{self, CameraTilt, FieldsOwned, Schedule, TiltNet};
use headshot::nets::{self, Landmarks, LocalizerNets, PoseNets, PoseRead, LANDMARKS};
use headshot::output::{Smoothing, WEBCAM_SMOOTHING};
use headshot::preprocess::INPUT;
use headshot::publisher::{check_fov, check_smoothing, Publisher};
use headshot::smoothing::Engine;
use headshot::tracker::{Frame, Lane, LaneAnswer, PoseReads, Tracker, DEFAULT_FOV_DEG};
use js_sys::{Float32Array, Object, Promise, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{future_to_promise, spawn_local, JsFuture};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn performance_now() -> f64;
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn console_error(message: &str);

    /// The page's nets.
    pub type Nets;

    #[wasm_bindgen(method, catch)]
    fn pose(this: &Nets, inputs: Float32Array, count: u32) -> Result<Promise, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn landmarks(this: &Nets, input: Float32Array) -> Result<Promise, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn localizer(this: &Nets, input: Float32Array) -> Result<Promise, JsValue>;

    /// The page's camera tilt net.
    pub type TiltNets;

    #[wasm_bindgen(method, catch, js_name = tiltFields)]
    fn tilt_fields(this: &TiltNets, input: Float32Array, width: u32, height: u32) -> Result<Promise, JsValue>;
}

/// performance.now() in nanoseconds: the clock a frame's capture time is given on.
fn now_ns() -> i64 {
    (performance_now() * 1e6) as i64
}

fn message(e: &JsValue) -> String {
    e.as_string().or_else(|| e.dyn_ref::<js_sys::Error>().map(|e| String::from(e.message()))).unwrap_or_else(|| format!("{e:?}"))
}

/// Calls one of the page's nets and checks its answer is as long as the net's output.
async fn call(model: &'static str, promise: Result<Promise, JsValue>, len: usize) -> Result<Vec<f32>, nets::Error> {
    let fail = |message: String| nets::Error { model, message };
    let value = JsFuture::from(promise.map_err(|e| fail(message(&e)))?).await.map_err(|e| fail(message(&e)))?;
    let out = value.dyn_into::<Float32Array>().map_err(|v| fail(format!("answered {v:?}, not a Float32Array")))?;
    if out.length() as usize != len {
        return Err(fail(format!("answered {} values, not {len}", out.length())));
    }
    Ok(out.to_vec())
}

fn input(data: &[f32]) -> Float32Array {
    let a = Float32Array::new_with_length(data.len() as u32);
    a.copy_from(data);
    a
}

struct PageNets(Nets);

impl Landmarks for PageNets {
    async fn landmark_visibility(&mut self, data: &[f32]) -> Result<[f32; LANDMARKS], nets::Error> {
        let v = call("the landmark net", self.0.landmarks(input(data)), LANDMARKS).await?;
        Ok(std::array::from_fn(|i| v[i]))
    }
}

impl PoseNets for PageNets {
    async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, nets::Error> {
        let batch = Float32Array::new_with_length((inputs.len() * INPUT * INPUT) as u32);
        for (k, data) in inputs.iter().enumerate() {
            batch.subarray((k * INPUT * INPUT) as u32, ((k + 1) * INPUT * INPUT) as u32).copy_from(data);
        }
        let v = call("the pose net", self.0.pose(batch, inputs.len() as u32), inputs.len() * 7).await?;
        Ok(v.chunks_exact(7).map(|r| PoseRead { pos_size: [r[0], r[1], r[2]], quat: [r[3], r[4], r[5], r[6]] }).collect())
    }
}

impl LocalizerNets for PageNets {
    async fn localizer(&mut self, data: &[f32]) -> Result<[f32; 5], nets::Error> {
        let v = call("the localizer", self.0.localizer(input(data)), 5).await?;
        Ok([v[0], v[1], v[2], v[3], v[4]])
    }
}

struct PageTilt(TiltNets);

impl TiltNet for PageTilt {
    async fn tilt_fields(&mut self, data: &[f32], width: usize, height: usize) -> Result<FieldsOwned, nets::Error> {
        let n = width * height;
        let v = call("the camera tilt net", self.0.tilt_fields(input(data), width as u32, height as u32), 5 * n).await?;
        Ok(FieldsOwned { up: v[..2 * n].to_vec(), up_confidence: v[2 * n..3 * n].to_vec(), latitude: v[3 * n..4 * n].to_vec(), latitude_confidence: v[4 * n..].to_vec() })
    }
}

/// Measures the camera on one grey frame (`width` x `height` bytes) with the page's tilt net. Resolves to
/// `{ rollDeg, pitchDeg, fovDeg, rollSdDeg, pitchSdDeg, logFocalSd }`, as the native tracker's `camera-tilt` line
/// gives them; rejects when the fit does not settle on a camera.
#[wasm_bindgen(js_name = measureCameraTilt)]
pub fn measure_camera_tilt(net: TiltNets, luma: Vec<u8>, width: usize, height: usize) -> Result<Promise, JsError> {
    if width.checked_mul(height) != Some(luma.len()) {
        return Err(JsError::new(&format!("a {width}x{height} grey frame is {width} x {height} bytes, not {}", luma.len())));
    }
    Ok(future_to_promise(async move {
        let tilt = camera_tilt::measure(&mut PageTilt(net), &luma, width, height).await.map_err(|e| JsError::new(&e.to_string()))?;
        Ok(tilt_to_js(&tilt).into())
    }))
}

const TILT_FIELDS: [&str; 6] = ["rollDeg", "pitchDeg", "fovDeg", "rollSdDeg", "pitchSdDeg", "logFocalSd"];

fn tilt_to_js(t: &CameraTilt) -> Object {
    let o = Object::new();
    for (k, v) in TILT_FIELDS.into_iter().zip([t.roll_deg, t.pitch_deg, t.fov_deg, t.roll_sd_deg, t.pitch_sd_deg, t.log_focal_sd]) {
        set(&o, k, v.into());
    }
    o
}

/// A measurement as [`tilt_to_js`] wrote it, its up taken again from its roll and pitch.
fn tilt_from_js(v: &JsValue) -> Result<CameraTilt, JsError> {
    let mut f = [0.0; 6];
    for (k, out) in TILT_FIELDS.into_iter().zip(&mut f) {
        *out = Reflect::get(v, &k.into()).ok().and_then(|n| n.as_f64()).filter(|n| n.is_finite()).ok_or_else(|| JsError::new(&format!("a camera tilt measurement with no finite {k}")))?;
    }
    if f[3..].iter().any(|sd| *sd <= 0.0) {
        return Err(JsError::new("a camera tilt measurement whose spreads are not all over 0"));
    }
    let [roll_deg, pitch_deg, fov_deg, roll_sd_deg, pitch_sd_deg, log_focal_sd] = f;
    Ok(CameraTilt { up: camera_tilt::up_from_roll_pitch(roll_deg.to_radians(), pitch_deg.to_radians()), roll_deg, pitch_deg, fov_deg, roll_sd_deg, pitch_sd_deg, log_focal_sd })
}

fn finite_turn(deg: f64) -> Result<f64, JsError> {
    if deg.is_finite() {
        Ok(deg)
    } else {
        Err(JsError::new(&format!("a turn of {deg} degrees")))
    }
}

/// The camera's tilt being measured: its schedule, and whether a frame it asked for is out.
struct TiltWatch {
    schedule: Schedule,
    out: bool,
}

type Inbox = Rc<RefCell<Option<Result<LaneAnswer, nets::Error>>>>;

#[wasm_bindgen]
pub struct HeadTracker {
    tracker: Rc<RefCell<Tracker<PageNets>>>,
    lane: Rc<RefCell<Lane<PageNets>>>,
    inbox: Inbox,
    /// Borrowed only between the tracker's reads, so the page can ask for a recenter, a field of view, a centre or
    /// smoothing while a frame is being read: one read holds the tracker throughout.
    publisher: Rc<RefCell<Publisher>>,
    /// After the last frame read: whether the tracker is following a head, and its status (None before the first).
    last: Rc<RefCell<(bool, Option<headshot::tracker::Status>)>>,
    /// The pose reads asked for since the last frame was taken, for the next to take up: one read holds the tracker
    /// throughout.
    reads_asked: Rc<Cell<Option<PoseReads>>>,
    /// From [`HeadTracker::start_camera_tilt`] until the tilt is measured or the measuring fails.
    tilt: Rc<RefCell<Option<TiltWatch>>>,
    /// The camera's up the centre is levelled by, in the frames' axes as they are turned now.
    up: RefCell<Option<[f64; 3]>>,
    /// How far clockwise the frames are turned (`setTurn`).
    turn: Cell<f64>,
}

impl HeadTracker {
    fn level(&self, up: Option<[f64; 3]>) {
        *self.up.borrow_mut() = up;
        self.publisher.borrow_mut().set_camera_up(up);
    }
}

/// The pose reads called `name`, by the names [`PoseReads::from_name`] takes.
fn pose_reads(name: &str) -> Result<PoseReads, JsError> {
    PoseReads::from_name(name).ok_or_else(|| JsError::new(&format!("no pose reads called {name:?}: it is \"one\", \"two\", \"four\", \"spread\" or \"all\"")))
}

/// The pose net's reads in a tracked frame with the reads called `name`; unnamed, with those a tracker takes unless
/// told.
#[wasm_bindgen(js_name = poseReadsPerFrame)]
pub fn pose_reads_per_frame(name: Option<String>) -> Result<u32, JsError> {
    let reads = name.as_deref().map(pose_reads).transpose()?.unwrap_or_default();
    Ok(reads.per_frame() as u32)
}

/// A host's smoothing settings, as [`HeadTracker::set_smoothing`] takes them. With no filter after
/// Headlock named it is [`WEBCAM_SMOOTHING`]'s.
fn smoothing_of(filter: &str, amount: f64, headlock_moves: f64, after_headlock: f64, after_headlock_filter: Option<&str>) -> Result<Smoothing, JsError> {
    let engine = Engine::from_name(filter).map_err(|e| JsError::new(&e))?;
    let after_engine = match after_headlock_filter {
        None => WEBCAM_SMOOTHING.after_engine,
        name => Engine::after_headlock_from_name(name).map_err(|e| JsError::new(&e))?,
    };
    // (A number left out comes from JavaScript as NaN, which the filters would carry on every pose after.)
    check_smoothing(amount, headlock_moves, after_headlock).map_err(|e| JsError::new(&e))?;
    Ok(Smoothing { engine, knob: amount, moves: headlock_moves, after_engine, after_headlock })
}

fn set(o: &Object, key: &str, v: JsValue) {
    Reflect::set(o, &key.into(), &v).expect("setting a field on a fresh object");
}

#[wasm_bindgen]
impl HeadTracker {
    /// `fov_deg` is the camera's diagonal field of view; undefined finds it from the camera
    /// ([`Publisher::finding_fov`]).
    #[wasm_bindgen(constructor)]
    pub fn new(frame_nets: Nets, lane_nets: Nets, fov_deg: Option<f64>) -> Result<HeadTracker, JsError> {
        static HOOK: std::sync::Once = std::sync::Once::new();
        HOOK.call_once(|| std::panic::set_hook(Box::new(|info| console_error(&format!("headshot: {info}")))));
        fov_deg.map_or(Ok(()), check_fov).map_err(|e| JsError::new(&e))?;
        Ok(HeadTracker {
            tracker: Rc::new(RefCell::new(Tracker::new(PageNets(frame_nets), now_ns, fov_deg.unwrap_or(DEFAULT_FOV_DEG)))),
            lane: Rc::new(RefCell::new(Lane::new(PageNets(lane_nets), now_ns))),
            inbox: Rc::default(),
            publisher: Rc::new(RefCell::new(fov_deg.map_or_else(Publisher::finding_fov, Publisher::new))),
            last: Rc::new(RefCell::new((false, None))),
            reads_asked: Rc::default(),
            tilt: Rc::default(),
            up: RefCell::default(),
            turn: Cell::new(0.0),
        })
    }

    /// Takes one grey frame (the camera's luma plane, `width` x `height` bytes), `capture_ms`
    /// its capture time on performance.now()'s clock. Resolves to `{ read, pose, centre }`:
    /// `read` false for a frame the tracker let go (a repeat, or one ahead of its pace), `pose`
    /// the smoothed pose when the frame published one, otherwise null, `centre`
    /// "taken" when a centre was taken at this frame, "missed" when a recenter found no
    /// tracked frame in time, otherwise null, `kept` the centre taken, as a string to give
    /// `setCentre` in a later session, otherwise null, and `measureTilt` true when this frame
    /// is to be measured for the camera's tilt (see `startCameraTilt`). The first pose
    /// published from a centre taken or given is marked `recentered`. One frame is taken at a time: a call made while
    /// the last one is still being read rejects.
    pub fn process(&self, luma: Vec<u8>, width: usize, height: usize, capture_ms: f64) -> Result<Promise, JsError> {
        if width == 0 || height == 0 {
            return Err(JsError::new(&format!("a {width}x{height} frame has no pixels")));
        }
        // (Checked: on wasm32 a frame of 65536 x 65536 wraps to 0 bytes, and the tracker's own check then panics with
        // the tracker borrowed, refusing every frame after.)
        if width.checked_mul(height) != Some(luma.len()) {
            return Err(JsError::new(&format!("a {width}x{height} grey frame is {width} x {height} bytes, not {}", luma.len())));
        }
        let (tracker, lane, inbox, publisher, last) = (self.tracker.clone(), self.lane.clone(), self.inbox.clone(), self.publisher.clone(), self.last.clone());
        let reads_asked = self.reads_asked.clone();
        let tilt = self.tilt.clone();
        // The tracker is held across its reads; a second call is refused rather than interleaved.
        #[allow(clippy::await_holding_refcell_ref)]
        let read = future_to_promise(async move {
            let mut t = tracker.try_borrow_mut().map_err(|_| JsError::new("process was called while the last frame was still being read"))?;
            let engine = {
                let mut p = publisher.borrow_mut();
                if let Some(deg) = p.begin_frame() {
                    t.set_fov(deg);
                }
                p.output.engine()
            };
            if let Some(answer) = inbox.borrow_mut().take() {
                t.lane_answer(answer);
            }
            if let Some(reads) = reads_asked.take() {
                t.set_pose_reads(reads);
            }
            let frame = Frame { luma: &luma, width, height, capture_ns: (capture_ms * 1e6) as i64 };
            t.set_registering(engine == Engine::Headlock);
            t.set_steadying(engine.steadies());
            let admitted = t.admit(&frame).map_err(|e| JsError::new(&e.to_string()))?;
            let measure_tilt = tilt.borrow_mut().as_mut().is_some_and(|w| {
                let send = w.schedule.send_now(now_ns());
                w.out |= send;
                send
            });
            let tracked = if admitted {
                if let Some(job) = t.take_lane_job() {
                    // The tracker hands out one job at a time, so the lane is never asked twice at once.
                    #[allow(clippy::await_holding_refcell_ref)]
                    spawn_local(async move {
                        let answer = lane.borrow_mut().run(job).await;
                        *inbox.borrow_mut() = Some(answer);
                    });
                }
                t.track().await.map_err(|e| JsError::new(&e.to_string()))?
            } else {
                None
            };
            *last.borrow_mut() = (t.tracking(), Some(t.status()));
            let signals = tracked.map(|_| t.signals());
            // After the tracker, so a recenter asked for while it worked can take this frame.
            let published = publisher.borrow_mut().publish(tracked.as_ref(), signals.as_ref(), t.fov_deg(), now_ns());
            let pose = match published.pose {
                None => JsValue::NULL,
                Some(p) => {
                    let o = Object::new();
                    for (k, v) in [("x", p.x), ("y", p.y), ("z", p.z), ("yaw", p.yaw), ("pitch", p.pitch), ("roll", p.roll)] {
                        set(&o, k, v.into());
                    }
                    for (k, v) in [("qw", p.quat.w), ("qx", p.quat.x), ("qy", p.quat.y), ("qz", p.quat.z)] {
                        set(&o, k, (v as f64).into());
                    }
                    set(&o, "captureMs", (p.capture_ns as f64 / 1e6).into());
                    set(&o, "recentered", published.recentered.into());
                    o.into()
                }
            };
            let result = Object::new();
            set(&result, "read", admitted.into());
            set(&result, "pose", pose);
            set(&result, "centre", published.centre().map_or(JsValue::NULL, JsValue::from));
            set(&result, "lockOn", published.lock_on.into());
            set(&result, "kept", published.kept.map_or(JsValue::NULL, JsValue::from));
            set(&result, "measureTilt", measure_tilt.into());
            Ok(result.into())
        });
        Ok(read)
    }

    /// Drops everything in frame coordinates, as a change of frame size does: for frames turned
    /// another way at the same size, such as a phone turned end over end. Called between
    /// frames; called while one is being read, it throws.
    pub fn restart(&self) -> Result<(), JsError> {
        self.tracker.try_borrow_mut().map_err(|_| JsError::new("restart was called while a frame was being read"))?.restart();
        Ok(())
    }

    /// Makes the next tracked frame the centre, if one comes within a quarter of a second.
    pub fn recenter(&self) {
        self.publisher.borrow_mut().recenter(now_ns());
    }

    /// Whether the tracker is following a head, as of the last frame taken.
    #[wasm_bindgen(getter)]
    pub fn tracking(&self) -> bool {
        self.last.borrow().0
    }

    /// The camera's diagonal field of view, from the next frame on. The pose is then on a new scale,
    /// so the centre goes, unless it is the one already in use.
    #[wasm_bindgen(js_name = setFov)]
    pub fn set_fov(&self, fov_deg: f64) -> Result<(), JsError> {
        check_fov(fov_deg).map_err(|e| JsError::new(&e))?;
        self.publisher.borrow_mut().ask_fov(fov_deg);
        Ok(())
    }

    /// The camera the frames come from, by its MediaStreamTrack's label: where the field of view is
    /// found, it is the one the camera's maker lists, if the label names a camera known.
    #[wasm_bindgen(js_name = cameraOpened)]
    pub fn camera_opened(&self, label: &str) {
        self.publisher.borrow_mut().camera_opened(label);
    }

    /// Goes on from a centre a frame result gave as `kept` in an earlier session, from the next
    /// frame on, in place of this session's. It must have been taken at the field of view the
    /// tracker is at, unless that is found from the camera.
    #[wasm_bindgen(js_name = setCentre)]
    pub fn set_centre(&self, kept: &str) -> Result<(), JsError> {
        self.publisher.borrow_mut().give_centre(kept).map_err(|e| JsError::new(&e))
    }

    /// The smoothing filter ("off", "accela", "one-euro", "steady" or "headlock"), how heavily it
    /// smooths, 0 lightest to 1 heaviest (steady has no amount), and for "headlock" how firmly it holds an axis the head is not
    /// moving while it moves another, 0 to 1, and the amount of the filter run after it, 0 for
    /// none; that filter is "accela" (unnamed) or "one-euro".
    #[wasm_bindgen(js_name = setSmoothing)]
    pub fn set_smoothing(&self, filter: &str, amount: f64, headlock_moves: f64, after_headlock: f64, after_headlock_filter: Option<String>) -> Result<(), JsError> {
        let s = smoothing_of(filter, amount, headlock_moves, after_headlock, after_headlock_filter.as_deref())?;
        self.publisher.borrow_mut().output.set_smoothing(s.engine, s.after_engine, s.knob, s.moves, s.after_headlock).map_err(|e| JsError::new(&e))
    }

    /// Which of the pose net's reads a tracked frame takes, from the next frame taken: "one", "two", "four" (what it
    /// takes until told), "spread" or "all". Any other name throws.
    #[wasm_bindgen(js_name = setPoseReads)]
    pub fn set_pose_reads(&self, name: &str) -> Result<(), JsError> {
        self.reads_asked.set(Some(pose_reads(name)?));
        Ok(())
    }

    /// Measures the camera's tilt anew, as for a camera just started: the centre goes back to
    /// the camera's own view of the head until it is measured, and from the next frame on
    /// `process` marks the frames to measure (`measureTilt`), each to be measured with
    /// `measureCameraTilt` and handed to `cameraTiltMeasured`. A measurement still out from
    /// before is not to be handed in.
    #[wasm_bindgen(js_name = startCameraTilt)]
    pub fn start_camera_tilt(&self) {
        self.level(None);
        *self.tilt.borrow_mut() = Some(TiltWatch { schedule: Schedule::default(), out: false });
    }

    /// Measures the camera's tilt again, as it may have been moved (a recenter): the centre stays
    /// levelled as it is until then, and the measuring goes as after `startCameraTilt`. One under
    /// way starts over, and the frame out from it is still to be answered.
    #[wasm_bindgen(js_name = measureCameraTiltAgain)]
    pub fn measure_camera_tilt_again(&self) {
        self.tilt.borrow_mut().get_or_insert_with(|| TiltWatch { schedule: Schedule::default(), out: false }).schedule.restart();
    }

    /// The measurement of the last frame `process` marked, as `measureCameraTilt` gave it, the
    /// frames then turned `turn_deg` clockwise (see `setTurn`): it is turned on with them to how
    /// they are turned now. Once there are enough, the centre is levelled by them taken together,
    /// which is returned (as a measurement is given) and the measuring ends; until then, null.
    /// The levelled centre is given out again as `kept` with the next pose.
    #[wasm_bindgen(js_name = cameraTiltMeasured)]
    pub fn camera_tilt_measured(&self, read: JsValue, turn_deg: f64) -> Result<JsValue, JsError> {
        let read = tilt_from_js(&read)?.turned(self.turn.get() - finite_turn(turn_deg)?);
        let mut tilt = self.tilt.borrow_mut();
        let Some(w) = tilt.as_mut().filter(|w| w.out) else {
            return Err(JsError::new("a camera tilt measurement was handed in with no frame out to be measured"));
        };
        w.out = false;
        let Some(measured) = w.schedule.answered(read) else { return Ok(JsValue::NULL) };
        *tilt = None;
        drop(tilt);
        *self.up.borrow_mut() = Some(measured.up);
        self.publisher.borrow_mut().set_camera_tilt(Some(&measured));
        Ok(tilt_to_js(&measured).into())
    }

    /// The frame out could not be measured: the measuring ends and the centre stays as it is
    /// (true), unless the frame is from before `measureCameraTiltAgain`, when it goes on (false).
    #[wasm_bindgen(js_name = cameraTiltFailed)]
    pub fn camera_tilt_failed(&self) -> bool {
        let mut tilt = self.tilt.borrow_mut();
        if let Some(w) = tilt.as_mut() {
            w.out = false;
            if !w.schedule.failed() {
                return false;
            }
        }
        *tilt = None;
        true
    }

    /// Levels the centre by a phone's or tablet's gravity, in place of measuring the tilt: its
    /// acceleration including gravity held still (DeviceMotionEvent's
    /// `accelerationIncludingGravity`, m/s²) and `screen.orientation.angle`, for frames from its
    /// front camera upright on the screen ([`camera_tilt::up_from_device_gravity`]). Returns
    /// `{ rollDeg, pitchDeg }`, or null for a reading too far from gravity's strength, which
    /// changes nothing. A measuring under way ends.
    #[wasm_bindgen(js_name = levelByGravity)]
    pub fn level_by_gravity(&self, x: f64, y: f64, z: f64, screen_angle_deg: f64) -> JsValue {
        let Some(up) = camera_tilt::up_from_device_gravity([x, y, z], screen_angle_deg) else { return JsValue::NULL };
        *self.tilt.borrow_mut() = None;
        self.level(Some(up));
        let (roll, pitch) = camera_tilt::roll_pitch_from_up(up);
        let o = Object::new();
        set(&o, "rollDeg", roll.to_degrees().into());
        set(&o, "pitchDeg", pitch.to_degrees().into());
        o.into()
    }

    /// Takes the centre as level again, with no measuring: for frames turned by an amount not
    /// known, until their up is known again.
    #[wasm_bindgen(js_name = clearCameraTilt)]
    pub fn clear_camera_tilt(&self) {
        *self.tilt.borrow_mut() = None;
        self.level(None);
    }

    /// How far clockwise the frames are turned before they are given to `process` (0 until
    /// told). The camera's up turns with them, so a centre levelled stays levelled.
    #[wasm_bindgen(js_name = setTurn)]
    pub fn set_turn(&self, clockwise_deg: f64) -> Result<(), JsError> {
        let by = finite_turn(clockwise_deg)? - self.turn.replace(clockwise_deg);
        if let Some(w) = self.tilt.borrow_mut().as_mut() {
            w.schedule.turn(by);
        }
        let up = *self.up.borrow();
        if let Some(up) = up {
            self.level(Some(camera_tilt::up_turned(up, by)));
        }
        Ok(())
    }

    /// The tracker's state after the last frame read, as JSON: the crop, the localizer's box,
    /// rates and latency; null before the first.
    pub fn status(&self) -> String {
        serde_json::to_string(&self.last.borrow().1).expect("the status is plain data")
    }
}

/// The tracker's smoothing for poses read and centred elsewhere: ARKit's, in an iOS app
/// (src/arkit.ts), as [`headshot::output::PoseFilter`] gives it.
#[wasm_bindgen]
pub struct PoseFilter {
    filter: headshot::output::PoseFilter,
}

#[wasm_bindgen]
impl PoseFilter {
    /// [`WEBCAM_SMOOTHING`], as for the Headshot tracker.
    #[wasm_bindgen(constructor)]
    pub fn new() -> PoseFilter {
        PoseFilter { filter: headshot::output::PoseFilter::new() }
    }

    /// As [`HeadTracker::set_smoothing`], but for "steady" (Steady reads the Headshot tracker's
    /// picture, which a pose from elsewhere does not come with).
    #[wasm_bindgen(js_name = setSmoothing)]
    pub fn set_smoothing(&mut self, filter: &str, amount: f64, headlock_moves: f64, after_headlock: f64, after_headlock_filter: Option<String>) -> Result<(), JsError> {
        let s = smoothing_of(filter, amount, headlock_moves, after_headlock, after_headlock_filter.as_deref())?;
        self.filter.set_smoothing(&s).map_err(|e| JsError::new(&e))
    }

    /// Starts again from the next pose, as at a new centre.
    pub fn reset(&mut self) {
        self.filter.reset();
    }

    /// One pose, centimetres and degrees, captured at `capture_ms`: back as
    /// [x, y, z, yaw, pitch, roll, qx, qy, qz, qw].
    // (The page calls it with the pose's values as they are, one argument each.)
    #[allow(clippy::too_many_arguments)]
    pub fn filter(&mut self, x: f64, y: f64, z: f64, yaw: f64, pitch: f64, roll: f64, capture_ms: f64) -> Vec<f64> {
        let pose = headshot::pose::Pose { x, y, z, yaw, pitch, roll, quat: headshot::quat::from_euler_yxz(yaw, pitch, roll), capture_ns: (capture_ms * 1e6) as i64 };
        let p = self.filter.filter(&pose);
        vec![p.x, p.y, p.z, p.yaw, p.pitch, p.roll, p.quat.x as f64, p.quat.y as f64, p.quat.z as f64, p.quat.w as f64]
    }
}

impl Default for PoseFilter {
    fn default() -> Self {
        Self::new()
    }
}
