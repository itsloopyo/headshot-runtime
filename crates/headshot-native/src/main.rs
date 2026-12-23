// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The Headshot tracker as a program of its own, for an app to start beside itself: it opens
//! the camera, follows the head in it on native ONNX Runtime, and writes each pose to its
//! standard output. The npm package starts it and speaks to it (packages/headshot/src/native),
//! so a page given it tracks as it does in the browser, on threads no page's work holds up.
//!
//!     headshot-tracker [--onnxruntime <library>] [--models <folder>] [--coreml <folder>]
//!     headshot-tracker cameras
//!     headshot-tracker bench [--onnxruntime <library>] [--models <folder>] [--coreml <folder>]
//!
//! Unnamed, ONNX Runtime's library and the Core ML nets (macOS) are looked for beside the
//! program and the ONNX models in `models` beside the program's folder, which is how the
//! package lays them out. HEADSHOT_COREML=ane|gpu|all|cpu|off says where Core ML runs the nets
//! (unset: the Neural Engine), or that ONNX Runtime's CPU reads them.
//!
//! It is told what to do in lines of JSON on its standard input ([`Command`]) and answers in
//! lines of JSON on its standard output; what it has to say to a person goes to standard
//! error. When its input closes (the app that started it is gone) it stops.

mod resident;

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;

use headshot::camera_tilt::CameraTilt;
use headshot::nets::{Landmarks, LocalizerNets, PoseNets, LOC_H, LOC_W};
use headshot::preprocess::INPUT;
use headshot::publisher::{camera_tilt_line, frame_line};
use headshot::tracker::PoseReads;
use headshot_host::camera::{self, CameraInfo, Opened};
use headshot_host::nets::{LaneNets, Nets};
use headshot_host::{priority, Backend, Config, FrameReport, Out, Ready, Session};
use headshot_ort::{block_on, now_ns, Files};
use serde::Deserialize;
use serde_json::{json, Value};

/// What the app asks, a line of JSON each.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum Command {
    /// Answered with `cameras`: the cameras there are, in the order a start with none named tries them.
    Cameras,
    /// Opens the camera named (with none: on Windows the first real camera that gives a picture, elsewhere the system default) and starts tracking. Answered with
    /// `started`, or `start-failed` when the camera does not open, after which it may be
    /// asked again.
    Start {
        #[serde(rename = "cameraId")]
        camera_id: Option<String>,
    },
    /// Makes the next tracked frame the centre, if one comes within a quarter of a second.
    Recenter,
    /// A centre kept from an earlier session. Answered with `centre-set` or `centre-refused`.
    Centre { centre: String },
    /// The camera's diagonal field of view in degrees. The centre goes, unless it is the one already in use.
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
        /// The filter run after Headlock: "one-euro" or "accela", unnamed the default's.
        #[serde(rename = "afterHeadlockFilter", alias = "afterHoldFilter", default)]
        after_headlock_filter: Option<String>,
    },
    /// Which of the pose net's reads a tracked frame takes, from the next frame read: "one", "two", "four" (what it takes
    /// until it is sent this), "spread" or "all". A line that names any other is no command, and is answered with
    /// `error`.
    PoseReads {
        #[serde(deserialize_with = "pose_reads")]
        reads: PoseReads,
    },
    /// Whether the camera's tilt is measured at each start (the `ready` line's `cameraTilt` says whether this program
    /// measures it at all). Off, a measuring under way ends and the centre is no longer levelled.
    CameraTilt { measure: bool },
    /// Lets the camera go and ends the program.
    Stop,
}

/// The pose reads a command names, by the names [`PoseReads::from_name`] takes.
fn pose_reads<'de, D: serde::Deserializer<'de>>(named: D) -> Result<PoseReads, D::Error> {
    let name = String::deserialize(named)?;
    PoseReads::from_name(&name).ok_or_else(|| serde::de::Error::custom(format!("no pose reads called {name:?}: it is \"one\", \"two\", \"four\", \"spread\" or \"all\"")))
}

impl Command {
    /// The host's command; None for a stop, which is not sent but asked of the session.
    fn into_host(self) -> Option<headshot_host::Command> {
        use headshot_host::Command as H;
        Some(match self {
            Command::Cameras => H::Cameras,
            Command::Start { camera_id } => H::Start { camera_id },
            Command::Recenter => H::Recenter,
            Command::Centre { centre } => H::Centre(centre),
            Command::Fov { fov_deg } => H::Fov(fov_deg),
            Command::Smoothing { filter, amount, headlock_moves, after_headlock, after_headlock_filter } => H::Smoothing { filter, amount, headlock_moves, after_headlock, after_headlock_filter },
            Command::PoseReads { reads } => H::PoseReads(reads),
            Command::CameraTilt { measure } => H::CameraTilt(measure),
            Command::Stop => return None,
        })
    }
}

/// The longest a line has waited to be written to the app since the last status said (microseconds): an app slow to
/// read its lines holds the tracker up here, and this shows it.
static WRITE_MOST_US: AtomicU64 = AtomicU64::new(0);

fn say(message: Value) {
    // The line is made whole first, so it goes to the app in one write: written to stdout piece by piece, a line
    // longer than stdout's 1 KB line buffer went out in several.
    thread_local! { static LINE: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) }; }
    let began = std::time::Instant::now();
    LINE.with_borrow_mut(|line| {
        line.clear();
        serde_json::to_writer(&mut *line, &message).expect("a JSON value serialises");
        line.push(b'\n');
        let mut out = std::io::stdout().lock();
        // With no one reading, the camera is let go of now rather than when the input closes.
        if let Err(e) = out.write_all(line).and_then(|()| out.flush()) {
            eprintln!("headshot-tracker: writing to the app: {e}");
            std::process::exit(1);
        }
    });
    WRITE_MOST_US.fetch_max(began.elapsed().as_micros() as u64, Ordering::Relaxed);
}

fn ms(ns: i64) -> f64 {
    ns as f64 / 1e6
}

/// Refuses an argument the program does not take: a mistyped flag would otherwise run it on the default paths.
fn known(args: &[String]) -> Result<(), String> {
    let mut rest = args;
    if let Some(first) = rest.first().filter(|a| matches!(a.as_str(), "cameras" | "bench")) {
        if first == "cameras" && rest.len() > 1 {
            return Err(format!("`cameras` takes no arguments, and was given {:?}", &rest[1..]));
        }
        rest = &rest[1..];
    }
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--onnxruntime" | "--models" | "--coreml" => i += 2,
            other => return Err(format!("{other:?} is not an argument this program takes (it takes `cameras`, `bench`, --onnxruntime, --models and --coreml)")),
        }
    }
    Ok(())
}

/// Where ONNX Runtime's library, the ONNX models and the Core ML models are: as named, else as
/// the package lays them out.
fn files(args: &[String]) -> Result<(Files, PathBuf), String> {
    let named = |flag: &str| args.iter().position(|a| a == flag).map(|i| args.get(i + 1).map(PathBuf::from).ok_or_else(|| format!("{flag} names nothing"))).transpose();
    let beside = || -> Result<PathBuf, String> {
        let exe = std::env::current_exe().map_err(|e| format!("this program's own path could not be found: {e}"))?;
        exe.parent().map(PathBuf::from).ok_or_else(|| String::from("this program has no folder"))
    };
    let library = if cfg!(target_os = "windows") {
        "onnxruntime.dll"
    } else if cfg!(target_os = "macos") {
        "libonnxruntime.dylib"
    } else {
        "libonnxruntime.so"
    };
    let onnxruntime = match named("--onnxruntime")? {
        Some(path) => path,
        None => beside()?.join(library),
    };
    let models = match named("--models")? {
        Some(path) => path,
        None => beside()?.join("..").join("models"),
    };
    let coreml = match named("--coreml")? {
        Some(path) => path,
        None => beside()?,
    };
    Ok((Files { onnxruntime, models }, coreml))
}

/// The CPU time this process has taken, all its threads', in nanoseconds; None where it is not
/// read. (What the Neural Engine does for it is the system's service's, not counted here.)
fn cpu_ns() -> Option<i64> {
    #[cfg(all(any(target_os = "macos", target_os = "linux"), target_pointer_width = "64"))]
    {
        #[repr(C)]
        struct Timespec {
            sec: i64,
            nsec: i64,
        }
        extern "C" {
            fn clock_gettime(clock: i32, t: *mut Timespec) -> i32;
        }
        const CLOCK_PROCESS_CPUTIME_ID: i32 = if cfg!(target_os = "macos") { 12 } else { 2 };
        let mut t = Timespec { sec: 0, nsec: 0 };
        // SAFETY: it writes a timespec, two 64-bit numbers on these systems, to the place given.
        if unsafe { clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &mut t) } == 0 {
            return Some(t.sec * 1_000_000_000 + t.nsec);
        }
    }
    None
}

/// `read` run at a camera's pace for 5 s after ten unmeasured: the median and slowest of the
/// times, and the CPU time a read took, for a line of `bench`.
fn timed(mut read: impl FnMut() -> Result<(), String>) -> Result<String, String> {
    for _ in 0..10 {
        read()?;
    }
    let mut times = Vec::new();
    let cpu = cpu_ns();
    let began = std::time::Instant::now();
    let mut due = began;
    while began.elapsed().as_secs() < 5 {
        let t = std::time::Instant::now();
        read()?;
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        due += std::time::Duration::from_micros(33_333);
        match due.checked_duration_since(std::time::Instant::now()) {
            Some(wait) => std::thread::sleep(wait),
            None => due = std::time::Instant::now(),
        }
    }
    let cpu = cpu.zip(cpu_ns()).map(|(a, b)| format!("; the process's CPU {:.1} ms a read", ms(b - a) / times.len() as f64)).unwrap_or_default();
    times.sort_by(f64::total_cmp);
    let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
    Ok(format!("{} times in 5 s: median {:.1} ms, 90th percentile {:.1}, 99th {:.1}, slowest {:.1}{cpu}", times.len(), at(0.5), at(0.9), at(0.99), at(1.0)))
}

/// `count` inputs of `len` values in [low, high], each a different pattern.
fn patterns(count: usize, len: usize, low: f32, high: f32) -> Vec<Vec<f32>> {
    (0..count).map(|k| (0..len).map(|i| low + (high - low) * ((i * 31 + k * 7) % 255) as f32 / 255.0).collect()).collect()
}

/// How far apart two reads' values are, at most.
fn apart(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

/// How long each net takes on this machine, read at a camera's pace: the pose net over a camera
/// frame's reads, then the lane's localizer and landmark net, each where HEADSHOT_COREML puts
/// it; and, for a net on Core ML, how far its reads are from ONNX Runtime's CPU's.
fn bench(files: &Files, coreml: &std::path::Path) -> Result<(), String> {
    priority::first();
    let backend = Backend::from_env()?;
    let loading = std::time::Instant::now();
    let (mut nets, pose_net, landmark_net) = Nets::load(files, coreml, backend, priority::first)?;
    // (As the tracker's frame loop: in real time where its nets are on the Neural Engine.)
    if priority::on_neural_engine(&[&pose_net, &landmark_net]) {
        priority::realtime();
    }
    println!("the pose net on {pose_net}, loaded in {:.0} ms", loading.elapsed().as_secs_f64() * 1000.0);
    let reads = PoseReads::default().per_frame();
    let inputs = patterns(reads, INPUT * INPUT, -1.0, 1.0);
    let refs: Vec<&[f32]> = inputs.iter().map(Vec::as_slice).collect();
    let times = timed(|| block_on(nets.pose(&refs)).map(drop).map_err(|e| e.to_string()))?;
    println!("a camera frame's {reads} pose reads, {times}");
    let one = std::time::Instant::now();
    block_on(nets.pose(&refs[..1])).map_err(|e| e.to_string())?;
    println!("a single read: {:.1} ms", one.elapsed().as_secs_f64() * 1000.0);
    // (What is read on the CPU is not read in real time.)
    priority::ordinary();
    priority::first();
    if !matches!(nets, Nets::Cpu(_)) {
        // How far its reads are from the CPU's (whose pose net is the int8 one).
        let mut cpu = headshot_ort::FrameNets::load(files).map_err(|e| e.to_string())?;
        let (want, got) = (block_on(cpu.pose(&refs)).map_err(|e| e.to_string())?, block_on(nets.pose(&refs)).map_err(|e| e.to_string())?);
        let off = |f: fn(&headshot::nets::PoseRead) -> Vec<f32>| want.iter().zip(&got).map(|(w, g)| apart(&f(w), &f(g))).fold(0.0f32, f32::max);
        println!("its reads against the CPU's: position and size within {:.4}, quaternion parts within {:.4}", off(|r| r.pos_size.to_vec()), off(|r| r.quat.to_vec()));
    }
    drop(nets);

    // The lane's nets, on the thread's priority the lane runs at.
    let loading = std::time::Instant::now();
    let (mut lane, localizer, landmark_net) = LaneNets::load(files, coreml, backend, priority::first)?;
    if priority::on_neural_engine(&[&localizer, &landmark_net]) {
        priority::realtime();
    }
    println!("the localizer on {localizer} and the landmark net on {landmark_net}, loaded in {:.0} ms", loading.elapsed().as_secs_f64() * 1000.0);
    let frames = patterns(4, LOC_W * LOC_H, -0.5, 0.5);
    let crops = patterns(4, INPUT * INPUT, -1.0, 1.0);
    let mut k = 0;
    let times = timed(|| {
        k += 1;
        block_on(lane.localizer(&frames[k % frames.len()])).map(drop).map_err(|e| e.to_string())
    })?;
    println!("a localizer read, {times}");
    let times = timed(|| {
        k += 1;
        block_on(lane.landmark_visibility(&crops[k % crops.len()])).map(drop).map_err(|e| e.to_string())
    })?;
    println!("a landmark read, {times}");
    priority::ordinary();
    priority::first();
    if localizer != "cpu" || landmark_net != "cpu" {
        let mut cpu = headshot_ort::LaneNets::load(files).map_err(|e| e.to_string())?;
        let (mut logit, mut corner, mut vis, mut mean) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for (frame, crop) in frames.iter().zip(&crops) {
            let (want, got) = (block_on(cpu.localizer(frame)).map_err(|e| e.to_string())?, block_on(lane.localizer(frame)).map_err(|e| e.to_string())?);
            logit = logit.max((want[0] - got[0]).abs());
            corner = corner.max(apart(&want[1..], &got[1..]));
            let (want, got) = (block_on(cpu.landmark_visibility(crop)).map_err(|e| e.to_string())?, block_on(lane.landmark_visibility(crop)).map_err(|e| e.to_string())?);
            vis = vis.max(apart(&want, &got));
            let m = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
            mean = mean.max((m(&want) - m(&got)).abs());
        }
        println!(
            "their reads against the CPU's: the localizer's logit within {logit:.4} and box corners within {corner:.4} (of [-1, 1]: {:.2} px of its {LOC_W}); a landmark's visibility within {vis:.4}, their mean within {mean:.4}",
            corner * LOC_W as f32 / 2.0
        );
    }
    Ok(())
}

/// How long the first tracking runs before the memory it has come to hold is kept (see [`resident`]).
const KEEP_TRACKING_AFTER_NS: i64 = 2_000_000_000;

/// The app's end of the session: each thing the session says, a line of JSON to standard output.
struct Lines {
    /// When the camera started, until the memory tracking has come to hold is kept (see [`resident`]), once in the
    /// program's life: two seconds into the first tracking that lasts that long.
    keep_tracking_at: Option<i64>,
    kept_tracking: bool,
    /// Whether the camera's tilt is measured (HEADSHOT_CAMERA_TILT), for the ready line.
    camera_tilt: bool,
    /// The recenter missed with no frame to say so, by when it was asked for: the next frame's line says it.
    missed: Option<i64>,
    /// When the app last asked for a recenter: one missed before another was asked for is not told of.
    recenter_asked: Arc<AtomicI64>,
}

impl Out for Lines {
    fn ready(&mut self, ready: &Ready) {
        resident::keep("with its nets loaded");
        say(json!({ "type": "ready", "version": env!("CARGO_PKG_VERSION"), "poseNet": ready.pose_net, "localizer": ready.localizer, "landmarkNet": ready.landmark_net, "laneLandmarkNet": ready.lane_landmark_net, "cameraTilt": self.camera_tilt }));
    }

    fn cameras(&mut self, cameras: Result<Vec<CameraInfo>, String>) {
        match cameras {
            Ok(cameras) => say(json!({ "type": "cameras", "cameras": cameras })),
            Err(why) => say(json!({ "type": "cameras", "error": why })),
        }
    }

    fn started(&mut self, opened: &Opened) {
        if !self.kept_tracking {
            self.keep_tracking_at = Some(now_ns() + KEEP_TRACKING_AFTER_NS);
        }
        say(json!({ "type": "started", "camera": opened.info, "width": opened.format.width, "height": opened.format.height, "fps": opened.format.fps }));
    }

    fn start_failed(&mut self, why: String) {
        say(json!({ "type": "start-failed", "message": why }));
    }

    fn frame(&mut self, frame: &FrameReport) {
        if self.keep_tracking_at.is_some_and(|at| frame.now_ns > at) {
            resident::keep("tracking");
            (self.keep_tracking_at, self.kept_tracking) = (None, true);
        }
        let mut status = serde_json::to_value(frame.status).expect("the status is plain data");
        status["camera_hz"] = json!(frame.camera_hz);
        status["behind"] = json!(frame.behind);
        status["late_frames"] = json!(frame.late_frames);
        status["late_poses"] = json!(frame.late_poses);
        status["camera_age_ms"] = json!(frame.camera_age_ms);
        status["write_most_ms"] = json!(WRITE_MOST_US.swap(0, Ordering::Relaxed) as f64 / 1000.0);
        let mut line = frame_line(frame.published, frame.read, frame.tracking, status, ms(frame.now_ns));
        let missed = self.missed.take().is_some_and(|pressed_ns| self.recenter_asked.load(Ordering::SeqCst) <= pressed_ns);
        if missed && frame.published.centre().is_none() {
            line["centre"] = json!("missed");
        }
        say(line);
    }

    fn recenter_missed(&mut self, pressed_ns: i64) {
        self.missed = Some(pressed_ns);
    }

    fn centre_set(&mut self) {
        say(json!({ "type": "centre-set" }));
    }

    fn centre_refused(&mut self, why: String) {
        say(json!({ "type": "centre-refused", "message": why }));
    }

    fn ended(&mut self, why: String) {
        // (The camera let go before two seconds of tracking: they are counted again from its next start.)
        self.keep_tracking_at = None;
        say(json!({ "type": "ended", "message": why }));
    }

    fn error(&mut self, why: String) {
        say(json!({ "type": "error", "message": why }));
    }

    fn camera_tilt(&mut self, tilt: &CameraTilt) {
        say(camera_tilt_line(Ok(tilt)));
    }

    fn camera_tilt_measuring(&mut self) {
        say(json!({ "type": "camera-tilt-measuring" }));
    }

    fn camera_tilt_failed(&mut self, why: String) {
        say(camera_tilt_line(Err(&why)));
    }
}

/// A stop read, or the input closed. While the camera opens (the player may be looking at the system's question of
/// whether the app may use it), the program ends at once.
fn stopping(session: &Session) {
    if session.stop() {
        std::process::exit(0);
    }
}

/// Reads the app's commands from standard input on a thread of its own, each sent to the session.
fn read_commands(session: Session, recenter_asked: Arc<AtomicI64>) -> Result<(), String> {
    std::thread::Builder::new()
        .name("headshot-commands".into())
        .spawn(move || {
            // Lines are read as bytes: one that is not UTF-8 is an error line to the app, as any other line that is no
            // command, not the end of the program.
            for line in std::io::stdin().lock().split(b'\n') {
                let line = line.unwrap_or_else(|e| {
                    eprintln!("headshot-tracker: reading a command: {e}");
                    std::process::exit(1);
                });
                if line.trim_ascii().is_empty() {
                    continue;
                }
                match serde_json::from_slice::<Command>(&line).map(Command::into_host) {
                    Ok(Some(command)) => {
                        if matches!(command, headshot_host::Command::Recenter) {
                            recenter_asked.store(now_ns(), Ordering::SeqCst);
                        }
                        session.send(command);
                    }
                    Ok(None) => return stopping(&session),
                    Err(e) => session.unread(format!("a line that is no command ({e}): {}", String::from_utf8_lossy(&line))),
                }
            }
            stopping(&session);
        })
        .map_err(|e| format!("starting the thread that reads commands: {e}"))?;
    Ok(())
}

fn run(files: Files, coreml: PathBuf) -> Result<(), String> {
    if !camera::SUPPORTED {
        return Err(format!("this build of the tracker does not open the camera on {} yet: it does on macOS and Windows", std::env::consts::OS));
    }
    let config = Config { files, coreml, backend: Backend::from_env()?, priority: true, fov_deg: None, pose_reads: PoseReads::default(), camera_tilt: camera_tilt_from_env()? };
    // (The process is the tracker's alone.)
    camera::raise_capture_queues();
    let (session, inbox) = headshot_host::session();
    let recenter_asked = Arc::new(AtomicI64::new(0));
    read_commands(session, recenter_asked.clone())?;
    headshot_host::run(&config, inbox, &mut Lines { keep_tracking_at: None, kept_tracking: false, camera_tilt: config.camera_tilt, missed: None, recenter_asked })
}

/// HEADSHOT_CAMERA_TILT=off leaves the camera's tilt unmeasured; unset or empty, it is measured.
fn camera_tilt_from_env() -> Result<bool, String> {
    match std::env::var("HEADSHOT_CAMERA_TILT") {
        Err(std::env::VarError::NotPresent) => Ok(headshot::camera_tilt::MEASURED_BY_DEFAULT),
        Ok(value) if value.is_empty() => Ok(headshot::camera_tilt::MEASURED_BY_DEFAULT),
        Ok(value) if value == "on" => Ok(true),
        Ok(value) if value == "off" => Ok(false),
        Ok(value) => Err(format!("HEADSHOT_CAMERA_TILT={value}: it is on or off")),
        Err(std::env::VarError::NotUnicode(value)) => Err(format!("HEADSHOT_CAMERA_TILT={value:?}: it is on or off")),
    }
}

fn main() {
    // A panic on any thread also goes to the app as an error line, which an app reads where it
    // does not read standard error. Not through say, whose line buffer the panicking thread may
    // be borrowing. The panic is on standard error already and goes on whatever this write does.
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(info);
        let mut line = json!({ "type": "error", "message": format!("headshot-tracker panicked: {info}") }).to_string();
        line.push('\n');
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(line.as_bytes()).and_then(|()| out.flush());
    }));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = known(&args).and_then(|()| match args.first().map(String::as_str) {
        Some("cameras") => camera::list().map(|cameras| println!("{}", json!(cameras))),
        Some("bench") => files(&args).and_then(|(files, coreml)| bench(&files, &coreml)),
        _ => files(&args).and_then(|(files, coreml)| run(files, coreml)),
    });
    if let Err(why) = done {
        // (To standard error first: with the app gone, say ends the program.)
        eprintln!("headshot-tracker: {why}");
        say(json!({ "type": "error", "message": why }));
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commands_are_read_as_the_package_writes_them() {
        let read = |line: &str| serde_json::from_str::<Command>(line);
        assert!(matches!(read(r#"{"type":"cameras"}"#), Ok(Command::Cameras)));
        assert!(matches!(read(r#"{"type":"start","cameraId":null}"#), Ok(Command::Start { camera_id: None })));
        assert!(matches!(read(r#"{"type":"start","cameraId":"abc"}"#), Ok(Command::Start { camera_id: Some(id) }) if id == "abc"));
        assert!(matches!(read(r#"{"type":"recenter"}"#), Ok(Command::Recenter)));
        assert!(matches!(read(r#"{"type":"centre","centre":"{}"}"#), Ok(Command::Centre { centre }) if centre == "{}"));
        assert!(matches!(read(r#"{"type":"fov","fovDeg":61.5}"#), Ok(Command::Fov { fov_deg }) if fov_deg == 61.5));
        assert!(matches!(
            read(r#"{"type":"smoothing","filter":"headlock","amount":0.75,"headlockMoves":0,"afterHeadlock":0.5}"#),
            Ok(Command::Smoothing { filter, amount, headlock_moves, after_headlock, after_headlock_filter: None }) if filter == "headlock" && amount == 0.75 && headlock_moves == 0.0 && after_headlock == 0.5
        ));
        assert!(matches!(
            read(r#"{"type":"smoothing","filter":"headlock","amount":0.75,"headlockMoves":0,"afterHeadlock":0.75,"afterHeadlockFilter":"accela"}"#),
            Ok(Command::Smoothing { after_headlock_filter: Some(f), .. }) if f == "accela"
        ));
        // (The old names of Headlock and its fields.)
        assert!(matches!(
            read(r#"{"type":"smoothing","filter":"hold","amount":0.75,"holdMoves":0.1,"afterHold":0.5,"afterHoldFilter":"accela"}"#),
            Ok(Command::Smoothing { headlock_moves, after_headlock, after_headlock_filter: Some(f), .. }) if headlock_moves == 0.1 && after_headlock == 0.5 && f == "accela"
        ));
        for (name, reads) in [("one", PoseReads::One), ("two", PoseReads::Two), ("four", PoseReads::Four), ("spread", PoseReads::Spread), ("all", PoseReads::All)] {
            assert!(matches!(read(&format!(r#"{{"type":"pose-reads","reads":"{name}"}}"#)), Ok(Command::PoseReads { reads: named }) if named == reads), "{name}");
        }
        assert!(matches!(read(r#"{"type":"camera-tilt","measure":false}"#), Ok(Command::CameraTilt { measure: false })));
        assert!(matches!(read(r#"{"type":"camera-tilt","measure":true}"#).map(Command::into_host), Ok(Some(headshot_host::Command::CameraTilt(true)))));
        assert!(read(r#"{"type":"camera-tilt"}"#).is_err());
        assert!(matches!(read(r#"{"type":"stop"}"#), Ok(Command::Stop)));
        assert!(read(r#"{"type":"open","path":"/etc/passwd"}"#).is_err());
        assert!(read("not json").is_err());
    }

    #[test]
    fn pose_reads_of_a_name_the_tracker_does_not_know_are_no_command() {
        let read = |line: &str| serde_json::from_str::<Command>(line).map(Command::into_host);
        assert!(matches!(read(r#"{"type":"pose-reads","reads":"all"}"#), Ok(Some(headshot_host::Command::PoseReads(PoseReads::All)))));
        let refused = read(r#"{"type":"pose-reads","reads":"nineteen"}"#).unwrap_err().to_string();
        assert!(refused.contains(r#"no pose reads called "nineteen""#), "{refused}");
        for line in [r#"{"type":"pose-reads"}"#, r#"{"type":"pose-reads","reads":19}"#, r#"{"type":"pose-reads","reads":"All"}"#] {
            assert!(read(line).is_err(), "{line}");
        }
    }

    #[test]
    fn the_files_are_as_named_or_as_the_package_lays_them_out() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (named, coreml) = files(&args(&["--onnxruntime", "/a/lib", "--models", "/b", "--coreml", "/c"])).unwrap();
        assert_eq!((named.onnxruntime, named.models, coreml), (PathBuf::from("/a/lib"), PathBuf::from("/b"), PathBuf::from("/c")));
        let (beside, coreml) = files(&[]).unwrap();
        let folder = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
        assert_eq!(beside.onnxruntime.parent(), Some(folder.as_path()));
        assert_eq!(beside.models, folder.join("..").join("models"));
        assert_eq!(coreml, folder);
        assert!(files(&args(&["--models"])).unwrap_err().contains("--models"));
    }

    #[test]
    fn an_argument_the_program_does_not_take_is_refused() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for good in [&[][..], &["cameras"], &["bench"], &["--onnxruntime", "/a", "--models", "/b"], &["bench", "--coreml", "/c"]] {
            assert_eq!(known(&args(good)), Ok(()), "{good:?}");
        }
        assert!(known(&args(&["--model", "/x"])).unwrap_err().contains("--model"));
        assert!(known(&args(&["camera"])).unwrap_err().contains("camera"));
        assert!(known(&args(&["--models", "/b", "extra"])).unwrap_err().contains("extra"));
        assert!(known(&args(&["cameras", "--models", "/b"])).unwrap_err().contains("cameras"));
    }
}
