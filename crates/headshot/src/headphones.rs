// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Headphones that track the head (AirPods, through Core Motion) lined up with the camera's
//! reading of the head, so that their turn can stand in for it: their gyros answer sooner
//! and do not lose a head turned far away.
//!
//! Both read one rigid head, so they are related by two fixed turns, the camera's rotation
//! = A · headphones · B: A the offset between their two worlds, B how the headphones sit on
//! the head. With the camera fixed in its world (ARKit's on a stand), [`Alignment::add`]
//! learns both from pairs of readings taken while the camera can be trusted (the head near
//! facing it, the headphones turning slowly), over a window: A from the axes of the pairs'
//! small turns (Horn's method), B then from the pairs themselves. Before a fit the headphones
//! are on the camera's axes as they are.
//!
//! A camera held in the hands moves in the headphones' world, so A does not hold still and is
//! not fitted: the headphones are lined up from one pair instead ([`Alignment::seed`]), and
//! their turn since then is read about their own world ([`crate::handheld`]).
//!
//! Core Motion's attitude is x toward the right ear, y forward, z up. It is put on the
//! camera's axes by a fixed mapping first, which the fit then refines.

use std::collections::VecDeque;

use crate::fmath;
use crate::quat::Quat;

/// The most pairs the fit is made over, about 8 s of frames.
pub const MAX_PAIRS: usize = 256;
/// One frame in this many is kept as a pair.
pub const SUBSAMPLE: u32 = 2;
/// The fit is made again each time this many pairs have come.
pub const REFIT_EVERY: u32 = 8;
/// No fit before this many pairs.
pub const MIN_PAIRS: usize = 30;
/// A pair is kept only with the camera's reading of the head this near no turn at all, in
/// radians (on a stand, the head facing where it faced as ARKit's session began),
pub const FRONTAL_RAD: f32 = 0.7;
/// and the headphones turned less than this since the frame before, in radians (about 0.7
/// degrees a frame), where the camera does not lag them.
pub const SLOW_RAD: f32 = 0.012;
/// A pair's small turn is left out of A's fit below this, in radians: its axis is noise.
const MIN_STEP_RAD: f32 = 0.01;

/// Core Motion's attitude on OpenTrack's rotation axes, as [`crate::arkit::face_pose`] gives
/// the face: a quarter turn about x, which keeps x and takes Core Motion's y to z and its z to
/// -y.
pub fn opentrack_axes(q: Quat) -> Quat {
    Quat::new(q.w, q.x, -q.z, q.y)
}

fn from_opentrack_axes(q: Quat) -> Quat {
    Quat::new(q.w, q.x, q.z, -q.y)
}

/// Core Motion's attitude on ARKit's face axes (x the head's left, y up, z out of the face),
/// and back: the same swap both ways.
pub fn face_axes(q: Quat) -> Quat {
    Quat::new(q.w, -q.x, q.z, q.y)
}

pub struct Alignment {
    map: fn(Quat) -> Quat,
    unmap: fn(Quat) -> Quat,
    /// The headphones' attitude that stands for the camera's identity, from one pair.
    seed: Option<Quat>,
    /// A and B.
    fit: Option<(Quat, Quat)>,
    /// (the camera's reading, the headphones' on the camera's axes)
    pairs: VecDeque<(Quat, Quat)>,
    frames: u32,
    since_fit: u32,
    last: Option<Quat>,
}

impl Alignment {
    /// For a camera reading on OpenTrack's axes ([`opentrack_axes`]).
    pub fn opentrack() -> Alignment {
        Alignment::new(opentrack_axes, from_opentrack_axes)
    }

    /// For a camera reading on ARKit's face axes ([`face_axes`]).
    pub fn face() -> Alignment {
        Alignment::new(face_axes, face_axes)
    }

    fn new(map: fn(Quat) -> Quat, unmap: fn(Quat) -> Quat) -> Alignment {
        Alignment { map, unmap, seed: None, fit: None, pairs: VecDeque::new(), frames: 0, since_fit: 0, last: None }
    }

    /// Forgets everything: for headphones put on afresh (their fit in the ears may be another).
    pub fn reset(&mut self) {
        *self = Alignment::new(self.map, self.unmap);
    }

    /// Forgets the line-up, for a camera whose world began again, and keeps the headphones'
    /// last reading for the next frame's speed.
    pub fn camera_restarted(&mut self) {
        *self = Alignment { last: self.last, ..Alignment::new(self.map, self.unmap) };
    }

    /// Whether a fit over the window has been made.
    pub fn is_fitted(&self) -> bool {
        self.fit.is_some()
    }

    /// Whether the headphones are lined up by a fit or a seed.
    pub fn is_lined_up(&self) -> bool {
        self.fit.is_some() || self.seed.is_some()
    }

    /// Lines the headphones up from one pair: they read as `camera` now.
    pub fn seed(&mut self, camera: Quat, headphones: Quat) {
        self.seed = Some(headphones * (self.unmap)(camera).inverse());
    }

    /// As [`Alignment::seed`] with the camera reading the identity.
    pub fn seed_identity(&mut self, headphones: Quat) {
        self.seed = Some(headphones);
    }

    /// One frame's pair, kept for the fit when it can be trusted.
    pub fn add(&mut self, camera: Quat, headphones: Quat) {
        // (A NaN passes the frontal and slow tests below, and the fit would turn it into a finite, wrong answer.)
        if ![camera.w, camera.x, camera.y, camera.z, headphones.w, headphones.x, headphones.y, headphones.z].iter().all(|v| v.is_finite()) {
            return;
        }
        let headphones = (self.map)(headphones);
        let slow = self.last.is_none_or(|last| angle(headphones * last.inverse()) < SLOW_RAD);
        self.last = Some(headphones);
        if angle(camera) >= FRONTAL_RAD || !slow {
            return;
        }
        self.frames += 1;
        if self.frames % SUBSAMPLE != 0 {
            return;
        }
        self.pairs.push_back((camera, headphones));
        if self.pairs.len() > MAX_PAIRS {
            self.pairs.pop_front();
        }
        self.since_fit += 1;
        if self.pairs.len() < MIN_PAIRS || self.since_fit < REFIT_EVERY {
            return;
        }
        self.since_fit = 0;
        let (a, b) = solve(&self.pairs);
        if a.w.is_finite() && b.w.is_finite() {
            self.fit = Some((a, b));
        }
    }

    /// The headphones' attitude on the camera's axes, lined up with it as well as is known.
    pub fn correct(&self, headphones: Quat) -> Quat {
        match (self.fit, self.seed) {
            (Some((a, b)), _) => a * (self.map)(headphones) * b,
            (None, Some(seed)) => (self.map)(seed.inverse() * headphones),
            (None, None) => (self.map)(headphones),
        }
    }
}

/// The angle of a rotation, in radians from 0 to π.
fn angle(q: Quat) -> f32 {
    2.0 * fmath::acos(q.w.abs().min(1.0))
}

/// The axis (on the positive half) and angle of a rotation.
fn axis_angle(q: Quat) -> ([f32; 3], f32) {
    let q = if q.w < 0.0 { -q } else { q };
    let s = (q.x * q.x + q.y * q.y + q.z * q.z).sqrt();
    let angle = 2.0 * fmath::atan2(s, q.w);
    (if s > 1e-7 { [q.x / s, q.y / s, q.z / s] } else { [0.0, 0.0, 1.0] }, angle)
}

fn solve(pairs: &VecDeque<(Quat, Quat)>) -> (Quat, Quat) {
    // h[i][j] = sum of w * headphones' axis i * camera's axis j, over the pairs' small turns.
    let mut h = [[0f32; 3]; 3];
    for (before, now) in pairs.iter().zip(pairs.iter().skip(1)) {
        let (camera_axis, camera_angle) = axis_angle(now.0 * before.0.inverse());
        let (phones_axis, phones_angle) = axis_angle(now.1 * before.1.inverse());
        let w = camera_angle.min(phones_angle);
        if w < MIN_STEP_RAD {
            continue;
        }
        for (i, row) in h.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v += w * phones_axis[i] * camera_axis[j];
            }
        }
    }
    let a = horn(&h);
    let b = mean(pairs.iter().map(|(camera, phones)| phones.inverse() * a.inverse() * *camera)).normalize();
    (a, b)
}

/// The rotation R with R · p ≈ q for the cross-covariance h = Σ p qᵀ: Horn's quaternion
/// method, the top eigenvector of a symmetric 4x4, found by power iteration after a shift
/// that makes it the largest in size.
fn horn(h: &[[f32; 3]; 3]) -> Quat {
    let [[sxx, sxy, sxz], [syx, syy, syz], [szx, szy, szz]] = *h;
    let mut k = [
        [sxx + syy + szz, syz - szy, szx - sxz, sxy - syx],
        [syz - szy, sxx - syy - szz, sxy + syx, szx + sxz],
        [szx - sxz, sxy + syx, -sxx + syy - szz, syz + szy],
        [sxy - syx, szx + sxz, syz + szy, -sxx - syy + szz],
    ];
    let shift = k.iter().flatten().fold(1.0, |shift, v| shift + v.abs());
    for (i, row) in k.iter_mut().enumerate() {
        row[i] += shift;
    }
    let v = power(&k, [1.0, 0.0, 0.0, 0.0], 48);
    Quat::new(v[0], v[1], v[2], v[3]).normalize()
}

/// The chordal mean of unit quaternions: the top eigenvector of Σ q qᵀ.
fn mean(qs: impl Iterator<Item = Quat>) -> Quat {
    let mut m = [[0f32; 4]; 4];
    for q in qs {
        let v = [q.w, q.x, q.y, q.z];
        for (i, row) in m.iter_mut().enumerate() {
            for (j, x) in row.iter_mut().enumerate() {
                *x += v[i] * v[j];
            }
        }
    }
    let v = power(&m, [1.0, 0.0, 0.0, 0.0], 32);
    Quat::new(v[0], v[1], v[2], v[3])
}

fn power(m: &[[f32; 4]; 4], mut v: [f32; 4], steps: usize) -> [f32; 4] {
    for _ in 0..steps {
        let mv = m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2] + row[3] * v[3]);
        let n = (mv[0] * mv[0] + mv[1] * mv[1] + mv[2] * mv[2] + mv[3] * mv[3]).sqrt();
        if n > 1e-12 {
            v = mv.map(|x| x / n);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_with_a_number_that_is_not_finite_is_not_kept() {
        let mut a = Alignment::opentrack();
        a.add(Quat::IDENTITY, Quat::IDENTITY);
        let (frames, last) = (a.frames, a.last);
        a.add(Quat::new(f32::NAN, 0.0, 0.0, 1.0), Quat::IDENTITY);
        a.add(Quat::IDENTITY, Quat::new(1.0, f32::INFINITY, 0.0, 0.0));
        assert_eq!((a.frames, a.last), (frames, last));
    }

    #[test]
    fn a_camera_restarted_keeps_the_last_reading_and_a_reset_does_not() {
        let mut a = Alignment::opentrack();
        a.add(Quat::IDENTITY, Quat::from_axis_angle(0.1, 0.0, 0.0, 1.0));
        a.seed_identity(Quat::IDENTITY);
        a.camera_restarted();
        assert!(a.last.is_some() && a.pairs.is_empty() && a.frames == 0 && !a.is_lined_up());
        a.reset();
        assert!(a.last.is_none());
    }
}
