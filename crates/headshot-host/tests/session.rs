// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! A session as an app that pushes in its own camera's frames drives it, on pictures with no head in them.
//!
//!     HEADSHOT_ORT=<the ONNX Runtime library> cargo test --release -p headshot-host --test session -- --ignored
//!
//! With `--features replay` and HEADSHOT_REPLAY_HCR=<a .hcr clip> the tests of the session's own camera run too, and
//! with `--no-default-features` the one of a build without a camera.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use headshot::calibration::PRESS_GIVE_UP_NS;
use headshot::camera_fov::DEFAULT_FOV_DEG;
use headshot::camera_tilt::CameraTilt;
use headshot::headlock::Signals;
use headshot::pose::Pose;
use headshot::publisher::Publisher;
use headshot::tracker::PoseReads;
use headshot_host::camera::{CameraInfo, Opened};
use headshot_host::{Backend, Command, Config, FovSource, FovState, FrameReport, Out, Ready, Session};
use headshot_ort::{now_ns, Files};

/// One at a time: they time what the loop does, and one sets the environment.
static ONE: Mutex<()> = Mutex::new(());

const WIDTH: usize = 640;
const HEIGHT: usize = 480;
/// Long enough for the nets to load, and the tilt to be read by its low-priority thread, on a busy machine.
const SOON: Duration = Duration::from_secs(240);

#[derive(Debug, Clone, PartialEq)]
enum Said {
    Ready,
    Cameras(Result<usize, String>),
    Started,
    StartFailed(String),
    Frame { read: bool, centre: Option<&'static str>, lock_on: f64, fov_deg: f64, width: usize },
    CentreSet,
    CentreRefused(String),
    CentreDropped,
    Ended,
    Closed,
    NameRefused,
    Error(String),
    Missed(i64),
    Fov(FovState),
    Tilt,
    TiltMeasuring,
    TiltFailed,
    Up(bool),
}

/// Run once, on the session's thread, as the field of view is next told.
type AtFov = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

struct Hear(Sender<Said>, AtFov);

impl Hear {
    fn say(&self, said: Said) {
        // (The test may have heard all it wants.)
        let _ = self.0.send(said);
    }
}

impl Out for Hear {
    fn ready(&mut self, _ready: &Ready) {
        self.say(Said::Ready);
    }
    fn cameras(&mut self, cameras: Result<Vec<CameraInfo>, String>) {
        self.say(Said::Cameras(cameras.map(|c| c.len())));
    }
    fn started(&mut self, _opened: &Opened) {
        self.say(Said::Started);
    }
    fn start_failed(&mut self, why: String) {
        self.say(Said::StartFailed(why));
    }
    fn frame(&mut self, frame: &FrameReport) {
        self.say(Said::Frame { read: frame.read, centre: frame.published.centre(), lock_on: frame.published.lock_on, fov_deg: frame.status.fov_deg, width: frame.status.frame_width });
    }
    fn centre_set(&mut self) {
        self.say(Said::CentreSet);
    }
    fn centre_refused(&mut self, why: String) {
        self.say(Said::CentreRefused(why));
    }
    fn centre_dropped(&mut self) {
        self.say(Said::CentreDropped);
    }
    fn ended(&mut self, _why: String) {
        self.say(Said::Ended);
    }
    fn camera_named(&mut self, id: Option<&str>) {
        if id.is_none() {
            self.say(Said::NameRefused);
        }
    }
    fn camera_closed(&mut self) {
        self.say(Said::Closed);
    }
    fn error(&mut self, why: String) {
        self.say(Said::Error(why));
    }
    fn recenter_missed(&mut self, pressed_ns: i64) {
        self.say(Said::Missed(pressed_ns));
    }
    fn fov(&mut self, fov: &FovState) {
        self.say(Said::Fov(*fov));
        if let Some(run) = self.1.lock().unwrap().take() {
            run();
        }
    }
    fn camera_tilt(&mut self, _tilt: &CameraTilt) {
        self.say(Said::Tilt);
    }
    fn camera_tilt_measuring(&mut self) {
        self.say(Said::TiltMeasuring);
    }
    fn camera_tilt_failed(&mut self, _why: String) {
        self.say(Said::TiltFailed);
    }
    fn camera_up(&mut self, up: Option<[f64; 3]>) {
        self.say(Said::Up(up.is_some()));
    }
}

struct App {
    session: Session,
    said: Receiver<Said>,
    at_fov: AtFov,
    thread: Option<JoinHandle<Result<(), String>>>,
    pushed: u8,
    _one: MutexGuard<'static, ()>,
}

impl App {
    /// A session that is ready, and nothing asked of it yet.
    fn new(camera_tilt: bool) -> App {
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let config = Config {
            files: Files {
                onnxruntime: std::env::var("HEADSHOT_ORT").expect("HEADSHOT_ORT names the ONNX Runtime library").into(),
                models: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models"),
            },
            coreml: PathBuf::new(),
            backend: Backend::OnnxRuntime,
            priority: true,
            fov_deg: None,
            pose_reads: PoseReads::default(),
            camera_tilt,
        };
        let (session, inbox) = headshot_host::session();
        let (say, said) = mpsc::channel();
        let at_fov = AtFov::default();
        let mut hear = Hear(say, at_fov.clone());
        let thread = std::thread::spawn(move || headshot_host::run(&config, inbox, &mut hear));
        let mut app = App { session, said, at_fov, thread: Some(thread), pushed: 0, _one: one };
        assert_eq!(app.until(|s| *s == Said::Ready), [Said::Ready]);
        app
    }

    fn push(&mut self) {
        // (A picture the same as the last is let go unread.)
        self.pushed = self.pushed.wrapping_add(40);
        let luma: Vec<u8> = (0..WIDTH * HEIGHT).map(|i| (i % 251) as u8 ^ self.pushed).collect();
        self.session.push_frame(&luma, WIDTH, WIDTH, HEIGHT, now_ns()).unwrap();
    }

    /// What is said up to the first that is `wanted`.
    fn until(&mut self, wanted: impl Fn(&Said) -> bool) -> Vec<Said> {
        let by = Instant::now() + SOON;
        let mut heard = Vec::new();
        loop {
            match self.said.recv_timeout(by.saturating_duration_since(Instant::now())) {
                Ok(said) => {
                    let last = wanted(&said);
                    heard.push(said);
                    if last {
                        return heard;
                    }
                }
                Err(RecvTimeoutError::Timeout) => panic!("not said within {SOON:?}, but {heard:?}"),
                Err(RecvTimeoutError::Disconnected) => panic!("the session ended, {:?}, having said {heard:?}", self.thread.take().map(JoinHandle::join)),
            }
        }
    }

    /// What is said for this long.
    fn hear(&mut self, long: Duration) -> Vec<Said> {
        std::thread::sleep(long);
        self.said.try_iter().collect()
    }

    /// A frame pushed in, and all said up to its report.
    fn frame(&mut self) -> Vec<Said> {
        // (One sooner after the last than the tracker's pace is let go.)
        std::thread::sleep(Duration::from_millis(60));
        self.push();
        self.until(|s| matches!(s, Said::Frame { .. }))
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.session.stop();
        if let Some(thread) = self.thread.take() {
            let ran = thread.join();
            if !std::thread::panicking() {
                ran.expect("the session's thread").expect("the session");
            }
        }
    }
}

/// A centre as a session at `fov_deg` keeps it.
fn kept_at(fov_deg: f64) -> String {
    let mut p = Publisher::new(fov_deg);
    p.recenter(0);
    p.begin_frame();
    let still = Signals { motion: 0.0, flow: None, distance_cm: Some(60.0) };
    p.publish(Some(&Pose { z: 60.0, ..Pose::ZERO }), Some(&still), fov_deg, 0).kept.expect("a centre taken is kept")
}

fn named(id: &str) -> Command {
    Command::PushedCamera { id: String::from(id) }
}

fn fov(fov_deg: f64, source: FovSource, measured_fov_deg: Option<f64>) -> Said {
    Said::Fov(FovState { fov_deg, source, measured_fov_deg })
}

fn read(lock_on: f64, fov_deg: f64) -> Said {
    Said::Frame { read: true, centre: None, lock_on, fov_deg, width: WIDTH }
}

#[test]
#[ignore = "needs ONNX Runtime: set HEADSHOT_ORT"]
fn what_is_sent_before_the_first_frame_pushed_in_is_in_effect_at_it() {
    let mut app = App::new(false);
    app.session.send(named("A camera"));
    app.session.send(Command::MeasuredFov(80.0));
    app.session.send(Command::Centre(kept_at(80.0)));
    let measured = fov(80.0, FovSource::Measured, Some(80.0));
    assert_eq!(app.frame(), [measured.clone(), Said::CentreSet, measured, read(1.0, 80.0)]);
    assert_eq!(app.frame(), [read(1.0, 80.0)], "the field of view is told once while it stands");
}

#[test]
#[ignore = "needs ONNX Runtime: set HEADSHOT_ORT"]
fn a_centre_is_of_the_camera_named_and_goes_with_it() {
    let mut app = App::new(false);
    app.session.send(Command::Centre(kept_at(DEFAULT_FOV_DEG)));
    app.session.send(named("A camera"));
    assert_eq!(app.frame(), [Said::CentreSet, fov(DEFAULT_FOV_DEG, FovSource::Default, None), read(1.0, DEFAULT_FOV_DEG)], "one given before the first camera is named is for it");
    app.session.send(named("A camera"));
    assert_eq!(app.frame(), [read(1.0, DEFAULT_FOV_DEG)], "the same camera named again keeps it");
    app.session.send(Command::Centre(kept_at(DEFAULT_FOV_DEG)));
    app.session.send(named("Webcam (046d:0843)"));
    assert_eq!(app.frame(), [Said::CentreSet, Said::CentreDropped, fov(90.0, FovSource::Listed, None), read(0.0, 90.0)], "one given since is of the camera named before");
}

#[test]
#[ignore = "needs ONNX Runtime: set HEADSHOT_ORT"]
fn a_frame_being_read_as_another_camera_is_named_is_let_go() {
    let mut app = App::new(false);
    let session = app.session.clone();
    // (The first field of view is told of with the first frame being read.)
    *app.at_fov.lock().unwrap() = Some(Box::new(move || session.send(named("Webcam (046d:0843)"))));
    app.push();
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(app.frame(), [fov(DEFAULT_FOV_DEG, FovSource::Default, None), fov(90.0, FovSource::Listed, None), read(0.0, 90.0)]);
}

#[test]
#[ignore = "needs ONNX Runtime: set HEADSHOT_ORT"]
fn the_field_of_view_is_told_as_it_changes_and_the_centre_goes_only_with_the_scale() {
    let mut app = App::new(false);
    app.session.send(named("Webcam (046d:0843)"));
    app.session.send(Command::MeasuredFov(80.0));
    app.session.send(Command::MeasuredFov(200.0));
    app.session.send(Command::Centre(kept_at(90.0)));
    let heard = app.frame();
    let listed = fov(90.0, FovSource::Listed, Some(80.0));
    assert_eq!(heard[..2], [fov(90.0, FovSource::Listed, None), listed.clone()]);
    assert!(matches!(&heard[2], Said::Error(why) if why.contains("200")), "{heard:?}");
    assert_eq!(heard[3..], [Said::CentreSet, listed.clone(), read(1.0, 90.0)]);
    app.session.send(Command::Fov(90.0));
    assert_eq!(app.frame(), [fov(90.0, FovSource::Asked, Some(80.0)), read(1.0, 90.0)]);
    app.session.send(Command::FindFov);
    assert_eq!(app.frame(), [listed, read(1.0, 90.0)]);
    app.session.send(Command::Fov(60.0));
    assert_eq!(app.frame(), [fov(60.0, FovSource::Asked, Some(80.0)), read(0.0, 60.0)]);
}

#[test]
#[ignore = "needs ONNX Runtime: set HEADSHOT_ORT"]
fn a_recenter_no_frame_answers_is_missed_once_with_no_frame_to_say_so() {
    let mut app = App::new(false);
    app.frame();
    let before = now_ns();
    app.session.send(Command::Recenter);
    let after = now_ns();
    let heard = app.until(|s| matches!(s, Said::Missed(_)));
    let late_ns = now_ns() - before;
    assert!(matches!(heard[..], [Said::Missed(at)] if (before..=after).contains(&at)), "{heard:?}");
    assert!((PRESS_GIVE_UP_NS..PRESS_GIVE_UP_NS + 1_000_000_000).contains(&late_ns), "told after {late_ns} ns");
    assert_eq!(app.frame(), [read(0.0, DEFAULT_FOV_DEG)], "a frame after it says nothing of it");
    assert_eq!(app.hear(Duration::from_millis(500)), []);
}

#[test]
#[ignore = "needs ONNX Runtime: set HEADSHOT_ORT"]
fn a_recenter_missed_while_frames_come_is_said_by_a_frame_alone() {
    let mut app = App::new(false);
    app.frame();
    app.session.send(Command::Recenter);
    let mut heard = Vec::new();
    for _ in 0..40 {
        app.push();
        heard.extend(app.hear(Duration::from_millis(100)));
    }
    assert_eq!(heard.iter().filter(|s| matches!(s, Said::Frame { centre: Some("missed"), .. })).count(), 1, "{heard:?}");
    assert!(!heard.iter().any(|s| matches!(s, Said::Missed(_))), "{heard:?}");
}

/// Frames pushed in until the tilt is measured or fails, and what was said.
fn until_the_tilt(app: &mut App) -> Vec<Said> {
    let by = Instant::now() + SOON;
    let mut heard = Vec::new();
    while !heard.iter().any(|s| matches!(s, Said::Tilt | Said::TiltFailed)) {
        assert!(Instant::now() < by, "{heard:?}");
        app.push();
        heard.extend(app.hear(Duration::from_millis(100)));
    }
    heard
}

#[test]
#[ignore = "needs ONNX Runtime: set HEADSHOT_ORT"]
fn the_tilt_is_measured_again_when_asked_with_the_centre_left() {
    let mut app = App::new(true);
    app.session.send(named("A camera"));
    app.session.send(Command::Centre(kept_at(DEFAULT_FOV_DEG)));
    let heard = until_the_tilt(&mut app);
    assert_eq!(heard.iter().filter(|s| **s == Said::TiltMeasuring).count(), 1, "{heard:?}");
    assert!(heard.contains(&Said::Up(false)), "the camera named is taken as level: {heard:?}");
    app.session.send(Command::MeasureTilt);
    let heard = until_the_tilt(&mut app);
    assert_eq!(heard.iter().filter(|s| **s == Said::TiltMeasuring).count(), 1, "{heard:?}");
    assert!(!heard.contains(&Said::Up(false)), "levelled as it was until it is measured: {heard:?}");
    assert!(heard.iter().all(|s| !matches!(s, Said::Frame { lock_on, centre, .. } if *lock_on != 1.0 || centre.is_some())), "the centre is untouched: {heard:?}");

    app.session.send(Command::CameraTilt(false));
    app.session.send(Command::MeasureTilt);
    app.session.send(named("Another"));
    let off = app.frame();
    assert!(!off.contains(&Said::TiltMeasuring), "{off:?}");
    app.session.send(Command::CameraTilt(true));
    assert!(!app.frame().contains(&Said::TiltMeasuring), "turned on, it waits to be asked");
    app.session.send(Command::MeasureTilt);
    assert!(app.frame().contains(&Said::TiltMeasuring));
}

#[test]
#[cfg(not(any(feature = "camera", feature = "replay")))]
#[ignore = "needs ONNX Runtime: set HEADSHOT_ORT"]
fn a_build_without_a_camera_turns_a_start_down_and_reads_frames_pushed_in() {
    let mut app = App::new(false);
    app.session.send(Command::Cameras);
    app.session.send(Command::Start { camera_id: None });
    let heard = app.until(|s| matches!(s, Said::StartFailed(_)));
    assert!(matches!(&heard[..], [Said::Cameras(Err(list)), Said::StartFailed(start)] if list.contains("no camera of its own") && start == list), "{heard:?}");
    assert!(app.frame().contains(&read(0.0, DEFAULT_FOV_DEG)));
}

#[test]
#[cfg(feature = "replay")]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn the_sessions_own_camera_is_not_named_over_and_a_recenter_is_missed_when_it_stalls() {
    let mut app = App::new(false);
    // (A frame every 8 s: a camera that has stalled, and not for long enough to be closed.)
    std::env::set_var("HEADSHOT_REPLAY_MS", "8000");
    app.session.send(Command::Start { camera_id: None });
    app.until(|s| matches!(s, Said::Frame { .. }));
    std::env::remove_var("HEADSHOT_REPLAY_MS");
    app.session.send(named("A camera"));
    let heard = app.until(|s| matches!(s, Said::Error(_)));
    assert!(matches!(&heard[..], [Said::NameRefused, Said::Error(why)] if why.contains("camera of its own")), "{heard:?}");
    app.session.send(Command::Recenter);
    let heard = app.until(|s| matches!(s, Said::Missed(_)));
    assert_eq!(heard.len(), 1, "{heard:?}");
    let heard = app.until(|s| matches!(s, Said::Frame { .. }));
    assert!(matches!(heard[..], [Said::Frame { centre: None, .. }]), "{heard:?}");
    app.session.send(Command::PauseCamera);
    app.session.send(named("A camera"));
    app.until(|s| matches!(s, Said::Error(_)));
    app.session.send(Command::CloseCamera);
    app.session.send(named("A camera"));
    app.session.send(Command::Centre(kept_at(DEFAULT_FOV_DEG)));
    assert!(app.frame().contains(&Said::CentreDropped), "closed, the frames pushed in are another camera's");
}

/// What is said up to when what `then` sends, while a first frame is being read, has been done and that frame is past:
/// a frame pushed in, 320 wide, or one of the session's own camera. (The first field of view is told of as a first frame
/// is read.)
#[cfg(feature = "replay")]
fn sent_while_a_frame_is_read(app: &mut App, pushed: bool, then: impl FnOnce(&Session) + Send + 'static) -> Vec<Said> {
    let session = app.session.clone();
    *app.at_fov.lock().unwrap() = Some(Box::new(move || {
        then(&session);
        session.send(Command::Cameras);
    }));
    if pushed {
        let luma: Vec<u8> = (0..320 * 240).map(|i| (i % 251) as u8).collect();
        app.session.push_frame(&luma, 320, 320, 240, now_ns()).unwrap();
    } else {
        app.session.send(Command::Start { camera_id: None });
    }
    let mut heard = app.until(|s| matches!(s, Said::Cameras(_)));
    app.session.send(Command::Cameras);
    heard.extend(app.until(|s| matches!(s, Said::Cameras(_))));
    heard.retain(|s| !matches!(s, Said::Cameras(_)));
    heard
}

#[test]
#[cfg(feature = "replay")]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn a_frame_pushed_in_and_being_read_as_the_sessions_own_camera_starts_is_let_go() {
    let mut app = App::new(false);
    let mut heard = sent_while_a_frame_is_read(&mut app, true, |session| {
        session.send(Command::Recenter);
        session.send(Command::Start { camera_id: None });
    });
    assert!(heard.contains(&Said::Started), "{heard:?}");
    heard.extend(app.until(|s| matches!(s, Said::Frame { .. })));
    assert!(!heard.iter().any(|s| matches!(s, Said::Frame { width: 320, .. })), "{heard:?}");
}

#[test]
#[cfg(feature = "replay")]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn a_frame_being_read_as_its_camera_is_closed_or_paused_is_let_go() {
    let heard = sent_while_a_frame_is_read(&mut App::new(false), false, Session::close_camera);
    assert!(matches!(heard[..], [Said::Started, Said::Fov(_), Said::Closed]), "{heard:?}");
    let heard = sent_while_a_frame_is_read(&mut App::new(false), false, |session| session.send(Command::PauseCamera));
    assert!(matches!(heard[..], [Said::Started, Said::Fov(_)]), "{heard:?}");
}
