// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

//! The tracker's nets: on macOS each on Core ML's Neural Engine where its model loads
//! (coreml.rs), else on ONNX Runtime's CPU (headshot-ort). The frame loop's are the pose net and
//! a landmark net ([`Nets`]); the lane's the localizer and a landmark net of its own ([`LaneNets`]).

use std::path::Path;

use headshot::nets::{self, Landmarks, LocalizerNets, PoseNets, PoseRead, LANDMARKS};
use headshot_ort::{Files, FrameNets, LandmarkSession, LoadError, LocalizerSession};

use crate::coreml::{CoreMlLandmarks, CoreMlLocalizer, CoreMlPose, Units};
use crate::Backend;

/// A backend's name for a person to read: `core-ml-neuralengine` and so on.
fn named(units: Units) -> String {
    format!("core-ml-{units:?}").to_lowercase()
}

/// A net that reads on Core ML where its model loads, else on ONNX Runtime's CPU; and on the
/// CPU from the first read Core ML fails (the Neural Engine's service gone, say), which it reads
/// again there, as that read's error would end the tracking.
enum OnCoreMl<M, C> {
    Cpu(C),
    /// With what the CPU's net is loaded from, should a read on Core ML fail, and what the thread
    /// it then reads on is put at (priority::first, or nothing with priority off).
    CoreMl { net: M, files: Files, start: fn() },
}

impl<M, C> OnCoreMl<M, C> {
    /// Core ML's net from `folder` with `coreml`, else the CPU's with `cpu`; where Core ML's
    /// does not load, why goes to standard error. With which reads, for a person to read.
    fn load(what: &str, files: &Files, folder: &Path, backend: Backend, start: fn(), coreml: impl FnOnce(&Path, Units) -> Result<M, String>, cpu: impl FnOnce(&Files) -> Result<C, LoadError>) -> Result<(Self, String), String> {
        if let Some(units) = Units::from_backend(backend) {
            match coreml(folder, units) {
                Ok(net) => return Ok((OnCoreMl::CoreMl { net, files: files.clone(), start }, named(units))),
                Err(why) => eprintln!("headshot-tracker: {what} reads on the CPU, as Core ML's did not load: {why}"),
            }
        }
        Ok((OnCoreMl::Cpu(cpu(files).map_err(|e| e.to_string())?), String::from("cpu")))
    }

    /// A read: with `coreml` on Core ML's net, or `on_cpu` on the CPU's (loaded with `cpu`).
    fn read<T>(&mut self, what: &'static str, coreml: impl FnOnce(&mut M) -> Result<T, nets::Error>, cpu: impl FnOnce(&Files) -> Result<C, LoadError>, on_cpu: impl Fn(&mut C) -> Result<T, nets::Error>) -> Result<T, nets::Error> {
        match self {
            OnCoreMl::Cpu(c) => on_cpu(c),
            OnCoreMl::CoreMl { net, files, start } => match coreml(net) {
                Ok(v) => Ok(v),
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
    CoreMl { pose: CoreMlPose, landmarks: LandmarkNet, files: Files, start: fn() },
}

impl Nets {
    /// The nets, with which runs the pose net and which the landmark net, for a person to read.
    /// Core ML's models are looked for in `coreml` where `backend` is Core ML's; where they do not
    /// load, why goes to standard error and the CPU's are taken. `start` is run first on each
    /// thread ONNX Runtime starts, and on the reading thread when it goes over to the CPU.
    pub fn load(files: &Files, coreml: &Path, backend: Backend, start: fn()) -> Result<(Nets, String, String), String> {
        if let Some(units) = Units::from_backend(backend) {
            match CoreMlPose::load(coreml, units) {
                Ok(pose) => {
                    let (landmarks, on) = LandmarkNet::load(files, coreml, backend, start)?;
                    return Ok((Nets::CoreMl { pose, landmarks, files: files.clone(), start }, named(units), on));
                }
                Err(why) => eprintln!("headshot-tracker: the pose net reads on the CPU, as Core ML's did not load: {why}"),
            }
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
            Nets::CoreMl { pose, files, start, .. } => match pose.pose(inputs) {
                Ok(reads) => Ok(reads),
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
