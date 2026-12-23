// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Head tracking with the Headshot models: 6DoF head pose from a grey camera frame. The
//! tracker runs no threads and reads no clock or file of its own; the host runs the nets
//! ([`nets`]), the localizer lane ([`tracker::Lane`]) and gives the clock, so the same code
//! runs natively and in a browser.

pub mod arkit;
pub mod calibration;
pub mod camera;
pub mod camera_fov;
pub mod camera_tilt;
pub mod coherence;
pub mod fill;
pub mod flow;
pub mod fmath;
pub mod give_way;
pub mod guided;
pub mod handheld;
pub mod headphones;
pub mod headlock;
/// The old names of [`headlock`]'s.
#[deprecated(note = "use headlock")]
pub mod hold {
    pub use crate::headlock::{Headlock as Hold, HeadlockParams as HoldParams, Signals};
}
pub mod jump_gate;
pub mod kept;
pub mod keyed_depth;
mod latency;
pub mod motion;
pub mod nets;
pub mod output;
pub mod pace;
pub mod phone;
pub mod pose;
pub mod preprocess;
pub mod publisher;
pub mod quat;
pub mod rect;
pub mod response;
pub mod roi;
pub mod smoothing;
pub mod steady;
pub mod tile;
pub mod tracker;
