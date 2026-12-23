// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The tracker's nets: on macOS each on Core ML's Neural Engine where its model loads
//! (coreml.rs), else on ONNX Runtime's CPU (headshot-ort); on iOS on Core ML alone. The frame loop's are the pose net and
//! a landmark net ([`Nets`]); the lane's the localizer and a landmark net of its own ([`LaneNets`]).

use std::path::{Path, PathBuf};

use headshot::nets::{self, Landmarks, LocalizerNets, PoseNets, PoseRead, LANDMARKS};
use headshot_ort::{Files, FrameNets, LandmarkSession, LoadError, LocalizerSession};

use crate::coreml::{CoreMlLandmarks, CoreMlLocalizer, CoreMlPose, Units};
use crate::Backend;

/// A backend's name for a person to read: `core-ml-neuralengine` and so on.
fn named(units: Units) -> String {
    format!("core-ml-{units:?}").to_lowercase()
}

/// Whether there is an ONNX Runtime for a net to read on where Core ML does not. An iPhone or iPad app ships none: there
/// a net that does not load on Core ML is the error, and one whose read fails goes over to Core ML's CPU.
const ONNX_RUNTIME: bool = !cfg!(target_os = "ios");

/// The error for a net Core ML did not load, where there is no ONNX Runtime.
fn no_cpu(what: &str, why: Option<String>) -> String {
    match why {
        Some(why) => format!("{what} did not load on Core ML, and there is no ONNX Runtime on iOS to read it: {why}"),
        None => format!("{what} was asked for on ONNX Runtime, which there is none of on iOS: choose one of Core ML's backends"),
    }
}

/// A net on Core ML, with what loads it again on Core ML's CPU should a read fail where there is no ONNX Runtime (iOS
/// refuses the GPU to an app in the background, say).
pub struct OnUnits<M> {
    net: M,
    units: Units,
    folder: PathBuf,
    load: fn(&Path, Units) -> Result<M, String>,
}

impl<M> OnUnits<M> {
    fn load(folder: &Path, units: Units, load: fn(&Path, Units) -> Result<M, String>) -> Result<OnUnits<M>, String> {
        Ok(OnUnits { net: load(folder, units)?, units, folder: folder.to_path_buf(), load })
    }

    /// Loads the net on Core ML's CPU after a read that failed with `e`, which is the error when it reads there already.
    fn go_to_cpu(&mut self, what: &'static str, e: nets::Error, start: fn()) -> Result<(), nets::Error> {
        let cpu = Units::from_backend(Backend::CoreMlCpu).filter(|cpu| *cpu != self.units);
        let Some(cpu) = cpu else { return Err(e) };
        eprintln!("headshot: {what} reads on Core ML's CPU from now on, as a read failed: {e}");
        // (Not in real time: the thread now works itself. See priority::realtime.)
        crate::priority::ordinary();
        start();
        self.net = (self.load)(&self.folder, cpu).map_err(|le| nets::Error { model: what, message: format!("{e}; and it did not load on Core ML's CPU: {le}") })?;
        self.units = cpu;
        Ok(())
    }
}

/// A net that reads on Core ML where its model loads, else on ONNX Runtime's CPU; and on the
/// CPU from the first read Core ML fails (the Neural Engine's service gone, say), which it reads
/// again there, as that read's error would end the tracking.
enum OnCoreMl<M, C> {
    Cpu(C),
    /// With what the CPU's net is loaded from, should a read on Core ML fail, and what the thread
    /// it then reads on is put at (priority::first, or nothing with priority off).
    CoreMl { on: OnUnits<M>, files: Files, start: fn() },
}

impl<M, C> OnCoreMl<M, C> {
    /// Core ML's net from `folder` with `coreml`, else the CPU's with `cpu`; where Core ML's
    /// does not load, why goes to standard error. With which reads, for a person to read.
    fn load(what: &str, files: &Files, folder: &Path, backend: Backend, start: fn(), coreml: fn(&Path, Units) -> Result<M, String>, cpu: impl FnOnce(&Files) -> Result<C, LoadError>) -> Result<(Self, String), String> {
        if let Some(units) = Units::from_backend(backend) {
            match OnUnits::load(folder, units, coreml) {
                Ok(on) => return Ok((OnCoreMl::CoreMl { on, files: files.clone(), start }, named(units))),
                Err(why) if !ONNX_RUNTIME => return Err(no_cpu(what, Some(why))),
                Err(why) => eprintln!("headshot-tracker: {what} reads on the CPU, as Core ML's did not load: {why}"),
            }
        }
        if !ONNX_RUNTIME {
            return Err(no_cpu(what, None));
        }
        Ok((OnCoreMl::Cpu(cpu(files).map_err(|e| e.to_string())?), String::from("cpu")))
    }

    /// A read: with `coreml` on Core ML's net, or `on_cpu` on the CPU's (loaded with `cpu`).
    fn read<T>(&mut self, what: &'static str, coreml: impl Fn(&mut M) -> Result<T, nets::Error>, cpu: impl FnOnce(&Files) -> Result<C, LoadError>, on_cpu: impl Fn(&mut C) -> Result<T, nets::Error>) -> Result<T, nets::Error> {
        match self {
            OnCoreMl::Cpu(c) => on_cpu(c),
            OnCoreMl::CoreMl { on, files, start } => match coreml(&mut on.net) {
                Ok(v) => Ok(v),
                Err(e) if !ONNX_RUNTIME => {
                    on.go_to_cpu(what, e, *start)?;
                    coreml(&mut on.net)
                }
                Err(e) => {
                    eprintln!("headshot-tracker: {what} reads on the CPU from now on, as a read on Core ML failed: {e}");
                    // (Not in real time: the thread now works itself. See priority::realtime.)
                    crate::priority::ordinary();
                    start();
                    let mut c = cpu(files).map_err(|le| nets::Error { model: what, message: format!("{e}; and the CPU's net did not load: {le}") })?;
                    let v = on_cpu(&mut c);
                    *self = OnCoreMl::Cpu(c);
                    v
                }
            },
        }
    }
}

/// The landmark net, for its visibility.
pub struct LandmarkNet(OnCoreMl<CoreMlLandmarks, LandmarkSession>);

impl LandmarkNet {
    fn load(files: &Files, folder: &Path, backend: Backend, start: fn()) -> Result<(LandmarkNet, String), String> {
        let (net, on) = OnCoreMl::load("the landmark net", files, folder, backend, start, CoreMlLandmarks::load, LandmarkSession::load)?;
        Ok((LandmarkNet(net), on))
    }

    fn run(&mut self, input: &[f32]) -> Result<[f32; LANDMARKS], nets::Error> {
        self.0.read("the landmark net", |n| n.run(input), LandmarkSession::load, |c| c.run(input))
    }
}

pub enum Nets {
    Cpu(FrameNets),
    /// With what the CPU's nets are loaded from, should a pose read on Core ML fail.
    CoreMl { pose: OnUnits<CoreMlPose>, landmarks: LandmarkNet, files: Files, start: fn() },
}

impl Nets {
    /// The nets, with which runs the pose net and which the landmark net, for a person to read.
    /// Core ML's models are looked for in `coreml` where `backend` is Core ML's; where they do not
    /// load, why goes to standard error and the CPU's are taken. `start` is run first on each
    /// thread ONNX Runtime starts, and on the reading thread when it goes over to the CPU.
    pub fn load(files: &Files, coreml: &Path, backend: Backend, start: fn()) -> Result<(Nets, String, String), String> {
        if let Some(units) = Units::from_backend(backend) {
            match OnUnits::load(coreml, units, CoreMlPose::load) {
                Ok(pose) => {
                    let (landmarks, on) = LandmarkNet::load(files, coreml, backend, start)?;
                    return Ok((Nets::CoreMl { pose, landmarks, files: files.clone(), start }, named(units), on));
                }
                Err(why) if !ONNX_RUNTIME => return Err(no_cpu("the pose net", Some(why))),
                Err(why) => eprintln!("headshot-tracker: the pose net reads on the CPU, as Core ML's did not load: {why}"),
            }
        }
        if !ONNX_RUNTIME {
            return Err(no_cpu("the pose net", None));
        }
        Ok((Nets::Cpu(FrameNets::load_with_thread_start(files, start).map_err(|e| e.to_string())?), String::from("cpu"), String::from("cpu")))
    }
}

impl Landmarks for Nets {
    async fn landmark_visibility(&mut self, input: &[f32]) -> Result<[f32; LANDMARKS], nets::Error> {
        match self {
            Nets::Cpu(n) => n.landmark_visibility(input).await,
            Nets::CoreMl { landmarks, .. } => landmarks.run(input),
        }
    }
}

impl PoseNets for Nets {
    async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, nets::Error> {
        match self {
            Nets::Cpu(n) => n.pose(inputs).await,
            Nets::CoreMl { pose, files, start, .. } => match pose.net.pose(inputs) {
                Ok(reads) => Ok(reads),
                Err(e) if !ONNX_RUNTIME => {
                    pose.go_to_cpu("the pose net", e, *start)?;
                    pose.net.pose(inputs)
                }
                // A read Core ML fails (the Neural Engine's service gone, say) would end the
                // tracking: from it on the CPU reads instead, and reads this one again.
                Err(e) => {
                    eprintln!("headshot-tracker: the pose net reads on the CPU from now on, as a read on Core ML failed: {e}");
                    // (Not in real time: the thread now works itself. See priority::realtime.)
                    crate::priority::ordinary();
                    start();
                    let mut cpu = FrameNets::load_with_thread_start(files, *start).map_err(|le| nets::Error { model: "the pose net", message: format!("{e}; and the CPU's nets did not load: {le}") })?;
                    let reads = cpu.pose(inputs).await;
                    *self = Nets::Cpu(cpu);
                    reads
                }
            },
        }
    }
}

/// The lane's nets: the localizer and its own landmark net, each on Core ML where its model
/// loads, else on one thread of ONNX Runtime's CPU (as headshot-ort's LaneNets). Beside a game
/// holding every core, on a hot Mac, the localizer on the CPU went from 2 ms to 100-1700 ms.
pub struct LaneNets {
    localizer: OnCoreMl<CoreMlLocalizer, LocalizerSession>,
    landmarks: LandmarkNet,
}

impl LaneNets {
    /// The nets, with which runs the localizer and which the landmark net, for a person to read.
    /// `start` is run on the lane's thread should it go over to the CPU.
    pub fn load(files: &Files, coreml: &Path, backend: Backend, start: fn()) -> Result<(LaneNets, String, String), String> {
        let (localizer, on) = OnCoreMl::load("the localizer", files, coreml, backend, start, CoreMlLocalizer::load, LocalizerSession::load)?;
        let (landmarks, landmarks_on) = LandmarkNet::load(files, coreml, backend, start)?;
        Ok((LaneNets { localizer, landmarks }, on, landmarks_on))
    }
}

impl Landmarks for LaneNets {
    async fn landmark_visibility(&mut self, input: &[f32]) -> Result<[f32; LANDMARKS], nets::Error> {
        self.landmarks.run(input)
    }
}

impl LocalizerNets for LaneNets {
    async fn localizer(&mut self, input: &[f32]) -> Result<[f32; 5], nets::Error> {
        self.localizer.read("the localizer", |n| n.run(input), LocalizerSession::load, |c| c.run(input))
    }
}

/// The camera tilt net: on ONNX Runtime's CPU, on two threads, the one it starts put after the tracker's others as the
/// calling thread is (priority::later). (On iOS the tilt is the device's: see crate::gravity.)
#[cfg(not(target_os = "ios"))]
pub fn tilt_net(config: &crate::Config) -> Result<headshot_ort::TiltSession, String> {
    let net = if config.priority {
        headshot_ort::TiltSession::load_with_thread_start(&config.files, 2, crate::priority::later)
    } else {
        headshot_ort::TiltSession::load(&config.files, 2)
    };
    net.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(target_os = "macos")]
    fn the_neural_engine_is_named_as_priority_knows_it() {
        // (Real time is given by these names: see priority::realtime.)
        assert!(crate::priority::on_neural_engine(&[&super::named(crate::coreml::Units::NeuralEngine)]));
        assert!(!crate::priority::on_neural_engine(&["core-ml-cpu", "core-ml-neuralengine"]));
        assert!(!crate::priority::on_neural_engine(&["cpu"]));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_frames_pose_model_is_of_the_reads_a_frame_takes() {
        // (Its batch is the model a tracked frame's reads run on in one go: see coreml::BATCHES.)
        assert_eq!(crate::coreml::BATCHES[0], headshot::tracker::PoseReads::default().per_frame());
        assert!(crate::coreml::BATCHES.contains(&1), "the depth crop's single read");
    }
}
