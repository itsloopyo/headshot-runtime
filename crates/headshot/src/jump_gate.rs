// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The pose jump gate. The pose net now and then flips 80 to 176 degrees in one
//! frame (a mirror ambiguity), faster than a head can turn. A pose that far from the last
//! accepted one is held back until the net tells a consistent story for `CONFIRM_FRAMES`
//! frames in a row, so a real fast turn passes and a flip-and-return never shows. The jump
//! is measured as the geodesic angle between quaternions, which has no pole. Position is
//! held with rotation, since one bad frame spoils both.

use crate::camera_fov::pose_at_fov;
use crate::pose::Pose;
use crate::quat::{self, geodesic_deg, Quat};

pub(crate) const JUMP_DEG: f64 = 35.0;
const CONSISTENT_DEG: f64 = 35.0;
const CONFIRM_FRAMES: u32 = 3;
/// So output that never agrees with itself cannot freeze tracking for good.
const MAX_HOLD_FRAMES: u32 = 6;

/// The last accepted pose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    pub quat: Quat,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Held {
    /// This pose as captured at `capture_ns`.
    pub fn pose(&self, capture_ns: i64) -> Pose {
        Pose { x: self.x, y: self.y, z: self.z, yaw: self.yaw, pitch: self.pitch, roll: self.roll, quat: self.quat, capture_ns }
    }
}

pub struct JumpGate {
    held: Held,
    has_accepted: bool,
    candidate: Quat,
    held_frames: u32,
    streak: u32,
}

impl Default for JumpGate {
    fn default() -> Self {
        JumpGate {
            held: Held { quat: Quat::IDENTITY, yaw: 0.0, pitch: 0.0, roll: 0.0, x: 0.0, y: 0.0, z: 0.0 },
            has_accepted: false,
            candidate: Quat::IDENTITY,
            held_frames: 0,
            streak: 0,
        }
    }
}

impl JumpGate {
    /// Forgets the accepted pose, so the next one passes untested (a fresh acquisition).
    pub fn reset(&mut self) {
        self.has_accepted = false;
        self.held_frames = 0;
        self.streak = 0;
    }

    /// Moves the accepted pose to another field of view of the camera, for a frame that holds it.
    pub fn move_to_fov(&mut self, from_deg: f64, to_deg: f64) {
        let moved = pose_at_fov(&self.held.pose(0), from_deg, to_deg);
        (self.held.z, self.held.quat) = (moved.z, moved.quat);
        (self.held.yaw, self.held.pitch, self.held.roll) = quat::to_euler_yxz(moved.quat);
    }

    pub fn held(&self) -> &Held {
        &self.held
    }

    /// Whether [`Self::accept`] takes a pose of this rotation at once, without weighing it
    /// as a jump.
    pub fn admits(&self, quat: Quat) -> bool {
        !self.has_accepted || geodesic_deg(quat, self.held.quat) <= JUMP_DEG
    }

    /// Whether this frame's pose is accepted; when it is not, publish [`Self::held`].
    pub fn accept(&mut self, pose: Held) -> bool {
        if self.admits(pose.quat) {
            self.take(pose);
            return true;
        }
        let delta = if self.held_frames == 0 { 0.0 } else { geodesic_deg(pose.quat, self.candidate) };
        self.streak = if self.held_frames == 0 || delta <= CONSISTENT_DEG { self.streak + 1 } else { 1 };
        self.held_frames += 1;
        self.candidate = pose.quat;
        if self.streak >= CONFIRM_FRAMES || self.held_frames >= MAX_HOLD_FRAMES {
            self.take(pose);
            return true;
        }
        false
    }

    fn take(&mut self, pose: Held) {
        self.held = pose;
        self.has_accepted = true;
        self.held_frames = 0;
        self.streak = 0;
    }
}
