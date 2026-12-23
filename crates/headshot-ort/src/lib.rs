// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The Headshot nets on a native ONNX Runtime, loaded from its shared library at run time
//! (onnxruntime.dll, libonnxruntime.so or libonnxruntime.dylib), so one build runs on Windows,
//! Linux and macOS against the runtime the host ships.
//!
//! Every read is answered before it returns, so [`block_on`] drives the tracker's futures.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::OnceLock;
use std::task::{Context, Poll, Waker};
use std::thread::JoinHandle;

use headshot::camera_tilt::{FieldsOwned, TiltNet, TILT_MODEL};
use headshot::nets::{self, Landmarks, LocalizerNets, PoseNets, PoseRead, LANDMARKS, LANDMARK_MODEL, LOCALIZER_MODEL, LOC_H, LOC_W, POSE_MODEL};
use headshot::preprocess::INPUT;
use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::TensorRef;

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("loading ONNX Runtime from {path}: {message}")]
    Runtime { path: PathBuf, message: String },
    #[error("{model}: {message}")]
    Model { model: String, message: String },
}

/// Where the runtime library and the models are.
#[derive(Debug, Clone)]
pub struct Files {
    pub onnxruntime: PathBuf,
    pub models: PathBuf,
}

/// Drives a future whose every await is ready at once, as the tracker's are over these nets.
pub fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("a future over the native nets waited on something"),
    }
}

/// Nanoseconds since the first call, for [`headshot::tracker::Clock`].
pub fn now_ns() -> i64 {
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    EPOCH.get_or_init(std::time::Instant::now).elapsed().as_nanos() as i64
}

/// The library ONNX Runtime was first loaded from, and its environment or why it did not load.
static ENVIRONMENT: OnceLock<(PathBuf, Result<Environment, String>)> = OnceLock::new();

/// The same file, however its path is written, where both can be found.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Loads the runtime library the first time; later calls reuse it. ONNX Runtime has one
/// environment in a process, which outlives every session: a later load from another library
/// is refused, naming both, and a first load that failed is not tried again.
/// Telemetry is turned off, both ways there are. Microsoft's builds from 1.29 send it over the
/// network from their start, which only the environment variable stops, so it is set before the
/// library loads. Their older Windows builds report through Windows event tracing, which ort
/// turns on unless told otherwise.
fn environment(lib: &Path) -> Result<&'static Environment, LoadError> {
    let load = || {
        // (Left alone where it is set: on Unix another thread may be reading the environment.)
        if std::env::var_os("ORT_DISABLE_TELEMETRY").is_none_or(|v| v != "1") {
            std::env::set_var("ORT_DISABLE_TELEMETRY", "1");
        }
        ort::init_from(lib).map_err(|e| e.to_string())?.with_name("headshot").with_telemetry(false).build().map_err(|e| e.to_string())
    };
    let (first, env) = ENVIRONMENT.get_or_init(|| (lib.to_path_buf(), load()));
    let fail = |message: String| LoadError::Runtime { path: lib.to_path_buf(), message };
    if !same_file(first, lib) {
        return Err(fail(match env {
            Ok(_) => format!("ONNX Runtime is loaded once in a process, and this one loaded it from {} already", first.display()),
            Err(why) => format!("ONNX Runtime is tried once in a process, and this one tried {} and it did not load ({why}): it is tried again only in a new one", first.display()),
        }));
    }
    env.as_ref().map_err(|message| fail(format!("{message} (ONNX Runtime is loaded once in a process: it is tried again only in a new one)")))
}

/// ONNX Runtime's pool threads for a session, each running the host's start first.
struct StartedThreads(fn());

impl ort::environment::ThreadManager for StartedThreads {
    type Thread = JoinHandle<()>;

    fn create(&self, work: impl FnOnce() + Send + 'static) -> ort::Result<JoinHandle<()>> {
        let start = self.0;
        std::thread::Builder::new()
            .name("headshot-onnx".into())
            .spawn(move || {
                // (The pool thread runs its work whatever the start did: without it the session would wait on it for
                // ever. A start that panicked has said why on standard error, and the thread runs as it began.)
                let _ = std::panic::catch_unwind(start);
                work();
            })
            .map_err(|e| ort::Error::new(format!("spawning an ONNX Runtime pool thread: {e}")))
    }

    fn join(thread: JoinHandle<()>) -> ort::Result<()> {
        thread.join().map_err(|_| ort::Error::new("an ONNX Runtime pool thread panicked"))
    }
}

/// One session, with the shape and names the tracker relies on checked at load. With a
/// `start`, ONNX Runtime starts its pool threads through [`StartedThreads`].
fn session(files: &Files, model: &str, threads: usize, start: Option<fn()>, inputs: &[(&str, &[i64])], outputs: &[(&str, &[i64])]) -> Result<Session, LoadError> {
    let env = environment(&files.onnxruntime)?;
    let path = files.models.join(model);
    let fail = |message: String| LoadError::Model { model: path.display().to_string(), message };
    let mut builder = Session::builder(env).map_err(|e| fail(e.to_string()))?;
    if let Some(start) = start {
        builder = builder.with_thread_manager(StartedThreads(start)).map_err(|e| fail(e.to_string()))?;
    }
    let session = builder
        .with_optimization_level(GraphOptimizationLevel::All)
        .map_err(|e| fail(e.to_string()))?
        .with_intra_threads(threads)
        .map_err(|e| fail(e.to_string()))?
        .with_inter_threads(1)
        .map_err(|e| fail(e.to_string()))?
        // Workers sleep between frames rather than spinning on cores a game wants.
        .with_config_entry("session.intra_op.allow_spinning", "0")
        .map_err(|e| fail(e.to_string()))?
        .commit_from_file(&path)
        .map_err(|e| fail(e.to_string()))?;
    let check = |kind: &str, have: Vec<(String, Vec<i64>)>, want: &[(&str, &[i64])]| -> Result<(), LoadError> {
        let want: Vec<(String, Vec<i64>)> = want.iter().map(|(n, s)| (n.to_string(), s.to_vec())).collect();
        if have != want {
            return Err(fail(format!("the {kind} are {have:?}, not the {want:?} this tracker was written for")));
        }
        Ok(())
    };
    let shape = |o: &ort::value::Outlet| (o.name().to_string(), o.dtype().tensor_shape().map(|s| s.to_vec()).unwrap_or_default());
    check("inputs", session.inputs().iter().map(shape).collect(), inputs)?;
    check("outputs", session.outputs().iter().map(shape).collect(), outputs)?;
    Ok(session)
}

const NET_INPUT: [i64; 4] = [1, 1, INPUT as i64, INPUT as i64];

fn run_error(model: &'static str, e: impl ToString) -> nets::Error {
    nets::Error { model, message: e.to_string() }
}

fn tensor<'a>(model: &'static str, shape: [i64; 4], data: &'a [f32]) -> Result<TensorRef<'a, f32>, nets::Error> {
    TensorRef::from_array_view((shape, data)).map_err(|e| run_error(model, e))
}

fn extract<'a>(model: &'static str, outputs: &'a ort::session::SessionOutputs, name: &str) -> Result<&'a [f32], nets::Error> {
    let value = outputs.get(name).ok_or_else(|| run_error(model, format!("no output named {name}")))?;
    let (_, data) = value.try_extract_tensor::<f32>().map_err(|e| run_error(model, e))?;
    Ok(data)
}

struct PoseSession(Session);

impl PoseSession {
    fn load(files: &Files, threads: usize, start: Option<fn()>) -> Result<PoseSession, LoadError> {
        Ok(PoseSession(session(files, POSE_MODEL, threads, start, &[("input", &NET_INPUT)], &[("pos_size", &[1, 3]), ("quat", &[1, 4])])?))
    }

    fn run(&mut self, input: &[f32]) -> Result<PoseRead, nets::Error> {
        const M: &str = "the pose net";
        let out = self.0.run(ort::inputs![tensor(M, NET_INPUT, input)?]).map_err(|e| run_error(M, e))?;
        let p = extract(M, &out, "pos_size")?;
        let q = extract(M, &out, "quat")?;
        Ok(PoseRead { pos_size: [p[0], p[1], p[2]], quat: [q[0], q[1], q[2], q[3]] })
    }
}

/// The landmark net alone, on one thread, for a host that reads the pose net another way.
pub struct LandmarkSession(Session);

impl LandmarkSession {
    pub fn load(files: &Files) -> Result<LandmarkSession, LoadError> {
        Ok(LandmarkSession(session(files, LANDMARK_MODEL, 1, None, &[("input", &NET_INPUT)], &[("landmarks", &[1, LANDMARKS as i64, 2]), ("visibility", &[1, LANDMARKS as i64])])?))
    }

    pub fn run(&mut self, input: &[f32]) -> Result<[f32; LANDMARKS], nets::Error> {
        const M: &str = "the landmark net";
        let out = self.0.run(ort::inputs![tensor(M, NET_INPUT, input)?]).map_err(|e| run_error(M, e))?;
        let v = extract(M, &out, "visibility")?;
        Ok(std::array::from_fn(|i| v[i]))
    }
}

type WindowAnswer = (Vec<Vec<f32>>, Result<Vec<PoseRead>, nets::Error>);

/// A pose net reading its share of a batch, on a thread that lives as long as the nets, so a
/// frame never waits on a busy machine to start a thread.
struct WindowWorker {
    jobs: Option<Sender<(Vec<Vec<f32>>, usize)>>,
    answers: Receiver<WindowAnswer>,
    thread: Option<JoinHandle<()>>,
    /// The input buffers, out with the worker while it reads them.
    spare: Vec<Vec<f32>>,
}

impl WindowWorker {
    fn start(mut net: PoseSession, name: &str, start: Option<fn()>) -> WindowWorker {
        let (jobs, rx) = mpsc::channel::<(Vec<Vec<f32>>, usize)>();
        let (tx, answers) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                if let Some(start) = start {
                    start();
                }
                for (inputs, n) in rx {
                    let reads = inputs[..n].iter().map(|input| net.run(input)).collect();
                    tx.send((inputs, reads)).expect("the nets wait for every answer");
                }
            })
            .expect("spawning a pose window thread");
        WindowWorker { jobs: Some(jobs), answers, thread: Some(thread), spare: Vec::new() }
    }

    fn send(&mut self, inputs: &[&[f32]]) {
        let mut bufs = std::mem::take(&mut self.spare);
        bufs.resize_with(bufs.len().max(inputs.len()), Vec::new);
        for (buf, input) in bufs.iter_mut().zip(inputs) {
            buf.clear();
            buf.extend_from_slice(input);
        }
        if self.jobs.as_ref().expect("the worker runs while the nets live").send((bufs, inputs.len())).is_err() {
            self.rethrow();
        }
    }

    fn receive(&mut self) -> Result<Vec<PoseRead>, nets::Error> {
        match self.answers.recv() {
            Ok((bufs, reads)) => {
                self.spare = bufs;
                reads
            }
            Err(_) => self.rethrow(),
        }
    }

    /// The worker hangs up only by panicking; its panic goes on in the caller's thread.
    fn rethrow(&mut self) -> ! {
        let thread = self.thread.take().expect("the worker's thread is joined once");
        std::panic::resume_unwind(thread.join().expect_err("a pose window thread stopped without panicking"))
    }
}

impl Drop for WindowWorker {
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(t) = self.thread.take() {
            t.join().expect("the pose window thread panicked");
        }
    }
}

/// The frame loop's nets: the pose net on two threads, two one-thread pose nets that read a
/// share of each batch beside it, and the landmark net.
pub struct FrameNets {
    pose: PoseSession,
    workers: [WindowWorker; 2],
    landmarks: LandmarkSession,
}

impl FrameNets {
    pub fn load(files: &Files) -> Result<FrameNets, LoadError> {
        FrameNets::load_inner(files, None)
    }

    /// As [`FrameNets::load`], with `start` run first on every thread the nets start: the two
    /// window workers and ONNX Runtime's pool threads. A host raises their priority with it.
    pub fn load_with_thread_start(files: &Files, start: fn()) -> Result<FrameNets, LoadError> {
        FrameNets::load_inner(files, Some(start))
    }

    fn load_inner(files: &Files, start: Option<fn()>) -> Result<FrameNets, LoadError> {
        // A one-thread session runs on its caller's thread and starts none.
        Ok(FrameNets {
            pose: PoseSession::load(files, 2, start)?,
            workers: [
                WindowWorker::start(PoseSession::load(files, 1, None)?, "headshot-pose-a", start),
                WindowWorker::start(PoseSession::load(files, 1, None)?, "headshot-pose-b", start),
            ],
            landmarks: LandmarkSession::load(files)?,
        })
    }
}

impl Landmarks for FrameNets {
    async fn landmark_visibility(&mut self, input: &[f32]) -> Result<[f32; LANDMARKS], nets::Error> {
        self.landmarks.run(input)
    }
}

impl PoseNets for FrameNets {
    /// A batch is split three ways: each worker takes a third of the reads after the first,
    /// and the two-thread net takes the first read and the rest. Of two reads the first worker
    /// takes the second.
    async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, nets::Error> {
        let per = inputs.len() / 3;
        let (a, b) = if per == 0 { (usize::from(inputs.len() == 2), 0) } else { (per, per) };
        if a == 0 {
            return inputs.iter().map(|input| self.pose.run(input)).collect();
        }
        let shares = [1..1 + a, 1 + a..1 + a + b];
        let busy = if b == 0 { 1 } else { 2 };
        for (worker, share) in self.workers.iter_mut().zip(shares.clone()).take(busy) {
            worker.send(&inputs[share]);
        }
        let mut reads = vec![PoseRead { pos_size: [0.0; 3], quat: [0.0; 4] }; inputs.len()];
        let main = (|| {
            reads[0] = self.pose.run(inputs[0])?;
            for k in 1 + a + b..inputs.len() {
                reads[k] = self.pose.run(inputs[k])?;
            }
            Ok(())
        })();
        // Every answer is taken before any error returns, so none is left to be read as the
        // next batch's.
        let mut workers_result = Ok(());
        for (worker, share) in self.workers.iter_mut().zip(shares).take(busy) {
            match worker.receive() {
                Ok(r) => reads[share].copy_from_slice(&r),
                Err(e) => workers_result = workers_result.and(Err(e)),
            }
        }
        workers_result?;
        main?;
        Ok(reads)
    }
}

/// The localizer alone, on one thread, for a host that reads the landmark net another way.
pub struct LocalizerSession(Session);

impl LocalizerSession {
    pub fn load(files: &Files) -> Result<LocalizerSession, LoadError> {
        Ok(LocalizerSession(session(files, LOCALIZER_MODEL, 1, None, &[("x", &[1, 1, LOC_H as i64, LOC_W as i64])], &[("logit_box", &[1, 5])])?))
    }

    pub fn run(&mut self, input: &[f32]) -> Result<[f32; 5], nets::Error> {
        const M: &str = "the localizer";
        let out = self.0.run(ort::inputs![tensor(M, [1, 1, LOC_H as i64, LOC_W as i64], input)?]).map_err(|e| run_error(M, e))?;
        let v = extract(M, &out, "logit_box")?;
        Ok([v[0], v[1], v[2], v[3], v[4]])
    }
}

/// The lane's nets: the localizer and its own landmark net, each on one thread, since they
/// run beside the pose net and the phone measured more than one stealing its cores.
pub struct LaneNets {
    localizer: LocalizerSession,
    landmarks: LandmarkSession,
}

impl LaneNets {
    pub fn load(files: &Files) -> Result<LaneNets, LoadError> {
        Ok(LaneNets { localizer: LocalizerSession::load(files)?, landmarks: LandmarkSession::load(files)? })
    }
}

impl Landmarks for LaneNets {
    async fn landmark_visibility(&mut self, input: &[f32]) -> Result<[f32; LANDMARKS], nets::Error> {
        self.landmarks.run(input)
    }
}

impl LocalizerNets for LaneNets {
    async fn localizer(&mut self, input: &[f32]) -> Result<[f32; 5], nets::Error> {
        self.localizer.run(input)
    }
}

/// The camera tilt net ([`headshot::camera_tilt`]), run once in a while off the frame loop.
pub struct TiltSession(Session);

impl TiltSession {
    pub fn load(files: &Files, threads: usize) -> Result<TiltSession, LoadError> {
        TiltSession::load_inner(files, threads, None)
    }

    /// As [`TiltSession::load`], with `start` run first on every thread the net starts: one fewer than `threads`, as the
    /// thread that runs it is the other.
    pub fn load_with_thread_start(files: &Files, threads: usize, start: fn()) -> Result<TiltSession, LoadError> {
        TiltSession::load_inner(files, threads, Some(start))
    }

    fn load_inner(files: &Files, threads: usize, start: Option<fn()>) -> Result<TiltSession, LoadError> {
        let plane: &[i64] = &[1, -1, -1];
        Ok(TiltSession(session(
            files,
            TILT_MODEL,
            threads,
            start,
            &[("image", &[1, 3, -1, -1])],
            &[("up_field", &[1, 2, -1, -1]), ("up_confidence", plane), ("latitude_field", &[1, 1, -1, -1]), ("latitude_confidence", plane)],
        )?))
    }
}

impl TiltNet for TiltSession {
    async fn tilt_fields(&mut self, input: &[f32], width: usize, height: usize) -> Result<FieldsOwned, nets::Error> {
        const M: &str = "the camera tilt net";
        let shape = [1, 3, height as i64, width as i64];
        let out = self.0.run(ort::inputs![tensor(M, shape, input)?]).map_err(|e| run_error(M, e))?;
        let plane = |name: &str, planes: usize| -> Result<Vec<f32>, nets::Error> {
            let v = extract(M, &out, name)?;
            if v.len() != planes * width * height {
                return Err(run_error(M, format!("{name} holds {} values, not {planes} planes of {width}x{height}", v.len())));
            }
            Ok(v.to_vec())
        };
        Ok(FieldsOwned { up: plane("up_field", 2)?, up_confidence: plane("up_confidence", 1)?, latitude: plane("latitude_field", 1)?, latitude_confidence: plane("latitude_confidence", 1)? })
    }
}
