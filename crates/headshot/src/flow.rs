// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! How the face moved in the picture between two frames: its shift, scale and turn, found by
//! registering the middle of the face crop in one frame against the next (Lucas-Kanade on a
//! similarity warp, coarse to fine).
//!
//! The pose net reads a still head differently every frame, about 0.6 degrees of yaw with a
//! correlation over 3 to 5 frames (owner1.hcr), so from the pose alone a slow turn cannot be
//! told from that noise for a long while. The face's texture can: on the same recording a
//! still face's registered shift varies by about 0.16 pixels a frame, a few hundredths of a
//! degree of yaw, and the shift follows the smoothed pose's frame-to-frame change with an R2
//! of 0.7 (yaw) to 0.9 (sideways lean).

use crate::preprocess::{subpixel_crop, AreaResizer};

/// The middle of the crop that is registered, as a fraction of its side: the face, little
/// background.
const FACE_FRACTION: f32 = 0.6;
/// The registered patch's side, cells.
const GRID: usize = 48;
/// How far past the patch the next frame is sampled, cells a side. A registration that ends
/// within a cell of it is refused, so the largest shift read is PAD - 1 cells.
const PAD: usize = 12;
const ITERATIONS: usize = 12;
/// A registration whose patches correlate worse than this is not trusted.
const MIN_CORRELATION: f32 = 0.85;
const MAX_SCALE_STEP: f32 = 0.15;
const MAX_TURN_STEP: f32 = 0.25;

/// The face's motion from one frame to the next. Shifts are fractions of the crop's side,
/// positive right and down in the picture; `log_scale` grows as the face nears the camera;
/// `turn` is radians, positive clockwise in the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flow {
    pub dx: f64,
    pub dy: f64,
    pub log_scale: f64,
    pub turn: f64,
}

/// Reusable buffers for [`Registrar::register`].
#[derive(Default)]
pub struct Registrar {
    crop: Vec<u8>,
    small: Vec<u8>,
    resizer: AreaResizer,
    before: Vec<f32>,
    template: Vec<f32>,
    search: Vec<f32>,
    template_half: Vec<f32>,
    search_half: Vec<f32>,
    solver: Solver,
}

/// Reusable buffers for [`lucas_kanade`].
#[derive(Default)]
struct Solver {
    normalised: Vec<f32>,
    descent: Vec<[f32; 4]>,
    warped: Vec<f32>,
}

impl Registrar {
    /// The face's motion from `prev` to `cur` (luma frames `w` by `h`) inside the crop centred
    /// at (`cx`, `cy`) with side `side` pixels. None when the patches do not register: a face
    /// blurred by a fast move, something passing in front of it, or a crop too small to read;
    /// and for a crop that is no face in the frame (not finite, or over twice the frame's size).
    #[allow(clippy::too_many_arguments)]
    pub fn register(&mut self, prev: &[u8], cur: &[u8], w: usize, h: usize, cx: f32, cy: f32, side: f32) -> Option<Flow> {
        if prev.len() != w * h || cur.len() != w * h || w == 0 || h == 0 {
            return None;
        }
        // (The crop is sampled into a buffer its side squared: a box from a caller that is far past the frame, or
        // infinite, would ask for gigabytes or overflow the size.)
        if !(cx.is_finite() && cy.is_finite() && side.is_finite()) || side > 2.0 * w.max(h) as f32 {
            return None;
        }
        let patch_px = side * FACE_FRACTION;
        let cell = patch_px / GRID as f32;
        if cell < 1.0 {
            return None;
        }
        let outer = GRID + 2 * PAD;
        // Both frames are sampled and blurred alike, and the template cut from the middle of
        // the first, so two identical frames register as no motion at all.
        sample(prev, w, h, cx, cy, cell * outer as f32, outer, &mut self.crop, &mut self.small, &mut self.resizer, &mut self.before);
        sample(cur, w, h, cx, cy, cell * outer as f32, outer, &mut self.crop, &mut self.small, &mut self.resizer, &mut self.search);
        self.template.resize(GRID * GRID, 0.0);
        for y in 0..GRID {
            self.template[y * GRID..(y + 1) * GRID].copy_from_slice(&self.before[(y + PAD) * outer + PAD..(y + PAD) * outer + PAD + GRID]);
        }
        // Coarse to fine: half resolution first, so a shift of several cells is caught.
        halve(&self.template, GRID, &mut self.template_half);
        halve(&self.search, outer, &mut self.search_half);
        let coarse = lucas_kanade(&self.template_half, GRID / 2, &self.search_half, outer / 2, [0.0; 4], &mut self.solver)?;
        let p = lucas_kanade(&self.template, GRID, &self.search, outer, [coarse.0[0] * 2.0, coarse.0[1] * 2.0, coarse.0[2], coarse.0[3]], &mut self.solver)?;
        let ([tx, ty, a, b], correlation) = p;
        if correlation < MIN_CORRELATION || tx.abs() > (PAD - 1) as f32 || ty.abs() > (PAD - 1) as f32 || a.abs() > MAX_SCALE_STEP || b.abs() > MAX_TURN_STEP {
            return None;
        }
        let per_cell = (FACE_FRACTION / GRID as f32) as f64;
        Some(Flow { dx: tx as f64 * per_cell, dy: ty as f64 * per_cell, log_scale: ((1.0 + a) as f64).ln(), turn: (b as f64).atan2(1.0 + a as f64) })
    }
}

/// The square of side `side_px` centred at (`cx`, `cy`), area-averaged to `n` by `n`, blurred
/// once with a 3x3 binomial so its gradients are smooth.
#[allow(clippy::too_many_arguments)]
fn sample(src: &[u8], w: usize, h: usize, cx: f32, cy: f32, side_px: f32, n: usize, crop: &mut Vec<u8>, small: &mut Vec<u8>, resizer: &mut AreaResizer, out: &mut Vec<f32>) {
    let side = (side_px.round() as usize).max(n);
    crop.resize(side * side, 0);
    small.resize(n * n, 0);
    subpixel_crop(src, w, h, cx, cy, side, crop);
    resizer.resize(crop, side, side, small, n, n);
    out.resize(n * n, 0.0);
    for y in 0..n {
        for x in 0..n {
            let mut s = 0.0;
            for (dy, wy) in [(-1i32, 1.0f32), (0, 2.0), (1, 1.0)] {
                for (dx, wx) in [(-1i32, 1.0f32), (0, 2.0), (1, 1.0)] {
                    let yy = (y as i32 + dy).clamp(0, n as i32 - 1) as usize;
                    let xx = (x as i32 + dx).clamp(0, n as i32 - 1) as usize;
                    s += wy * wx * small[yy * n + xx] as f32;
                }
            }
            out[y * n + x] = s / 16.0;
        }
    }
}

fn halve(img: &[f32], n: usize, out: &mut Vec<f32>) {
    let m = n / 2;
    out.resize(m * m, 0.0);
    for y in 0..m {
        for x in 0..m {
            let i = 2 * y * n + 2 * x;
            out[y * m + x] = 0.25 * (img[i] + img[i + 1] + img[i + n] + img[i + n + 1]);
        }
    }
}

fn bilinear(img: &[f32], n: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (n - 1) as f32 - 1e-3);
    let y = y.clamp(0.0, (n - 1) as f32 - 1e-3);
    let (x0, y0) = (x as usize, y as usize);
    let (ax, ay) = (x - x0 as f32, y - y0 as f32);
    let i = y0 * n + x0;
    let top = img[i] + (img[i + 1] - img[i]) * ax;
    let bot = img[i + n] + (img[i + n + 1] - img[i + n]) * ax;
    top + (bot - top) * ay
}

/// Registers `template` (`n` by `n`) inside `search` (`m` by `m`, the same scale, centred on
/// it), from `start`. Returns the warp [tx, ty, a, b], taking a template point (x, y) about its
/// centre to (x + a x - b y + tx, y + b x + a y + ty) about the search's centre, and the
/// patches' correlation there. Brightness and contrast are matched first, so a change of
/// exposure is not read as motion.
fn lucas_kanade(template: &[f32], n: usize, search: &[f32], m: usize, start: [f32; 4], solver: &mut Solver) -> Option<([f32; 4], f32)> {
    let c = (n as f32 - 1.0) * 0.5;
    let off = (m - n) as f32 * 0.5;
    let count = (n * n) as f32;
    let mean = template.iter().sum::<f32>() / count;
    let var = template.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / count;
    if var < 1.0 {
        return None;
    }
    let sd = var.sqrt();
    let t = &mut solver.normalised;
    t.clear();
    t.extend(template.iter().map(|v| (v - mean) / sd));
    // Steepest descent images from the template's gradients, and their Hessian.
    let sdi = &mut solver.descent;
    sdi.resize(n * n, [0.0; 4]);
    let mut hess = [[0.0f64; 4]; 4];
    for y in 0..n {
        for x in 0..n {
            let i = y * n + x;
            let gx = if x == 0 || x == n - 1 { 0.0 } else { 0.5 * (t[i + 1] - t[i - 1]) };
            let gy = if y == 0 || y == n - 1 { 0.0 } else { 0.5 * (t[i + n] - t[i - n]) };
            let (px, py) = (x as f32 - c, y as f32 - c);
            let j = [gx, gy, gx * px + gy * py, -gx * py + gy * px];
            sdi[i] = j;
            for r in 0..4 {
                for k in r..4 {
                    hess[r][k] += (j[r] * j[k]) as f64;
                }
            }
        }
    }
    // (Summed above the diagonal only: the products below it are the same.)
    for (r, k) in (0..4).flat_map(|r| (0..r).map(move |k| (r, k))) {
        hess[r][k] = hess[k][r];
    }
    let inv = invert4(hess)?;
    let warped = &mut solver.warped;
    warped.resize(n * n, 0.0);
    let mut p = start;
    let mut steps = 0;
    let mut converged = false;
    // Each pass warps at p and measures the correlation there, so the correlation returned is
    // that of the warp returned.
    loop {
        for y in 0..n {
            for x in 0..n {
                let (px, py) = (x as f32 - c, y as f32 - c);
                let wx = px + p[2] * px - p[3] * py + p[0] + c + off;
                let wy = py + p[3] * px + p[2] * py + p[1] + c + off;
                warped[y * n + x] = bilinear(search, m, wx, wy);
            }
        }
        let wm = warped.iter().sum::<f32>() / count;
        let wv = warped.iter().map(|v| (v - wm) * (v - wm)).sum::<f32>() / count;
        if wv < 1.0 {
            return None;
        }
        let ws = wv.sqrt();
        let mut g = [0.0f64; 4];
        let mut dot = 0.0f64;
        for i in 0..n * n {
            let wn = (warped[i] - wm) / ws;
            let r = wn - t[i];
            dot += (wn * t[i]) as f64;
            for k in 0..4 {
                g[k] += (sdi[i][k] * r) as f64;
            }
        }
        if converged || steps == ITERATIONS {
            return Some((p, (dot / count as f64) as f32));
        }
        let mut step = [0.0f32; 4];
        for r in 0..4 {
            step[r] = -(0..4).map(|k| inv[r][k] * g[k]).sum::<f64>() as f32;
        }
        for k in 0..4 {
            p[k] += step[k];
        }
        if !p.iter().all(|v| v.is_finite()) {
            return None;
        }
        steps += 1;
        converged = step[0].abs() < 1e-3 && step[1].abs() < 1e-3 && step[2].abs() < 1e-5 && step[3].abs() < 1e-5;
    }
}

// (Row operations read one row of the matrix while writing another.)
#[allow(clippy::needless_range_loop)]
fn invert4(a: [[f64; 4]; 4]) -> Option<[[f64; 4]; 4]> {
    let mut m = [[0.0; 8]; 4];
    for r in 0..4 {
        m[r][..4].copy_from_slice(&a[r]);
        m[r][4 + r] = 1.0;
    }
    for col in 0..4 {
        let pivot = (col..4).max_by(|&i, &j| m[i][col].abs().total_cmp(&m[j][col].abs()))?;
        if m[pivot][col].abs() < 1e-9 {
            return None;
        }
        m.swap(col, pivot);
        let d = m[col][col];
        for v in m[col].iter_mut() {
            *v /= d;
        }
        for r in 0..4 {
            if r != col {
                let f = m[r][col];
                for k in 0..8 {
                    m[r][k] -= f * m[col][k];
                }
            }
        }
    }
    let mut out = [[0.0; 4]; 4];
    for r in 0..4 {
        out[r].copy_from_slice(&m[r][4..]);
    }
    Some(out)
}
