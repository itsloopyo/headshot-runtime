// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The head's size for depth, measured against keyframes of the face itself.
//!
//! The pose net's size reading wanders by a few percent with the head still (on a webcam at
//! a metre, 2 to 4 cm over 5 s, measured on the owner's LifeCam on 6 November 2026), which
//! no smoothing removes without lagging a real lean. How much the face grew or shrank in
//! the picture can be measured far more finely, by registering the face against an earlier
//! frame of it. So depth is a keyframe's size times the face's scale against that keyframe.
//! Every net reading taken while a keyframe is in use is one more measurement of that
//! keyframe's size, and is averaged into it: a still head gives a still depth, and a lean
//! shows at once at its true size.
//!
//! Registration only holds while the face looks the same, so each keyframe serves the head
//! rotations near its own, and a few are kept: looking back to where a keyframe was made
//! returns to the depth it had there. Through a frame no keyframe registers (a blink, a
//! word), the depth is carried from the frame before by registering the face against that
//! frame, and a new keyframe starts from the depth carried the same way, or from less of that
//! frame's change the faster the head is turning.
//!
//! The estimate steps whenever a reading moves its keyframe or another keyframe takes over,
//! and on a turning head that is every few frames: a new keyframe every 4 degrees, a reading
//! every fourth frame, each reading off by 2 to 3% while the face moves. So the size shown
//! is not the estimate itself. It moves with the face's registered change of scale from the
//! frame before, which is a lean, and closes [`FOLD`] of the rest of its distance to the
//! estimate a frame at 30 frames a second. Taken whole while the head turns, the registered
//! change carried the shown depth away from the readings, so the faster the head turns the less
//! of it is taken ([`TURN_STEP_DEG_S`]). The share closed and the turn's speed go by the
//! frames' capture times: counted in frames, the smoothed depth of owner1.hcr's 15 frame a
//! second copy trailed the 30 frame one by 42 ms where sideways position trailed by 8, and by
//! the clock, 17 ms and 0. The turn is still measured over [`TURN_FRAMES`] frames.

use std::collections::VecDeque;

use crate::quat::{geodesic_deg, Quat};

/// The registered patch's side in pixels.
pub const PATCH: usize = 64;
/// The patch covers this many head half-heights: the head and its outline, whose edge
/// carries the scale where the face has little detail. On a held-out recording with marker-measured head poses, a
/// patch of the face alone (1.35) took the depth error's 90th percentile from 17.7% to 19.7%.
const PATCH_SPAN: f32 = 1.7;
/// The current frame is sampled over this many pixels a side, at the patch's pixel scale,
/// so the face can move and grow inside it.
const WINDOW: usize = 96;
/// A keyframe serves head rotations this close to its own.
pub const KEY_TURN_DEG: f64 = 4.0;
/// Registrations below this normalised correlation are not trusted (a blink, a word, blur).
pub const MIN_CORRELATION: f32 = 0.95;
/// A registered scale past this is a different picture, not a lean.
const MAX_LN_SCALE: f64 = 0.25;
pub const MAX_KEYS: usize = 8;
/// A keyframe's size is the mean of at most this many net readings, so it can still follow
/// the slow change of a long session. At a reading every fourth frame at 30 Hz, 16 s.
pub const MAX_WEIGHT: f64 = 120.0;
/// A reading this far from its keyframe's size, three times running, means the keyframe's
/// size is wrong: it is let converge again quickly.
const DISAGREE_LN: f64 = 0.05;
const DISAGREE_RUNS: u32 = 3;
pub const REWEIGHT: f64 = 2.0;
/// Frames in a row a near keyframe may fail to register before the face is taken to have
/// changed for good (a new expression, new light) and a new keyframe is made.
pub const NEW_KEY_AFTER: u32 = 15;
/// The least weight, in readings, a new keyframe gives the size it was carried to. On a turning
/// head a keyframe lives a few frames and takes a reading or two. At least a
/// whole reading's, with the last frame's registered step and half the weight carried however fast
/// the turn, put the published depth of three recordings with ARKit's distance 7.2% off at the 90th
/// percentile with the head turned past 20 degrees, against 6.2% now.
const MIN_START_WEIGHT: f64 = 0.2;
const KEYS_TRIED: usize = 2;
const ITERATIONS: usize = 30;
/// The share of the distance to the estimate the shown size closes a frame at 30 frames a
/// second. On owner1.hcr,
/// against showing the estimate as it is, depth wobbled 0.06 cm rather than 0.38 through its
/// turns and 0.12 rather than 1.03 through its nods; two second means of it while the head
/// moved were 2.3 cm rms off the net's readings rather than 1.5, and its still stretches at
/// the start and end were unchanged. At 0.2 it wobbled 0.08 and 0.19 cm and was no nearer
/// the readings.
pub const FOLD: f64 = 0.1;
/// The head's turn, in degrees a second, under which the shown size moves with all of the
/// registered change of scale, and over which with none of it (half a degree and two degrees a
/// frame at 30 frames a second). Moving with all of it through every turn put the shown depth
/// of owner1.hcr's moving head 3.1 cm rms off the readings.
const TURN_STEP_DEG_S: (f64, f64) = (15.0, 60.0);
/// The head's turn is measured over this many frames. Measured from one frame to the next,
/// the net's jitter in the rotation of owner1.hcr's leaning head put its fast lean a frame
/// behind; over 4, not behind.
const TURN_FRAMES: usize = 4;

/// A face patch with what inverse-compositional registration needs from it.
struct Template {
    /// Zero mean, unit variance.
    pixels: Vec<f32>,
    /// The six steepest-descent images, per pixel.
    descent: Vec<[f32; 6]>,
    /// `None` when the patch's gradients do not fix all six warp parameters (a flat patch,
    /// or stripes), which then never registers.
    hessian_inv: Option<[[f64; 6]; 6]>,
}

struct Key {
    template: Template,
    /// The frame-pixel side the template was sampled over.
    side: f32,
    rotation: Quat,
    /// ln of the head's half-height, in pixels, in the keyframe.
    ln_size: f64,
    weight: f64,
    disagreements: u32,
    used: u64,
}

/// What [`KeyedDepth::track`] found this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Source {
    /// Registered against an existing keyframe, at this normalised correlation.
    Registered { correlation: f32 },
    /// A new keyframe was made here.
    NewKey,
    /// A keyframe was near but did not register: carried from the frame before. A net
    /// reading of this frame is not taken.
    Held,
    /// The face runs off the picture, so nothing is registered: the size follows the net.
    Keyless,
}

impl Source {
    /// Whether [`KeyedDepth::measure`] takes a net reading of this frame.
    pub fn takes_reading(self) -> bool {
        !matches!(self, Source::Held)
    }
}

#[derive(Default)]
pub struct KeyedDepth {
    keys: Vec<Key>,
    /// The keyframe this frame registered against or made, if any.
    current: Option<usize>,
    /// The last keyframe registered against or made, whose weight a new one inherits.
    last_key: Option<usize>,
    source: Option<Source>,
    /// ln of the face's scale against the current keyframe.
    ln_scale: f64,
    last_ln_size: Option<f64>,
    last_ln_raw: f64,
    misses: u32,
    /// Whether every frame since the last keyframe registered or made was carried by a
    /// registration, so a new keyframe's start can keep some of the last one's weight.
    chain: bool,
    /// The last frame's face patch and the frame-pixel side it covers, for carrying the
    /// depth across a frame no keyframe registers.
    previous: Vec<f32>,
    previous_side: Option<f32>,
    carry: Option<Template>,
    clock: u64,
    /// ln of the half-height shown on the last frame.
    ln_shown: Option<f64>,
    /// This frame's shown ln half-height before it closes on the estimate.
    shown_from: Option<f64>,
    /// The head's rotation and capture time on the last [`TURN_FRAMES`] frames.
    rotations: VecDeque<(Quat, i64)>,
    /// The share of the distance to the estimate the shown size closes this frame: [`FOLD`] a
    /// 30th of a second, none for a frame captured no later than the last.
    fold: f64,
    /// The share of this frame's registered step the shown size takes, and a new keyframe's
    /// start, which keeps the same share of the weight it would have with the head not turning.
    step_share: f64,
    /// This frame's face patch.
    patch: Vec<f32>,
    window: Vec<f32>,
    warped: Vec<f32>,
    normal: Vec<f32>,
    scratch: SampleScratch,
}

impl KeyedDepth {
    pub fn reset(&mut self) {
        self.keys.clear();
        self.current = None;
        self.last_key = None;
        self.source = None;
        self.last_ln_size = None;
        self.previous_side = None;
        self.misses = 0;
        self.chain = false;
        self.ln_shown = None;
        self.shown_from = None;
        self.rotations.clear();
    }

    pub fn key_count(&self) -> usize {
        self.keys.len()
    }

    /// The head's half-height in pixels this frame. `cx`, `cy` and `raw_size` are the pose
    /// net's face centre and half-height on this frame's tracking crop, `rotation` the
    /// head's rotation as the camera sees it, `capture_ns` the frame's capture time.
    #[allow(clippy::too_many_arguments)]
    pub fn track(&mut self, luma: &[u8], w: usize, h: usize, cx: f32, cy: f32, raw_size: f32, rotation: Quat, capture_ns: i64) -> (f32, Source) {
        self.clock += 1;
        let since = |ns: i64| (capture_ns - ns) as f64 * 1e-9;
        let turned = self.rotations.front().filter(|&&(_, ns)| since(ns) > 0.0).map_or(0.0, |&(r, ns)| geodesic_deg(rotation, r) / since(ns));
        self.fold = match self.rotations.back() {
            Some(&(_, ns)) => 1.0 - (1.0 - FOLD).powf(since(ns).max(0.0) * 30.0),
            None => FOLD,
        };
        if self.rotations.len() == TURN_FRAMES {
            self.rotations.pop_front();
        }
        self.rotations.push_back((rotation, capture_ns));
        self.step_share = 1.0 - ((turned - TURN_STEP_DEG_S.0) / (TURN_STEP_DEG_S.1 - TURN_STEP_DEG_S.0)).clamp(0.0, 1.0);
        let ln_raw = (raw_size as f64).ln();
        let side = PATCH_SPAN * raw_size;
        sample_window(luma, w, h, cx, cy, side, PATCH, &mut self.patch, &mut self.scratch);
        if self.patch.iter().any(|v| v.is_nan()) {
            let ln_size = self.raw_carry(ln_raw);
            self.misses = 0;
            self.chain = false;
            return self.finish(ln_size, ln_raw, side, None, Source::Keyless, None);
        }

        let mut near = [(0.0f64, 0usize); MAX_KEYS];
        let mut count = 0;
        for (i, k) in self.keys.iter().enumerate() {
            let turn = geodesic_deg(rotation, k.rotation);
            if turn < KEY_TURN_DEG {
                // Of the near keyframes the one in use is tried first, so a still head keeps
                // one keyframe rather than flickering between two.
                let rank = if Some(i) == self.last_key { -1.0 } else { turn };
                near[count] = (rank, i);
                count += 1;
            }
        }
        let near = &mut near[..count];
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(_, i) in near.iter().take(KEYS_TRIED) {
            let key_side = self.keys[i].side;
            sample_window(luma, w, h, cx, cy, key_side * WINDOW as f32 / PATCH as f32, WINDOW, &mut self.window, &mut self.scratch);
            if let Some((ln_s, correlation)) = register(&self.keys[i].template, &self.window, &mut self.warped, &mut self.normal) {
                if correlation >= MIN_CORRELATION && ln_s.abs() < MAX_LN_SCALE {
                    let step = if self.current == Some(i) {
                        Some(ln_s - self.ln_scale)
                    } else {
                        // Another keyframe than the last frame's: the change is registered
                        // against the last frame itself.
                        let last = self.last_ln_size;
                        self.carry_from_previous(luma, w, h, cx, cy, ln_raw).zip(last).map(|((carried, registered), last)| if registered { carried - last } else { 0.0 })
                    };
                    self.keys[i].used = self.clock;
                    self.ln_scale = ln_s;
                    self.misses = 0;
                    self.chain = true;
                    let ln_size = self.keys[i].ln_size + ln_s;
                    return self.finish(ln_size, ln_raw, side, Some(i), Source::Registered { correlation }, step);
                }
            }
        }

        let carried = self.carry_from_previous(luma, w, h, cx, cy, ln_raw);
        let (ln_size, registered) = carried.unwrap_or_else(|| (self.raw_carry(ln_raw), false));
        self.chain &= registered;
        if !near.is_empty() {
            self.misses += 1;
            if self.misses < NEW_KEY_AFTER {
                return self.finish(ln_size, ln_raw, side, None, Source::Held, self.last_ln_size.map(|last| if registered { ln_size - last } else { 0.0 }));
            }
        }
        self.misses = 0;

        // A keyframe whose start was not registered all the way from the last one (the
        // first, or one after a move too fast to register) holds no information yet: the
        // first net reading sets it.
        // With the head not turning, a registered start is about as good as the last keyframe's
        // size, so it keeps half that keyframe's weight. The face's outline changes as it turns,
        // which registers as a change of scale: the faster the turn, the less of this frame's
        // registered step the start takes, and the less weight it keeps, down to
        // [`MIN_START_WEIGHT`], as it may be missing a lean.
        let weight = match (self.chain, self.last_key) {
            (true, Some(i)) => (0.5 * self.step_share * self.keys[i].weight).max(MIN_START_WEIGHT),
            _ => 0.0,
        };
        self.chain = true;
        let step = self.last_ln_size.map(|last| if registered { ln_size - last } else { 0.0 });
        let ln_size = match self.last_ln_size {
            Some(last) if registered => last + self.step_share * (ln_size - last),
            _ => ln_size,
        };
        let slot = self.keep(side, rotation, ln_size, weight);
        self.ln_scale = 0.0;
        self.finish(ln_size, ln_raw, side, Some(slot), Source::NewKey, step)
    }

    /// Makes this frame's patch a keyframe in the bank, in place of the keyframe used longest
    /// ago once the bank is full (whose memory it takes over), and returns its place.
    fn keep(&mut self, side: f32, rotation: Quat, ln_size: f64, weight: f64) -> usize {
        let used = self.clock;
        if self.keys.len() < MAX_KEYS {
            self.keys.push(Key { template: Template::new(&self.patch), side, rotation, ln_size, weight, disagreements: 0, used });
            return self.keys.len() - 1;
        }
        let lru = (0..self.keys.len()).min_by_key(|&i| self.keys[i].used).expect("the bank is full");
        let key = &mut self.keys[lru];
        key.template.fill(&self.patch, &mut self.normal);
        (key.side, key.rotation, key.ln_size, key.weight, key.disagreements, key.used) = (side, rotation, ln_size, weight, 0, used);
        lru
    }

    /// One net reading of the head's half-height in this frame, after a [`Self::track`]
    /// whose source takes readings: averaged into the keyframe in use. Returns this frame's
    /// half-height again.
    pub fn measure(&mut self, size: f32) -> f32 {
        let ln_measured = (size as f64).ln();
        let (ln_size, fresh) = match (self.source, self.current) {
            (Some(Source::Keyless), _) => (ln_measured, true),
            (Some(Source::Registered { .. } | Source::NewKey), Some(i)) => {
                let key = &mut self.keys[i];
                let fresh = key.weight == 0.0;
                let innovation = ln_measured - self.ln_scale - key.ln_size;
                if innovation.abs() > DISAGREE_LN {
                    key.disagreements += 1;
                    if key.disagreements >= DISAGREE_RUNS {
                        key.weight = key.weight.min(REWEIGHT);
                        key.disagreements = 0;
                    }
                } else {
                    key.disagreements = 0;
                }
                key.weight = (key.weight + 1.0).min(MAX_WEIGHT);
                key.ln_size += innovation / key.weight;
                (key.ln_size + self.ln_scale, fresh)
            }
            (source, _) => panic!("measure follows a track that takes readings, not {source:?}"),
        };
        self.last_ln_size = Some(ln_size);
        self.show(ln_size, fresh).exp() as f32
    }

    /// ln of the half-height shown this frame, for an estimate of `ln_size`: this frame's share
    /// ([`FOLD`] a 30th of a second) of the way from where [`Self::finish`] carried the shown size to, or the estimate itself when
    /// `fresh` (on a keyframe's first reading, or with the face off the picture) or with nothing
    /// to carry from. Folding a keyframe's first reading in like any other put owner1.hcr's
    /// fast leans a frame further behind.
    fn show(&mut self, ln_size: f64, fresh: bool) -> f64 {
        let shown = match self.shown_from {
            Some(from) if !fresh => from + self.fold * (ln_size - from),
            _ => ln_size,
        };
        self.ln_shown = Some(shown);
        shown
    }

    /// The depth carried from the last frame by registering this frame against it, and
    /// whether that registration held; `None` with no last frame to carry from.
    fn carry_from_previous(&mut self, luma: &[u8], w: usize, h: usize, cx: f32, cy: f32, ln_raw: f64) -> Option<(f64, bool)> {
        let last = self.last_ln_size?;
        let prev_side = self.previous_side?;
        let carry = self.carry.get_or_insert_with(Template::empty);
        carry.fill(&self.previous, &mut self.normal);
        sample_window(luma, w, h, cx, cy, prev_side * WINDOW as f32 / PATCH as f32, WINDOW, &mut self.window, &mut self.scratch);
        Some(match register(carry, &self.window, &mut self.warped, &mut self.normal) {
            Some((ln_s, correlation)) if correlation >= MIN_CORRELATION && ln_s.abs() < MAX_LN_SCALE => (last + ln_s, true),
            // A fast move blurs both frames: the net's own size ratio, which roll distorts.
            _ => (last + (ln_raw - self.last_ln_raw), false),
        })
    }

    fn raw_carry(&self, ln_raw: f64) -> f64 {
        self.last_ln_size.map_or(ln_raw, |l| l + (ln_raw - self.last_ln_raw))
    }

    /// Records this frame, whose face patch is in `patch`, and returns its half-height.
    /// `step` is the change of ln size from the frame before as registered, 0 when it did
    /// not register (the net's own size ratio, which roll distorts, is not shown), and
    /// `None` when there is nothing to carry the shown size from.
    fn finish(&mut self, ln_size: f64, ln_raw: f64, side: f32, current: Option<usize>, source: Source, step: Option<f64>) -> (f32, Source) {
        self.current = current;
        if current.is_some() {
            self.last_key = current;
        }
        self.source = Some(source);
        self.last_ln_size = Some(ln_size);
        self.last_ln_raw = ln_raw;
        if source == Source::Keyless {
            self.previous_side = None;
        } else {
            std::mem::swap(&mut self.previous, &mut self.patch);
            self.previous_side = Some(side);
        }
        self.shown_from = self.ln_shown.zip(step).map(|(shown, step)| shown + self.step_share * step);
        (self.show(ln_size, source == Source::Keyless).exp() as f32, source)
    }
}

impl Template {
    fn empty() -> Template {
        Template { pixels: Vec::new(), descent: Vec::new(), hessian_inv: None }
    }

    fn new(window: &[f32]) -> Template {
        let mut t = Template::empty();
        t.fill(window, &mut Vec::new());
        t
    }

    fn fill(&mut self, window: &[f32], scratch: &mut Vec<f32>) {
        normalised(window, scratch);
        std::mem::swap(&mut self.pixels, scratch);
        let pixels = &self.pixels;
        let n = PATCH;
        let c = (n as f32 - 1.0) * 0.5;
        self.descent.clear();
        self.descent.resize(n * n, [0.0; 6]);
        let mut hessian = [[0.0f64; 6]; 6];
        for y in 1..n - 1 {
            for x in 1..n - 1 {
                let gx = 0.5 * (pixels[y * n + x + 1] - pixels[y * n + x - 1]);
                let gy = 0.5 * (pixels[(y + 1) * n + x] - pixels[(y - 1) * n + x]);
                let (u, v) = (x as f32 - c, y as f32 - c);
                let d = [gx * u, gx * v, gy * u, gy * v, gx, gy];
                for a in 0..6 {
                    for b in a..6 {
                        hessian[a][b] += d[a] as f64 * d[b] as f64;
                    }
                }
                self.descent[y * n + x] = d;
            }
        }
        // (Summed above the diagonal only: the products below it are the same.)
        for (a, b) in (0..6).flat_map(|a| (0..a).map(move |b| (a, b))) {
            hessian[a][b] = hessian[b][a];
        }
        self.hessian_inv = invert6(&hessian);
    }
}

/// A sample's two pixels either side and the weight between them, or None outside the frame.
type Tap = Option<(usize, usize, f32)>;

/// [`sample_window`]'s working memory, kept from one call to the next.
#[derive(Default)]
struct SampleScratch {
    /// The box-filtered window before its binomial.
    boxed: Vec<f32>,
    columns: Vec<Tap>,
    rows: Vec<Tap>,
}

/// Zero mean and unit variance over the patch, into `out`; a flat patch stays flat.
fn normalised(p: &[f32], out: &mut Vec<f32>) {
    let n = p.len() as f32;
    let mean = p.iter().sum::<f32>() / n;
    let var = p.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / n;
    let k = if var > 1e-6 { var.sqrt().recip() } else { 0.0 };
    out.clear();
    out.extend(p.iter().map(|v| (v - mean) * k));
}

/// The `side` x `side` frame-pixel square centred on (cx, cy), box-filtered down to `n` x
/// `n` (supersampled bilinear) and softened by a 3x3 binomial. A pixel whose footprint
/// leaves the frame is NaN.
#[allow(clippy::too_many_arguments)]
fn sample_window(luma: &[u8], w: usize, h: usize, cx: f32, cy: f32, side: f32, n: usize, out: &mut Vec<f32>, scratch: &mut SampleScratch) {
    let SampleScratch { boxed: scratch, columns, rows } = scratch;
    let step = side / n as f32;
    let sub = (step.ceil() as usize).clamp(1, 6);
    let x0 = cx - 0.5 * side;
    let y0 = cy - 0.5 * side;
    // Each sample's column and row, worked out once for every sample on it: the two pixels either
    // side and the weight between them, or None outside the frame.
    let taps = |taps: &mut Vec<Tap>, start: f32, last: usize| {
        taps.clear();
        taps.extend((0..n * sub).map(|k| {
            let (i, s) = (k / sub, k % sub);
            let v = start + (i as f32 + (s as f32 + 0.5) / sub as f32) * step - 0.5;
            (v >= 0.0 && v <= last as f32).then(|| {
                let vi = v as usize;
                (vi, (vi + 1).min(last), v - vi as f32)
            })
        }));
    };
    taps(columns, x0, w - 1);
    taps(rows, y0, h - 1);
    scratch.clear();
    scratch.resize(n * n, 0.0);
    let inv = 1.0 / (sub * sub) as f32;
    for j in 0..n {
        for i in 0..n {
            let mut acc = 0.0;
            for &row in &rows[j * sub..(j + 1) * sub] {
                for &column in &columns[i * sub..(i + 1) * sub] {
                    acc += match (column, row) {
                        (Some((xi, x1, ax)), Some((yi, y1, ay))) => {
                            let (top_row, bot_row) = (&luma[yi * w..yi * w + w], &luma[y1 * w..y1 * w + w]);
                            let top = top_row[xi] as f32 + (top_row[x1] as f32 - top_row[xi] as f32) * ax;
                            let bot = bot_row[xi] as f32 + (bot_row[x1] as f32 - bot_row[xi] as f32) * ax;
                            top + (bot - top) * ay
                        }
                        _ => f32::NAN,
                    };
                }
            }
            scratch[j * n + i] = acc * inv;
        }
    }
    out.clear();
    out.resize(n * n, 0.0);
    for j in 0..n {
        for i in 0..n {
            let mut acc = 0.0;
            for (dj, wj) in [(-1i32, 1.0f32), (0, 2.0), (1, 1.0)] {
                for (di, wi) in [(-1i32, 1.0f32), (0, 2.0), (1, 1.0)] {
                    let (y, x) = ((j as i32 + dj).clamp(0, n as i32 - 1) as usize, (i as i32 + di).clamp(0, n as i32 - 1) as usize);
                    acc += wj * wi * scratch[y * n + x];
                }
            }
            out[j * n + i] = acc / 16.0;
        }
    }
}

/// Inverse-compositional Lucas-Kanade with an affine warp, on normalised intensities (so a
/// change of exposure is not a change of scale). `window` is `WINDOW` x `WINDOW` at the
/// template's pixel scale, centred where the template's centre is expected. Returns ln of
/// the face's scale against the template and the normalised correlation at the end, or
/// `None` when the warp leaves the window or does not settle.
// (`!(x > y)` is true of a NaN too, which is refused with the rest.)
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn register(t: &Template, window: &[f32], warped: &mut Vec<f32>, normal: &mut Vec<f32>) -> Option<(f64, f32)> {
    let hessian_inv = t.hessian_inv.as_ref()?;
    let n = PATCH;
    let wn = WINDOW;
    let c = (n as f64 - 1.0) * 0.5;
    let wc = (wn as f64 - 1.0) * 0.5;
    // Template coordinates (centred) to window coordinates (centred): [a b tx; c d ty].
    let mut m = [[1.0f64, 0.0, 0.0], [0.0, 1.0, 0.0]];
    warped.clear();
    warped.resize(n * n, 0.0);
    let sample = |x: f64, y: f64| -> Option<f32> {
        if !(x >= 0.0 && y >= 0.0 && x <= (wn - 1) as f64 && y <= (wn - 1) as f64) {
            return None;
        }
        let (xi, yi) = (x as usize, y as usize);
        let (ax, ay) = ((x - xi as f64) as f32, (y - yi as f64) as f32);
        let (x1, y1) = ((xi + 1).min(wn - 1), (yi + 1).min(wn - 1));
        let p = |cc: usize, r: usize| window[r * wn + cc];
        let top = p(xi, yi) + (p(x1, yi) - p(xi, yi)) * ax;
        let bot = p(xi, y1) + (p(x1, y1) - p(xi, y1)) * ax;
        let v = top + (bot - top) * ay;
        (!v.is_nan()).then_some(v)
    };
    for _ in 0..ITERATIONS {
        for y in 0..n {
            for x in 0..n {
                let (u, v) = (x as f64 - c, y as f64 - c);
                let wx = m[0][0] * u + m[0][1] * v + m[0][2] + wc;
                let wy = m[1][0] * u + m[1][1] * v + m[1][2] + wc;
                warped[y * n + x] = sample(wx, wy)?;
            }
        }
        normalised(warped, normal);
        let mut b = [0.0f64; 6];
        let mut cc = 0.0f64;
        for (k, (&iv, &tv)) in normal.iter().zip(&t.pixels).enumerate() {
            let e = (iv - tv) as f64;
            let d = &t.descent[k];
            for a in 0..6 {
                b[a] += d[a] as f64 * e;
            }
            cc += (iv * tv) as f64;
        }
        let correlation = (cc / (n * n) as f64) as f32;
        let mut dp = [0.0f64; 6];
        for a in 0..6 {
            dp[a] = (0..6).map(|k| hessian_inv[a][k] * b[k]).sum();
        }
        // W(p) <- W(p) o W(dp)^-1.
        let (da, db, dc, dd, dtx, dty) = (1.0 + dp[0], dp[1], dp[2], 1.0 + dp[3], dp[4], dp[5]);
        let det = da * dd - db * dc;
        if det.abs() < 1e-9 {
            return None;
        }
        let inv = [[dd / det, -db / det, (db * dty - dd * dtx) / det], [-dc / det, da / det, (dc * dtx - da * dty) / det]];
        m = [
            [m[0][0] * inv[0][0] + m[0][1] * inv[1][0], m[0][0] * inv[0][1] + m[0][1] * inv[1][1], m[0][0] * inv[0][2] + m[0][1] * inv[1][2] + m[0][2]],
            [m[1][0] * inv[0][0] + m[1][1] * inv[1][0], m[1][0] * inv[0][1] + m[1][1] * inv[1][1], m[1][0] * inv[0][2] + m[1][1] * inv[1][2] + m[1][2]],
        ];
        // Settled: the last step moves the patch's corners by well under a hundredth of a
        // pixel. The correlation is that of the warp just before this last small step.
        if dp[..4].iter().all(|v| v.abs() < 5e-5) && dp[4].abs() < 5e-3 && dp[5].abs() < 5e-3 {
            let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
            if !(det > 0.0) {
                return None;
            }
            return Some((0.5 * det.ln(), correlation));
        }
    }
    None
}

// (`!(x > y)` is true of a NaN too, which is refused with the rest.)
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn invert6(a: &[[f64; 6]; 6]) -> Option<[[f64; 6]; 6]> {
    let scale = a.iter().flatten().fold(0.0f64, |s, v| s.max(v.abs()));
    let mut m = *a;
    let mut inv = [[0.0f64; 6]; 6];
    for (i, row) in inv.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    for col in 0..6 {
        let pivot = (col..6).max_by(|&x, &y| m[x][col].abs().total_cmp(&m[y][col].abs())).expect("six rows");
        m.swap(col, pivot);
        inv.swap(col, pivot);
        let p = m[col][col];
        if !(p.abs() > 1e-12 * scale) {
            return None;
        }
        for k in 0..6 {
            m[col][k] /= p;
            inv[col][k] /= p;
        }
        for r in 0..6 {
            if r != col {
                let f = m[r][col];
                for k in 0..6 {
                    m[r][k] -= f * m[col][k];
                    inv[r][k] -= f * inv[col][k];
                }
            }
        }
    }
    Some(inv)
}
