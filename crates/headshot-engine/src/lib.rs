// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Headshot head tracking inside a game's own process: the C API in include/headshot_engine.h,
//! over headshot-host, for the engine plugins. Each function is that header's; it says what each
//! does and the rules they keep.

use std::collections::VecDeque;
use std::ffi::{c_char, CStr};
use std::io::ErrorKind;
use std::net::{Ipv4Addr, UdpSocket};
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use headshot::camera_tilt::CameraTilt;
use headshot::fill::FrameFill;
use headshot::pose::Pose;
use headshot::publisher::{check_fov, check_smoothing};
use headshot::smoothing::Engine;
use headshot::tracker::PoseReads;
use headshot::response::{AxisResponse, Axis, Curve, Point, Preset, Response, MAX_POINTS, SENSITIVITY_RANGE};
use headshot_host::camera::{self, CameraInfo, Opened};
use headshot_host::{Backend, Command, Config, FovSource, FovState, FrameReport, Out, Ready};
use headshot_ort::Files;

mod beside;
mod opentrack;

pub const ABI_VERSION: u32 = 1;

pub const OK: i32 = 0;
pub const ERR_NULL: i32 = -1;
pub const ERR_SIZE: i32 = -2;
pub const ERR_ARGUMENT: i32 = -3;
pub const ERR_STATE: i32 = -4;
pub const ERR_BUSY: i32 = -5;
pub const ERR_INTERNAL: i32 = -6;
pub const ERR_CAMERA_TEXT: i32 = -7;

pub const STATE_LOADING: i32 = 0;
pub const STATE_READY: i32 = 1;
pub const STATE_STARTING: i32 = 2;
pub const STATE_STARTED: i32 = 3;
pub const STATE_FAILED: i32 = 4;

pub const EVENT_READY: i32 = 1;
pub const EVENT_STARTED: i32 = 2;
pub const EVENT_START_FAILED: i32 = 3;
pub const EVENT_ENDED: i32 = 4;
pub const EVENT_CAMERA_CLOSED: i32 = 5;
pub const EVENT_CAMERAS: i32 = 6;
pub const EVENT_CENTRE_TAKEN: i32 = 7;
pub const EVENT_CENTRE_MISSED: i32 = 8;
pub const EVENT_CENTRE_SET: i32 = 9;
pub const EVENT_CENTRE_REFUSED: i32 = 10;
pub const EVENT_ERROR: i32 = 11;
pub const EVENT_FAILED: i32 = 12;
pub const EVENT_EVENTS_DROPPED: i32 = 13;
pub const EVENT_SOURCE: i32 = 14;
pub const EVENT_CENTRE_LEVELLED: i32 = 15;
pub const EVENT_RECENTER_EXTERNAL: i32 = 16;

pub const CAMERA_TILT_DEFAULT: i32 = 0;
pub const CAMERA_TILT_ON: i32 = 1;
pub const CAMERA_TILT_OFF: i32 = 2;

pub const SOURCE_WEBCAM: i32 = 0;
pub const SOURCE_OPENTRACK: i32 = 1;
pub const SOURCE_OPENTRACK_REMOTE: i32 = 2;

pub const AXIS_YAW: i32 = 0;
pub const AXIS_PITCH: i32 = 1;
pub const AXIS_ROLL: i32 = 2;
pub const AXIS_X: i32 = 3;
pub const AXIS_Y: i32 = 4;
pub const AXIS_Z: i32 = 5;

pub const FOV_UNKNOWN: i32 = 0;
pub const FOV_ASKED: i32 = 1;
pub const FOV_LISTED: i32 = 2;
pub const FOV_MEASURED: i32 = 3;
pub const FOV_DEFAULT: i32 = 4;

/// Events kept for the game to take; past this the oldest go, and are counted.
pub const EVENT_QUEUE: usize = 64;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct HeadshotConfig {
    pub size: u32,
    pub backend: i32,
    pub models_dir: *const c_char,
    pub coreml_dir: *const c_char,
    pub onnxruntime_path: *const c_char,
    pub fov_deg: f64,
    pub normal_priority: i32,
    pub pose_reads: i32,
    pub camera_tilt: i32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HeadshotPose {
    pub size: u32,
    pub recentered: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub qw: f32,
    pub qx: f32,
    pub qy: f32,
    pub qz: f32,
    pub capture_ns: i64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct HeadshotPoll {
    pub size: u32,
    pub state: i32,
    pub tracking: i32,
    pub has_pose: i32,
    pub pose: HeadshotPose,
    pub frames_read: u64,
    pub poses: u64,
    pub rate_hz: f32,
    pub latency_p50_ms: f32,
    pub latency_p95_ms: f32,
    pub camera_hz: f32,
    pub late_frames: u64,
    pub late_poses: u64,
    pub lock_on: f32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct HeadshotEvent {
    pub size: u32,
    pub kind: i32,
    pub message_len: u32,
    pub width: u32,
    pub height: u32,
    pub reserved: u32,
    pub fps: f64,
    pub count: u64,
}

/// What a call failed with: its code and, for headshot_engine_last_error, why.
struct Fail(i32, String);

thread_local! {
    static LAST_ERROR: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// What a panic said.
fn said(panic: &(dyn std::any::Any + Send)) -> String {
    panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_else(|| String::from("a panic"))
}

/// Runs a call: its value, or on a failure (or a panic, which may not cross into the game's code) its code, with the
/// message kept for headshot_engine_last_error.
fn call(f: impl FnOnce() -> Result<i32, Fail>) -> i32 {
    let fail = match std::panic::catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => return v,
        Ok(Err(fail)) => fail,
        Err(panic) => Fail(ERR_INTERNAL, format!("headshot-engine panicked: {}", said(&*panic))),
    };
    LAST_ERROR.with_borrow_mut(|last| *last = fail.1);
    fail.0
}

/// A lock on what the session's thread and the game share. (A panic while it was held leaves what was written; the
/// session's thread then fails, and says so.)
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Copies `s` into a caller's buffer of `cap` bytes, NUL-terminated and cut at a character's end. Its full length.
///
/// # Safety
/// `buf` is NULL or good for `cap` bytes.
unsafe fn copy_out(s: &str, buf: *mut c_char, cap: usize) -> usize {
    if !buf.is_null() && cap > 0 {
        let mut n = s.len().min(cap - 1);
        while !s.is_char_boundary(n) {
            n -= 1;
        }
        std::ptr::copy_nonoverlapping(s.as_ptr(), buf.cast::<u8>(), n);
        *buf.add(n) = 0;
    }
    s.len()
}

/// A caller's string; NULL refused.
///
/// # Safety
/// `p` is NULL or a NUL-terminated string.
unsafe fn text<'a>(p: *const c_char, what: &str) -> Result<&'a str, Fail> {
    if p.is_null() {
        return Err(Fail(ERR_NULL, format!("{what} is NULL")));
    }
    CStr::from_ptr(p).to_str().map_err(|_| Fail(ERR_ARGUMENT, format!("{what} is not UTF-8")))
}

/// A struct that starts with its size.
///
/// # Safety
/// Implemented only for `#[repr(C)]` structs whose first field is a `u32` size.
unsafe trait SizeFirst {
    /// The fewest bytes a caller's struct may have: its size at ABI 1, the first.
    const LEAST: usize;
}

unsafe impl SizeFirst for HeadshotPose {
    const LEAST: usize = std::mem::size_of::<HeadshotPose>();
}
unsafe impl SizeFirst for HeadshotPoll {
    const LEAST: usize = std::mem::offset_of!(HeadshotPoll, lock_on);
}
unsafe impl SizeFirst for HeadshotEvent {
    const LEAST: usize = std::mem::size_of::<HeadshotEvent>();
}
unsafe impl SizeFirst for HeadshotConfig {
    // (camera_tilt came later: a config without it leaves it 0, the default.)
    const LEAST: usize = std::mem::offset_of!(HeadshotConfig, camera_tilt);
}

/// The size a caller's struct says it has, at least `T::LEAST`.
///
/// # Safety
/// `p` is NULL or points at a struct of the caller's that starts with its size.
unsafe fn caller_size<T: SizeFirst>(p: *const T, what: &str) -> Result<usize, Fail> {
    if p.is_null() {
        return Err(Fail(ERR_NULL, format!("{what} is NULL")));
    }
    let size = *(p as *const u32) as usize;
    if size < T::LEAST {
        return Err(Fail(ERR_SIZE, format!("{what} has its size set to {size} bytes, but it must be at least {} (set size to sizeof the struct)", T::LEAST)));
    }
    Ok(size)
}

/// Writes `value` to the caller's struct, no more than the size it says it has; its size is left as it was.
///
/// # Safety
/// As [`caller_size`], and the struct is good for the size it says.
unsafe fn write_out<T: SizeFirst + Copy>(out: *mut T, value: T, what: &str) -> Result<(), Fail> {
    let size = caller_size(out, what)?;
    let n = size.min(std::mem::size_of::<T>()) - 4;
    std::ptr::copy_nonoverlapping((&value as *const T).cast::<u8>().add(4), out.cast::<u8>().add(4), n);
    Ok(())
}

fn pose_out(p: &Pose, recentered: bool) -> HeadshotPose {
    HeadshotPose {
        size: std::mem::size_of::<HeadshotPose>() as u32,
        recentered: i32::from(recentered),
        x: p.x,
        y: p.y,
        z: p.z,
        yaw: p.yaw,
        pitch: p.pitch,
        roll: p.roll,
        qw: p.quat.w,
        qx: p.quat.x,
        qy: p.quat.y,
        qz: p.quat.z,
        capture_ns: p.capture_ns,
    }
}

struct Event {
    kind: i32,
    message: String,
    width: u32,
    height: u32,
    fps: f64,
    count: u64,
}

impl Event {
    fn new(kind: i32, message: String) -> Event {
        Event { kind, message, width: 0, height: 0, fps: 0.0, count: 0 }
    }
}

/// What the game polls, written by the session's thread.
struct Polled {
    /// What the game asked for last, until the session has answered everything asked: then what it answered.
    state: i32,
    /// The camera was asked for last (a start, not a stop).
    want_camera: bool,
    /// Starts and stops sent and not yet answered. Their answers come in the order they were sent; only the last
    /// one's says what the state is.
    asked: u32,
    tracking: bool,
    /// The last frame's pose and whether it was the first from a new centre.
    pose: Option<(Pose, bool)>,
    frames_read: u64,
    poses: u64,
    rate_hz: f32,
    latency_p50_ms: f32,
    latency_p95_ms: f32,
    camera_hz: f32,
    late_frames: u64,
    late_poses: u64,
    /// 1 once the tracker has a centre, which stays through a stop and the same camera's next start.
    lock_on: f32,
    /// A field of view was asked for, and the centre goes with the last. The first frame told of after may have been read
    /// before that; the next was not, and says whether there is a centre.
    centre_going: bool,
    /// The field of view the session last told of.
    fov: Option<FovState>,
    /// The camera last opened, or named for the frames pushed in, by its id.
    last_camera: Option<String>,
    /// The one the session has come to: frames told of while it is not `last_camera` are another camera's.
    heard_camera: Option<String>,
    /// Names sent with headshot_session_set_pushed_camera that the session has not come to: until it has, `last_camera`
    /// is the last one sent, whatever the session tells of meanwhile.
    names_sent: u32,
    fill: FrameFill,
    events: VecDeque<Event>,
    dropped: u64,
    cameras: Vec<CameraInfo>,
    camera: Option<CameraInfo>,
    kept: Option<String>,
    /// The camera's tilt has been measured since the camera opened (on iOS, taken from the device's gravity for the
    /// frames' turn now), and the centre is levelled by it.
    levelled: bool,
    /// The game has turned tracking on (a start not yet stopped), whether or not the camera is open.
    wanted: bool,
    /// The UDP port OpenTrack poses are listened for on while tracking is on; 0 for none.
    port: u16,
    /// OpenTrack is listened for on this machine's loopback address alone, not on every network it is on.
    local_only: bool,
    /// An OpenTrack sender's poses, and whether they are followed now in place of the webcam's.
    follow: opentrack::Follow,
    following: bool,
    /// What is done to each pose as the game takes it, and whether an OpenTrack sender's are shaped too.
    response: Response,
    shape_opentrack: bool,
}

impl Polled {
    fn new() -> Polled {
        Polled {
            state: STATE_LOADING,
            want_camera: false,
            asked: 0,
            tracking: false,
            pose: None,
            frames_read: 0,
            poses: 0,
            rate_hz: 0.0,
            latency_p50_ms: 0.0,
            latency_p95_ms: 0.0,
            camera_hz: 0.0,
            late_frames: 0,
            late_poses: 0,
            lock_on: 0.0,
            centre_going: false,
            fov: None,
            last_camera: None,
            heard_camera: None,
            names_sent: 0,
            fill: FrameFill::new(),
            events: VecDeque::new(),
            dropped: 0,
            cameras: Vec::new(),
            camera: None,
            kept: None,
            levelled: false,
            wanted: false,
            port: opentrack::DEFAULT_PORT,
            local_only: false,
            follow: opentrack::Follow::default(),
            following: false,
            response: Response::default(),
            shape_opentrack: false,
        }
    }

    /// A pose as the game gets it: the last thing done to it, after the smoothing.
    fn shaped(&self, pose: Pose, of_sender: bool) -> Pose {
        if of_sender && !self.shape_opentrack {
            pose
        } else {
            self.response.apply(&pose)
        }
    }

    /// Where the poses come from now: SOURCE_.
    fn source(&self) -> i32 {
        match (self.following, self.follow.remote()) {
            (true, Some(true)) => SOURCE_OPENTRACK_REMOTE,
            (true, _) => SOURCE_OPENTRACK,
            (false, _) => SOURCE_WEBCAM,
        }
    }

    fn push_source(&mut self, why: String) {
        let mut event = Event::new(EVENT_SOURCE, why);
        event.count = self.source() as u64;
        self.push(event);
    }

    fn push(&mut self, event: Event) {
        if self.events.len() == EVENT_QUEUE {
            self.events.pop_front();
            self.dropped += 1;
        }
        self.events.push_back(event);
    }

    /// The camera is gone: nothing is followed until it starts again.
    fn camera_gone(&mut self) {
        self.camera = None;
        self.tracking = false;
        self.pose = None;
        if self.lock_on < 1.0 {
            self.lock_on = 0.0;
        }
        self.fill.stop();
    }

    /// A start or a stop was answered: whether it was the last asked, whose answer is the state.
    fn answered(&mut self) -> bool {
        self.asked = self.asked.saturating_sub(1);
        self.asked == 0 && self.state != STATE_FAILED
    }

    fn fail(&mut self, why: String) {
        self.camera_gone();
        self.state = STATE_FAILED;
        self.push(Event::new(EVENT_FAILED, why));
    }
}

/// The session's end of what the game polls.
struct Polling(Arc<Mutex<Polled>>);

impl Out for Polling {
    fn ready(&mut self, _ready: &Ready) {
        let mut p = lock(&self.0);
        p.state = if p.want_camera { STATE_STARTING } else { STATE_READY };
        p.push(Event::new(EVENT_READY, String::new()));
    }

    fn cameras(&mut self, cameras: Result<Vec<CameraInfo>, String>) {
        let mut p = lock(&self.0);
        match cameras {
            Ok(cameras) => {
                p.cameras = cameras;
                p.push(Event::new(EVENT_CAMERAS, String::new()));
            }
            Err(why) => {
                p.cameras.clear();
                p.push(Event::new(EVENT_CAMERAS, why));
            }
        }
    }

    fn started(&mut self, opened: &Opened) {
        let mut p = lock(&self.0);
        if p.answered() {
            p.state = STATE_STARTED;
        }
        p.camera = Some(opened.info.clone());
        p.heard_camera = Some(opened.info.id.clone());
        // (Stopped as it opened, with the camera of the frames pushed in named since, it is not the last.)
        if p.names_sent == 0 {
            p.last_camera = Some(opened.info.id.clone());
        }
        // (A start takes the centre back to its unlevelled self until the tilt is measured again.)
        p.levelled = false;
        let f = opened.format;
        p.push(Event { kind: EVENT_STARTED, message: opened.info.label.clone(), width: f.width, height: f.height, fps: f.fps, count: 0 });
    }

    fn start_failed(&mut self, why: String) {
        let mut p = lock(&self.0);
        p.camera_gone();
        if p.answered() {
            p.want_camera = false;
            p.state = STATE_READY;
        }
        p.push(Event::new(EVENT_START_FAILED, why));
    }

    fn frame(&mut self, frame: &FrameReport) {
        let mut p = lock(&self.0);
        let published = frame.published;
        if p.heard_camera != p.last_camera {
            // (The centre taken on the last camera goes with it.)
            if published.centre().is_some() {
                p.push(Event::new(EVENT_CENTRE_MISSED, String::new()));
            }
            return;
        }
        p.tracking = frame.tracking;
        let before_the_fov = std::mem::take(&mut p.centre_going) && published.lock_on == 1.0 && published.centre() != Some("taken");
        if !before_the_fov {
            p.lock_on = published.lock_on as f32;
        }
        if frame.read {
            p.pose = published.pose.map(|pose| (pose, published.recentered));
            p.frames_read += 1;
            p.poses += u64::from(published.pose.is_some());
            p.fill.take(published.pose.as_ref(), published.recentered);
        }
        let s = frame.status;
        (p.rate_hz, p.latency_p50_ms, p.latency_p95_ms) = (s.rate_hz, s.latency_p50_ms, s.latency_p95_ms);
        p.camera_hz = frame.camera_hz.unwrap_or(0.0) as f32;
        (p.late_frames, p.late_poses) = (frame.late_frames, frame.late_poses);
        if published.kept.is_some() {
            p.kept.clone_from(&published.kept);
        }
        // (A centre levelled by the camera's tilt is kept anew with no centre taken. One kept anew unlevelled, as at
        // a start before the tilt is measured, is not told of: the one kept before stays the one to keep.)
        if published.kept.is_some() && published.centre() != Some("taken") && (p.levelled || published.kept_for_fov) {
            p.push(Event::new(EVENT_CENTRE_LEVELLED, String::new()));
        }
        match published.centre() {
            Some("taken") => p.push(Event::new(EVENT_CENTRE_TAKEN, String::new())),
            Some(_) => p.push(Event::new(EVENT_CENTRE_MISSED, String::new())),
            None => {}
        }
    }

    fn centre_set(&mut self) {
        let mut p = lock(&self.0);
        p.centre_going = false;
        p.push(Event::new(EVENT_CENTRE_SET, String::new()));
    }

    fn centre_dropped(&mut self) {
        lock(&self.0).lock_on = 0.0;
    }

    fn camera_named(&mut self, id: Option<&str>) {
        let mut p = lock(&self.0);
        if let Some(id) = id {
            p.heard_camera = Some(String::from(id));
        }
        p.names_sent -= 1;
        if p.names_sent == 0 {
            p.last_camera = p.heard_camera.clone();
        }
    }

    fn centre_refused(&mut self, why: String) {
        lock(&self.0).push(Event::new(EVENT_CENTRE_REFUSED, why));
    }

    fn recenter_missed(&mut self, _pressed_ns: i64) {
        lock(&self.0).push(Event::new(EVENT_CENTRE_MISSED, String::new()));
    }

    fn fov(&mut self, fov: &FovState) {
        let mut p = lock(&self.0);
        let of_the_last = p.heard_camera.is_some() && p.heard_camera != p.last_camera;
        p.fov = Some(FovState { measured_fov_deg: fov.measured_fov_deg.filter(|_| !of_the_last), ..*fov });
    }

    fn ended(&mut self, why: String) {
        let mut p = lock(&self.0);
        p.camera_gone();
        // (With a start or a stop still to answer, its answer says what the state is.)
        if p.asked == 0 && p.state != STATE_FAILED {
            p.want_camera = false;
            p.state = STATE_READY;
        }
        p.push(Event::new(EVENT_ENDED, why));
    }

    fn error(&mut self, why: String) {
        lock(&self.0).push(Event::new(EVENT_ERROR, why));
    }

    fn camera_closed(&mut self) {
        let mut p = lock(&self.0);
        p.camera_gone();
        if p.answered() {
            p.state = STATE_READY;
        }
        p.push(Event::new(EVENT_CAMERA_CLOSED, String::new()));
    }

    fn camera_tilt(&mut self, _tilt: &CameraTilt) {
        lock(&self.0).levelled = true;
    }

    fn camera_up(&mut self, up: Option<[f64; 3]>) {
        lock(&self.0).levelled = up.is_some();
    }

    fn resumed(&mut self, opened: &Opened) {
        let mut p = lock(&self.0);
        p.camera = Some(opened.info.clone());
        let f = opened.format;
        p.push(Event { kind: EVENT_STARTED, message: opened.info.label.clone(), width: f.width, height: f.height, fps: f.fps, count: 0 });
    }

    fn resume_failed(&mut self, why: String) {
        let mut p = lock(&self.0);
        p.camera_gone();
        if p.asked == 0 && p.state != STATE_FAILED {
            p.want_camera = false;
            p.state = STATE_READY;
        }
        p.push(Event::new(EVENT_START_FAILED, why));
    }
}

/// A session, as the game holds it.
pub struct Session {
    host: headshot_host::Session,
    polled: Arc<Mutex<Polled>>,
    /// Tells the OpenTrack listener's thread to end.
    quit: Arc<AtomicBool>,
}

/// A session is open in this process (made and not yet freed).
static OPEN: AtomicBool = AtomicBool::new(false);
/// The last session's thread, which the next session's waits for before it loads: a session freed while it loaded or
/// opened the camera may still hold them.
static LAST_THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
/// The last session's OpenTrack listener, which the next one waits for before it listens: it may still hold the port.
static LAST_LISTENER: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

/// # Safety
/// `p` is NULL or a session from headshot_session_new not yet freed.
unsafe fn session<'a>(p: *mut Session) -> Result<&'a Session, Fail> {
    p.as_ref().ok_or_else(|| Fail(ERR_NULL, String::from("the session is NULL")))
}

/// A session that has not failed: one that has would take a command and never answer it.
///
/// # Safety
/// As [`session`].
unsafe fn live<'a>(p: *mut Session) -> Result<&'a Session, Fail> {
    let session = session(p)?;
    if lock(&session.polled).state == STATE_FAILED {
        return Err(Fail(ERR_STATE, String::from("the session failed (see its HEADSHOT_EVENT_FAILED event): free it and make another")));
    }
    Ok(session)
}

/// Copies a camera's id and name out, refusing a buffer too short for either (a cut id would name no camera).
///
/// # Safety
/// `id` and `label` NULL or good for their caps.
unsafe fn camera_out(camera: &CameraInfo, id: *mut c_char, id_cap: usize, label: *mut c_char, label_cap: usize) -> Result<i32, Fail> {
    let id_len = copy_out(&camera.id, id, id_cap);
    let label_len = copy_out(&camera.label, label, label_cap);
    if (!id.is_null() && id_len >= id_cap) || (!label.is_null() && label_len >= label_cap) {
        return Err(Fail(ERR_SIZE, format!("the camera's id needs {} bytes and its name {}, with their NULs", id_len + 1, label_len + 1)));
    }
    Ok(OK)
}

fn config(c: &HeadshotConfig) -> Result<Config, Fail> {
    let arg = |why: String| Fail(ERR_ARGUMENT, why);
    // SAFETY: the caller's strings, NULL or NUL-terminated (the header's contract).
    let models = unsafe { text(c.models_dir, "the config's models_dir")? };
    // (No ONNX Runtime is loaded on iOS: the nets are Core ML's. One asked for is refused, not left unused.)
    let ort = if cfg!(target_os = "ios") {
        if !c.onnxruntime_path.is_null() || c.backend == 5 {
            return Err(arg(String::from("there is no ONNX Runtime on iOS, where the nets read on Core ML: leave onnxruntime_path NULL, and backend HEADSHOT_BACKEND_DEFAULT or one of Core ML's")));
        }
        PathBuf::new()
    } else if c.onnxruntime_path.is_null() {
        beside::onnx_runtime().map_err(|why| Fail(ERR_INTERNAL, format!("finding ONNX Runtime beside this library: {why}")))?
    } else {
        PathBuf::from(unsafe { text(c.onnxruntime_path, "the config's onnxruntime_path")? })
    };
    let coreml = if c.coreml_dir.is_null() { models } else { unsafe { text(c.coreml_dir, "the config's coreml_dir")? } };
    let backend = match c.backend {
        0 | 1 => Backend::NeuralEngine,
        2 => Backend::Gpu,
        3 => Backend::All,
        4 => Backend::CoreMlCpu,
        5 => Backend::OnnxRuntime,
        other => return Err(arg(format!("backend is {other}: it must be from 0 to 5 (HEADSHOT_BACKEND_)"))),
    };
    let pose_reads = match c.pose_reads {
        0 | 3 => PoseReads::Four,
        1 => PoseReads::All,
        2 => PoseReads::Spread,
        4 => PoseReads::One,
        other => return Err(arg(format!("pose_reads is {other}: it must be from 0 to 4 (HEADSHOT_POSE_READS_)"))),
    };
    let fov_deg = (c.fov_deg != 0.0).then_some(c.fov_deg);
    fov_deg.map_or(Ok(()), check_fov).map_err(arg)?;
    if !matches!(c.normal_priority, 0 | 1) {
        return Err(arg(format!("normal_priority is {}: it must be 0 or 1", c.normal_priority)));
    }
    let camera_tilt = match c.camera_tilt {
        CAMERA_TILT_DEFAULT => headshot::camera_tilt::MEASURED_BY_DEFAULT,
        CAMERA_TILT_ON => true,
        CAMERA_TILT_OFF => false,
        other => return Err(arg(format!("camera_tilt is {other}: it must be from 0 to 2 (HEADSHOT_CAMERA_TILT_)"))),
    };
    Ok(Config {
        files: Files { onnxruntime: ort, models: PathBuf::from(models) },
        coreml: PathBuf::from(coreml),
        backend,
        priority: c.normal_priority == 0,
        fov_deg,
        pose_reads,
        camera_tilt,
    })
}

/// The caller's config, read no further than the size it says it has: a field past it is 0.
///
/// # Safety
/// As [`caller_size`], and the struct is good for the size it says.
unsafe fn read_config(c: *const HeadshotConfig) -> Result<HeadshotConfig, Fail> {
    let size = caller_size(c, "the config")?;
    let mut given = HeadshotConfig { size: 0, backend: 0, models_dir: std::ptr::null(), coreml_dir: std::ptr::null(), onnxruntime_path: std::ptr::null(), fov_deg: 0.0, normal_priority: 0, pose_reads: 0, camera_tilt: 0 };
    std::ptr::copy_nonoverlapping(c.cast::<u8>(), (&mut given as *mut HeadshotConfig).cast::<u8>(), size.min(std::mem::size_of::<HeadshotConfig>()));
    Ok(given)
}

fn new_session(c: *const HeadshotConfig, out: *mut *mut Session) -> Result<i32, Fail> {
    if out.is_null() {
        return Err(Fail(ERR_NULL, String::from("the pointer to write the session to is NULL")));
    }
    // SAFETY: the caller's config, its size first (the header's contract).
    let config = config(&unsafe { read_config(c) }?)?;
    if OPEN.swap(true, Ordering::SeqCst) {
        return Err(Fail(ERR_BUSY, String::from("this process already has a session open, and can only have one at a time: free it first")));
    }
    let (host, inbox) = headshot_host::session();
    let polled = Arc::new(Mutex::new(Polled::new()));
    let theirs = polled.clone();
    let mut last = lock(&LAST_THREAD);
    let previous = last.take();
    let thread = std::thread::Builder::new().name("headshot-session".into()).spawn(move || {
        if let Some(previous) = previous {
            // (Its own failures were its session's to say.)
            let _ = previous.join();
        }
        let ran = std::panic::catch_unwind(AssertUnwindSafe(|| headshot_host::run(&config, inbox, &mut Polling(theirs.clone()))));
        let failed = match ran {
            Ok(Ok(())) => return,
            Ok(Err(why)) => why,
            Err(panic) => format!("the session's thread panicked: {}", said(&*panic)),
        };
        lock(&theirs).fail(failed);
    });
    match thread {
        Ok(thread) => *last = Some(thread),
        Err(e) => {
            OPEN.store(false, Ordering::SeqCst);
            return Err(Fail(ERR_INTERNAL, format!("starting the session's thread: {e}")));
        }
    }
    let quit = Arc::new(AtomicBool::new(false));
    let (their_polled, their_host, their_quit) = (polled.clone(), host.clone(), quit.clone());
    let mut last_listener = lock(&LAST_LISTENER);
    let previous = last_listener.take();
    let listener = std::thread::Builder::new().name("headshot-opentrack".into()).spawn(move || {
        if let Some(previous) = previous {
            let _ = previous.join();
        }
        listen(&their_polled, &their_host, &their_quit);
    });
    match listener {
        Ok(listener) => *last_listener = Some(listener),
        Err(e) => {
            host.stop();
            OPEN.store(false, Ordering::SeqCst);
            return Err(Fail(ERR_INTERNAL, format!("starting the OpenTrack listener's thread: {e}")));
        }
    }
    // SAFETY: checked for NULL above; the caller's place for a pointer.
    unsafe { *out = Box::into_raw(Box::new(Session { host, polled, quit })) };
    Ok(OK)
}

/// How long the listener waits for a packet before it looks at the session again, and how long
/// between tries to listen on a port another program holds (a game left open, say).
const LISTEN_TICK: Duration = Duration::from_millis(50);
const BIND_RETRY_NS: i64 = 500_000_000;
/// As big as a datagram can be: Windows fails the read of one larger than the buffer.
const MAX_DATAGRAM: usize = 65_536;

/// The OpenTrack listener, for the session's life: while tracking is on it listens on the port, and
/// follows a sender in place of the webcam from its first packet until it is silent for
/// opentrack::SILENT_NS, the camera let go meanwhile and opened again after.
fn listen(polled: &Mutex<Polled>, host: &headshot_host::Session, quit: &AtomicBool) {
    let mut socket: Option<(UdpSocket, u16, bool)> = None;
    let mut next_bind_ns = 0;
    let mut bind_failure: Option<String> = None;
    let mut buf = vec![0u8; MAX_DATAGRAM];
    while !quit.load(Ordering::SeqCst) {
        let (wanted, port, local_only) = {
            let p = lock(polled);
            (p.wanted && p.state != STATE_FAILED, p.port, p.local_only)
        };
        if !wanted || port == 0 {
            socket = None;
            bind_failure = None;
            stop_following(polled, host);
            std::thread::sleep(LISTEN_TICK);
            continue;
        }
        if socket.as_ref().is_some_and(|(_, on, local)| (*on, *local) != (port, local_only)) {
            socket = None;
        }
        if socket.is_none() {
            // (A sender followed before the socket went still has to be let go once it is silent.)
            switch_source(polled, host, port);
            if headshot_ort::now_ns() < next_bind_ns {
                std::thread::sleep(LISTEN_TICK);
                continue;
            }
            let address = if local_only { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED };
            let bound = bind_alone(address, port).and_then(|s| s.set_read_timeout(Some(LISTEN_TICK)).map(|()| s));
            match bound {
                Ok(s) => {
                    socket = Some((s, port, local_only));
                    bind_failure = None;
                }
                Err(e) => {
                    let why = format!("could not listen for OpenTrack on UDP port {port} ({e}); trying again every half second");
                    if bind_failure.as_deref() != Some(why.as_str()) {
                        lock(polled).push(Event::new(EVENT_ERROR, why.clone()));
                        bind_failure = Some(why);
                    }
                    next_bind_ns = headshot_ort::now_ns() + BIND_RETRY_NS;
                    continue;
                }
            }
        }
        let (s, _, _) = socket.as_ref().expect("bound above");
        match s.recv_from(&mut buf) {
            Ok((n, from)) => {
                if let Some(packet) = opentrack::parse(&buf[..n]) {
                    let mut p = lock(polled);
                    // (Tracking may have been turned off since the listener looked.)
                    if p.wanted {
                        p.follow.take(&packet, opentrack::is_remote(&from), headshot_ort::now_ns());
                    }
                }
            }
            // (Windows gives a UDP socket ConnectionReset for an ICMP port unreachable: it says nothing of this socket.)
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset | ErrorKind::Interrupted) => {}
            Err(e) => {
                lock(polled).push(Event::new(EVENT_ERROR, format!("reading OpenTrack's UDP port {port} failed ({e}); listening again")));
                socket = None;
            }
        }
        switch_source(polled, host, port);
    }
}

/// A UDP socket on the address and port. Windows lets a socket on 127.0.0.1 take a port another program
/// holds on 0.0.0.0, and that program's loopback packets with it: the port is tried on 0.0.0.0 first,
/// so that a program holding it is told of as on every system.
fn bind_alone(address: Ipv4Addr, port: u16) -> std::io::Result<UdpSocket> {
    if address.is_loopback() {
        drop(UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))?);
    }
    UdpSocket::bind((address, port))
}

/// Tracking or the port turned off: the sender is no longer followed.
fn stop_following(polled: &Mutex<Polled>, host: &headshot_host::Session) {
    let mut p = lock(polled);
    if p.following {
        p.following = false;
        p.camera_gone();
        // (Tracking turned off: the stop closes the camera. A failed session has no camera. The port turned
        // off with tracking on: the webcam again.)
        if p.wanted && p.state != STATE_FAILED {
            host.send(Command::ResumeCamera);
            p.push_source(String::from("the OpenTrack port was turned off: back to the webcam"));
        }
    }
    p.follow.reset();
}

/// Follows the sender while its packets are fresh, and the webcam again once they stop.
fn switch_source(polled: &Mutex<Polled>, host: &headshot_host::Session, port: u16) {
    let now = headshot_ort::now_ns();
    let mut p = lock(polled);
    let fresh = p.wanted && p.follow.fresh(now);
    if fresh && !p.following {
        p.following = true;
        // (The webcam's last pose is not the head's once the sender is followed, nor when it stops.)
        p.camera_gone();
        host.send(Command::PauseCamera);
        let from = if p.follow.remote() == Some(true) { "another machine" } else { "this machine" };
        p.push_source(format!("following OpenTrack on UDP port {port}, from {from}, instead of the webcam"));
    } else if !fresh && p.following {
        p.following = false;
        p.follow.reset();
        p.camera_gone();
        host.send(Command::ResumeCamera);
        p.push_source(String::from("nothing came from the OpenTrack sender for a second: back to the webcam"));
    }
}

#[no_mangle]
pub extern "C" fn headshot_engine_abi_version() -> u32 {
    ABI_VERSION
}

/// # Safety
/// `buf` is NULL or good for `cap` bytes.
#[no_mangle]
pub unsafe extern "C" fn headshot_engine_version(buf: *mut c_char, cap: usize) -> usize {
    copy_out(env!("CARGO_PKG_VERSION"), buf, cap)
}

#[no_mangle]
pub extern "C" fn headshot_engine_now_ns() -> i64 {
    headshot_ort::now_ns()
}

/// # Safety
/// `buf` is NULL or good for `cap` bytes.
#[no_mangle]
pub unsafe extern "C" fn headshot_engine_last_error(buf: *mut c_char, cap: usize) -> usize {
    LAST_ERROR.with_borrow(|last| copy_out(last, buf, cap))
}

/// # Safety
/// `config` is NULL or a headshot_config good for the size it says; `out` is NULL or a place for a pointer.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_new(config: *const HeadshotConfig, out: *mut *mut Session) -> i32 {
    call(|| new_session(config, out))
}

/// # Safety
/// `session` is NULL or a session from headshot_session_new, not used again after.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_free(session: *mut Session) {
    if session.is_null() {
        return;
    }
    call(|| {
        let session = Box::from_raw(session);
        session.quit.store(true, Ordering::SeqCst);
        session.host.stop();
        drop(session);
        OPEN.store(false, Ordering::SeqCst);
        Ok(OK)
    });
}

/// # Safety
/// `session` as headshot_session_free's; `out` is NULL or a headshot_poll good for the size it says.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_poll(session: *mut Session, out: *mut HeadshotPoll) -> i32 {
    call(|| {
        let session = self::session(session)?;
        let value = {
            let p = lock(&session.polled);
            // (While an OpenTrack sender is followed its poses are the session's, whatever the camera does.)
            let following = p.following && p.wanted && p.state != STATE_FAILED;
            let pose = if following { p.follow.latest().map(|pose| (pose, false)) } else { p.pose };
            HeadshotPoll {
                size: 0,
                state: if following { STATE_STARTED } else { p.state },
                // (Followed means fresh: the listener lets a sender go once it is silent.)
                tracking: i32::from(following || p.tracking),
                has_pose: i32::from(pose.is_some()),
                pose: pose.map_or_else(HeadshotPose::default, |(pose, recentered)| pose_out(&p.shaped(pose, following), recentered)),
                frames_read: p.frames_read,
                poses: p.poses,
                rate_hz: p.rate_hz,
                latency_p50_ms: p.latency_p50_ms,
                latency_p95_ms: p.latency_p95_ms,
                camera_hz: p.camera_hz,
                late_frames: p.late_frames,
                late_poses: p.late_poses,
                lock_on: if following { 1.0 } else { p.lock_on },
                reserved: 0,
            }
        };
        write_out(out, value, "the poll")?;
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's; `out` is NULL or a headshot_pose good for the size it says.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_pose_at(session: *mut Session, now_ns: i64, out: *mut HeadshotPose) -> i32 {
    call(|| {
        let session = self::session(session)?;
        caller_size(out, "the pose")?;
        let drawn = {
            let mut p = lock(&session.polled);
            let following = p.following && p.wanted && p.state != STATE_FAILED;
            let drawn = if following { p.follow.at(now_ns).map(|pose| (pose, false)) } else { p.fill.at(now_ns).map(|drawn| (drawn.pose, drawn.recentered)) };
            drawn.map(|(pose, recentered)| (p.shaped(pose, following), recentered))
        };
        let Some((pose, recentered)) = drawn else { return Ok(0) };
        write_out(out, pose_out(&pose, recentered), "the pose")?;
        Ok(1)
    })
}

/// # Safety
/// `session` as headshot_session_free's; `out` is NULL or a headshot_event good for the size it says; `message` is
/// NULL or good for `cap` bytes.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_next_event(session: *mut Session, out: *mut HeadshotEvent, message: *mut c_char, cap: usize) -> i32 {
    call(|| {
        let session = self::session(session)?;
        caller_size(out, "the event")?;
        let mut p = lock(&session.polled);
        // (The events dropped were the oldest: they are told of before those kept.)
        let (event, count) = if p.dropped > 0 {
            (Event::new(EVENT_EVENTS_DROPPED, String::new()), std::mem::take(&mut p.dropped))
        } else {
            match p.events.pop_front() {
                Some(event) => {
                    let count = event.count;
                    (event, count)
                }
                None => return Ok(0),
            }
        };
        let message_len = copy_out(&event.message, message, cap) as u32;
        write_out(out, HeadshotEvent { size: 0, kind: event.kind, message_len, width: event.width, height: event.height, reserved: 0, fps: event.fps, count }, "the event")?;
        Ok(1)
    })
}

/// # Safety
/// `session` as headshot_session_free's.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_list_cameras(session: *mut Session) -> i32 {
    call(|| {
        live(session)?.host.send(Command::Cameras);
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_camera_count(session: *mut Session) -> i32 {
    call(|| Ok(lock(&self::session(session)?.polled).cameras.len() as i32))
}

/// # Safety
/// `session` as headshot_session_free's; `id` and `label` NULL or good for their caps.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_camera_at(session: *mut Session, index: u32, id: *mut c_char, id_cap: usize, label: *mut c_char, label_cap: usize) -> i32 {
    call(|| {
        let p = lock(&self::session(session)?.polled);
        let camera = p.cameras.get(index as usize).ok_or_else(|| Fail(ERR_ARGUMENT, format!("there is no camera at index {index}: the list has {}", p.cameras.len())))?;
        camera_out(camera, id, id_cap, label, label_cap)
    })
}

/// # Safety
/// As headshot_session_camera_at.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_camera(session: *mut Session, id: *mut c_char, id_cap: usize, label: *mut c_char, label_cap: usize) -> i32 {
    call(|| {
        let p = lock(&self::session(session)?.polled);
        let camera = p.camera.as_ref().ok_or_else(|| Fail(ERR_STATE, String::from("no camera is open")))?;
        camera_out(camera, id, id_cap, label, label_cap)
    })
}

/// # Safety
/// `session` as headshot_session_free's; `camera_id` NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_start(session: *mut Session, camera_id: *const c_char) -> i32 {
    call(|| {
        let session = self::session(session)?;
        let camera_id = if camera_id.is_null() { None } else { Some(text(camera_id, "the camera id")?.to_string()) };
        let mut p = lock(&session.polled);
        if p.state == STATE_FAILED {
            return Err(Fail(ERR_STATE, String::from("the session failed: free it and make another")));
        }
        if p.want_camera {
            return Err(Fail(ERR_STATE, String::from("the camera is open or opening already")));
        }
        // (macOS and iOS end a process that asks for the camera without saying why it wants it.)
        if !camera::usage_described() {
            return Err(Fail(ERR_CAMERA_TEXT, format!("the app's Info.plist has no NSCameraUsageDescription, and {} ends an app that asks for the camera without one: add one saying why the game uses the camera", if cfg!(target_os = "ios") { "iOS" } else { "macOS" })));
        }
        p.want_camera = true;
        p.wanted = true;
        p.asked += 1;
        if p.state != STATE_LOADING {
            p.state = STATE_STARTING;
        }
        session.host.send(Command::Start { camera_id });
        // (A start while a sender is followed, its camera lost before: the camera is let go again once open.)
        if p.following {
            session.host.send(Command::PauseCamera);
        }
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_stop(session: *mut Session) -> i32 {
    call(|| {
        let session = self::session(session)?;
        let mut p = lock(&session.polled);
        if p.state == STATE_FAILED || !(p.want_camera || p.wanted) {
            return Err(Fail(ERR_STATE, String::from("no camera is open or opening")));
        }
        p.wanted = false;
        p.following = false;
        p.follow.reset();
        // (Tracking on with its camera lost: nothing to close.)
        if !p.want_camera {
            return Ok(OK);
        }
        p.want_camera = false;
        p.asked += 1;
        if p.state != STATE_LOADING {
            p.state = STATE_READY;
        }
        session.host.close_camera();
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's; `camera_id` a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_set_pushed_camera(session: *mut Session, camera_id: *const c_char) -> i32 {
    call(|| {
        let session = live(session)?;
        let id = text(camera_id, "the camera id")?.to_string();
        let mut p = lock(&session.polled);
        if p.want_camera {
            return Err(Fail(ERR_STATE, String::from("the camera of frames pushed in can only be named while the session has no camera open or starting")));
        }
        // (At once, and not when the session comes to it: the last camera's pose and measured field of view are not this
        // one's. What it tells of them until then is let go: see Polled::heard_camera.)
        if p.last_camera.as_ref() != Some(&id) {
            p.camera_gone();
            let another = p.last_camera.replace(id.clone()).is_some();
            if let Some(fov) = p.fov.as_mut().filter(|_| another) {
                fov.measured_fov_deg = None;
            }
        }
        p.names_sent += 1;
        session.host.send(Command::PushedCamera { id });
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's; `luma` NULL or good for `stride * (height - 1) + width` bytes.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_push_frame(session: *mut Session, luma: *const u8, stride: usize, width: u32, height: u32, capture_ns: i64) -> i32 {
    call(|| {
        let session = self::session(session)?;
        if luma.is_null() {
            return Err(Fail(ERR_NULL, String::from("the frame is NULL")));
        }
        let (width, height) = (width as usize, height as usize);
        if width == 0 || height == 0 || stride < width {
            return Err(Fail(ERR_ARGUMENT, format!("a frame of {width} by {height} with rows {stride} bytes apart is not valid: width and height must be over 0, and the rows at least width bytes apart")));
        }
        let needed = stride.checked_mul(height - 1).and_then(|n| n.checked_add(width)).filter(|n| *n <= isize::MAX as usize);
        let needed = needed.ok_or_else(|| Fail(ERR_ARGUMENT, format!("a frame of {width} by {height} with rows {stride} bytes apart is too big")))?;
        {
            let p = lock(&session.polled);
            if p.state == STATE_FAILED || p.want_camera {
                return Err(Fail(ERR_STATE, String::from("frames can only be pushed while the session has no camera open or starting, and has not failed")));
            }
        }
        let luma = std::slice::from_raw_parts(luma, needed);
        session.host.push_frame(luma, stride, width, height, capture_ns).map_err(|why| Fail(ERR_STATE, why))?;
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_recenter(session: *mut Session) -> i32 {
    call(|| {
        let session = live(session)?;
        let mut p = lock(&session.polled);
        if p.following {
            p.push(Event::new(EVENT_RECENTER_EXTERNAL, String::from("Head tracking is coming from an external tracker, so recenter it there.")));
        } else {
            session.host.send(Command::Recenter);
        }
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_set_opentrack_port(session: *mut Session, port: i32) -> i32 {
    call(|| {
        let session = live(session)?;
        let port = u16::try_from(port).map_err(|_| Fail(ERR_ARGUMENT, format!("the UDP port is {port}: it must be from 1 to 65535, or 0 for none")))?;
        lock(&session.polled).port = port;
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_set_opentrack_local_only(session: *mut Session, local_only: i32) -> i32 {
    call(|| {
        let session = live(session)?;
        let local_only = match local_only {
            0 => false,
            1 => true,
            _ => return Err(Fail(ERR_ARGUMENT, format!("local_only is {local_only}: it must be 1 for this machine only, or 0 for every network"))),
        };
        lock(&session.polled).local_only = local_only;
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_source(session: *mut Session) -> i32 {
    call(|| Ok(lock(&self::session(session)?.polled).source()))
}

/// # Safety
/// `session` as headshot_session_free's.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_set_fov(session: *mut Session, fov_deg: f64) -> i32 {
    call(|| {
        let session = live(session)?;
        let command = if fov_deg == 0.0 {
            Command::FindFov
        } else {
            check_fov(fov_deg).map_err(|why| Fail(ERR_ARGUMENT, why))?;
            Command::Fov(fov_deg)
        };
        let mut p = lock(&session.polled);
        session.host.send(command);
        let same = p.fov.is_some_and(|fov| if fov_deg == 0.0 { fov.source != FovSource::Asked } else { fov.fov_deg == fov_deg });
        if same && !p.centre_going {
            return Ok(OK);
        }
        // (Poses on the new scale come from the next frame on: the poses drawn between frames start over with them.)
        p.fill.restart();
        p.lock_on = 0.0;
        p.centre_going = true;
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_set_measured_fov(session: *mut Session, fov_deg: f64) -> i32 {
    call(|| {
        let session = live(session)?;
        check_fov(fov_deg).map_err(|why| Fail(ERR_ARGUMENT, why))?;
        session.host.send(Command::MeasuredFov(fov_deg));
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's; `fov_deg` and `measured_fov_deg` each NULL or a place for a double.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_fov(session: *mut Session, fov_deg: *mut f64, measured_fov_deg: *mut f64) -> i32 {
    call(|| {
        let fov = lock(&self::session(session)?.polled).fov;
        if !fov_deg.is_null() {
            *fov_deg = fov.map_or(0.0, |fov| fov.fov_deg);
        }
        if !measured_fov_deg.is_null() {
            *measured_fov_deg = fov.and_then(|fov| fov.measured_fov_deg).unwrap_or(0.0);
        }
        Ok(match fov.map(|fov| fov.source) {
            None => FOV_UNKNOWN,
            Some(FovSource::Asked) => FOV_ASKED,
            Some(FovSource::Listed) => FOV_LISTED,
            Some(FovSource::Measured) => FOV_MEASURED,
            Some(FovSource::Default) => FOV_DEFAULT,
        })
    })
}

/// # Safety
/// `session` as headshot_session_free's.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_measure_tilt(session: *mut Session) -> i32 {
    call(|| {
        live(session)?.host.send(Command::MeasureTilt);
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's; `filter` a NUL-terminated string, `after_headlock_filter` NULL or one.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_set_smoothing(session: *mut Session, filter: *const c_char, amount: f64, headlock_moves: f64, after_headlock: f64, after_headlock_filter: *const c_char) -> i32 {
    call(|| {
        let session = live(session)?;
        let filter = text(filter, "the filter")?.to_string();
        let after_headlock_filter = if after_headlock_filter.is_null() { None } else { Some(text(after_headlock_filter, "the filter after Headlock")?.to_string()) };
        let arg = |why: String| Fail(ERR_ARGUMENT, why);
        Engine::from_name(&filter).map_err(arg)?;
        Engine::after_headlock_from_name(after_headlock_filter.as_deref()).map_err(arg)?;
        check_smoothing(amount, headlock_moves, after_headlock).map_err(arg)?;
        session.host.send(Command::Smoothing { filter, amount, headlock_moves, after_headlock, after_headlock_filter });
        Ok(OK)
    })
}

/// `count` points from `points`, two doubles each.
unsafe fn curve_side(points: *const f64, count: u32, what: &str) -> Result<Vec<Point>, Fail> {
    let count = count as usize;
    if count > MAX_POINTS {
        return Err(Fail(ERR_ARGUMENT, format!("the {what} side has {count} points, and a side holds at most {MAX_POINTS}")));
    }
    if count == 0 {
        return Ok(Vec::new());
    }
    if points.is_null() {
        return Err(Fail(ERR_NULL, format!("the {what} side's points are NULL, with a count of {count}")));
    }
    Ok(std::slice::from_raw_parts(points, count * 2).chunks_exact(2).map(|p| Point { x: p[0], y: p[1] }).collect())
}

/// # Safety
/// `session` as headshot_session_free's; `pos` and `neg` each NULL with a count of 0, or good for two doubles a point.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_set_response(session: *mut Session, axis: i32, sensitivity: f64, linked: i32, pos: *const f64, pos_count: u32, neg: *const f64, neg_count: u32) -> i32 {
    call(|| {
        let session = live(session)?;
        let arg = |why: String| Fail(ERR_ARGUMENT, why);
        let axis = usize::try_from(axis).ok().and_then(|i| Axis::ALL.get(i)).ok_or_else(|| arg(format!("the axis is {axis}: it must be a HEADSHOT_AXIS_")))?;
        if !SENSITIVITY_RANGE.contains(&sensitivity) {
            return Err(arg(format!("the sensitivity is {sensitivity}: it must be from {} to {}", SENSITIVITY_RANGE.start(), SENSITIVITY_RANGE.end())));
        }
        let linked = match linked {
            0 => false,
            1 => true,
            _ => return Err(arg(format!("linked is {linked}: it must be 1 for the same both ways, or 0"))),
        };
        let (pos, neg) = (curve_side(pos, pos_count, "positive")?, curve_side(neg, neg_count, "negative")?);
        let curve = Curve::from_stored(linked, &pos, &neg).map_err(|e| arg(e.to_string()))?;
        *lock(&session.polled).response.axis_mut(*axis) = AxisResponse { sensitivity, curve };
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's; `preset` a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_set_response_preset(session: *mut Session, preset: *const c_char) -> i32 {
    call(|| {
        let session = live(session)?;
        let id = text(preset, "the response preset")?;
        let preset = Preset::from_id(id).ok_or_else(|| {
            let known: Vec<&str> = Preset::ALL.iter().map(|p| p.id()).collect();
            Fail(ERR_ARGUMENT, format!("no response preset is called {id:?}: there are {}", known.join(", ")))
        })?;
        let mut p = lock(&session.polled);
        for axis in Axis::ALL {
            p.response.axis_mut(axis).curve = preset.curve(axis);
        }
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_set_opentrack_response(session: *mut Session, on: i32) -> i32 {
    call(|| {
        let session = live(session)?;
        let on = match on {
            0 => false,
            1 => true,
            _ => return Err(Fail(ERR_ARGUMENT, format!("on is {on}: it must be 1 to shape an OpenTrack sender's poses too, or 0"))),
        };
        lock(&session.polled).shape_opentrack = on;
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's; `kept` a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_set_centre(session: *mut Session, kept: *const c_char) -> i32 {
    call(|| {
        let session = live(session)?;
        session.host.send(Command::Centre(text(kept, "the kept centre")?.to_string()));
        Ok(OK)
    })
}

/// # Safety
/// `session` as headshot_session_free's; `buf` NULL or good for `cap` bytes.
#[no_mangle]
pub unsafe extern "C" fn headshot_session_kept(session: *mut Session, buf: *mut c_char, cap: usize) -> i32 {
    call(|| {
        let len = lock(&self::session(session)?.polled).kept.as_deref().map_or(0, |kept| copy_out(kept, buf, cap));
        i32::try_from(len).map_err(|_| Fail(ERR_INTERNAL, format!("the kept centre is too long: {len} bytes")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_from_before_camera_tilt_measures_the_tilt() {
        let models = std::ffi::CString::new("m").unwrap();
        let full = HeadshotConfig { size: std::mem::size_of::<HeadshotConfig>() as u32, backend: 0, models_dir: models.as_ptr(), coreml_dir: std::ptr::null(), onnxruntime_path: models.as_ptr(), fov_deg: 0.0, normal_priority: 0, pose_reads: 2, camera_tilt: CAMERA_TILT_OFF };
        let read = unsafe { read_config(&full) }.ok().unwrap();
        assert_eq!(read.camera_tilt, CAMERA_TILT_OFF);
        assert!(!config(&read).ok().unwrap().camera_tilt);
        let before = HeadshotConfig { size: std::mem::offset_of!(HeadshotConfig, camera_tilt) as u32, ..full };
        let read = unsafe { read_config(&before) }.ok().unwrap();
        assert_eq!((read.camera_tilt, read.pose_reads), (CAMERA_TILT_DEFAULT, 2));
        assert!(config(&read).ok().unwrap().camera_tilt);
        assert!(config(&HeadshotConfig { camera_tilt: CAMERA_TILT_ON, ..read }).ok().unwrap().camera_tilt);
    }

    #[test]
    fn nothing_of_the_last_camera_pushed_in_comes_back_before_the_session_comes_to_the_next() {
        let (host, _inbox) = headshot_host::session();
        let mut session = Session { host, polled: Arc::new(Mutex::new(Polled::new())), quit: Arc::default() };
        let mut out = Polling(session.polled.clone());
        let tell = |out: &mut Polling, tick| {
            let pose = headshot::pose::Pose { z: 60.0, ..headshot::pose::Pose::ZERO };
            let published = headshot::publisher::Published { tick, pose: Some(pose), kept: None, kept_for_fov: false, recentered: false, lock_on: 1.0 };
            let status = headshot::tracker::Status::default();
            out.frame(&FrameReport { published: &published, read: true, tracking: true, status: &status, camera_hz: None, behind: false, late_frames: 0, late_poses: 0, camera_age_ms: 0.0, now_ns: 0 });
        };
        let followed = |session: &Session| {
            let p = lock(&session.polled);
            (p.tracking, p.pose.is_some(), p.fov.and_then(|fov| fov.measured_fov_deg))
        };
        let fov = |measured| FovState { fov_deg: 80.0, source: FovSource::Measured, measured_fov_deg: measured };
        let name = |session: &mut Session, id: &CStr| assert_eq!(unsafe { headshot_session_set_pushed_camera(session, id.as_ptr()) }, OK);
        name(&mut session, c"one");
        out.camera_named(Some("one"));
        out.fov(&fov(Some(80.0)));
        tell(&mut out, headshot::calibration::Tick::Nothing);
        assert_eq!(followed(&session), (true, true, Some(80.0)));

        name(&mut session, c"two");
        out.fov(&fov(Some(81.0)));
        tell(&mut out, headshot::calibration::Tick::Recentered);
        assert_eq!(followed(&session), (false, false, None));
        let told: Vec<i32> = lock(&session.polled).events.iter().map(|e| e.kind).collect();
        assert_eq!(told, [EVENT_CENTRE_MISSED], "a recenter is answered, and no centre of the last camera's is told of");
        out.camera_named(Some("two"));
        tell(&mut out, headshot::calibration::Tick::Nothing);
        assert_eq!(followed(&session), (true, true, None));

        // A camera of the session's own, stopped as it opened.
        name(&mut session, c"three");
        let opened = Opened { info: CameraInfo { id: String::from("its own"), label: String::new() }, format: headshot::camera::Format { width: 640, height: 480, fps: 30.0 } };
        out.started(&opened);
        tell(&mut out, headshot::calibration::Tick::Nothing);
        assert_eq!(followed(&session), (false, false, None));
        out.camera_named(Some("three"));
        out.fov(&fov(Some(82.0)));
        tell(&mut out, headshot::calibration::Tick::Nothing);
        assert_eq!(followed(&session), (true, true, Some(82.0)), "the camera named since is followed");

        name(&mut session, c"refused");
        out.camera_named(None);
        tell(&mut out, headshot::calibration::Tick::Nothing);
        assert!(followed(&session).0, "a name refused leaves the camera there was");
        out.started(&opened);
        tell(&mut out, headshot::calibration::Tick::Nothing);
        assert!(followed(&session).0, "and the next start is heard");
    }

    #[test]
    fn the_response_shapes_the_webcam_and_an_opentrack_sender_only_once_asked() {
        let (host, _inbox) = headshot_host::session();
        let mut session = Session { host, polled: Arc::new(Mutex::new(Polled::new())), quit: Arc::default() };
        let yaws = |session: &mut Session, now_ns: i64| {
            let mut polled = HeadshotPoll { size: std::mem::size_of::<HeadshotPoll>() as u32, ..HeadshotPoll::default() };
            assert_eq!(unsafe { headshot_session_poll(session, &mut polled) }, OK);
            let mut drawn = HeadshotPose { size: std::mem::size_of::<HeadshotPose>() as u32, ..HeadshotPose::default() };
            assert_eq!(unsafe { headshot_session_pose_at(session, now_ns, &mut drawn) }, 1);
            assert_eq!((drawn.qw, drawn.qy), (polled.pose.qw, polled.pose.qy), "drawn and polled are turned alike");
            (polled.pose.yaw.round(), drawn.yaw.round())
        };
        let webcam = Pose { yaw: 10.0, quat: headshot::quat::from_euler_yxz(10.0, 0.0, 0.0), ..Pose::ZERO };
        {
            let mut p = lock(&session.polled);
            p.pose = Some((webcam, false));
            p.fill.take(Some(&webcam), false);
        }
        assert_eq!(yaws(&mut session, 0), (10.0, 10.0), "one to one until a response is set");
        let point = [10.0, 40.0];
        assert_eq!(unsafe { headshot_session_set_response(&mut session, AXIS_YAW, 2.0, 1, point.as_ptr(), 1, std::ptr::null(), 0) }, OK);
        assert_eq!(yaws(&mut session, 0), (80.0, 80.0));

        {
            let mut p = lock(&session.polled);
            (p.wanted, p.following) = (true, true);
            p.follow.take(&[0.0, 0.0, 0.0, -10.0, 0.0, 0.0], true, 0);
        }
        assert_eq!(yaws(&mut session, 0), (-10.0, -10.0), "a sender's poses are as it sends them");
        assert_eq!(unsafe { headshot_session_set_opentrack_response(&mut session, 1) }, OK);
        assert_eq!(yaws(&mut session, 0), (-80.0, -80.0));
        assert_eq!(unsafe { headshot_session_set_opentrack_response(&mut session, 0) }, OK);
        assert_eq!(yaws(&mut session, 0), (-10.0, -10.0));
    }

    #[test]
    fn a_response_that_is_not_one_is_refused_and_changes_nothing() {
        let (host, _inbox) = headshot_host::session();
        let mut session = Session { host, polled: Arc::new(Mutex::new(Polled::new())), quit: Arc::default() };
        let falling = [10.0, 40.0, 20.0, 30.0];
        let set = |session: &mut Session, axis, sensitivity, linked, points: *const f64, count| unsafe { headshot_session_set_response(session, axis, sensitivity, linked, points, count, std::ptr::null(), 0) };
        assert_eq!(set(&mut session, 6, 1.0, 1, std::ptr::null(), 0), ERR_ARGUMENT);
        assert_eq!(set(&mut session, -1, 1.0, 1, std::ptr::null(), 0), ERR_ARGUMENT);
        assert_eq!(set(&mut session, AXIS_Z, 0.0, 1, std::ptr::null(), 0), ERR_ARGUMENT);
        assert_eq!(set(&mut session, AXIS_Z, f64::NAN, 1, std::ptr::null(), 0), ERR_ARGUMENT);
        assert_eq!(set(&mut session, AXIS_Z, 1.0, 2, std::ptr::null(), 0), ERR_ARGUMENT);
        assert_eq!(set(&mut session, AXIS_Z, 1.0, 1, falling.as_ptr(), 2), ERR_ARGUMENT);
        assert_eq!(set(&mut session, AXIS_Z, 1.0, 1, falling.as_ptr(), 6), ERR_ARGUMENT, "too many are not read");
        assert_eq!(set(&mut session, AXIS_Z, 1.0, 1, std::ptr::null(), 1), ERR_NULL);
        assert_eq!(unsafe { headshot_session_set_response_preset(&mut session, c"nope".as_ptr()) }, ERR_ARGUMENT);
        assert_eq!(unsafe { headshot_session_set_opentrack_response(&mut session, 2) }, ERR_ARGUMENT);
        assert!(lock(&session.polled).response.is_even() && !lock(&session.polled).shape_opentrack);
    }

    #[test]
    fn a_response_preset_sets_every_curve_and_leaves_the_sensitivities() {
        let (host, _inbox) = headshot_host::session();
        let mut session = Session { host, polled: Arc::new(Mutex::new(Polled::new())), quit: Arc::default() };
        assert_eq!(unsafe { headshot_session_set_response(&mut session, AXIS_X, 3.0, 1, std::ptr::null(), 0, std::ptr::null(), 0) }, OK);
        assert_eq!(unsafe { headshot_session_set_response_preset(&mut session, c"cockpit".as_ptr()) }, OK);
        let response = lock(&session.polled).response;
        assert_eq!(response.0.map(|axis| axis.curve), Preset::Cockpit.curves());
        assert_eq!(response.0.map(|axis| axis.sensitivity), [1.0, 1.0, 1.0, 3.0, 1.0, 1.0]);
    }

    #[test]
    fn a_string_out_is_cut_at_a_characters_end_and_its_length_given() {
        let mut buf = [0x7f as c_char; 6];
        // "héllo": h, two bytes of é, l, l, o.
        let len = unsafe { copy_out("héllo", buf.as_mut_ptr(), 3) };
        assert_eq!(len, 6);
        assert_eq!(unsafe { CStr::from_ptr(buf.as_ptr()) }.to_str().unwrap(), "h", "é does not fit beside the NUL");
        assert_eq!(unsafe { copy_out("héllo", buf.as_mut_ptr(), 6) }, 6);
        assert_eq!(unsafe { CStr::from_ptr(buf.as_ptr()) }.to_str().unwrap(), "héll");
        assert_eq!(unsafe { copy_out("x", std::ptr::null_mut(), 0) }, 1, "the length alone, for a NULL buffer");
    }

    #[test]
    fn a_struct_out_is_written_no_further_than_its_size() {
        // A newer caller's poll, with fields after this library's: what lies after them is not touched.
        const OURS: usize = std::mem::size_of::<HeadshotPoll>();
        #[repr(C, align(8))]
        struct Newer([u8; OURS + 16]);
        let mut newer = Newer([0xa5; OURS + 16]);
        let space = &mut newer.0;
        let theirs = (OURS + 16) as u32;
        space[..4].copy_from_slice(&theirs.to_ne_bytes());
        let value = HeadshotPoll { state: STATE_STARTED, frames_read: 7, ..HeadshotPoll::default() };
        unsafe { write_out(space.as_mut_ptr().cast::<HeadshotPoll>(), value, "the poll") }.ok().unwrap();
        assert_eq!(u32::from_ne_bytes(space[..4].try_into().unwrap()), theirs, "the size is the caller's");
        assert_eq!(i32::from_ne_bytes(space[4..8].try_into().unwrap()), STATE_STARTED);
        assert!(space[OURS..].iter().all(|b| *b == 0xa5));
        let least = HeadshotPoll::LEAST as u32;
        space[..4].copy_from_slice(&(least - 1).to_ne_bytes());
        assert!(matches!(unsafe { write_out(space.as_mut_ptr().cast::<HeadshotPoll>(), value, "the poll") }, Err(Fail(ERR_SIZE, _))));
    }

    #[test]
    #[cfg(feature = "abi-check")]
    fn the_structs_are_laid_out_as_the_c_compiler_lays_out_the_header() {
        use std::mem::{offset_of as at, size_of};
        extern "C" {
            static headshot_engine_c_layout: [usize; 45];
            static headshot_engine_c_layout_len: usize;
            static headshot_engine_c_function_count: usize;
        }
        let rust = [
            size_of::<HeadshotConfig>(), at!(HeadshotConfig, backend), at!(HeadshotConfig, models_dir), at!(HeadshotConfig, coreml_dir),
            at!(HeadshotConfig, onnxruntime_path), at!(HeadshotConfig, fov_deg), at!(HeadshotConfig, normal_priority), at!(HeadshotConfig, pose_reads),
            at!(HeadshotConfig, camera_tilt),
            size_of::<HeadshotPose>(), at!(HeadshotPose, recentered), at!(HeadshotPose, x), at!(HeadshotPose, y), at!(HeadshotPose, z), at!(HeadshotPose, yaw),
            at!(HeadshotPose, pitch), at!(HeadshotPose, roll), at!(HeadshotPose, qw), at!(HeadshotPose, qx), at!(HeadshotPose, qy), at!(HeadshotPose, qz),
            at!(HeadshotPose, capture_ns),
            size_of::<HeadshotPoll>(), at!(HeadshotPoll, state), at!(HeadshotPoll, tracking), at!(HeadshotPoll, has_pose), at!(HeadshotPoll, pose),
            at!(HeadshotPoll, frames_read), at!(HeadshotPoll, poses), at!(HeadshotPoll, rate_hz), at!(HeadshotPoll, latency_p50_ms),
            at!(HeadshotPoll, latency_p95_ms), at!(HeadshotPoll, camera_hz), at!(HeadshotPoll, late_frames), at!(HeadshotPoll, late_poses),
            at!(HeadshotPoll, lock_on), at!(HeadshotPoll, reserved),
            size_of::<HeadshotEvent>(), at!(HeadshotEvent, kind), at!(HeadshotEvent, message_len), at!(HeadshotEvent, width), at!(HeadshotEvent, height),
            at!(HeadshotEvent, reserved), at!(HeadshotEvent, fps), at!(HeadshotEvent, count),
        ];
        // SAFETY: tests/abi.c defines them, constant.
        let (c, len, functions) = unsafe { (headshot_engine_c_layout, headshot_engine_c_layout_len, headshot_engine_c_function_count) };
        assert_eq!(len, rust.len());
        assert_eq!(c, rust);
        assert_eq!(functions, 31, "every function in the header");
    }

    #[test]
    fn a_poll_from_before_lock_on_is_filled_as_far_as_it_goes() {
        let mut space = [0xa5u8; std::mem::size_of::<HeadshotPoll>()];
        let old = std::mem::offset_of!(HeadshotPoll, lock_on);
        space[..4].copy_from_slice(&(old as u32).to_ne_bytes());
        let value = HeadshotPoll { late_poses: 9, lock_on: 1.0, ..HeadshotPoll::default() };
        // SAFETY: the struct says the size of the fields before lock_on, and the space holds them.
        unsafe { write_out(space.as_mut_ptr().cast::<HeadshotPoll>(), value, "the poll") }.ok().unwrap();
        assert_eq!(u64::from_ne_bytes(space[old - 8..old].try_into().unwrap()), 9);
        assert!(space[old..].iter().all(|b| *b == 0xa5));
    }

    #[test]
    fn the_camera_gone_empties_a_lock_under_way_and_leaves_one_made() {
        let mut p = Polled::new();
        p.lock_on = 0.6;
        p.camera_gone();
        assert_eq!(p.lock_on, 0.0);
        p.lock_on = 1.0;
        p.camera_gone();
        assert_eq!(p.lock_on, 1.0);
    }

    #[test]
    fn a_full_queue_drops_its_oldest_and_counts_them() {
        let mut p = Polled::new();
        for i in 0..EVENT_QUEUE + 3 {
            p.push(Event::new(EVENT_ERROR, i.to_string()));
        }
        assert_eq!(p.dropped, 3);
        assert_eq!(p.events.front().unwrap().message, "3");
    }
}

