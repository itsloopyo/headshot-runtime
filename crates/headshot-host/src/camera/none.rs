// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! No camera: a system this program does not yet open one on, or a build without the `camera` feature.

use super::{CameraInfo, Opened, Sink};

fn why() -> String {
    if !cfg!(feature = "camera") {
        return String::from("this build has no camera of its own (headshot-host's `camera` feature is off): the app pushes frames in");
    }
    format!("this build of the tracker does not open the camera on {} yet: it does on macOS, Windows and 64-bit Linux", std::env::consts::OS)
}

/// Never made: nothing opens.
pub enum Camera {}

#[cfg(target_os = "ios")]
impl Camera {
    pub fn turn_deg(&self) -> f64 {
        match *self {}
    }

    pub fn is_front(&self) -> bool {
        match *self {}
    }
}

pub fn authorize() -> Result<(), String> {
    Err(why())
}

pub fn list() -> Result<Vec<CameraInfo>, String> {
    Err(why())
}

pub fn open(_id: Option<&str>, _sink: Box<dyn Sink>) -> Result<(Camera, Opened), String> {
    Err(why())
}
