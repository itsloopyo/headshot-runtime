// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Which of a camera's formats to open. The numbers are in
//! packages/headshot/src/camera-format.json, which the browser package reads too, and which
//! apps that open their own camera can take from this repository;
//! tests/data/camera-format-cases.json holds every port of [`choose_format`] to the same
//! answers.
//!
//! Rate before size: a frame every 17 ms keeps the pose fresher than a larger picture every 33.
//! Size still matters at a distance: faces under 32 px are dropped, and a head at couch
//! distance is 40 to 120 px in a 1440-wide frame, so the size is the one closest
//! to the target, not the smallest, and a phone, which is often across the room from a TV, has a
//! larger minimum than a webcam: a 40 px head at 1440 wide is 35 px at 1280.

use std::sync::OnceLock;

use serde::Deserialize;

/// What the camera is: a webcam sits in front of the player, a phone may be across the room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Camera {
    Webcam,
    Phone,
}

/// One of a camera's native formats.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Format {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rule {
    /// The tracker reads up to this many frames a second, so a faster format buys nothing.
    pub max_fps: f64,
    /// A format this far under the fastest counts as the fastest: 59.94 beside 60.
    pub same_rate_fps: f64,
    /// The size wanted at the chosen rate: the closest at or under it, else the closest over.
    pub target_width: u32,
    pub target_height: u32,
    /// A picture smaller than the camera's minimum is passed over for its rate while a larger
    /// one of at least `min_usable_fps` exists.
    pub webcam_min_width: u32,
    pub webcam_min_height: u32,
    pub phone_min_width: u32,
    pub phone_min_height: u32,
    pub min_usable_fps: f64,
}

impl Rule {
    pub fn min_size(&self, camera: Camera) -> (u32, u32) {
        match camera {
            Camera::Webcam => (self.webcam_min_width, self.webcam_min_height),
            Camera::Phone => (self.phone_min_width, self.phone_min_height),
        }
    }
}

pub fn rule() -> &'static Rule {
    static RULE: OnceLock<Rule> = OnceLock::new();
    RULE.get_or_init(|| serde_json::from_str(include_str!("../../../packages/headshot/src/camera-format.json")).expect("camera-format.json holds the rule"))
}

/// Among the formats of at least the camera's minimum size, if any of those reaches the usable rate,
/// those at the fastest rate up to the tracker's; among them the size closest to the target at
/// or under it, else the closest over; then at that size the rate nearest the tracker's, since
/// a camera's shutter is held under its frame time and a faster format only darkens the
/// picture. Where two formats tie, the earlier in the camera's list wins. None for an empty list.
pub fn choose_format(formats: &[Format], camera: Camera) -> Option<usize> {
    let r = rule();
    let (min_width, min_height) = r.min_size(camera);
    let large = |f: &Format| f.width >= min_width && f.height >= min_height;
    let any_large = formats.iter().any(|f| large(f) && f.fps >= r.min_usable_fps);
    let sized: Vec<usize> = (0..formats.len()).filter(|&i| !any_large || large(&formats[i])).collect();
    let rate = |i: usize| formats[i].fps.min(r.max_fps);
    let fastest = sized.iter().map(|&i| rate(i)).max_by(f64::total_cmp)?;
    let eligible: Vec<usize> = sized.into_iter().filter(|&i| rate(i) >= fastest - r.same_rate_fps).collect();
    let target = r.target_width as u64 * r.target_height as u64;
    let area = |i: usize| formats[i].width as u64 * formats[i].height as u64;
    let size = eligible
        .iter()
        .copied()
        .filter(|&i| area(i) <= target)
        .max_by(|&a, &b| area(a).cmp(&area(b)).then(b.cmp(&a)))
        .or_else(|| eligible.iter().copied().min_by_key(|&i| area(i)))?;
    let (w, h) = (formats[size].width, formats[size].height);
    eligible
        .into_iter()
        .filter(|&i| formats[i].width == w && formats[i].height == h)
        .max_by(|&a, &b| rate(a).total_cmp(&rate(b)).then(formats[b].fps.total_cmp(&formats[a].fps)).then(b.cmp(&a)))
}
