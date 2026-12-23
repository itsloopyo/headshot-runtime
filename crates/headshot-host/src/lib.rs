// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The native tracker's host as a library: the camera, the nets (Core ML on macOS where its
//! models load, else ONNX Runtime's CPU; on iOS Core ML alone), and the loop that reads each frame with the lane on a
//! thread of its own. The tracker program (crates/headshot-native) is a shell over it that speaks
//! JSON lines; the engines' C API (crates/headshot-engine) runs it inside a game's own process.
//!
//! So nothing here acts on the whole process: no exit, no abort, no state shared between
//! sessions but ONNX Runtime's one environment (see headshot-ort), and priorities set only on
//! threads of the host's own.

// (Where it cannot open a camera, what would take the camera's frames is built and not used.)
#![cfg_attr(not(all(feature = "camera", any(target_os = "macos", target_os = "ios", target_os = "windows"))), allow(dead_code))]

pub mod camera;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod coreml;
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
#[path = "no_coreml.rs"]
mod coreml;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod gravity;
mod host;
pub mod nets;
pub mod priority;

pub use headshot::publisher::{FovSource, FovState};
pub use host::{run, session, Command, Config, FrameReport, Inbox, Out, Ready, Session, NO_FRAME_NS};

/// What a panic said.
pub(crate) fn said(panic: &(dyn std::any::Any + Send)) -> String {
    panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_else(|| String::from("a panic"))
}

/// Where the nets read. On macOS the first four are Core ML on those compute units, each net on
/// ONNX Runtime's CPU where its Core ML model does not load; `OnnxRuntime` is the CPU throughout.
/// On iOS they are the same with no ONNX Runtime to go to: a net that does not load on Core ML
/// ends the session with why, and `OnnxRuntime` does not load. Elsewhere every backend is ONNX Runtime's CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    NeuralEngine,
    Gpu,
    All,
    CoreMlCpu,
    OnnxRuntime,
}

impl Backend {
    /// By the names HEADSHOT_COREML takes: ane, gpu, all, cpu, off.
    pub fn from_name(name: &str) -> Result<Backend, String> {
        match name {
            "ane" => Ok(Backend::NeuralEngine),
            "gpu" => Ok(Backend::Gpu),
            "all" => Ok(Backend::All),
            "cpu" => Ok(Backend::CoreMlCpu),
            "off" => Ok(Backend::OnnxRuntime),
            other => Err(format!("a backend called {other:?}: it is ane, gpu, all, cpu or off")),
        }
    }

    /// As HEADSHOT_COREML says, unset or empty the Neural Engine. (A testing switch: a value it
    /// does not name is an error, not guessed at.) Read on macOS only, where there is Core ML.
    pub fn from_env() -> Result<Backend, String> {
        if !cfg!(target_os = "macos") {
            return Ok(Backend::NeuralEngine);
        }
        match std::env::var("HEADSHOT_COREML") {
            Err(std::env::VarError::NotPresent) => Ok(Backend::NeuralEngine),
            Err(std::env::VarError::NotUnicode(value)) => Err(format!("HEADSHOT_COREML={value:?}: it is ane, gpu, all, cpu or off")),
            Ok(value) if value.is_empty() => Ok(Backend::NeuralEngine),
            Ok(value) => Backend::from_name(&value).map_err(|_| format!("HEADSHOT_COREML={value}: it is ane, gpu, all, cpu or off")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Backend;

    #[test]
    fn backends_go_by_the_names_headshot_coreml_takes() {
        for (name, backend) in [("ane", Backend::NeuralEngine), ("gpu", Backend::Gpu), ("all", Backend::All), ("cpu", Backend::CoreMlCpu), ("off", Backend::OnnxRuntime)] {
            assert_eq!(Backend::from_name(name), Ok(backend));
        }
        assert!(Backend::from_name("ANE").unwrap_err().contains("ane, gpu"));
    }
}
