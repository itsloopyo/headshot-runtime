// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Headshot's pose with the net's frame-to-frame noise averaged out where the picture shows
//! the head is not moving.
//!
//! The pose net reads a still head differently every frame: 0.30 degrees of yaw, 0.75 of
//! pitch and 0.27 of roll from frame to frame on the owner's evening recording.
//! A filter that judges motion from the pose itself cannot
//! tell that noise from a small turn until several frames have passed, so it either lags or
//! keeps the noise. The picture can: inside a still head's box it changes by under 0.006
//! ([`crate::motion::image_change`]) and inside a moving one by 0.03 and up, in the frame the
//! move happens.
//!
//! Each axis is a Kalman filter on a position and a velocity, so a steady pan or lean is
//! followed without a standing lag. The head's acceleration is assumed small while the
//! picture is still and grows with the picture's change; a reading further from the
//! prediction than the noise explains (a slow move the picture hardly shows, such as a lean
//! straight at the camera) opens it as a move would. Measured on the recordings with
//! synthetic slow moves added at a still picture: a 10 degree a second pan and a 5 cm a
//! second lean are followed with a mean error under 0.2 degrees and 0.03 cm.

use crate::pose::Pose;
use crate::quat;

/// The net's noise on a still head, one standard deviation a frame: yaw, pitch, roll in
/// degrees, then x, y, z in centimetres (still1.hcr and the still ends of shake1.hcr). Read
/// through five windows; the four diagonal windows added since took the published still-head
/// jitter down by a further 10 to 20%.
const NOISE: [f64; 6] = [0.35, 0.6, 0.3, 0.05, 0.05, 0.05];
/// A still head's acceleration noise, degrees per second to the 1.5.
const STILL_ACCEL: f64 = 0.7;
/// Picture change that counts as still: over the most a still head's box changed.
const STILL_MOTION: f32 = 0.008;
/// Acceleration noise added per unit of picture change past [`STILL_MOTION`]. Higher follows
/// a moving head sooner and carries more of the net's noise as judder: on the owner's
/// recordings 800 judders about as much as Accela at 0.5, 7 to 10 ms behind the pose on a
/// turn, and 3000 judders 30% more for those milliseconds back.
const ACCEL_PER_MOTION: f64 = 800.0;
/// The picture change a reading too far from the prediction is treated as.
const SURPRISE_MOTION: f64 = 0.05;
/// Standard deviations from the prediction past which a reading is a surprise.
const SURPRISE_SIGMA: f64 = 4.5;
/// Centimetres of position per degree, for the acceleration noise of x, y and z.
const CM_PER_DEG: f64 = 0.15;
/// The frame interval assumed for a first step, seconds.
const FIRST_DT_S: f64 = 1.0 / 30.0;

#[derive(Clone, Copy)]
struct Axis {
    x: f64,
    v: f64,
    /// Covariance of (x, v): [xx, xv, vv].
    p: [f64; 3],
}

#[derive(Default)]
pub struct Steady {
    state: Option<([Axis; 6], i64)>,
}

impl Steady {
    pub fn reset(&mut self) {
        self.state = None;
    }

    /// `pose` with its noise filtered, given how much the picture in the head's box changed
    /// since the last frame (NaN when unknown, which starts the filter afresh at `pose`).
    /// Away from the pitch pole only: there the Euler angles are not independent, and the
    /// pose passes through unfiltered.
    pub fn filter(&mut self, pose: &Pose, motion: f32) -> Pose {
        let raw = [pose.yaw, pose.pitch, pose.roll, pose.x, pose.y, pose.z];
        let (axes, last_ns) = match self.state.as_mut() {
            Some(s) if !motion.is_nan() && quat::yxz_pole_fade(pose.quat) >= 1.0 => s,
            _ => {
                self.state = Some((std::array::from_fn(|i| Axis { x: raw[i], v: 0.0, p: [NOISE[i] * NOISE[i], 0.0, 0.0] }), pose.capture_ns));
                return *pose;
            }
        };
        let dt = if pose.capture_ns > *last_ns { (pose.capture_ns - *last_ns) as f64 * 1e-9 } else { FIRST_DT_S };
        *last_ns = pose.capture_ns;
        let moving = (motion - STILL_MOTION).max(0.0) as f64;
        let mut out = [0.0; 6];
        for i in 0..6 {
            let scale = if i < 3 { 1.0 } else { CM_PER_DEG };
            let a = &mut axes[i];
            // Yaw and roll can cross +-180 between frames; the step is taken the short way.
            let reading = if i == 0 || i == 2 { a.x + wrap_deg(raw[i] - a.x) } else { raw[i] };
            let q = (scale * (STILL_ACCEL + ACCEL_PER_MOTION * moving)).powi(2);
            a.x += a.v * dt;
            let [pxx, pxv, pvv] = a.p;
            a.p = [pxx + 2.0 * dt * pxv + dt * dt * pvv + q * dt.powi(3) / 3.0, pxv + dt * pvv + q * dt * dt / 2.0, pvv + q * dt];
            let r = NOISE[i] * NOISE[i];
            let innovation = reading - a.x;
            if innovation * innovation > SURPRISE_SIGMA * SURPRISE_SIGMA * (a.p[0] + r) {
                let q = (scale * ACCEL_PER_MOTION * SURPRISE_MOTION).powi(2);
                a.p = [a.p[0] + q * dt.powi(3) / 3.0, a.p[1] + q * dt * dt / 2.0, a.p[2] + q * dt];
            }
            let s = a.p[0] + r;
            let (kx, kv) = (a.p[0] / s, a.p[1] / s);
            a.x += kx * innovation;
            a.v += kv * innovation;
            let [pxx, pxv, pvv] = a.p;
            a.p = [(1.0 - kx) * pxx, (1.0 - kx) * pxv, pvv - kv * pxv];
            if i == 0 || i == 2 {
                a.x = wrap_deg(a.x);
            }
            out[i] = a.x;
        }
        Pose { yaw: out[0], pitch: out[1], roll: out[2], x: out[3], y: out[4], z: out[5], quat: quat::from_euler_yxz(out[0], out[1], out[2]), capture_ns: pose.capture_ns }
    }
}

/// An angle in degrees taken into (-180, 180].
fn wrap_deg(a: f64) -> f64 {
    let w = a.rem_euclid(360.0);
    if w > 180.0 { w - 360.0 } else { w }
}
