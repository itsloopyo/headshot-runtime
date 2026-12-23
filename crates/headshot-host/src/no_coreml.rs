// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Core ML where there is none (every system but macOS and iOS): coreml.rs's names, whose models never
//! load and whose switch is always off, so the nets read on ONNX Runtime's CPU.

use std::path::Path;

use headshot::nets::{self, PoseRead, LANDMARKS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Units {}

impl Units {
    pub fn from_backend(_: crate::Backend) -> Option<Units> {
        None
    }
}

pub enum CoreMlPose {}
pub enum CoreMlLocalizer {}
pub enum CoreMlLandmarks {}

impl CoreMlPose {
    pub fn load(_: &Path, units: Units) -> Result<CoreMlPose, String> {
        match units {}
    }

    pub fn pose(&mut self, _: &[&[f32]]) -> Result<Vec<PoseRead>, nets::Error> {
        match *self {}
    }
}

impl CoreMlLocalizer {
    pub fn load(_: &Path, units: Units) -> Result<CoreMlLocalizer, String> {
        match units {}
    }

    pub fn run(&mut self, _: &[f32]) -> Result<[f32; 5], nets::Error> {
        match *self {}
    }
}

impl CoreMlLandmarks {
    pub fn load(_: &Path, units: Units) -> Result<CoreMlLandmarks, String> {
        match units {}
    }

    pub fn run(&mut self, _: &[f32]) -> Result<[f32; LANDMARKS], nets::Error> {
        match *self {}
    }
}
