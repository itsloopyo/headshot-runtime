// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! A session: the frame loop, fed by the camera or by frames pushed in, told what to do through
//! its [`Session`], and saying what happens to an [`Out`].

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

#[cfg(not(target_os = "ios"))]
use headshot::camera_tilt::{self, Schedule};
use headshot::camera_tilt::CameraTilt;
use headshot::publisher::{check_fov, let_go, FovState, Published, Publisher, NEVER_FRESH, STALE_NS};
use headshot::smoothing::Engine;
use headshot::tracker::{DEFAULT_FOV_DEG, Frame, Lane, LaneAnswer, LaneJob, PoseReads, Status, Tracker, INFERENCE_TARGET_HZ};
use headshot_ort::{block_on, now_ns, Files};

use crate::camera::{self, CameraInfo, Opened};
#[cfg(not(target_os = "ios"))]
use crate::nets::tilt_net;
use crate::nets::{LaneNets, Nets};
use crate::{priority, Backend};

/// The tracker is behind under this share of the rate it can read the camera at, and has caught
/// up over the second, as the browser's worker has it.
const BEHIND_UNDER: f64 = 0.85;
const CAUGHT_UP_OVER: f64 = 0.95;
/// A camera that gives no frame for this long has stopped, whatever it says. A camera the
/// system has not let the app use, and one that is asleep, open and then give nothing.
pub const NO_FRAME_NS: i64 = 10_000_000_000;
/// With no camera named, a camera that gives no picture for this long after it opens is closed and
/// the next one tried.
const FALL_OVER_NS: i64 = 3_000_000_000;
const NS_PER_S: i64 = 1_000_000_000;
/// Frames have stopped once none has come for this long: until then a recenter past its time is left for the next
/// frame to say it was missed.
const FRAMES_STOPPED_NS: i64 = 500_000_000;

/// What a session is made with.
#[derive(Debug, Clone)]
pub struct Config {
    pub files: Files,
    /// Where the Core ML models are (macOS and iOS).
    pub coreml: PathBuf,
    pub backend: Backend,
    /// Whether the host's threads go before others, and the one that measures the camera's tilt after them (see
    /// [`priority`]). Only ever its own threads.
    pub priority: bool,
    /// The camera's diagonal field of view in degrees; None to find it from the camera
    /// ([`headshot::publisher::Publisher::finding_fov`]).
    pub fov_deg: Option<f64>,
    pub pose_reads: PoseReads,
    /// Whether the camera's tilt is measured from its first frames and again at each recenter, on a thread of its own, and
    /// the centre levelled by it ([`headshot::publisher::Publisher::set_camera_tilt`]). Needs
    /// [`headshot::camera_tilt::TILT_MODEL`] among the models. On iOS the tilt is the device's
    /// instead, from its gravity (crate::gravity), for the session's own camera and not for frames pushed in.
    pub camera_tilt: bool,
}

/// What a session is asked to do.
#[derive(Debug, Clone)]
pub enum Command {
    /// Answered with [`Out::cameras`].
    Cameras,
    /// Opens the camera named (with none: on Windows the first real camera that gives a picture, elsewhere the system default) and starts tracking. Answered with
    /// [`Out::started`] or [`Out::start_failed`], after which it may be asked again.
    Start { camera_id: Option<String> },
    /// The camera the frames pushed in come from ([`Session::push_frame`]), by its id, or by its label where that is what
    /// carries its USB ids; sent before its first frame. As at a start, a centre of another camera named is dropped
    /// ([`Out::centre_dropped`]), and the camera is taken as level ([`Out::camera_up`]) until its tilt is measured from
    /// its first frames. A centre given before the first camera is named is for that camera, and one given after is
    /// this camera's. A frame of the last camera's still waiting, or being read, is let go. Answered with [`Out::error`], and nothing
    /// changed, while the session has a camera of its own, open or paused.
    PushedCamera { id: String },
    /// Makes the next tracked frame the centre, if one comes within a quarter of a second. The
    /// camera may have been moved, so where its tilt is measured it is measured again, the
    /// centre levelled as it was until then.
    Recenter,
    /// Measures the camera's tilt again from the next frame, as a recenter does, with the centre levelled as it was until
    /// then. Nothing while the tilt is not measured ([`Config::camera_tilt`], [`Command::CameraTilt`]).
    MeasureTilt,
    /// A centre kept from an earlier session. Answered with [`Out::centre_set`] or [`Out::centre_refused`].
    Centre(String),
    /// The camera's diagonal field of view in degrees. The centre goes, unless it is the one already in use.
    Fov(f64),
    /// The camera's field of view is found again, after a [`Command::Fov`]. The centre goes, unless the one found is the
    /// one already in use.
    FindFov,
    /// The camera's field of view as measured in an earlier session of the same camera ([`FovState::measured_fov_deg`]),
    /// sent after the camera is started or named. Used where the field of view is to be found and the camera's maker lists
    /// none, with the centre moved to it, until this session's first measurement takes its place.
    MeasuredFov(f64),
    Smoothing { filter: String, amount: f64, headlock_moves: f64, after_headlock: f64, after_headlock_filter: Option<String> },
    /// Which of the pose net's reads a tracked frame takes, from the next frame read.
    PoseReads(PoseReads),
    /// Whether the camera's tilt is measured at each start, where [`Config::camera_tilt`] has it
    /// measured at all (it is, until this says otherwise). Off, a measuring under way ends and
    /// the centre is no longer levelled; on, the tilt is measured from the next start or recenter
    /// (on iOS, the next start).
    CameraTilt(bool),
    /// Lets the camera go, the session kept. Answered with [`Out::camera_closed`]. Sent by [`Session::close_camera`],
    /// which also turns down a start sent before it that has not opened the camera yet.
    CloseCamera,
    /// Lets the camera a start opened go, for another source of poses, keeping the start: not answered, and nothing
    /// is said to the app. Nothing without a start since the last close.
    PauseCamera,
    /// Opens the camera a PauseCamera let go again, answered with [`Out::resumed`] or [`Out::resume_failed`]. Nothing
    /// unless paused.
    ResumeCamera,
}

/// What the nets loaded on, for a person to read.
#[derive(Debug, Clone)]
pub struct Ready {
    pub pose_net: String,
    pub localizer: String,
    pub landmark_net: String,
    pub lane_landmark_net: String,
}

/// A frame read (or let go with a recenter answered at it), as the app is told of it.
pub struct FrameReport<'a> {
    pub published: &'a Published,
    /// Whether the frame was read and its pose sent.
    pub read: bool,
    pub tracking: bool,
    pub status: &'a Status,
    /// The camera's rate over the last second or more; None before a second has gone.
    pub camera_hz: Option<f64>,
    /// The tracker reads fewer frames than the camera gives, up to the most it reads.
    pub behind: bool,
    /// Frames let go as too old when they came, and poses as too old when read.
    pub late_frames: u64,
    pub late_poses: u64,
    /// How old the camera's last frame was when it came.
    pub camera_age_ms: f64,
    /// When the report was made, on [`now_ns`]'s clock.
    pub now_ns: i64,
}

/// Where a session says what happens, each call on the session's own thread, in order.
pub trait Out {
    /// The nets are loaded and have each read once.
    fn ready(&mut self, ready: &Ready);
    fn cameras(&mut self, cameras: Result<Vec<CameraInfo>, String>);
    fn started(&mut self, opened: &Opened);
    fn start_failed(&mut self, why: String);
    fn frame(&mut self, frame: &FrameReport);
    fn centre_set(&mut self);
    fn centre_refused(&mut self, why: String);
    /// The camera being started is not the one the centre was taken on, which is dropped.
    fn centre_dropped(&mut self) {}
    /// A [`Command::PushedCamera`] was come to, once for each: the frames told of from here on are of the camera it named,
    /// or, for None, of the session's own as before, as it was refused ([`Out::error`] says why).
    fn camera_named(&mut self, _id: Option<&str>) {}
    /// The camera stopped giving frames, and why.
    fn ended(&mut self, why: String);
    /// Something asked of the session that it could not do.
    fn error(&mut self, why: String);
    /// The camera was let go as [`Command::CloseCamera`] asked (or none was open). The tracker program never asks.
    fn camera_closed(&mut self) {}
    /// The camera opened again after [`Command::ResumeCamera`]. The tracker program never asks.
    fn resumed(&mut self, _opened: &Opened) {}
    /// The camera did not open again after [`Command::ResumeCamera`], and why.
    fn resume_failed(&mut self, _why: String) {}
    /// A recenter asked for at `_pressed_ns` ([`now_ns`]'s clock) found no head, as no frame came to take
    /// it by [`headshot::calibration::PRESS_GIVE_UP_NS`] after it and frames have stopped. Where a frame comes, its report says so instead
    /// ([`Published::centre`]), and never both.
    fn recenter_missed(&mut self, _pressed_ns: i64) {}
    /// The camera's field of view from the next frame on: told each time any of it changes, and once as the first frame
    /// is read.
    fn fov(&mut self, _fov: &FovState) {}
    /// The camera's tilt, measured with [`Config::camera_tilt`]: the centre is levelled by it
    /// from here on. Its field of view as measured is given here, and the one taken from it at [`Out::fov`].
    fn camera_tilt(&mut self, _tilt: &CameraTilt) {}
    /// The camera's tilt is being measured, from a camera just started or a recenter:
    /// [`Out::camera_tilt`] or [`Out::camera_tilt_failed`] follows, and this may come again
    /// before it does.
    fn camera_tilt_measuring(&mut self) {}
    /// The centre is levelled by this up of the camera's (x right, y down, z forward), on iOS from the device's gravity
    /// in place of [`Out::camera_tilt`]; or, for None, it is taken as level again: on iOS as the frames turned, until
    /// the next, and anywhere when the tilt is turned off ([`Command::CameraTilt`]) or is to be measured for a camera
    /// just named ([`Command::PushedCamera`]).
    fn camera_up(&mut self, _up: Option<[f64; 3]>) {}
    /// The camera's tilt was not measured, and why: tracking goes on with the centre as it was.
    fn camera_tilt_failed(&mut self, why: String) {
        self.error(format!("the camera's tilt was not measured, so the centre stays as it was: {why}"));
    }
}

enum Event {
    /// A command, when it was sent, and how many closes of the camera had been asked for then.
    Command(Command, i64, u64),
    /// Something the app sent that is no command, and why.
    Unread(String),
    Stop,
    /// A frame was put in the slot.
    Frame,
    /// A camera ended, and which (Shared::camera_generation).
    CameraEnded(String, u64),
}

/// A frame's luma, tightly packed.
#[derive(Default)]
struct Grey {
    luma: Vec<u8>,
    width: usize,
    height: usize,
    capture_ns: i64,
    /// Shared::names as it was given.
    names: u64,
}

/// The newest frame, until the tracker takes it, and buffers for the ones after.
#[derive(Default)]
struct Slot {
    newest: Option<Grey>,
    /// Every buffer not in use: with one filling, one newest and one the tracker reads, a buffer let go here would
    /// be made again for the next frame.
    spare: Vec<Grey>,
}

/// How late the frames come: how many were let go as too old, and how old the last one was (in microseconds).
struct Late {
    frames: AtomicU64,
    age_us: AtomicU64,
    /// When the last fresh frame came (now_ns), or NEVER_FRESH before any.
    fresh_ns: AtomicI64,
}

impl Default for Late {
    fn default() -> Late {
        Late { frames: AtomicU64::new(0), age_us: AtomicU64::new(0), fresh_ns: AtomicI64::new(NEVER_FRESH) }
    }
}

/// What a session's handles and its loop share.
#[derive(Default)]
struct Shared {
    /// The camera is being asked for and opened, which holds the loop: the player may be looking at the system's
    /// question of whether the app may use the camera.
    opening: AtomicBool,
    /// A stop has been asked for: a start still waiting does not open the camera. (Each side sets its own flag
    /// before it reads the other's, so a stop asked as a start begins opening is seen by one of them.)
    stopping: AtomicBool,
    /// A camera is open: frames are not pushed in beside its own.
    camera_on: AtomicBool,
    /// How many closes of the camera have been asked for (see [`Session::close_camera`]).
    closes: AtomicU64,
    /// How many times the camera of frames pushed in has been named: each frame has the count it was given at, so one of
    /// the last camera's is told from one of the camera named since.
    names: AtomicU64,
    slot: Mutex<Slot>,
    /// Every frame given, by the camera or pushed in.
    given: AtomicU64,
    late: Late,
    /// Each camera opened is numbered: an end told of by one let go since says nothing of the one open now.
    camera_generation: AtomicU64,
    /// The number of the last camera that said it ended.
    ended_generation: AtomicU64,
}

/// The way frames come into a session, from the camera's thread or from the app's.
#[derive(Clone)]
struct Intake {
    shared: Arc<Shared>,
    events: Sender<Event>,
}

impl Intake {
    fn frame(&self, luma: &[u8], stride: usize, width: usize, height: usize, age_ns: i64) {
        let capture_ns = now_ns() - age_ns;
        let names = self.shared.names.load(Ordering::SeqCst);
        let late = &self.shared.late;
        self.shared.given.fetch_add(1, Ordering::Relaxed);
        late.age_us.store(u64::try_from(age_ns / 1000).unwrap_or(0), Ordering::Relaxed);
        let now = now_ns();
        if age_ns <= STALE_NS {
            late.fresh_ns.store(now, Ordering::Relaxed);
        } else if let_go(age_ns, now, late.fresh_ns.load(Ordering::Relaxed)) {
            // (Not read: what it shows is gone, and fresher frames are coming. Counted, and said in the status.)
            late.frames.fetch_add(1, Ordering::Relaxed);
            return;
        }
        // Copied into the spare buffer with the slot let go, so that the tracker's loop, in real time, never waits on
        // this thread, which is not, while it copies; then put in as the newest. A frame the tracker has not taken is
        // written over (it reads the newest), and its buffer is the next spare.
        let mut grey = self.shared.slot.lock().expect("the frame slot").spare.pop().unwrap_or_default();
        grey.luma.clear();
        if stride == width {
            grey.luma.extend_from_slice(&luma[..width * height]);
        } else {
            grey.luma.reserve(width * height);
            for row in 0..height {
                grey.luma.extend_from_slice(&luma[row * stride..row * stride + width]);
            }
        }
        (grey.width, grey.height, grey.capture_ns, grey.names) = (width, height, capture_ns, names);
        let waiting = {
            let mut slot = self.shared.slot.lock().expect("the frame slot");
            let over = slot.newest.replace(grey);
            let waiting = over.is_some();
            if let Some(over) = over {
                slot.spare.push(over);
            }
            waiting
        };
        if !waiting {
            // (Gone when the session has ended.)
            let _ = self.events.send(Event::Frame);
        }
    }
}

/// Where an opened camera's frames go: the intake, with the camera's number.
struct CameraSink {
    intake: Intake,
    generation: u64,
}

impl camera::Sink for CameraSink {
    fn frame(&mut self, luma: &[u8], stride: usize, width: usize, height: usize, age_ns: i64) {
        self.intake.frame(luma, stride, width, height, age_ns);
    }

    fn ended(&mut self, why: String) {
        self.intake.shared.ended_generation.store(self.generation, Ordering::SeqCst);
        let _ = self.intake.events.send(Event::CameraEnded(why, self.generation));
    }
}

/// A session's handle: what the app tells it through. Clone it for each thread that does.
#[derive(Clone)]
pub struct Session {
    intake: Intake,
}

/// The session's side of its handle, for [`run`].
pub struct Inbox {
    events: Receiver<Event>,
    intake: Intake,
}

/// A new session's handle, and the inbox to [`run`] it with.
pub fn session() -> (Session, Inbox) {
    let (events, inbox) = mpsc::channel();
    let intake = Intake { shared: Arc::default(), events };
    (Session { intake: intake.clone() }, Inbox { events: inbox, intake })
}

impl Session {
    pub fn send(&self, command: Command) {
        // (Gone when the session has ended, and then there is no one to answer.)
        let closes = self.intake.shared.closes.load(Ordering::SeqCst);
        if matches!(command, Command::PushedCamera { .. }) {
            self.intake.shared.names.fetch_add(1, Ordering::SeqCst);
        }
        let _ = self.intake.events.send(Event::Command(command, now_ns(), closes));
    }

    /// Lets the camera go, and turns down a start sent before this that is still waiting: one opening already is let
    /// go once it opens. Answered with [`Out::camera_closed`].
    pub fn close_camera(&self) {
        self.intake.shared.closes.fetch_add(1, Ordering::SeqCst);
        self.send(Command::CloseCamera);
    }

    /// Says to the app, through its [`Out`], that something it sent was no command.
    pub fn unread(&self, why: String) {
        let _ = self.intake.events.send(Event::Unread(why));
    }

    /// Ends the session: [`run`] lets the camera go and returns. Returns whether the camera was being opened when it
    /// was asked, which holds the loop until the system answers (the player may be looking at its question of whether
    /// the app may use the camera); the camera is let go as soon as it opens.
    pub fn stop(&self) -> bool {
        let shared = &self.intake.shared;
        shared.stopping.store(true, Ordering::SeqCst);
        let opening = shared.opening.load(Ordering::SeqCst);
        let _ = self.intake.events.send(Event::Stop);
        opening
    }

    /// A frame from the app's own camera: `height` rows of `width` bytes of luma, each `stride` after the last,
    /// captured at `capture_ns` on [`now_ns`]'s clock. Taken as a camera's are (see [`camera::Sink`]). Commands sent
    /// before the first frame are in effect as it is read; [`Command::PushedCamera`] names the camera.
    pub fn push_frame(&self, luma: &[u8], stride: usize, width: usize, height: usize, capture_ns: i64) -> Result<(), String> {
        if width == 0 || height == 0 || stride < width {
            return Err(format!("a frame of {width} by {height} with rows {stride} bytes apart"));
        }
        let needed = stride.checked_mul(height - 1).and_then(|n| n.checked_add(width));
        let needed = needed.ok_or_else(|| format!("a frame of {width} by {height} with rows {stride} bytes apart is more bytes than there can be"))?;
        if luma.len() < needed {
            return Err(format!("a frame of {width} by {height} with rows {stride} bytes apart needs {needed} bytes, and was given {}", luma.len()));
        }
        if self.intake.shared.camera_on.load(Ordering::SeqCst) {
            return Err(String::from("the session's camera is open: frames are pushed only to a session that has not started its camera"));
        }
        self.intake.frame(luma, stride, width, height, now_ns() - capture_ns);
        Ok(())
    }
}

/// The lane's answers to the jobs it is sent.
type LaneAnswers = Receiver<Result<LaneAnswer, headshot::nets::Error>>;

/// The camera's tilt being measured, on frames sent to a thread of its own.
#[cfg(not(target_os = "ios"))]
struct TiltWatch {
    jobs: Sender<Grey>,
    answers: Receiver<Result<CameraTilt, String>>,
    schedule: Schedule,
}

/// The camera levelled by the device's gravity, read as the frames come.
#[cfg(target_os = "ios")]
struct TiltWatch {
    motion: crate::gravity::Motion,
    levelling: crate::gravity::Levelling,
}

struct Running<'o> {
    tracker: Tracker<Nets>,
    publisher: Publisher,
    intake: Intake,
    jobs: Sender<LaneJob>,
    answers: LaneAnswers,
    out: &'o mut dyn Out,
    camera: Option<camera::Camera>,
    /// A frame is in the slot.
    frame_waiting: bool,
    /// When a frame last came, or the camera was started.
    last_frame_ns: i64,
    /// The count of frames given when the watch on the camera last looked, and when that count last moved.
    given_seen: u64,
    given_ns: i64,
    /// The count and time the camera's rate was last taken at.
    counted: (u64, i64),
    camera_hz: Option<f64>,
    behind: bool,
    done: bool,
    /// The camera the last start asked for (None within: the default), until a close.
    asked_camera: Option<Option<String>>,
    /// The camera the centre is of: the last one started or named, or None with one given since it closed, which is for the next.
    centre_camera: Option<String>,
    /// The last camera was named by a PushedCamera and not started: a centre given is of it.
    pushed_camera: bool,
    /// How many PushedCameras have been taken from the inbox, and the count at the last one not refused: a frame given at
    /// a lower one is another camera's.
    names_heard: u64,
    named_at: u64,
    /// The camera is let go by a PauseCamera, for a ResumeCamera to open again.
    paused: bool,
    /// The tilt being measured: from each start and recenter with [`Config::camera_tilt`], until it is
    /// measured or the measuring fails. (Not at a resume: the camera is the one paused.)
    tilt: Option<TiltWatch>,
    /// What the tilt thread loads its net from, with [`Config::camera_tilt`] (on iOS, only that it is on).
    tilt_config: Option<Config>,
    /// The tilt is to be measured from the next frame: set as the session begins (for frames
    /// pushed in), at each start and at a recenter.
    tilt_due: bool,
    /// The app asked for the tilt not to be measured ([`Command::CameraTilt`]).
    tilt_off: bool,
    /// The field of view last told to the app.
    fov_told: FovState,
    /// A frame has been read.
    begun: bool,
    /// The lane's thread and the tilt's, those of measurements given up included.
    threads: Vec<JoinHandle<()>>,
}

/// Moves `given_ns` to now when the camera has given a frame, read or let go as too old, since `given_seen` was taken.
fn note_given(given: u64, given_seen: &mut u64, given_ns: &mut i64, now: i64) {
    if given != *given_seen {
        *given_seen = given;
        *given_ns = now;
    }
}

/// Why a camera none of whose frames has been read for NO_FRAME_NS is closed, given when it last gave one at all.
fn no_frame_why(given_ns: i64, now: i64) -> String {
    let s = NO_FRAME_NS / NS_PER_S;
    if now - given_ns <= NO_FRAME_NS {
        format!("every frame the camera gave for {s} s came more than {} ms after it was taken, too late to show the head", STALE_NS / 1_000_000)
    } else if cfg!(target_os = "ios") {
        format!("the camera gave no picture for {s} s, as after the app was in the background")
    } else {
        format!(
            "the camera gave no picture for {s} s. On macOS this is what an app is given when it has not been let use the camera (System Settings > Privacy & Security > Camera), and what a camera that is asleep gives"
        )
    }
}

impl Running<'_> {
    fn shared(&self) -> &Shared {
        &self.intake.shared
    }

    fn on(&mut self, event: Event) {
        match event {
            Event::Frame => {
                self.frame_waiting = true;
                self.last_frame_ns = now_ns();
            }
            Event::Stop => self.done = true,
            Event::Unread(why) => self.out.error(why),
            Event::CameraEnded(why, generation) => {
                // (Told of once: the camera's own word of it and the watch on its frames can both come. A camera
                // tried and let go before this one may have said it ended after it was let go.)
                if generation == self.shared().camera_generation.load(Ordering::SeqCst) && self.close_camera() {
                    self.out.ended(why);
                }
            }
            Event::Command(command, at_ns, closes) => {
                self.command(command, at_ns, closes);
                self.tell_fov();
            }
        }
    }

    fn tell_fov(&mut self) {
        let fov = self.publisher.fov();
        if fov != self.fov_told {
            self.fov_told = fov;
            self.out.fov(&fov);
        }
    }

    /// The frames from here on are this camera's, just started or named.
    fn camera_named(&mut self, id: &str) {
        if self.centre_camera.replace(String::from(id)).is_some_and(|last| last != id) {
            self.publisher.drop_centre();
            self.out.centre_dropped();
        }
        self.publisher.camera_opened(id);
        // (The camera may be another, or the same one moved: the centre goes back to its own view of the
        // head until the tilt is measured anew. Not at a resume: the camera is the one paused.)
        if self.measures_tilt() {
            self.publisher.set_camera_tilt(None);
            self.tilt = None;
            self.tilt_due = true;
        }
    }

    fn measures_tilt(&self) -> bool {
        self.tilt_config.is_some() && !self.tilt_off
    }

    /// Lets the camera go, and the frame it left waiting. Whether one was open.
    fn close_camera(&mut self) -> bool {
        // (Core Motion is let go with the camera, but for a pause: a resume carries the level on. Also when the camera
        // went at a pause, so a close then lets it go.)
        #[cfg(target_os = "ios")]
        if !self.paused {
            self.tilt = None;
        }
        if self.camera.take().is_none() {
            return false;
        }
        self.shared().camera_on.store(false, Ordering::SeqCst);
        self.frame_waiting = false;
        self.shared().slot.lock().expect("the frame slot").newest = None;
        true
    }

    fn command(&mut self, command: Command, at_ns: i64, closes: u64) {
        match command {
            Command::Cameras => self.out.cameras(camera::list()),
            Command::Start { camera_id } => {
                if self.camera.is_some() {
                    return self.out.start_failed(String::from("the tracker is already started"));
                }
                if self.intake.shared.closes.load(Ordering::SeqCst) != closes {
                    return self.out.start_failed(String::from("the camera was closed before it was opened"));
                }
                // (Not at a resume: the engine resumes by itself, and nothing would open the camera again after a refusal.)
                if camera::screen_locked() {
                    return self.out.start_failed(String::from("the screen is locked, and a Mac gives every app black frames while it is: unlock it and start head tracking again"));
                }
                self.asked_camera = Some(camera_id.clone());
                self.paused = false;
                match self.open_camera(camera_id.as_deref(), closes) {
                    Ok(opened) => {
                        self.camera_named(&opened.info.id);
                        self.pushed_camera = false;
                        // (Before the app hears of the start, when it may ask for it.)
                        self.tell_fov();
                        self.out.started(&opened);
                    }
                    Err(why) => self.out.start_failed(why),
                }
            }
            Command::PushedCamera { id } => {
                self.names_heard += 1;
                if self.camera.is_some() || self.paused {
                    self.out.camera_named(None);
                    return self.out.error(format!("{id} was named as the camera frames are pushed in from, but the session has a camera of its own: close it first"));
                }
                self.camera_named(&id);
                self.pushed_camera = true;
                self.named_at = self.names_heard;
                self.out.camera_named(Some(&id));
                if self.measures_tilt() {
                    self.out.camera_up(None);
                }
            }
            Command::PauseCamera => {
                // (Only a camera open now: one lost or never opened is not opened again by the resume.)
                if self.camera.is_some() && !self.paused {
                    self.paused = true;
                    self.close_camera();
                }
            }
            Command::ResumeCamera => {
                // (A close asked since this was sent closes the camera anyway: it is not opened for it.)
                if !std::mem::take(&mut self.paused) || self.camera.is_some() || self.intake.shared.closes.load(Ordering::SeqCst) != closes {
                    return;
                }
                let Some(camera_id) = self.asked_camera.clone() else { return };
                match self.open_camera(camera_id.as_deref(), closes) {
                    Ok(opened) => self.out.resumed(&opened),
                    Err(why) => {
                        // (No camera to level now: Core Motion goes, and a start brings it back.)
                        #[cfg(target_os = "ios")]
                        {
                            self.tilt = None;
                        }
                        self.out.resume_failed(why)
                    }
                }
            }
            Command::Recenter => {
                self.publisher.recenter(at_ns);
                self.measure_tilt_again();
            }
            Command::MeasureTilt => self.measure_tilt_again(),
            Command::Centre(centre) => match self.publisher.give_centre(&centre) {
                Ok(()) => {
                    if self.camera.is_none() && !self.pushed_camera {
                        self.centre_camera = None;
                    }
                    self.out.centre_set()
                }
                Err(why) => self.out.centre_refused(why),
            },
            Command::Fov(fov_deg) => match check_fov(fov_deg) {
                Ok(()) => self.publisher.ask_fov(fov_deg),
                Err(why) => self.out.error(why),
            },
            Command::FindFov => self.publisher.find_fov(),
            Command::MeasuredFov(fov_deg) => match check_fov(fov_deg) {
                Ok(()) => self.publisher.give_measured_fov(fov_deg),
                Err(why) => self.out.error(why),
            },
            Command::Smoothing { filter, amount, headlock_moves, after_headlock, after_headlock_filter } => {
                if let Err(why) = self.publisher.set_line_smoothing(&filter, amount, headlock_moves, after_headlock, after_headlock_filter.as_deref()) {
                    self.out.error(why);
                }
            }
            Command::PoseReads(reads) => self.tracker.set_pose_reads(reads),
            Command::CameraTilt(on) => {
                self.tilt_off = !on;
                if !on {
                    self.tilt = None;
                    self.tilt_due = false;
                    self.publisher.set_camera_tilt(None);
                    self.out.camera_up(None);
                }
            }
            Command::CloseCamera => {
                self.asked_camera = None;
                self.paused = false;
                self.close_camera();
                self.out.camera_closed();
            }
        }
    }

    /// Opens the camera for a start or a resume, unless a stop of the session came first.
    fn open_camera(&mut self, camera_id: Option<&str>, closes: u64) -> Result<camera::Opened, String> {
        let shared = self.intake.shared.clone();
        shared.opening.store(true, Ordering::SeqCst);
        if shared.stopping.load(Ordering::SeqCst) {
            shared.opening.store(false, Ordering::SeqCst);
            return Err(String::from("the tracker was stopped before its camera was opened"));
        }
        // (Frames pushed in from here on are refused, so that none comes beside the camera's.)
        shared.camera_on.store(true, Ordering::SeqCst);
        let opened = camera::authorize().and_then(|()| self.open_first_with_picture(camera_id, closes));
        shared.opening.store(false, Ordering::SeqCst);
        match opened {
            Ok((camera, opened)) => {
                self.camera = Some(camera);
                self.last_frame_ns = now_ns();
                self.counted = (shared.given.load(Ordering::Relaxed), now_ns());
                Ok(opened)
            }
            Err(why) => {
                shared.camera_on.store(false, Ordering::SeqCst);
                Err(why)
            }
        }
    }

    /// Opens the camera named, or else each camera camera::candidates gives in turn until one gives a picture within
    /// FALL_OVER_NS: one that does not open, opens and gives nothing, or ends, is let go for the next. The last is kept
    /// whatever it gives, for the watch on its frames to judge; when none opens, the first one's reason is the answer.
    /// A stop or close asked while one is being tried keeps that one, for the stop or close to let go.
    fn open_first_with_picture(&mut self, named: Option<&str>, closes: u64) -> Result<(camera::Camera, camera::Opened), String> {
        let candidates = camera::candidates(named);
        let last = candidates.len() - 1;
        let mut first_failure: Option<String> = None;
        for (i, id) in candidates.iter().enumerate() {
            let generation = self.shared().camera_generation.fetch_add(1, Ordering::SeqCst) + 1;
            let given = self.shared().given.load(Ordering::SeqCst);
            let opened = camera::open(id.as_deref(), Box::new(CameraSink { intake: self.intake.clone(), generation }));
            let (camera, opened) = match opened {
                Ok(it) => it,
                Err(why) if i == last => return Err(first_failure.unwrap_or(why)),
                Err(why) => {
                    self.out.error(format!("camera {} did not open, so the next is tried: {why}", id.as_deref().unwrap_or("(default)")));
                    first_failure.get_or_insert(why);
                    continue;
                }
            };
            if i == last {
                return Ok((camera, opened));
            }
            let until = now_ns() + FALL_OVER_NS;
            let gave = loop {
                let shared = self.shared();
                if shared.given.load(Ordering::SeqCst) != given || shared.stopping.load(Ordering::SeqCst) || shared.closes.load(Ordering::SeqCst) != closes {
                    break true;
                }
                if shared.ended_generation.load(Ordering::SeqCst) == generation || now_ns() > until {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            if gave {
                return Ok((camera, opened));
            }
            // (Closes the camera before the next is opened; a system's stand-in Camera, camera/none.rs, has nothing to close.)
            #[allow(clippy::drop_non_drop)]
            drop(camera);
            self.shared().slot.lock().expect("the frame slot").newest = None;
            self.out.error(format!("camera \"{}\" gave no picture in {} s, so the next is tried", opened.info.label, FALL_OVER_NS / NS_PER_S));
        }
        unreachable!("the last camera is returned in the loop")
    }

    /// The camera's rate, from the frames it gave over the last second or more.
    fn count_camera(&mut self) {
        let now = now_ns();
        if now - self.counted.1 < NS_PER_S {
            return;
        }
        let given = self.shared().given.load(Ordering::Relaxed);
        self.camera_hz = Some((given - self.counted.0) as f64 * 1e9 / (now - self.counted.1) as f64);
        self.counted = (given, now);
    }

    /// Whether the tracker, reading `rate_hz` frames a second, is reading fewer than the camera
    /// gives, up to the most it reads.
    fn update_behind(&mut self, rate_hz: f32) {
        let want = self.camera_hz.map(|hz| hz.min(INFERENCE_TARGET_HZ as f64));
        match want {
            Some(want) if rate_hz > 0.0 => {
                if f64::from(rate_hz) < BEHIND_UNDER * want {
                    self.behind = true;
                } else if f64::from(rate_hz) > CAUGHT_UP_OVER * want {
                    self.behind = false;
                }
            }
            _ => self.behind = false,
        }
    }

    /// One frame through the tracker, as the browser's process (crates/headshot-wasm) takes it.
    fn frame(&mut self, grey: &Grey, events: &Receiver<Event>) -> Result<(), headshot::nets::Error> {
        self.count_camera();
        if let Some(deg) = self.publisher.begin_frame() {
            self.tracker.set_fov(deg);
        }
        if !std::mem::replace(&mut self.begun, true) {
            self.out.fov(&self.fov_told);
        }
        match self.answers.try_recv() {
            Ok(answer) => self.tracker.lane_answer(answer),
            Err(TryRecvError::Empty) => {}
            // (Without the lane no head would ever be found again: better to say so and stop.)
            Err(TryRecvError::Disconnected) => return Err(lane_ended()),
        }
        let engine = self.publisher.output.engine();
        self.tracker.set_registering(engine == Engine::Headlock);
        self.tracker.set_steadying(engine.steadies());
        let admitted = self.tracker.admit(&Frame { luma: &grey.luma, width: grey.width, height: grey.height, capture_ns: grey.capture_ns })?;
        self.watch_tilt(grey);
        self.tell_fov();
        let tracked = if admitted {
            if let Some(job) = self.tracker.take_lane_job() {
                // The lane reads it beside this frame's reads, on its own thread.
                self.jobs.send(job).map_err(|_| lane_ended())?;
            }
            block_on(self.tracker.track())?
        } else {
            None
        };
        // What was asked while the tracker worked, so a recenter asked then can take this frame.
        let camera = self.camera_open();
        while let Ok(event) = events.try_recv() {
            self.on(event);
        }
        // (Its pose would be the next camera's, or one of a camera let go: a recenter asked for waits for that one's
        // first frame.)
        if self.frame_gone(camera, grey) {
            return Ok(());
        }
        let signals = tracked.map(|_| self.tracker.signals());
        let mut published = self.publisher.publish(tracked.as_ref(), signals.as_ref(), self.tracker.fov_deg(), now_ns());
        let centre = published.centre();
        // (A frame let go says nothing new, unless a recenter was answered at it.)
        if !admitted && centre.is_none() {
            return Ok(());
        }
        let status = self.tracker.status();
        self.update_behind(status.rate_hz);
        // A pose read from a frame older than STALE_NS (the tracker held up) is not sent while fresher ones are coming:
        // the view holds the last one.
        let now = now_ns();
        let read = admitted && !self.publisher.let_go_late(&mut published, now);
        let late = &self.intake.shared.late;
        let report = FrameReport {
            published: &published,
            read,
            tracking: self.tracker.tracking(),
            status: &status,
            camera_hz: self.camera_hz,
            behind: self.behind,
            late_frames: late.frames.load(Ordering::Relaxed),
            late_poses: self.publisher.late_poses(),
            camera_age_ms: late.age_us.load(Ordering::Relaxed) as f64 / 1000.0,
            now_ns: now,
        };
        self.out.frame(&report);
        Ok(())
    }
}

#[cfg(not(target_os = "ios"))]
impl Running<'_> {
    /// Starts measuring when it is due, on a new thread (a measurement still out with an old
    /// one is of the last camera's frame, and goes with it). Then takes the tilt thread's
    /// answer, if there is one, and sends it this frame when it is free and due. With
    /// enough measurements ([`Schedule`]), levels the centre by them.
    fn watch_tilt(&mut self, grey: &Grey) {
        if std::mem::take(&mut self.tilt_due) {
            let config = self.tilt_config.clone().expect("the tilt is due only where it is measured");
            match start_tilt(config) {
                Ok((tilt, thread)) => {
                    self.tilt = Some(tilt);
                    self.threads.retain(|t| !t.is_finished());
                    self.threads.push(thread);
                    self.out.camera_tilt_measuring();
                }
                Err(why) => return self.out.camera_tilt_failed(why),
            }
        }
        let Some(tilt) = &mut self.tilt else { return };
        match tilt.answers.try_recv() {
            Ok(Ok(read)) => {
                if let Some(measured) = tilt.schedule.answered(read) {
                    // (Its thread ends, and its net with it.)
                    self.tilt = None;
                    self.publisher.set_camera_tilt(Some(&measured));
                    return self.out.camera_tilt(&measured);
                }
            }
            Ok(Err(why)) => {
                if tilt.schedule.failed() {
                    return self.tilt_failed(why);
                }
                // (Its thread ended with the error: a new one measures from the next frame.)
                self.tilt = None;
                self.tilt_due = true;
                return;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return self.tilt_failed(String::from("the tilt thread ended")),
        }
        if tilt.schedule.send_now(now_ns()) {
            let frame = Grey { luma: grey.luma.clone(), width: grey.width, height: grey.height, capture_ns: grey.capture_ns, names: grey.names };
            if tilt.jobs.send(frame).is_err() {
                // (It ends with its error as its answer, which may be waiting.)
                let why = match tilt.answers.try_recv() {
                    Ok(Err(why)) => why,
                    _ => String::from("the tilt thread ended"),
                };
                self.tilt_failed(why);
            }
        }
    }

    /// The camera may have been moved: its tilt is measured from the next frames on, with the
    /// centre levelled as it is until then. (One thread and its net serve however many recenters
    /// come while it measures.)
    fn measure_tilt_again(&mut self) {
        match &mut self.tilt {
            Some(tilt) => tilt.schedule.restart(),
            None => self.tilt_due = self.measures_tilt(),
        }
    }

    /// Tracking goes on as it did before the tilt was measured, the centre as it is, and the app is told why.
    fn tilt_failed(&mut self, why: String) {
        self.tilt = None;
        self.out.camera_tilt_failed(why);
    }
}

/// The tilt thread: loads the tilt net (here, so the session is ready without waiting on it), then measures each
/// frame it is sent. Ends with its first error, as the answer.
#[cfg(not(target_os = "ios"))]
fn start_tilt(config: Config) -> Result<(TiltWatch, JoinHandle<()>), String> {
    let (jobs, jobs_rx) = mpsc::channel::<Grey>();
    let (answers_tx, answers) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("headshot-tilt".into())
        .spawn(move || {
            if config.priority {
                priority::later();
            }
            let mut net = match tilt_net(&config) {
                Ok(net) => net,
                Err(why) => return drop(answers_tx.send(Err(why))),
            };
            for grey in jobs_rx {
                let read = block_on(camera_tilt::measure(&mut net, &grey.luma, grey.width, grey.height)).map_err(|e| e.to_string());
                let failed = read.is_err();
                if answers_tx.send(read).is_err() || failed {
                    break;
                }
            }
        })
        .map_err(|e| format!("starting the tilt thread: {e}"))?;
    Ok((TiltWatch { jobs, answers, schedule: Schedule::default() }, thread))
}

#[cfg(target_os = "ios")]
impl Running<'_> {
    /// A recenter: the centre is levelled by the next second the device is held still, however little it was moved.
    fn measure_tilt_again(&mut self) {
        if let Some(tilt) = &mut self.tilt {
            tilt.levelling.level_again();
        }
    }

    /// Starts Core Motion when the tilt is due, then levels the centre by the device's gravity as
    /// [`crate::gravity::Levelling`] says, at the camera's frames' turn.
    fn watch_tilt(&mut self, _grey: &Grey) {
        use crate::gravity::{Levelling, Motion, Step, FIRST_NS, MEAN_NS};
        if std::mem::take(&mut self.tilt_due) {
            let Some(camera) = &self.camera else {
                return self.out.camera_tilt_failed(String::from(
                    "on iOS the camera's tilt is the device's, from its gravity, and that is the tilt of the session's own camera, not of frames pushed in",
                ));
            };
            if !camera.is_front() {
                return self.out.camera_tilt_failed(String::from("on iOS the camera's tilt is read from the device's gravity for the front camera only, and this is another"));
            }
            match Motion::start() {
                Ok(motion) => {
                    self.tilt = Some(TiltWatch { motion, levelling: Levelling::new(now_ns()) });
                    self.out.camera_tilt_measuring();
                }
                Err(why) => return self.out.camera_tilt_failed(why),
            }
        }
        let (Some(tilt), Some(camera)) = (&mut self.tilt, &self.camera) else { return };
        match tilt.levelling.step(tilt.motion.reading(), camera.turn_deg(), now_ns()) {
            Step::Nothing => {}
            Step::Level(up) => {
                self.publisher.set_camera_up(Some(up));
                self.out.camera_up(Some(up));
            }
            Step::Unlevel => {
                self.publisher.set_camera_up(None);
                self.out.camera_up(None);
            }
            Step::NoMotion => {
                self.tilt = None;
                self.out.camera_tilt_failed(format!("Core Motion gave no reading of the device's gravity within {} s of the camera starting", FIRST_NS / NS_PER_S));
            }
            Step::Unclear => self.out.error(format!(
                "the camera is not yet levelled by the device's gravity: the device was moving, or lay too flat to tell which way up the camera's frames are. It is levelled once the device is held still, upright or on its side, for {} s",
                MEAN_NS / NS_PER_S
            )),
        }
    }
}

fn lane_ended() -> headshot::nets::Error {
    headshot::nets::Error { model: "the localizer", message: String::from("the lane's thread ended") }
}

fn nothing() {}

/// The lane on a thread of its own: the jobs to send it, its answers, and the thread.
fn start_lane(lane_nets: LaneNets, first: bool, realtime: bool) -> Result<(Sender<LaneJob>, LaneAnswers, JoinHandle<()>), String> {
    let (jobs, jobs_rx) = mpsc::channel::<LaneJob>();
    let (answers_tx, answers) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("headshot-lane".into())
        .spawn(move || {
            // (Finding the face goes before a game's work as reading the pose does: the localizer runs on this thread.)
            if first {
                priority::first();
            }
            if realtime {
                priority::realtime();
            }
            let mut lane = Lane::new(lane_nets, now_ns);
            for job in jobs_rx {
                // (A panic ends the lane with its message as the answer, which ends the session: the lane holds no
                // lock the frame loop takes.)
                let answer = std::panic::catch_unwind(AssertUnwindSafe(|| block_on(lane.run(job))))
                    .unwrap_or_else(|panic| Err(headshot::nets::Error { model: "the lane", message: format!("the lane's thread panicked: {}", crate::said(&*panic)) }));
                let failed = answer.is_err();
                if answers_tx.send(answer).is_err() || failed {
                    break;
                }
            }
        })
        .map_err(|e| format!("starting the lane's thread: {e}"))?;
    Ok((jobs, answers, thread))
}

/// Runs a session on the calling thread until it is stopped (see [`Session::stop`]): loads the nets, says it is
/// [`Out::ready`], then reads each frame the camera gives or the app pushes in. An error ends it, the camera let go.
/// With `config.priority`, the calling thread is put among those the system runs first, as the lane's and ONNX
/// Runtime's are; so a host that wants its own thread left as it is runs this on one it made for it.
pub fn run(config: &Config, inbox: Inbox, out: &mut dyn Out) -> Result<(), String> {
    let Inbox { events, intake } = inbox;
    let start: fn() = if config.priority { priority::first } else { nothing };
    start();
    let (mut frame_nets, pose_net, landmark_net) = Nets::load(&config.files, &config.coreml, config.backend, start)?;
    let (mut lane_nets, localizer, lane_landmark_net) = LaneNets::load(&config.files, &config.coreml, config.backend, start)?;
    if intake.shared.stopping.load(Ordering::SeqCst) {
        return Ok(());
    }
    // The frame loop and the lane in real time where their nets are on Core ML (see priority::realtime): a game's
    // threads otherwise keep them off the cores while the Neural Engine's reads are done. (Not ONNX Runtime's CPU
    // threads, nor a thread whose nets read on the CPU: real time is for threads that do little themselves.)
    if config.priority && priority::on_neural_engine(&[&pose_net, &landmark_net]) {
        priority::realtime();
    }
    let lane_realtime = config.priority && priority::on_neural_engine(&[&localizer, &lane_landmark_net]);
    // Each net read once before the session says it is ready.
    block_on(headshot::nets::warm(&mut frame_nets, &mut lane_nets, config.pose_reads.per_frame())).map_err(|e| e.to_string())?;
    let (jobs, answers, lane_thread) = start_lane(lane_nets, config.priority, lane_realtime)?;
    let mut tracker = Tracker::new(frame_nets, now_ns, config.fov_deg.unwrap_or(DEFAULT_FOV_DEG));
    tracker.set_pose_reads(config.pose_reads);
    let publisher = config.fov_deg.map_or_else(Publisher::finding_fov, Publisher::new);
    let mut running = Running {
        tracker,
        fov_told: publisher.fov(),
        publisher,
        intake,
        jobs,
        answers,
        out,
        camera: None,
        frame_waiting: false,
        last_frame_ns: now_ns(),
        given_seen: 0,
        given_ns: now_ns(),
        counted: (0, now_ns()),
        camera_hz: None,
        behind: false,
        done: false,
        asked_camera: None,
        centre_camera: None,
        pushed_camera: false,
        names_heard: 0,
        named_at: 0,
        paused: false,
        tilt: None,
        tilt_config: config.camera_tilt.then(|| config.clone()),
        tilt_due: config.camera_tilt,
        tilt_off: false,
        begun: false,
        threads: vec![lane_thread],
    };
    running.out.ready(&Ready { pose_net, localizer, landmark_net, lane_landmark_net });
    let ran = running.run(&events);
    // (The camera is let go before the nets.)
    running.camera = None;
    running.shared().camera_on.store(false, Ordering::SeqCst);
    // The threads end once nothing can send them more, and are waited for: one still reading a net as the process
    // exits crashes it, ONNX Runtime having been taken down under it.
    let threads = std::mem::take(&mut running.threads);
    drop(running);
    for thread in threads {
        // (One that panicked was already told of, as an error of the lane's or the tilt's.)
        let _ = thread.join();
    }
    ran
}

impl Running<'_> {
    /// How long to wait for an event before looking again: a second while the camera is on, to see that it still gives
    /// frames, and until a recenter no frame has answered is missed. None to wait for as long as it takes.
    fn wait(&self) -> Option<Duration> {
        let watch = self.camera.is_some().then_some(Duration::from_secs(1));
        let missed = self.missed_at().map(|at| Duration::from_nanos(u64::try_from(at - now_ns()).unwrap_or(0)));
        watch.into_iter().chain(missed).min()
    }

    /// Which camera of the session's own is open, if any.
    fn camera_open(&self) -> Option<u64> {
        self.camera.as_ref().map(|_| self.shared().camera_generation.load(Ordering::SeqCst))
    }

    /// Whether the session ended, or the camera of this frame went, since `camera` was the one open.
    fn frame_gone(&self, camera: Option<u64>, grey: &Grey) -> bool {
        self.done || self.camera_open() != camera || grey.names < self.named_at
    }

    /// When a recenter waiting for a frame is missed if none comes.
    fn missed_at(&self) -> Option<i64> {
        self.publisher.recenter_deadline_ns().map(|at| (at + 1).max(self.last_frame_ns + FRAMES_STOPPED_NS))
    }

    fn run(&mut self, events: &Receiver<Event>) -> Result<(), String> {
        while !self.done {
            if !self.frame_waiting {
                let event = match self.wait() {
                    Some(wait) => events.recv_timeout(wait),
                    None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match event {
                    Ok(event) => self.on(event),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            note_given(self.shared().given.load(Ordering::Relaxed), &mut self.given_seen, &mut self.given_ns, now_ns());
            if self.camera.is_some() && now_ns() - self.last_frame_ns > NO_FRAME_NS {
                let generation = self.shared().camera_generation.load(Ordering::SeqCst);
                self.on(Event::CameraEnded(no_frame_why(self.given_ns, now_ns()), generation));
            }
            while let Ok(event) = events.try_recv() {
                self.on(event);
            }
            if self.done {
                continue;
            }
            if !std::mem::take(&mut self.frame_waiting) {
                if self.missed_at().is_some_and(|at| now_ns() >= at) {
                    if let Some(pressed_ns) = self.publisher.recenter_missed(now_ns()) {
                        self.out.recenter_missed(pressed_ns);
                    }
                }
                continue;
            }
            let Some(grey) = self.shared().slot.lock().expect("the frame slot").newest.take() else { continue };
            // (Whatever was sent before it was given is in effect as it is read, its camera's name surely.)
            let camera = self.camera_open();
            while let Some(event) = if self.names_heard < grey.names { events.recv().ok() } else { events.try_recv().ok() } {
                self.on(event);
            }
            let read = if self.frame_gone(camera, &grey) { Ok(()) } else { self.frame(&grey, events) };
            self.shared().slot.lock().expect("the frame slot").spare.push(grey);
            read.map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intake() -> (Intake, Receiver<Event>) {
        let (events, rx) = mpsc::channel();
        (Intake { shared: Arc::default(), events }, rx)
    }

    #[test]
    fn a_pushed_frame_too_big_to_size_is_refused() {
        let (host, _inbox) = session();
        // (stride * (height - 1) + width wraps to 1 on 64 bits, and the old check took the one byte for the frame.)
        let why = host.push_frame(&[0], 1 << (usize::BITS - 1), 1, 3, 0).unwrap_err();
        assert!(why.contains("more bytes than there can be"), "{why}");
    }

    #[test]
    fn late_is_let_go_only_while_fresh_ones_come() {
        let ms = 1_000_000i64;
        // Fresh: always used.
        assert!(!let_go(100 * ms, 10_000 * ms, 9_990 * ms));
        // Late with a fresh one just now: let go.
        assert!(let_go(400 * ms, 10_000 * ms, 9_900 * ms));
        // Late with none fresh for longer than the stale age (or ever): used however late.
        assert!(!let_go(1_600 * ms, 10_000 * ms, 9_000 * ms));
        assert!(!let_go(400 * ms, 0, NEVER_FRESH));
    }

    #[test]
    fn a_frame_wider_in_memory_than_its_picture_is_packed_tightly() {
        let (intake, _rx) = intake();
        // Two rows of three pixels, four bytes apart; the last row has no padding after it.
        intake.frame(&[1, 2, 3, 99, 4, 5, 6], 4, 3, 2, 0);
        let grey = intake.shared.slot.lock().unwrap().newest.take().expect("a frame");
        assert_eq!((grey.luma.as_slice(), grey.width, grey.height), ([1, 2, 3, 4, 5, 6].as_slice(), 3, 2));
    }

    #[test]
    fn a_frame_not_yet_taken_is_written_over_and_told_of_once() {
        let (intake, rx) = intake();
        intake.frame(&[1, 2], 2, 2, 1, 0);
        intake.frame(&[3, 4], 2, 2, 1, 0);
        assert!(matches!(rx.try_recv(), Ok(Event::Frame)));
        assert!(rx.try_recv().is_err(), "one frame waits, so one is told of");
        let grey = intake.shared.slot.lock().unwrap().newest.take().expect("a frame");
        assert_eq!(grey.luma, [3, 4]);
        assert_eq!(intake.shared.given.load(Ordering::Relaxed), 2);
        // Taken, the next is told of again, and written into the buffer handed back.
        intake.shared.slot.lock().unwrap().spare.push(grey);
        intake.frame(&[5, 6], 2, 2, 1, 0);
        assert!(matches!(rx.try_recv(), Ok(Event::Frame)));
        assert_eq!(intake.shared.slot.lock().unwrap().newest.as_ref().expect("a frame").luma, [5, 6]);
    }

    #[test]
    fn a_frame_is_timed_at_its_capture_not_its_coming() {
        let (intake, _rx) = intake();
        let before = now_ns();
        intake.frame(&[0], 1, 1, 1, 40_000_000);
        let capture_ns = intake.shared.slot.lock().unwrap().newest.as_ref().expect("a frame").capture_ns;
        assert!(capture_ns >= before - 40_000_000 && capture_ns <= now_ns() - 40_000_000, "{capture_ns}");
    }

    #[test]
    fn a_frame_older_than_stale_is_let_go_and_counted_while_fresh_ones_come() {
        let (intake, rx) = intake();
        intake.frame(&[0], 1, 1, 1, 30_000_000);
        assert!(intake.shared.slot.lock().unwrap().newest.take().is_some(), "a fresh one is read");
        let _ = rx.try_recv();
        intake.frame(&[0], 1, 1, 1, 2_000_000_000);
        assert!(intake.shared.slot.lock().unwrap().newest.is_none(), "a frame two seconds old just after a fresh one is not read");
        assert!(rx.try_recv().is_err(), "nor told of");
        assert_eq!(intake.shared.late.frames.load(Ordering::Relaxed), 1);
        assert_eq!(intake.shared.late.age_us.load(Ordering::Relaxed), 2_000_000);
    }

    #[test]
    fn a_late_frame_with_none_fresh_is_read() {
        let (intake, _rx) = intake();
        intake.frame(&[0], 1, 1, 1, 2_000_000_000);
        assert!(intake.shared.slot.lock().unwrap().newest.is_some(), "with no fresh frame, a late one is read however late");
        assert_eq!(intake.shared.late.frames.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_camera_whose_frames_all_come_too_old_is_not_taken_for_one_that_gives_none() {
        let (intake, _rx) = intake();
        let (mut given_seen, mut given_ns) = (0, 0);
        let now = NO_FRAME_NS + 1;
        note_given(intake.shared.given.load(Ordering::Relaxed), &mut given_seen, &mut given_ns, now);
        assert!(no_frame_why(given_ns, now).contains("no picture"), "{}", no_frame_why(given_ns, now));
        intake.frame(&[0], 1, 1, 1, 2_000_000_000);
        note_given(intake.shared.given.load(Ordering::Relaxed), &mut given_seen, &mut given_ns, now);
        assert!(no_frame_why(given_ns, now + NO_FRAME_NS).contains("too late"), "{}", no_frame_why(given_ns, now + NO_FRAME_NS));
        note_given(intake.shared.given.load(Ordering::Relaxed), &mut given_seen, &mut given_ns, now + NO_FRAME_NS + 1);
        assert!(no_frame_why(given_ns, now + NO_FRAME_NS + 1).contains("no picture"), "none given since");
    }

    #[test]
    fn a_pushed_frame_is_checked_and_taken_as_a_cameras() {
        let (session, inbox) = session();
        assert!(session.push_frame(&[0; 5], 3, 3, 2, now_ns()).unwrap_err().contains("needs 6 bytes"));
        assert!(session.push_frame(&[0; 6], 2, 3, 2, now_ns()).is_err(), "rows closer than a row is wide");
        assert!(session.push_frame(&[], 0, 0, 0, now_ns()).is_err());
        session.push_frame(&[1, 2, 3, 9, 4, 5, 6], 4, 3, 2, now_ns() - 20_000_000).unwrap();
        assert!(matches!(inbox.events.try_recv(), Ok(Event::Frame)));
        let grey = inbox.intake.shared.slot.lock().unwrap().newest.take().expect("a frame");
        assert_eq!(grey.luma, [1, 2, 3, 4, 5, 6]);
        inbox.intake.shared.camera_on.store(true, Ordering::SeqCst);
        assert!(session.push_frame(&[0], 1, 1, 1, now_ns()).unwrap_err().contains("camera is open"));
    }

    #[test]
    fn a_stop_says_whether_the_camera_was_opening() {
        let (session, inbox) = session();
        assert!(!session.stop());
        inbox.intake.shared.opening.store(true, Ordering::SeqCst);
        assert!(session.stop());
        assert!(inbox.intake.shared.stopping.load(Ordering::SeqCst));
    }
}
