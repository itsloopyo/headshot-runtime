// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

//! The nets on Core ML (macOS and iOS): coreml.m, which this file calls. A camera frame's pose reads
//! (`PoseReads::default()`'s four: the narrow crop and three windows) are one run of a model of
//! that batch on the Neural Engine, and a single read (the upright depth crop) a run of a one-read
//! model; reads of another count are run in the batches these models take. The lane's localizer
//! and landmark net, and the frame's landmark net, read there too, so the tracker leaves the CPU
//! to the app.

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::Path;

use headshot::nets::{self, PoseRead, LANDMARKS, LOC_H, LOC_W};
use headshot::preprocess::INPUT;

extern "C" {
    fn hs_ml_free(s: *mut c_char);
    fn hs_ml_open(path: *const c_char, input: *const c_char, shape: *const u32, outputs: *const *const c_char, count: u32, units: u32, error: *mut *mut c_char) -> *mut c_void;
    fn hs_ml_run(model: *mut c_void, input: *mut f32, outputs: *const *mut f32, widths: *const u32) -> *mut c_char;
    fn hs_ml_close(model: *mut c_void);
}

/// The batches of the pose models tools/coreml_models.py writes (its POSE_BATCHES), the frame's
/// first: as many as a tracked frame reads by default, and one. Where either is missing the pose
/// net reads on ONNX Runtime's CPU (on iOS, which has none, the session ends with why).
pub const BATCHES: [usize; 2] = [4, 1];
/// The localizer's and the landmark net's models, which tools/coreml_models.py writes beside them,
/// in headshot/ under the Core ML folder with the Headshot Model Licence.
pub const LOCALIZER: &str = "headshot/head-localizer.mlpackage";
pub const LANDMARK: &str = "headshot/head-landmarks.mlpackage";

pub fn model_name(batch: usize) -> String {
    format!("headshot/pose-c5-b{batch}.mlpackage")
}

/// Where Core ML runs the nets: the Neural Engine is the default, since a game's drawing holds
/// the GPU and its threads the CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Units {
    NeuralEngine = 0,
    Gpu = 1,
    All = 2,
    Cpu = 3,
}

impl Units {
    /// Where the backend asked for runs the nets on Core ML; None for ONNX Runtime's CPU.
    pub fn from_backend(backend: crate::Backend) -> Option<Units> {
        match backend {
            crate::Backend::NeuralEngine => Some(Units::NeuralEngine),
            crate::Backend::Gpu => Some(Units::Gpu),
            crate::Backend::All => Some(Units::All),
            crate::Backend::CoreMlCpu => Some(Units::Cpu),
            crate::Backend::OnnxRuntime => None,
        }
    }
}

/// A string coreml.m made, taken and freed; None for NULL.
fn take(s: *mut c_char) -> Option<String> {
    if s.is_null() {
        return None;
    }
    // SAFETY: coreml.m hands out NUL-terminated strings from strdup, for hs_ml_free to free.
    unsafe {
        let text = CStr::from_ptr(s).to_string_lossy().into_owned();
        hs_ml_free(s);
        Some(text)
    }
}

/// One Core ML model of a fixed batch, with its input and output buffers.
struct Model {
    handle: *mut c_void,
    batch: usize,
    /// One read's input values.
    read: usize,
    input: Vec<f32>,
    /// Each output's (batch, width) values, in the order opened for.
    outputs: Vec<Vec<f32>>,
    widths: Vec<u32>,
    /// What the net is, for its errors.
    what: &'static str,
}

// SAFETY: an MLModel may be used from any thread, one prediction at a time, which &mut gives.
unsafe impl Send for Model {}

impl Drop for Model {
    fn drop(&mut self) {
        // SAFETY: the handle is from hs_ml_open and closed once.
        unsafe { hs_ml_close(self.handle) }
    }
}

impl Model {
    /// The model at `path`, whose input `input` is `batch` reads of `read` (channels, height,
    /// width), with each of `outputs`, (batch, width), read from it.
    fn open(what: &'static str, path: &Path, input: &str, batch: usize, read: [usize; 3], outputs: &[(&str, usize)], units: Units) -> Result<Model, String> {
        // (An iOS app carries the models compiled, by tools/ios_engine.py.)
        let compiled = path.with_extension("mlmodelc");
        let path = if cfg!(target_os = "ios") { &compiled } else { path };
        let c = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| format!("{}: a path with a NUL in it", path.display()))?;
        let name = CString::new(input).expect("an input name without a NUL");
        let names: Vec<CString> = outputs.iter().map(|(n, _)| CString::new(*n).expect("an output name without a NUL")).collect();
        let pointers: Vec<*const c_char> = names.iter().map(|n| n.as_ptr()).collect();
        let shape = [batch as u32, read[0] as u32, read[1] as u32, read[2] as u32];
        let mut error = std::ptr::null_mut();
        // SAFETY: the strings are NUL-terminated and live through the call, the shape is four
        // sizes, the outputs `count` names, and the error a place for a string.
        let handle = unsafe { hs_ml_open(c.as_ptr(), name.as_ptr(), shape.as_ptr(), pointers.as_ptr(), pointers.len() as u32, units as u32, &mut error) };
        if handle.is_null() {
            return Err(take(error).unwrap_or_else(|| format!("{} did not load", path.display())));
        }
        let n = read.iter().product();
        Ok(Model {
            handle,
            batch,
            read: n,
            input: vec![0.0; batch * n],
            outputs: outputs.iter().map(|(_, w)| vec![0.0; batch * w]).collect(),
            widths: outputs.iter().map(|(_, w)| *w as u32).collect(),
            what,
        })
    }

    /// Reads up to the batch's inputs into the outputs. In a short batch the places after them
    /// hold what they last held, and their reads are let go (each read in a batch is its own).
    fn run(&mut self, inputs: &[&[f32]]) -> Result<(), nets::Error> {
        let n = self.read;
        assert!(!inputs.is_empty() && inputs.len() <= self.batch);
        for (k, input) in inputs.iter().enumerate() {
            if input.len() != n {
                return Err(nets::Error { model: self.what, message: format!("an input of {} values, not {n}", input.len()) });
            }
            self.input[k * n..(k + 1) * n].copy_from_slice(input);
        }
        let outputs: Vec<*mut f32> = self.outputs.iter_mut().map(|o| o.as_mut_ptr()).collect();
        // SAFETY: the buffers are the batch's sizes, which hs_ml_open checked the model takes,
        // and one output buffer and width for each output it was opened for.
        let failed = take(unsafe { hs_ml_run(self.handle, self.input.as_mut_ptr(), outputs.as_ptr(), self.widths.as_ptr()) });
        match failed {
            Some(message) => Err(nets::Error { model: self.what, message }),
            None => Ok(()),
        }
    }

    /// Output `k`'s values for read `read`.
    fn output(&self, k: usize, read: usize) -> &[f32] {
        let w = self.widths[k] as usize;
        &self.outputs[k][read * w..(read + 1) * w]
    }
}

/// The pose net's Core ML models, largest batch first.
pub struct CoreMlPose {
    models: Vec<Model>,
}

impl CoreMlPose {
    /// The models in `folder`, each read once so the first frame does not wait on what a first read sets up.
    pub fn load(folder: &Path, units: Units) -> Result<CoreMlPose, String> {
        let open = |b: usize| Model::open("the pose net on Core ML", &folder.join(model_name(b)), "input", b, [1, INPUT, INPUT], &[("pos_size", 3), ("quat", 4)], units);
        let models = BATCHES.iter().map(|&b| open(b)).collect::<Result<Vec<_>, _>>()?;
        let mut pose = CoreMlPose { models };
        let blank = vec![0.0f32; INPUT * INPUT];
        for b in BATCHES {
            pose.pose(&vec![blank.as_slice(); b]).map_err(|e| e.to_string())?;
        }
        Ok(pose)
    }

    /// Each run takes the smallest model that holds what is left, or the largest.
    pub fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, nets::Error> {
        let mut reads = Vec::with_capacity(inputs.len());
        let mut rest = inputs;
        while !rest.is_empty() {
            let model = match self.models.iter().rposition(|m| m.batch >= rest.len()) {
                Some(i) => &mut self.models[i],
                None => &mut self.models[0],
            };
            let take = rest.len().min(model.batch);
            model.run(&rest[..take])?;
            reads.extend((0..take).map(|k| {
                let (p, q) = (model.output(0, k), model.output(1, k));
                PoseRead { pos_size: std::array::from_fn(|i| p[i]), quat: std::array::from_fn(|i| q[i]) }
            }));
            rest = &rest[take..];
        }
        Ok(reads)
    }
}

/// The localizer's Core ML model: one 288x224 letterboxed frame a read.
pub struct CoreMlLocalizer(Model);

impl CoreMlLocalizer {
    /// The model in `folder`, read once so the first search does not wait on what a first read sets up.
    pub fn load(folder: &Path, units: Units) -> Result<CoreMlLocalizer, String> {
        let mut net = CoreMlLocalizer(Model::open("the localizer on Core ML", &folder.join(LOCALIZER), "x", 1, [1, LOC_H, LOC_W], &[("logit_box", 5)], units)?);
        net.run(&vec![0.0f32; LOC_W * LOC_H]).map_err(|e| e.to_string())?;
        Ok(net)
    }

    pub fn run(&mut self, input: &[f32]) -> Result<[f32; 5], nets::Error> {
        self.0.run(&[input])?;
        let v = self.0.output(0, 0);
        Ok(std::array::from_fn(|i| v[i]))
    }
}

/// The landmark net's Core ML model, of which only the visibility is read: one 129x129 crop a read.
pub struct CoreMlLandmarks(Model);

impl CoreMlLandmarks {
    /// The model in `folder`, read once so the first probe does not wait on what a first read sets up.
    pub fn load(folder: &Path, units: Units) -> Result<CoreMlLandmarks, String> {
        let mut net = CoreMlLandmarks(Model::open("the landmark net on Core ML", &folder.join(LANDMARK), "input", 1, [1, INPUT, INPUT], &[("visibility", LANDMARKS)], units)?);
        net.run(&vec![0.0f32; INPUT * INPUT]).map_err(|e| e.to_string())?;
        Ok(net)
    }

    pub fn run(&mut self, input: &[f32]) -> Result<[f32; LANDMARKS], nets::Error> {
        self.0.run(&[input])?;
        let v = self.0.output(0, 0);
        Ok(std::array::from_fn(|i| v[i]))
    }
}

/// The camera tilt net's Core ML models, one for each input size tools/coreml_models.py writes (its TILT_SIZES), in
/// geocalib/ under the Core ML folder: the one a frame's input needs is loaded with the first such frame. (On macOS the
/// native tracker reads this net on ONNX Runtime's CPU.)
#[cfg(target_os = "ios")]
pub struct CoreMlTilt {
    folder: std::path::PathBuf,
    units: Units,
    loaded: Option<(usize, usize, Model)>,
}

#[cfg(target_os = "ios")]
impl CoreMlTilt {
    /// On the GPU, or the CPU where `backend` is Core ML's CPU: the two the tool checks these models on.
    pub fn new(folder: &Path, backend: crate::Backend) -> CoreMlTilt {
        let units = if backend == crate::Backend::CoreMlCpu { Units::Cpu } else { Units::Gpu };
        CoreMlTilt { folder: folder.to_path_buf(), units, loaded: None }
    }
}

#[cfg(target_os = "ios")]
impl headshot::camera_tilt::TiltNet for CoreMlTilt {
    async fn tilt_fields(&mut self, input: &[f32], width: usize, height: usize) -> Result<headshot::camera_tilt::FieldsOwned, nets::Error> {
        const WHAT: &str = "the camera tilt net on Core ML";
        if !matches!(&self.loaded, Some((w, h, _)) if (*w, *h) == (width, height)) {
            let path = self.folder.join(format!("geocalib/geocalib-pinhole-{width}x{height}.mlmodelc"));
            let fail = |message: String| nets::Error { model: WHAT, message };
            if !path.exists() {
                return Err(fail(format!("there is no tilt net for a {width}x{height} input: {} is missing", path.display())));
            }
            let plane = width * height;
            let outputs = [("up_field", 2 * plane), ("up_confidence", plane), ("latitude_field", plane), ("latitude_confidence", plane)];
            self.loaded = Some((width, height, Model::open(WHAT, &path, "image", 1, [3, height, width], &outputs, self.units).map_err(fail)?));
        }
        let (_, _, model) = self.loaded.as_mut().expect("loaded above");
        model.run(&[input])?;
        let out = |k: usize| model.output(k, 0).to_vec();
        Ok(headshot::camera_tilt::FieldsOwned { up: out(0), up_confidence: out(1), latitude: out(2), latitude_confidence: out(3) })
    }
}
