// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The small stateful pieces of the crop loop: RoiAccela, RoiAnchorStability, and the crop's
//! centre and size as they follow the face (follow_centre, RoiSize).

use crate::fmath;
use crate::rect::Rect;

const BOX_MAX_STEP_FRAC: f32 = 0.25;
const ROI_SIZE_EMA_ALPHA: f32 = 0.15;
const ROI_SIZE_CLAMP_SPAN: f32 = 0.03;
const ROI_SIZE_FOLLOW_DEADZONE: f32 = 0.06;
const ROI_SIZE_FOLLOW_GAIN: f32 = 2.0;
const ROI_SIZE_MAX_SPAN: f32 = 0.20;
const ROI_SIZE_ALPHA_GAIN: f32 = 2.0;
const ROI_SIZE_ALPHA_MAX: f32 = 0.45;
const ROI_LOC_SIZE_LO: f32 = 0.85;
const ROI_LOC_SIZE_HI: f32 = 1.25;
const ROI_LOC_STALE_FRAMES: i32 = 6;
const ROI_SIZE_VEL_EMA: f32 = 0.3;
const ROI_SIZE_PRESSURE_RUNS: u32 = 3;
const ROI_LOC_SIZE_HI_RELEASED: f32 = 2.4;
const ROI_SIZE_RELEASE_MAX_RUNS: u32 = 60;
const ROI_CENTER_SMOOTH: f32 = 0.30;
const ROI_CENTER_FOLLOW_GAIN: f32 = 4.0;
const ROI_CENTER_FOLLOW_DEADZONE: f32 = 0.04;

/// A per-edge deadzone on the crop box fed back to the next frame. Sub-threshold jitter of
/// a still head is frozen, which would otherwise surface as rotation shimmer; past the
/// deadzone the residual ramps to 1 by `ramp_px`, so a fast sweep is not rate-limited.
/// It smooths only the feedback crop, never the published pose.
///
/// The thresholds are in pixels, tuned on 640x480 and kept at 1280x960: scaling them by the
/// frame's short side measured worse (15 September 2026).
pub struct RoiAccela {
    deadzone_px: f32,
    smoothing: f32,
    ramp_px: f32,
    edges: Option<[f32; 4]>,
}

impl Default for RoiAccela {
    fn default() -> Self {
        RoiAccela { deadzone_px: 3.5, smoothing: 0.35, ramp_px: 20.0, edges: None }
    }
}

impl RoiAccela {
    pub fn filter(&mut self, b: Rect) -> Rect {
        let cur = [b.left, b.top, b.right, b.bottom];
        let out = match self.edges {
            None => cur,
            Some(prev) => std::array::from_fn(|i| self.step(prev[i], cur[i])),
        };
        self.edges = Some(out);
        Rect::new(out[0], out[1], out[2], out[3])
    }

    pub fn step(&self, prev: f32, cur: f32) -> f32 {
        let delta = cur - prev;
        if delta.abs() < self.deadzone_px {
            return prev;
        }
        let residual = delta - delta.signum() * self.deadzone_px;
        let t = ((delta.abs() - self.deadzone_px) / self.ramp_px).clamp(0.0, 1.0);
        prev + residual * (self.smoothing + (1.0 - self.smoothing) * t)
    }

    pub fn reset(&mut self) {
        self.edges = None;
    }
}

/// Whether the localizer's box has held within 1% of its size for four runs in a row.
#[derive(Default)]
pub struct RoiAnchorStability {
    last: Option<[f32; 4]>,
    stable_updates: u32,
}

impl RoiAnchorStability {
    pub fn update(&mut self, b: Rect) -> bool {
        let cur = [b.left, b.top, b.right, b.bottom];
        let change = match self.last {
            Some(last) => (0..4).map(|i| (cur[i] - last[i]).abs()).fold(0.0f32, f32::max),
            None => f32::NAN,
        };
        let tolerance = 0.01 * b.width().max(b.height());
        // NaN never compares below, as the Android NaN-seeded left edge does not.
        self.stable_updates = if change < tolerance { self.stable_updates + 1 } else { 0 };
        self.last = Some(cur);
        self.stable_updates >= 4
    }

    pub fn reset(&mut self) {
        self.last = None;
        self.stable_updates = 0;
    }
}

/// The crop's centre a frame on from `(ex, ey)`, for a face box of `anchored`: an EMA, heavy
/// at rest, opening as the crop falls behind, with each step bounded to plausible head motion.
pub(crate) fn follow_centre((ex, ey): (f32, f32), anchored: &Rect) -> (f32, f32) {
    let (mut err_x, mut err_y) = (anchored.center_x() - ex, anchored.center_y() - ey);
    let fs = anchored.size();
    let max_step = BOX_MAX_STEP_FRAC * fs;
    let d = fmath::hypot(err_x, err_y);
    if d > max_step && d > 0.0 {
        let k = max_step / d;
        err_x *= k;
        err_y *= k;
    }
    let lag = if fs > 0.0 { fmath::hypot(err_x, err_y) / fs } else { 0.0 };
    let center_alpha = (ROI_CENTER_SMOOTH + (lag - ROI_CENTER_FOLLOW_DEADZONE).max(0.0) * ROI_CENTER_FOLLOW_GAIN).clamp(ROI_CENTER_SMOOTH, 1.0);
    (ex + center_alpha * err_x, ey + center_alpha * err_y)
}

/// The crop's size: clamped to +-3% of a slow EMA at rest, the span and the EMA opening for a
/// genuine approach or retreat, and bounded by the localizer's box, from whose upper bound a
/// crop that keeps wanting to be bigger while the landmarks fail is released for a while.
#[derive(Default)]
pub(crate) struct RoiSize {
    ema: Option<f32>,
    vel: f32,
    pressure_runs: u32,
    released: bool,
    released_runs: u32,
}

impl RoiSize {
    /// Forgets the smoothed size. A release from the localizer's bound stays.
    pub(crate) fn clear(&mut self) {
        self.ema = None;
        self.vel = 0.0;
    }

    pub(crate) fn end_release(&mut self) {
        self.pressure_runs = 0;
        self.released = false;
        self.released_runs = 0;
    }

    /// Whether the crop is released from the localizer's upper bound.
    pub(crate) fn released(&self) -> bool {
        self.released
    }

    /// The next crop's size for a face box of `size`, at most `max`. `localizer_size` is the
    /// localizer's box size on a frame its fresh, valid and confident answer is applied, and
    /// `landmarks_failing` whether the landmark visibility the lane last read on a localizer
    /// box was under the bar a head is acquired at.
    pub(crate) fn follow(&mut self, size: f32, max: f32, localizer_size: Option<f32>, landmarks_failing: bool) -> f32 {
        let mut sz = size.min(max);
        let ema = *self.ema.get_or_insert(sz);
        let wanted = sz;
        let size_lag = if ema > 0.0 { (sz - ema).abs() / ema } else { 0.0 };
        let span = (ROI_SIZE_CLAMP_SPAN + (size_lag - ROI_SIZE_FOLLOW_DEADZONE).max(0.0) * ROI_SIZE_FOLLOW_GAIN).clamp(ROI_SIZE_CLAMP_SPAN, ROI_SIZE_MAX_SPAN);
        sz = sz.clamp(ema * (1.0 - span), ema * (1.0 + span));
        if let Some(loc_sz) = localizer_size.filter(|loc_sz| *loc_sz > 4.0) {
            let wants_bigger = wanted > ROI_LOC_SIZE_HI * loc_sz;
            if self.released {
                self.released_runs += 1;
                if !wants_bigger || self.released_runs >= ROI_SIZE_RELEASE_MAX_RUNS {
                    self.end_release();
                }
            } else {
                self.pressure_runs = if wants_bigger && landmarks_failing { self.pressure_runs + 1 } else { 0 };
                if self.pressure_runs >= ROI_SIZE_PRESSURE_RUNS {
                    self.released = true;
                    self.released_runs = 0;
                }
            }
            let stale_growth = fmath::powi(1.0 + self.vel.max(0.0), ROI_LOC_STALE_FRAMES);
            let hi = if self.released { ROI_LOC_SIZE_HI_RELEASED } else { (ROI_LOC_SIZE_HI * stale_growth).min(ROI_LOC_SIZE_HI_RELEASED) };
            sz = sz.clamp(ROI_LOC_SIZE_LO * loc_sz, hi * loc_sz);
        }
        let size_alpha = (ROI_SIZE_EMA_ALPHA + (size_lag - ROI_SIZE_FOLLOW_DEADZONE).max(0.0) * ROI_SIZE_ALPHA_GAIN).clamp(ROI_SIZE_EMA_ALPHA, ROI_SIZE_ALPHA_MAX);
        let new_ema = ema + size_alpha * (sz - ema);
        self.ema = Some(new_ema);
        self.vel += ROI_SIZE_VEL_EMA * ((new_ema - ema) / ema.max(1.0) - self.vel);
        new_ema
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_near(got: f32, want: f32, what: &str) {
        assert!((got - want).abs() < 1e-2, "{what}: got {got}, want {want}");
    }

    #[test]
    fn the_crop_centre_holds_at_rest_lags_a_small_move_and_bounds_a_jump() {
        let face = Rect::square(100.0, 100.0, 100.0);
        assert_eq!(follow_centre((100.0, 100.0), &face), (100.0, 100.0));
        let (x, y) = follow_centre((102.0, 100.0), &face);
        assert_near(x, 101.4, "a lag inside the deadzone closes at the resting share");
        assert_eq!(y, 100.0);
        let (x, y) = follow_centre((0.0, 100.0), &face);
        assert_near(x, 25.0, "a jump moves a quarter of the box");
        assert_eq!(y, 100.0);
    }

    #[test]
    fn the_crop_size_starts_at_the_face_and_is_capped_and_held_near_its_average() {
        let mut size = RoiSize::default();
        assert_eq!(size.follow(100.0, 1000.0, None, true), 100.0);
        assert_near(size.follow(101.0, 1000.0, None, true), 100.15, "a small change is averaged in");
        assert_near(size.follow(200.0, 1000.0, None, true), 109.16, "a big one opens the span and the average, to their limits");
        assert_eq!(RoiSize::default().follow(500.0, 62.0, None, true), 62.0);
    }

    #[test]
    fn the_localizer_bounds_the_crop_size_until_pressure_releases_it() {
        let mut size = RoiSize::default();
        assert_near(size.follow(100.0, 1000.0, Some(200.0), false), 110.5, "a crop under 0.85 of the localizer's box is pulled up to it");

        let mut size = RoiSize::default();
        size.follow(100.0, 1000.0, Some(50.0), true);
        size.follow(100.0, 1000.0, Some(50.0), true);
        assert!(!size.released);
        size.follow(100.0, 1000.0, Some(50.0), true);
        assert!(size.released, "three runs wanting more than the localizer allows, the landmarks failing");
        size.follow(100.0, 1000.0, Some(100.0), false);
        assert!(!size.released, "the release ends once the crop fits the localizer's box");

        let mut size = RoiSize::default();
        for _ in 0..3 {
            size.follow(100.0, 1000.0, Some(50.0), false);
        }
        assert!(!size.released, "passing landmarks hold the bound");
        for _ in 0..3 {
            size.follow(100.0, 1000.0, Some(3.0), true);
        }
        assert!(!size.released, "a localizer box of 4 pixels or less bounds nothing");
    }
}
