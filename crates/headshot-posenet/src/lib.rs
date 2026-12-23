// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The pose net (pose-c5) run directly, for the browser's CPU. ONNX Runtime's WebAssembly build
//! reads the int8 net no faster than the float one, about 14 ms a read on an Apple M-series
//! core, where a native int8 build reads one in 2 ms; a frame is four reads (nineteen with
//! `PoseReads::All`). This runs the int8 net's weights on WebAssembly's int8 dot product
//! (`gemm`) at about native speed.
//!
//! The weights come from tools/pose_weights.py, which describes the file. Each convolution's
//! input is read as 7 bits, on the step that tool gives it; its output is kept exact, put on
//! its scale, group-normed (8 groups), scaled, offset and clipped to 0..6 in f32. Activations
//! are kept pixel by pixel, the channels of a pixel side by side.
//!
//! In WebAssembly the module exports `hs_alloc`, `hs_load`, `hs_input`, `hs_run` and
//! `hs_error` for packages/headshot's pose worker; see the end of this file.

pub mod gemm;

use std::fmt;

/// The net's input side, and the floats one read gives: [dx, dy, dsize, qx, qy, qz, qw].
pub const INPUT: usize = 129;
pub const READ: usize = 7;

const GROUPS: usize = 8;
const EPS: f32 = 1e-5;
const CONVS: usize = 10;
const STRIDES: [usize; CONVS] = [2, 2, 1, 2, 1, 2, 1, 1, 2, 1];
const CHANNELS: [usize; CONVS] = [32, 64, 64, 128, 128, 256, 256, 256, 384, 384];
const FEATURES: usize = 384;

#[derive(Debug, Clone, PartialEq)]
pub struct LoadError(String);

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "the pose net's weights: {}", self.0)
    }
}

impl std::error::Error for LoadError {}

struct Conv {
    out_c: usize,
    in_c: usize,
    stride: usize,
    /// The step an input value of 1 stands for; 0 for the float stem.
    in_step: f32,
    /// Per channel: the step an output of 1 stands for (input step times weight step).
    out_step: Vec<f32>,
    /// Group norm scale and bias per group, then the per-channel scale and bias after it.
    gs: [f32; GROUPS],
    gb: [f32; GROUPS],
    cs: Vec<f32>,
    cb: Vec<f32>,
    /// int8 weights packed for gemm, k ordered (ky, kx, channel); empty for the stem.
    packed: Vec<i8>,
    /// The stem's float weights, [tap][out channel].
    stem: Vec<f32>,
}

/// A buffer of activations, `side` x `side` pixels of `c` channels.
#[derive(Default)]
struct Act {
    data: Vec<f32>,
    side: usize,
    c: usize,
}

pub struct Net {
    convs: Vec<Conv>,
    pos_w: Vec<f32>,
    pos_b: Vec<f32>,
    quat_w: Vec<f32>,
    quat_b: Vec<f32>,
    /// Scratch: a padded 7-bit input, its rows of k for gemm, gemm's sums, the norm's two
    /// per-channel rows, and activations.
    padded: Vec<u8>,
    cols: Vec<u8>,
    sums: Vec<i32>,
    norm: Vec<f32>,
    acts: [Act; 3],
}

impl fmt::Debug for Net {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Net").field("channels", &self.convs.iter().map(|c| c.out_c).collect::<Vec<_>>()).finish_non_exhaustive()
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], LoadError> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len()).ok_or_else(|| LoadError(format!("ends at byte {}, short of {} more", self.bytes.len(), n)))?;
        let s = &self.bytes[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, LoadError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("4 bytes")))
    }
    fn f32s(&mut self, n: usize) -> Result<Vec<f32>, LoadError> {
        let bytes = n.checked_mul(4).ok_or_else(|| LoadError(format!("{n} floats are more bytes than an address holds")))?;
        Ok(self.take(bytes)?.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().expect("4 bytes"))).collect())
    }
}

impl Net {
    /// The net from the bytes tools/pose_weights.py writes.
    pub fn load(bytes: &[u8]) -> Result<Net, LoadError> {
        let mut r = Reader { bytes, at: 0 };
        if r.take(4)? != b"HSPN" {
            return Err(LoadError("not a Headshot pose net file".into()));
        }
        let version = r.u32()?;
        if version != 1 {
            return Err(LoadError(format!("version {version}: this reads version 1")));
        }
        let layers = r.u32()? as usize;
        if layers != CONVS {
            return Err(LoadError(format!("{layers} convolutions, not the {CONVS} of the pose net")));
        }
        let mut convs = Vec::with_capacity(CONVS);
        let mut in_c_want = 1;
        for (i, (&stride_want, &out_c_want)) in STRIDES.iter().zip(&CHANNELS).enumerate() {
            let (out_c, in_c, stride) = (r.u32()? as usize, r.u32()? as usize, r.u32()? as usize);
            let in_step = r.f32s(1)?[0];
            // (Each width is the net's: a residual add of another width, or a width of 0, would misread or panic.)
            if in_c != in_c_want || stride != stride_want || out_c != out_c_want {
                return Err(LoadError(format!("convolution {i} is {in_c} to {out_c} channels at stride {stride}, not the pose net's")));
            }
            let gs: [f32; GROUPS] = r.f32s(GROUPS)?.try_into().expect("8");
            let gb: [f32; GROUPS] = r.f32s(GROUPS)?.try_into().expect("8");
            let (cs, cb) = (r.f32s(out_c)?, r.f32s(out_c)?);
            let k = in_c * 9;
            let weights = out_c.checked_mul(k).ok_or_else(|| LoadError(format!("convolution {i}'s {out_c}x{k} weights are more than an address holds")))?;
            let (out_step, packed, stem) = if i == 0 {
                // [out][in = 1][3][3] to [tap][out].
                let w = r.f32s(weights)?;
                let stem = (0..9 * out_c).map(|j| w[(j % out_c) * 9 + j / out_c]).collect();
                (vec![1.0; out_c], Vec::new(), stem)
            } else {
                if in_step.is_nan() || in_step <= 0.0 {
                    return Err(LoadError(format!("convolution {i} has an input step of {in_step}")));
                }
                let steps = r.f32s(out_c)?;
                let raw = r.take(weights)?;
                // [out][in][ky][kx] to [out][(ky, kx, in)], the order the input's rows are cut in.
                let mut w = vec![0i8; weights];
                for o in 0..out_c {
                    for c in 0..in_c {
                        for t in 0..9 {
                            w[o * k + t * in_c + c] = raw[(o * in_c + c) * 9 + t] as i8;
                        }
                    }
                }
                (steps.iter().map(|s| s * in_step).collect(), gemm::pack(&w, out_c, k), Vec::new())
            };
            convs.push(Conv { out_c, in_c, stride, in_step, out_step, gs, gb, cs, cb, packed, stem });
            in_c_want = out_c;
        }
        if in_c_want != FEATURES {
            return Err(LoadError(format!("the last convolution gives {in_c_want} features, not {FEATURES}")));
        }
        let (pos_w, pos_b, quat_w, quat_b) = (r.f32s(3 * FEATURES)?, r.f32s(3)?, r.f32s(4 * FEATURES)?, r.f32s(4)?);
        if r.at != bytes.len() {
            return Err(LoadError(format!("{} bytes left over", bytes.len() - r.at)));
        }
        Ok(Net { convs, pos_w, pos_b, quat_w, quat_b, padded: Vec::new(), cols: Vec::new(), sums: Vec::new(), norm: Vec::new(), acts: Default::default() })
    }

    /// Reads each 129x129 input in `inputs` (back to back), writing [`READ`] floats for each to `out`.
    pub fn run(&mut self, inputs: &[f32], out: &mut [f32]) {
        let count = inputs.len() / (INPUT * INPUT);
        assert!(inputs.len() == count * INPUT * INPUT && out.len() == count * READ);
        for (x, o) in inputs.chunks_exact(INPUT * INPUT).zip(out.chunks_exact_mut(READ)) {
            self.read(x, o);
        }
    }

    fn read(&mut self, x: &[f32], out: &mut [f32]) {
        let [mut h, mut a, mut t] = std::mem::take(&mut self.acts);
        self.stem(x, &mut h);
        // Blocks 1, 2 and 4: a strided convolution, then one more added to it. Block 3 adds two.
        for (first, extra) in [(1, 1), (3, 1), (5, 2), (8, 1)] {
            self.conv(first, &h, &mut a);
            std::mem::swap(&mut h, &mut a);
            for i in first + 1..=first + extra {
                self.conv(i, &h, &mut t);
                for (v, w) in h.data.iter_mut().zip(&t.data) {
                    *v += w;
                }
            }
        }
        let mut f = [0f32; FEATURES];
        for px in h.data.chunks_exact(FEATURES) {
            for (s, v) in f.iter_mut().zip(px) {
                *s += v;
            }
        }
        let pixels = (h.side * h.side) as f32;
        f.iter_mut().for_each(|s| *s /= pixels);
        let dot = |w: &[f32], b: f32| w.iter().zip(&f).map(|(w, f)| w * f).sum::<f32>() + b;
        for ((o, w), b) in out[..3].iter_mut().zip(self.pos_w.chunks_exact(FEATURES)).zip(&self.pos_b) {
            *o = dot(w, *b);
        }
        let q: [f32; 4] = std::array::from_fn(|i| dot(&self.quat_w[i * FEATURES..(i + 1) * FEATURES], self.quat_b[i]));
        let norm = q.iter().map(|v| v * v).sum::<f32>().sqrt();
        for (o, v) in out[3..].iter_mut().zip(&q) {
            *o = v / norm;
        }
        self.acts = [h, a, t];
    }

    /// The float stem: 1 channel to 32 at stride 2.
    fn stem(&mut self, x: &[f32], out: &mut Act) {
        let c = &self.convs[0];
        let side = (INPUT - 1) / 2 + 1;
        let oc = c.out_c;
        out.data.clear();
        out.data.resize(side * side * oc, 0.0);
        (out.side, out.c) = (side, oc);
        for oy in 0..side {
            for ox in 0..side {
                let acc = &mut out.data[(oy * side + ox) * oc..][..oc];
                for ky in 0..3 {
                    let iy = (2 * oy + ky).wrapping_sub(1);
                    if iy >= INPUT {
                        continue;
                    }
                    for kx in 0..3 {
                        let ix = (2 * ox + kx).wrapping_sub(1);
                        if ix >= INPUT {
                            continue;
                        }
                        let v = x[iy * INPUT + ix];
                        for (a, w) in acc.iter_mut().zip(&c.stem[(ky * 3 + kx) * oc..][..oc]) {
                            *a += v * w;
                        }
                    }
                }
            }
        }
        norm(c, out, &mut self.norm);
    }

    /// Convolution `i` of `input`, normed and clipped, into `out`.
    fn conv(&mut self, i: usize, input: &Act, out: &mut Act) {
        let c = &self.convs[i];
        debug_assert_eq!(input.c, c.in_c);
        let (side, ch, s) = (input.side, c.in_c, c.stride);
        let osd = (side - 1) / s + 1;
        let pixels = osd * osd;
        let n = pixels.next_multiple_of(4);
        let k = 9 * ch;
        // The input on 7 bits, with a border of zeros (the convolution pads with 0). The buffer
        // holds the last convolution's input, so only the border is cleared: the inside is all
        // written below.
        let ps = side + 2;
        self.padded.resize(ps * ps * ch, 0);
        self.padded[..ps * ch].fill(0);
        self.padded[(ps - 1) * ps * ch..].fill(0);
        let inv = 1.0 / c.in_step;
        for y in 0..side {
            let line = &mut self.padded[(y + 1) * ps * ch..][..ps * ch];
            line[..ch].fill(0);
            line[(ps - 1) * ch..].fill(0);
            for (q, &v) in line[ch..][..side * ch].iter_mut().zip(&input.data[y * side * ch..][..side * ch]) {
                *q = (v * inv + 0.5).clamp(0.0, 127.0) as u8;
            }
        }
        // Each output pixel's row of k: its nine taps' channels, tap by tap. Every row up to
        // `pixels` is written whole; gemm also reads the rows after it, up to `n`, whose sums are
        // never used, so the buffer is not cleared (what is left there is 0 to 127, as gemm needs).
        self.cols.resize(n * k, 0);
        for oy in 0..osd {
            for ox in 0..osd {
                let row = &mut self.cols[(oy * osd + ox) * k..][..k];
                for ky in 0..3 {
                    let src = ((oy * s + ky) * ps + ox * s) * ch;
                    row[ky * 3 * ch..][..3 * ch].copy_from_slice(&self.padded[src..src + 3 * ch]);
                }
            }
        }
        self.sums.resize(n * c.out_c, 0);
        gemm::gemm(&c.packed, &self.cols, &mut self.sums, c.out_c, k, n);
        out.data.resize(pixels * c.out_c, 0.0);
        for (px, sums) in out.data.chunks_exact_mut(c.out_c).zip(self.sums.chunks_exact(c.out_c)) {
            for ((v, &s), step) in px.iter_mut().zip(sums).zip(&c.out_step) {
                *v = s as f32 * step;
            }
        }
        (out.side, out.c) = (osd, c.out_c);
        norm(c, out, &mut self.norm);
    }
}

/// Group norm over 8 groups of channels, the channel's scale and bias, and a clip to 0..6, in place.
/// `scratch` holds two rows of a value per channel, kept from one call to the next.
fn norm(c: &Conv, a: &mut Act, scratch: &mut Vec<f32>) {
    let ch = a.c;
    let per = ch / GROUPS;
    let count = (a.side * a.side * per) as f64;
    scratch.clear();
    scratch.resize(2 * ch, 0.0);
    let (row_a, row_b) = scratch.split_at_mut(ch);
    // Per channel in f32 (at most 65x65 values each, so a sum keeps about 4 digits more than it
    // needs), then per group in f64; the deviations are taken from the group's mean, in a second pass.
    let sum = row_a;
    for px in a.data.chunks_exact(ch) {
        for (s, &v) in sum.iter_mut().zip(px) {
            *s += v;
        }
    }
    let mean: [f64; GROUPS] = std::array::from_fn(|g| sum[g * per..(g + 1) * per].iter().map(|&s| s as f64).sum::<f64>() / count);
    let centre = sum;
    for (j, m) in centre.iter_mut().enumerate() {
        *m = mean[j / per] as f32;
    }
    let dev = row_b;
    for px in a.data.chunks_exact(ch) {
        for ((d, &v), m) in dev.iter_mut().zip(px).zip(&*centre) {
            let e = v - m;
            *d += e * e;
        }
    }
    let inv: [f64; GROUPS] = std::array::from_fn(|g| 1.0 / (dev[g * per..(g + 1) * per].iter().map(|&d| d as f64).sum::<f64>() / count + EPS as f64).sqrt());
    // y = ((v - mean) * inv * gs + gb) * cs + cb = v * mul + add.
    let (mul, add) = (centre, dev);
    for j in 0..ch {
        mul[j] = (inv[j / per] * c.gs[j / per] as f64 * c.cs[j] as f64) as f32;
        add[j] = ((c.gb[j / per] as f64 - mean[j / per] * inv[j / per] * c.gs[j / per] as f64) * c.cs[j] as f64 + c.cb[j] as f64) as f32;
    }
    for px in a.data.chunks_exact_mut(ch) {
        for ((v, m), b) in px.iter_mut().zip(&*mul).zip(&*add) {
            *v = (*v * m + b).clamp(0.0, 6.0);
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod exports {
    //! The module's interface for packages/headshot/src/assets/pose-worker.ts: memory is asked
    //! for with `hs_alloc`, the weights given to `hs_load`, and each batch written to the
    //! buffer `hs_input` gives and read by `hs_run`, which gives its answers' address.

    use super::{Net, INPUT, READ};
    use std::cell::RefCell;

    #[derive(Default)]
    struct State {
        net: Option<Net>,
        input: Vec<f32>,
        output: Vec<f32>,
        error: String,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    /// `len` bytes the caller fills and hands to `hs_load`, which frees them.
    #[no_mangle]
    pub extern "C" fn hs_alloc(len: usize) -> *mut u8 {
        Box::into_raw(vec![0u8; len].into_boxed_slice()) as *mut u8
    }

    /// Loads the weights at `ptr` (from `hs_alloc(len)`). 0 when loaded; otherwise the length of
    /// the message `hs_error` points at.
    ///
    /// # Safety
    /// `ptr` is from `hs_alloc(len)` and not yet given back.
    #[no_mangle]
    pub unsafe extern "C" fn hs_load(ptr: *mut u8, len: usize) -> usize {
        let bytes = Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len));
        STATE.with_borrow_mut(|s| match Net::load(&bytes) {
            Ok(net) => {
                s.net = Some(net);
                0
            }
            Err(e) => {
                s.error = e.to_string();
                s.error.len()
            }
        })
    }

    /// The last load's message.
    #[no_mangle]
    pub extern "C" fn hs_error() -> *const u8 {
        STATE.with_borrow(|s| s.error.as_ptr())
    }

    /// Where to write `count` inputs, 129x129 floats each, back to back.
    #[no_mangle]
    pub extern "C" fn hs_input(count: usize) -> *mut f32 {
        STATE.with_borrow_mut(|s| {
            s.input.resize(count * INPUT * INPUT, 0.0);
            s.input.as_mut_ptr()
        })
    }

    /// Reads the `count` inputs written; their 7 floats each are at the address given.
    #[no_mangle]
    pub extern "C" fn hs_run(count: usize) -> *const f32 {
        STATE.with_borrow_mut(|s| {
            let State { net, input, output, .. } = s;
            output.resize(count * READ, 0.0);
            net.as_mut().expect("hs_run before hs_load").run(&input[..count * INPUT * INPUT], output);
            output.as_ptr()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file for a net of the pose net's shape with weights from a seed, and those weights as floats.
    fn file(seed: u32) -> Vec<u8> {
        file_of(seed, CHANNELS)
    }

    fn file_of(seed: u32, chans: [usize; CONVS]) -> Vec<u8> {
        let mut x = seed;
        let mut rnd = move || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / (1 << 24) as f32
        };
        let mut b = b"HSPN".to_vec();
        b.extend(1u32.to_le_bytes());
        b.extend(10u32.to_le_bytes());
        let mut in_c = 1;
        for (i, &oc) in chans.iter().enumerate() {
            for v in [oc as u32, in_c as u32, STRIDES[i] as u32] {
                b.extend(v.to_le_bytes());
            }
            let step = if i == 0 { 0.0 } else { 0.03 + 0.02 * rnd() };
            b.extend(step.to_le_bytes());
            for _ in 0..GROUPS {
                b.extend((0.5 + rnd()).to_le_bytes());
            }
            for _ in 0..GROUPS {
                b.extend((rnd() - 0.5).to_le_bytes());
            }
            for _ in 0..oc {
                b.extend((0.5 + rnd()).to_le_bytes());
            }
            for _ in 0..oc {
                b.extend((rnd() * 0.5).to_le_bytes());
            }
            if i == 0 {
                for _ in 0..oc * 9 {
                    b.extend((rnd() - 0.5).to_le_bytes());
                }
            } else {
                for _ in 0..oc {
                    b.extend((0.002 + 0.002 * rnd()).to_le_bytes());
                }
                for _ in 0..oc * in_c * 9 {
                    b.push(((rnd() * 255.0) as i32 - 127) as i8 as u8);
                }
            }
            in_c = oc;
        }
        for n in [3 * FEATURES, 3, 4 * FEATURES, 4] {
            for _ in 0..n {
                b.extend((rnd() - 0.5).to_le_bytes());
            }
        }
        b
    }

    /// The net read the plain way: each layer's convolution over [c][y][x], in f64.
    fn reference(bytes: &[u8], x: &[f32]) -> [f32; READ] {
        let net = Net::load(bytes).unwrap();
        let mut act: Vec<f64> = x.iter().map(|&v| v as f64).collect(); // [c][y][x]
        let mut side = INPUT;
        let layer = |i: usize, input: &[f64], side: usize| -> (Vec<f64>, usize) {
            let c = &net.convs[i];
            let os = (side - 1) / c.stride + 1;
            let mut y = vec![0f64; c.out_c * os * os];
            for o in 0..c.out_c {
                for ci in 0..c.in_c {
                    for ky in 0..3 {
                        for kx in 0..3 {
                            let w = if i == 0 { c.stem[(ky * 3 + kx) * c.out_c + o] as f64 } else { 0.0 };
                            let wq = if i == 0 { 0.0 } else { weight(c, o, (ky * 3 + kx) * c.in_c + ci) as f64 };
                            for oy in 0..os {
                                for ox in 0..os {
                                    let (iy, ix) = ((oy * c.stride + ky) as isize - 1, (ox * c.stride + kx) as isize - 1);
                                    if iy < 0 || ix < 0 || iy >= side as isize || ix >= side as isize {
                                        continue;
                                    }
                                    let v = input[(ci * side + iy as usize) * side + ix as usize];
                                    y[(o * os + oy) * os + ox] += if i == 0 { v * w } else { (v / c.in_step as f64 + 0.5).floor().clamp(0.0, 127.0) * wq };
                                }
                            }
                        }
                    }
                }
            }
            let per = c.out_c / GROUPS * os * os;
            for g in 0..GROUPS {
                let s = &mut y[g * per..(g + 1) * per];
                if i > 0 {
                    for (j, v) in s.iter_mut().enumerate() {
                        *v *= c.out_step[g * c.out_c / GROUPS + j / (os * os)] as f64;
                    }
                }
                let mean = s.iter().sum::<f64>() / per as f64;
                let var = s.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / per as f64;
                for (j, v) in s.iter_mut().enumerate() {
                    let ch = g * c.out_c / GROUPS + j / (os * os);
                    *v = (((*v - mean) / (var + EPS as f64).sqrt() * c.gs[g] as f64 + c.gb[g] as f64) * c.cs[ch] as f64 + c.cb[ch] as f64).clamp(0.0, 6.0);
                }
            }
            (y, os)
        };
        (act, side) = layer(0, &act, side);
        for (first, extra) in [(1, 1), (3, 1), (5, 2), (8, 1)] {
            (act, side) = layer(first, &act, side);
            for i in first + 1..=first + extra {
                let (t, _) = layer(i, &act, side);
                act.iter_mut().zip(&t).for_each(|(a, t)| *a += t);
            }
        }
        let f: Vec<f64> = act.chunks_exact(side * side).map(|c| c.iter().sum::<f64>() / (side * side) as f64).collect();
        let dot = |w: &[f32], b: f32| w.iter().zip(&f).map(|(w, f)| *w as f64 * f).sum::<f64>() + b as f64;
        let pos: Vec<f64> = net.pos_w.chunks_exact(FEATURES).zip(&net.pos_b).map(|(w, b)| dot(w, *b)).collect();
        let q: Vec<f64> = net.quat_w.chunks_exact(FEATURES).zip(&net.quat_b).map(|(w, b)| dot(w, *b)).collect();
        let n = q.iter().map(|v| v * v).sum::<f64>().sqrt();
        std::array::from_fn(|i| if i < 3 { pos[i] as f32 } else { (q[i - 3] / n) as f32 })
    }

    /// Unpacks weight (o, k) from a convolution's packed weights.
    fn weight(c: &Conv, o: usize, k: usize) -> i8 {
        let kk = 9 * c.in_c;
        c.packed[(o / gemm::BLOCK) * gemm::BLOCK * kk + (k / gemm::KGROUP) * gemm::BLOCK * gemm::KGROUP + (o % gemm::BLOCK) * gemm::KGROUP + k % gemm::KGROUP]
    }

    fn input(seed: usize) -> Vec<f32> {
        (0..INPUT * INPUT).map(|i| ((i / INPUT) as f32 * 0.07 + (i % INPUT) as f32 * 0.05 + seed as f32).sin() * 0.45).collect()
    }

    #[test]
    fn a_read_agrees_with_the_net_read_the_plain_way() {
        let bytes = file(7);
        let mut net = Net::load(&bytes).unwrap();
        for seed in 0..2 {
            let x = input(seed);
            let mut got = [0f32; READ];
            net.run(&x, &mut got);
            let want = reference(&bytes, &x);
            // The net in f32 and in f64 put a few activations into the next 7-bit step from each
            // other, each moving the answer a little; a mistake in a layer moves it by far more.
            for (g, w) in got.iter().zip(&want) {
                assert!((g - w).abs() < 0.01 * w.abs().max(1.0), "read {got:?}, plainly {want:?}");
            }
        }
    }

    #[test]
    fn a_batch_reads_each_input_as_alone() {
        let mut net = Net::load(&file(3)).unwrap();
        let (a, b) = (input(1), input(2));
        let mut one = [0f32; READ];
        let mut two = [0f32; 2 * READ];
        net.run(&b, &mut one);
        net.run(&[a, b].concat(), &mut two);
        assert_eq!(one[..], two[READ..]);
    }

    #[test]
    fn a_file_of_another_shape_or_length_is_refused() {
        let good = file(1);
        assert!(Net::load(&good[..good.len() - 1]).unwrap_err().0.contains("short"));
        assert!(Net::load(&[good.as_slice(), &[0]].concat()).unwrap_err().0.contains("left over"));
        let mut v2 = good.clone();
        v2[4] = 2;
        assert!(Net::load(&v2).unwrap_err().0.contains("version 2"));
        assert!(Net::load(b"nope").unwrap_err().0.contains("not a Headshot"));
        // Chained widths that are not the net's: a residual convolution narrower than its block's.
        assert!(Net::load(&file_of(1, [32, 64, 32, 128, 128, 256, 256, 256, 384, 384])).unwrap_err().0.contains("convolution 2"));
    }
}
