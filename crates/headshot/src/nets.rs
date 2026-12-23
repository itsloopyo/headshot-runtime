// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The three Headshot nets as the tracker asks for them. The host runs them: on ONNX Runtime
//! natively, on onnxruntime-web in a browser. Each read is awaited, so a host whose inference
//! is asynchronous answers through the same tracker as one whose answers are ready at once.
//!
//! The localizer finds the head in the frame, the pose net reads position, size and rotation
//! off a 129x129 crop, and the landmark net's mean visibility says whether a crop holds a face
//! at all.

#![allow(async_fn_in_trait)]

/// Under the models folder, beside their licence (the Headshot Model Licence).
pub const LOCALIZER_MODEL: &str = "headshot/head-localizer.onnx";
pub const POSE_MODEL: &str = "headshot/pose-c5-int8conv.onnx";
pub const LANDMARK_MODEL: &str = "headshot/head-landmarks.onnx";

/// The localizer's input, fixed by the model.
pub const LOC_W: usize = 288;
pub const LOC_H: usize = 224;
/// The landmark net's landmarks.
pub const LANDMARKS: usize = 68;

#[derive(Debug, Clone, thiserror::Error)]
#[error("running {model}: {message}")]
pub struct Error {
    pub model: &'static str,
    pub message: String,
}

/// One pose net read: pos_size is [dx, dy, dsize] in half-patch units (dsize is half the
/// head's vertical extent), quat is (x, y, z, w).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PoseRead {
    pub pos_size: [f32; 3],
    pub quat: [f32; 4],
}

/// The landmark net, used only for the visibility of its 68 landmarks: a chair has no facial
/// geometry to be visible.
pub trait Landmarks {
    /// The visibility of each landmark on one 129x129 contract input.
    async fn landmark_visibility(&mut self, input: &[f32]) -> Result<[f32; LANDMARKS], Error>;
}

/// The nets the frame loop reads every frame through.
pub trait PoseNets: Landmarks {
    /// The pose net on each 129x129 contract input, answered in the same order. The reads are
    /// independent, so a host may run them at once or as one batch.
    async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, Error>;
}

/// The nets the localizer lane reads through.
pub trait LocalizerNets: Landmarks {
    /// The raw [logit, x0, y0, x1, y1] on one 288x224 letterboxed frame, box corners in
    /// [-1, 1] of the letterboxed canvas.
    async fn localizer(&mut self, input: &[f32]) -> Result<[f32; 5], Error>;
}

/// The landmark net's mean visibility, summed in the order the net gives it.
pub(crate) async fn mean_visibility(net: &mut impl Landmarks, input: &[f32]) -> Result<f32, Error> {
    let v = net.landmark_visibility(input).await?;
    Ok(v.iter().sum::<f32>() / v.len() as f32)
}

/// Reads each net once on a blank input, `pose_reads` pose reads at once, so the first frame
/// does not wait on what a first read sets up: for a host to run before it says it is ready.
pub async fn warm(frame: &mut impl PoseNets, lane: &mut impl LocalizerNets, pose_reads: usize) -> Result<(), Error> {
    let blank = vec![0.0f32; crate::preprocess::INPUT * crate::preprocess::INPUT];
    frame.pose(&vec![blank.as_slice(); pose_reads]).await?;
    frame.landmark_visibility(&blank).await?;
    lane.localizer(&vec![0.0f32; LOC_W * LOC_H]).await?;
    lane.landmark_visibility(&blank).await?;
    Ok(())
}
