// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

//! A system this program does not yet open the camera on.

use super::{CameraInfo, Opened, Sink};

fn why() -> String {
    format!("this build of the tracker does not open the camera on {} yet: it does on macOS, Windows and 64-bit Linux", std::env::consts::OS)
}

pub struct Camera;

pub fn authorize() -> Result<(), String> {
    Err(why())
}

pub fn list() -> Result<Vec<CameraInfo>, String> {
    Err(why())
}

pub fn open(_id: Option<&str>, _sink: Box<dyn Sink>) -> Result<(Camera, Opened), String> {
    Err(why())
}
