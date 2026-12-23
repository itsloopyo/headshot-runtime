// SPDX-License-Identifier: LicenseRef-Headshot-Runtime AND ISC
// Copyright (c) 2026 itsloopyo
// Copyright (c) 2021 Michael Welter <michael@welter-4d.de> (the parts from opentrack's
// tracker-neuralnet; ISC, see THIRD-PARTY-NOTICES.md)

//! The model input preprocessing: the preprocessing contract the models were trained
//! through, without OpenCV: cv2.getRectSubPix, cv2.resize INTER_AREA and the contract's 90th-percentile
//! brightness normalisation. The golden test pins it to the contract's own fixture. The
//! crop and the normalisation are those of opentrack's tracker-neuralnet (ISC; see
//! THIRD-PARTY-NOTICES.md).

use crate::fmath;

/// The pose and landmark nets' input side.
pub const INPUT: usize = 129;
/// The crop is this much bigger than the box it is cut around.
pub const PATCH_MULT: f32 = 1.05;
const BRIGHTNESS_PERCENTILE: f32 = 90.0;
const BETA: f64 = -0.5;

/// cv2.getRectSubPix: a size x size subpixel bilinear crop centred on (cx, cy), the border
/// replicated for samples outside the image, rounded to u8.
pub fn subpixel_crop(src: &[u8], src_w: usize, src_h: usize, cx: f32, cy: f32, size: usize, out: &mut [u8]) {
    let start_x = cx - (size as f32 - 1.0) * 0.5;
    let start_y = cy - (size as f32 - 1.0) * 0.5;
    if size == 0 {
        return;
    }
    let (max_x, max_y) = (src_w as i32 - 1, src_h as i32 - 1);
    // Every row samples the same columns, so each column's two pixels and weight are worked out once.
    let columns: Vec<(usize, usize, f32)> = (0..size)
        .map(|i| {
            let fx = start_x + i as f32;
            let x0 = fx.floor() as i32;
            (x0.clamp(0, max_x) as usize, (x0 + 1).clamp(0, max_x) as usize, fx - x0 as f32)
        })
        .collect();
    for (j, out_row) in out[..size * size].chunks_exact_mut(size).enumerate() {
        let fy = start_y + j as f32;
        let y0 = fy.floor() as i32;
        let ay = fy - y0 as f32;
        let top_row = &src[y0.clamp(0, max_y) as usize * src_w..][..src_w];
        let bot_row = &src[(y0 + 1).clamp(0, max_y) as usize * src_w..][..src_w];
        for (o, &(x0c, x1c, ax)) in out_row.iter_mut().zip(&columns) {
            let p00 = top_row[x0c] as f32;
            let p01 = top_row[x1c] as f32;
            let p10 = bot_row[x0c] as f32;
            let p11 = bot_row[x1c] as f32;
            let top = p00 + (p01 - p00) * ax;
            let bot = p10 + (p11 - p10) * ax;
            *o = ((top + (bot - top) * ay + 0.5) as i32).clamp(0, 255) as u8;
        }
    }
}

/// [`subpixel_crop`] turned by `angle` radians; positive turns the image counter-clockwise.
#[allow(clippy::too_many_arguments)]
pub fn rotated_subpixel_crop(src: &[u8], src_w: usize, src_h: usize, cx: f32, cy: f32, size: usize, angle: f32, out: &mut [u8]) {
    let (cr, sr) = (fmath::cos(angle), fmath::sin(angle));
    let half = (size as f32 - 1.0) * 0.5;
    let (max_x, max_y) = (src_w as i32 - 1, src_h as i32 - 1);
    // (cx + dx * cr) and (cy + dx * sr) are the same on every row.
    let columns: Vec<(f32, f32)> = (0..size)
        .map(|i| {
            let dx = i as f32 - half;
            (cx + dx * cr, cy + dx * sr)
        })
        .collect();
    let mut di = 0;
    for j in 0..size {
        let dy = j as f32 - half;
        let (dy_sr, dy_cr) = (dy * sr, dy * cr);
        for &(col_x, col_y) in &columns {
            let fx = col_x - dy_sr;
            let fy = col_y + dy_cr;
            let x0 = fx.floor() as i32;
            let y0 = fy.floor() as i32;
            let ax = fx - x0 as f32;
            let ay = fy - y0 as f32;
            let x0c = x0.clamp(0, max_x) as usize;
            let x1c = (x0 + 1).clamp(0, max_x) as usize;
            let row0 = y0.clamp(0, max_y) as usize * src_w;
            let row1 = (y0 + 1).clamp(0, max_y) as usize * src_w;
            let p00 = src[row0 + x0c] as f32;
            let p01 = src[row0 + x1c] as f32;
            let p10 = src[row1 + x0c] as f32;
            let p11 = src[row1 + x1c] as f32;
            let top = p00 + (p01 - p00) * ax;
            let bot = p10 + (p11 - p10) * ax;
            out[di] = ((top + (bot - top) * ay + 0.5) as i32).clamp(0, 255) as u8;
            di += 1;
        }
    }
}

/// cv2.resize INTER_AREA: each output pixel is the area-weighted mean of the source pixels
/// its footprint covers, which does not alias as the crop drifts by subpixels. The weights
/// are a product of one along each axis, so the mean is taken a row at a time and then a
/// column at a time.
pub fn resize_area(src: &[u8], src_w: usize, src_h: usize, dst: &mut [u8], dst_w: usize, dst_h: usize) {
    AreaResizer::default().resize(src, src_w, src_h, dst, dst_w, dst_h);
}

/// [`resize_area`] with its working memory kept from one call to the next: the weights are
/// worked out again only when a size changes.
#[derive(Default)]
pub struct AreaResizer {
    wx: AreaWeights,
    wy: AreaWeights,
    rows: Vec<f64>,
    acc: Vec<f64>,
}

impl AreaResizer {
    pub fn resize(&mut self, src: &[u8], src_w: usize, src_h: usize, dst: &mut [u8], dst_w: usize, dst_h: usize) {
        let AreaResizer { wx, wy, rows, acc } = self;
        wx.set(src_w, dst_w);
        wy.set(src_h, dst_h);
        rows.resize(src_h * dst_w, 0.0);
        for (iy, row) in rows.chunks_exact_mut(dst_w).enumerate() {
            let line = &src[iy * src_w..(iy + 1) * src_w];
            for (ox, out) in row.iter_mut().enumerate() {
                *out = wx.taps(ox).iter().map(|&(ix, w)| line[ix] as f64 * w).sum();
            }
        }
        let norm = (src_w as f64 / dst_w as f64) * (src_h as f64 / dst_h as f64);
        // Each output row is summed a whole source row at a time, in the taps' order.
        acc.resize(dst_w, 0.0);
        for (oy, out) in dst[..dst_h * dst_w].chunks_exact_mut(dst_w).enumerate() {
            acc.fill(0.0);
            for &(iy, w) in wy.taps(oy) {
                for (a, &r) in acc.iter_mut().zip(&rows[iy * dst_w..(iy + 1) * dst_w]) {
                    *a += r * w;
                }
            }
            for (o, &a) in out.iter_mut().zip(acc.iter()) {
                *o = ((a / norm + 0.5) as i32).clamp(0, 255) as u8;
            }
        }
    }
}

/// For each of `dst` output pixels along one axis, the source pixels its footprint covers
/// and how much of each.
#[derive(Default)]
struct AreaWeights {
    src: usize,
    dst: usize,
    taps: Vec<(usize, f64)>,
    /// Where each output pixel's taps end in `taps`.
    ends: Vec<usize>,
}

impl AreaWeights {
    fn set(&mut self, src: usize, dst: usize) {
        if (self.src, self.dst) == (src, dst) {
            return;
        }
        self.src = src;
        self.dst = dst;
        self.taps.clear();
        self.ends.clear();
        let scale = src as f64 / dst as f64;
        for o in 0..dst {
            let (start, end) = (o as f64 * scale, (o + 1) as f64 * scale);
            // In float, (o + 1) * scale can land a hair past the source's edge for some ratios.
            let covered = start.floor() as usize..(end.ceil() as usize).min(src);
            self.taps.extend(covered.map(|i| (i, (i as f64 + 1.0).min(end) - (i as f64).max(start))).filter(|&(_, w)| w > 0.0));
            self.ends.push(self.taps.len());
        }
    }

    fn taps(&self, o: usize) -> &[(usize, f64)] {
        let start = if o == 0 { 0 } else { self.ends[o - 1] };
        &self.taps[start..self.ends[o]]
    }
}

/// The contract's find_input_intensity_quantile: the smallest intensity whose cumulative
/// count first exceeds `percent`% of the pixels.
pub fn intensity_quantile(img: &[u8], percent: f32) -> i32 {
    let mut hist = [0usize; 256];
    for &p in img {
        hist[p as usize] += 1;
    }
    let threshold = (img.len() as f32 * percent * 0.01) as usize;
    let mut accum = 0;
    for (i, &n) in hist.iter().enumerate() {
        accum += n;
        if accum > threshold {
            return i as i32;
        }
    }
    255
}

/// The contract's normalize_brightness scale (the offset is a fixed -0.5).
pub fn brightness_alpha(quantile: i32) -> f64 {
    if quantile < 127 {
        BRIGHTNESS_PERCENTILE as f64 / 100.0 * 0.5 / quantile.max(5) as f64
    } else {
        1.0 / 255.0
    }
}

/// Normalises a resized u8 image into the net's floats. The quantile is taken on this
/// image, the resized one, as the contract does.
pub fn normalize_brightness(img: &[u8], out: &mut [f32]) {
    let alpha = brightness_alpha(intensity_quantile(img, BRIGHTNESS_PERCENTILE)) as f32;
    let beta = BETA as f32;
    for (o, &p) in out.iter_mut().zip(img) {
        *o = p as f32 * alpha + beta;
    }
}

/// The localizer's input: `src` fitted into dst_w x dst_h keeping its aspect, the rest
/// padded with black, sampled bilinearly, each value `v * scale + offset`. The localizer
/// was trained on letterboxed frames, so this is the only way it may be fed.
#[allow(clippy::too_many_arguments)]
pub fn letterbox_to_float(src: &[u8], src_w: usize, src_h: usize, dst: &mut [f32], dst_w: usize, dst_h: usize, scale: f32, offset: f32) {
    let fit = (dst_w as f32 / src_w as f32).min(dst_h as f32 / src_h as f32);
    let ratio = 1.0 / fit;
    let pad_x = (dst_w as f32 - src_w as f32 * fit) * 0.5;
    let pad_y = (dst_h as f32 - src_h as f32 * fit) * 0.5;
    let (last_x, last_y) = ((src_w - 1) as f32, (src_h - 1) as f32);
    let mut di = 0;
    for j in 0..dst_h {
        let sy = (j as f32 - pad_y) * ratio;
        for i in 0..dst_w {
            let sx = (i as f32 - pad_x) * ratio;
            if sx < 0.0 || sy < 0.0 || sx > last_x || sy > last_y {
                // Black, normalised the same way, as the training letterbox padded with 0.
                dst[di] = offset;
                di += 1;
                continue;
            }
            let y0 = sy as usize;
            let y1 = (y0 + 1).min(src_h - 1);
            let wy = sy - y0 as f32;
            let x0 = sx as usize;
            let x1 = (x0 + 1).min(src_w - 1);
            let wx = sx - x0 as f32;
            let p00 = src[y0 * src_w + x0] as f32;
            let p01 = src[y0 * src_w + x1] as f32;
            let p10 = src[y1 * src_w + x0] as f32;
            let p11 = src[y1 * src_w + x1] as f32;
            let top = p00 + (p01 - p00) * wx;
            let bot = p10 + (p11 - p10) * wx;
            dst[di] = (top + (bot - top) * wy) * scale + offset;
            di += 1;
        }
    }
}
