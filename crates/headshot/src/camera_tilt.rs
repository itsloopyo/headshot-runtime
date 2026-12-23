// SPDX-License-Identifier: LicenseRef-Headshot-Runtime AND Apache-2.0
// Copyright (c) 2026 itsloopyo
// Copyright 2024 ETH Zurich (the parts reproduced from GeoCalib, https://github.com/cvg/GeoCalib
// at commit 1dedb29; Apache-2.0, changed by itsloopyo as THIRD-PARTY-NOTICES.md says)

//! The camera's roll and pitch against gravity, and its field of view, from one frame of the
//! room: the fit that GeoCalib (Veicht et al., ECCV 2024) runs on its network's perspective
//! fields. The network ([`TILT_MODEL`]) gives, at every pixel of its input, which way is up in
//! the picture and how far above or below the horizon that pixel's ray points, each with a
//! confidence. A pinhole camera with the principal point at the centre, a focal length and a
//! gravity direction predicts both fields; Levenberg-Marquardt finds the camera whose fields
//! are nearest, with GeoCalib's Huber loss, confidence weights, damping and start.
//!
//! The frame is the camera's: x right, y down, z forward. `up` is the unit vector pointing
//! up, against gravity. Roll and pitch are GeoCalib's: a camera looking above the horizon has
//! a positive pitch.

#![allow(async_fn_in_trait)]

use crate::nets;

/// Whether a tracker measures the camera's tilt and levels the centre by it unless told not to.
pub const MEASURED_BY_DEFAULT: bool = true;

/// Under the models folder, beside its own licence (CC BY 4.0, not the Headshot Model Licence).
pub const TILT_MODEL: &str = "geocalib/geocalib-pinhole-int8w.onnx";
/// The network's input's short side; the long side keeps the frame's aspect, cut down to a
/// multiple of [`TILT_MULTIPLE`] about the centre.
pub const TILT_SHORT_SIDE: usize = 320;
pub const TILT_MULTIPLE: usize = 32;

const STEPS: usize = 30;
const LAMBDA_START: f64 = 0.1;
const LAMBDA_MIN: f64 = 1e-6;
const LAMBDA_MAX: f64 = 1e2;
const DAMPING_EPS: f64 = 1e-6;
/// The Huber loss's scale for both fields.
const LOSS_SCALE: f64 = 1e-2;
/// GeoCalib's start: a focal length of 0.7 of the long side.
const START_FOCAL: f64 = 0.7;

/// The network's four outputs at its input's size: `up` holds the x plane then the y plane.
pub struct Fields<'a> {
    pub width: usize,
    pub height: usize,
    pub up: &'a [f32],
    pub up_confidence: &'a [f32],
    pub latitude: &'a [f32],
    pub latitude_confidence: &'a [f32],
}

/// The fitted camera, on the field's pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tilt {
    pub up: [f64; 3],
    pub roll_deg: f64,
    pub pitch_deg: f64,
    /// Focal length in the field's pixels.
    pub focal: f64,
    /// Standard deviations from the inverse of the fit's weighted Gauss-Newton Hessian:
    /// relative, for comparing one frame's fit with another's, not calibrated errors.
    pub roll_sd_deg: f64,
    pub pitch_sd_deg: f64,
    pub log_focal_sd: f64,
}

impl Tilt {
    /// The field of view across `extent` pixels of the frame the fields were read from, at
    /// `scale` field pixels to a frame pixel ([`input_size`]'s scale).
    pub fn fov_deg(&self, extent: f64, scale: f64) -> f64 {
        (2.0 * (extent * scale / (2.0 * self.focal)).atan()).to_degrees()
    }
}

/// The network's four outputs for one input, as [`Fields`] reads them.
pub struct FieldsOwned {
    pub up: Vec<f32>,
    pub up_confidence: Vec<f32>,
    pub latitude: Vec<f32>,
    pub latitude_confidence: Vec<f32>,
}

/// The network, run by the host.
pub trait TiltNet {
    /// The fields on one input from [`input_from_luma`]: three planes of `width` by `height`.
    async fn tilt_fields(&mut self, input: &[f32], width: usize, height: usize) -> Result<FieldsOwned, nets::Error>;
}

/// A camera measured from one of its frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraTilt {
    /// Up in the camera's frame: x right, y down, z forward (see the module's doc).
    pub up: [f64; 3],
    pub roll_deg: f64,
    pub pitch_deg: f64,
    /// The diagonal field of view of the frame it was measured on, as the tracker takes one.
    pub fov_deg: f64,
    /// The fit's relative spreads ([`Tilt`]).
    pub roll_sd_deg: f64,
    pub pitch_sd_deg: f64,
    pub log_focal_sd: f64,
}

impl CameraTilt {
    /// Up in the tracker's raw frame, where a tracked pose's rotation is: (-x, y, -z) of the
    /// camera's. That is ARKit's camera axes (OpenCV's turned half a turn about x) turned half
    /// a turn about z. (Measured, not derived: on ARKit sessions the tracker's rotation is
    /// ARKit's head in the camera turned half a turn about the camera's z on both sides, and a
    /// head held upright has its up within 13 to 16 degrees of this one on sessions with the
    /// phone pitched 20 degrees down, against 43 to 50 with z left as it is.)
    pub fn up_in_tracker(&self) -> [f64; 3] {
        up_in_tracker(self.up)
    }

    /// The same camera, its frames turned `clockwise_deg` further clockwise as they are shown
    /// (see [`up_turned`]): roll moves with them, pitch, the field of view and the spreads stay.
    pub fn turned(&self, clockwise_deg: f64) -> CameraTilt {
        let up = up_turned(self.up, clockwise_deg);
        let (roll, pitch) = roll_pitch_from_up(up);
        CameraTilt { up, roll_deg: roll.to_degrees(), pitch_deg: pitch.to_degrees(), ..*self }
    }

    /// Measurements of one camera taken together, each weighted by the inverse of its
    /// spread's square: up by roll's and pitch's, the field of view by the focal length's.
    /// One frame alone can be read badly (a plain wall, a frame taken as the camera woke).
    pub fn combine(reads: &[CameraTilt]) -> CameraTilt {
        assert!(!reads.is_empty(), "a measurement to combine");
        assert!(
            reads.iter().all(|r| [r.roll_sd_deg, r.pitch_sd_deg, r.log_focal_sd].iter().all(|sd| sd.is_finite() && *sd > 0.0)),
            "measurements as measure gives them, every spread finite and over 0: {reads:?}"
        );
        let (mut up, mut up_weight, mut log_tan, mut fov_weight) = ([0.0; 3], 0.0, 0.0, 0.0);
        for r in reads {
            let w = 1.0 / (r.roll_sd_deg.powi(2) + r.pitch_sd_deg.powi(2));
            for (u, v) in up.iter_mut().zip(r.up) {
                *u += w * v;
            }
            up_weight += w;
            let w = 1.0 / r.log_focal_sd.powi(2);
            log_tan += w * (r.fov_deg.to_radians() / 2.0).tan().ln();
            fov_weight += w;
        }
        let n = up.iter().map(|v| v * v).sum::<f64>().sqrt();
        let up = up.map(|v| v / n);
        let (roll, pitch) = roll_pitch_from_up(up);
        // The spread of a weighted mean: the square root of the sum of w² sd² over W².
        let spread = |sd: fn(&CameraTilt) -> f64| reads.iter().map(|r| (sd(r) / (r.roll_sd_deg.powi(2) + r.pitch_sd_deg.powi(2))).powi(2)).sum::<f64>().sqrt() / up_weight;
        CameraTilt {
            up,
            roll_deg: roll.to_degrees(),
            pitch_deg: pitch.to_degrees(),
            fov_deg: (2.0 * (log_tan / fov_weight).exp().atan()).to_degrees(),
            roll_sd_deg: spread(|r| r.roll_sd_deg),
            pitch_sd_deg: spread(|r| r.pitch_sd_deg),
            log_focal_sd: fov_weight.recip().sqrt(),
        }
    }
}

/// Up in the camera's axes, in the tracker's raw frame ([`CameraTilt::up_in_tracker`]).
pub fn up_in_tracker(up: [f64; 3]) -> [f64; 3] {
    [-up[0], up[1], -up[2]]
}

/// Up in the camera's axes when its frames are turned `clockwise_deg` further clockwise as
/// they are shown. In the frame's axes (x right, y down) a clockwise turn takes x toward y:
/// the right edge goes to the bottom, so (1, 0) goes to (cos, sin); z, the view axis, stays.
pub fn up_turned(up: [f64; 3], clockwise_deg: f64) -> [f64; 3] {
    let (s, c) = clockwise_deg.to_radians().sin_cos();
    [up[0] * c - up[1] * s, up[0] * s + up[1] * c, up[2]]
}

/// A device's acceleration with gravity, at rest, is taken as gravity only within this, in m/s².
pub const DEVICE_GRAVITY_RANGE: (f64, f64) = (7.0, 12.5);

/// Up in the axes of a phone's or tablet's front camera (see the module's doc), from the
/// device's acceleration including gravity, held still, and the screen's angle; None for a
/// reading too far from gravity's strength to be it.
///
/// `gravity` is on the device's axes as the W3C DeviceMotionEvent and Android give them: x to
/// the right of the screen and y to its top in the device's natural orientation, z out of the
/// screen toward the person; at rest it points up, away from the ground (lying face up it
/// reads (0, 0, 9.81)). `screen_angle_deg` is `screen.orientation.angle`: the screen's content
/// turned that far counterclockwise from the natural orientation, as a device turned that far
/// counterclockwise shows it upright.
///
/// The camera's frames are taken as upright on the screen as it is shown, as the browser
/// tracker reads them (turned so, where the browser hands them the sensor's way up):
///
/// 1. The screen's axes as shown, on the device's: x_s = cos a x_d - sin a y_d,
///    y_s = sin a x_d + cos a y_d, z_s = z_d. (At a = 90 the device's top points left: the
///    screen's right is the device's bottom, -y_d, and its top is the device's right, x_d.)
/// 2. The front camera looks out of the screen, along z_s, and its frame's y runs down the
///    screen, -y_s. Its x is y cross z = -y_s cross z_s = -x_s: its frames are not mirrored, so
///    the screen's right is the frame's left.
///
/// So up in the camera's axes is (-u.x_s, -u.y_s, u.z_s). A device held upright reads (0, 9.81,
/// 0): up is (0, -1, 0), a level camera's. Lying face up it reads (0, 0, 9.81): up is (0, 0, 1),
/// a camera looking straight up, pitch +90.
pub fn up_from_device_gravity(gravity: [f64; 3], screen_angle_deg: f64) -> Option<[f64; 3]> {
    let n = gravity.iter().map(|v| v * v).sum::<f64>().sqrt();
    if !(DEVICE_GRAVITY_RANGE.0..=DEVICE_GRAVITY_RANGE.1).contains(&n) {
        return None;
    }
    let u = gravity.map(|v| v / n);
    let (s, c) = screen_angle_deg.to_radians().sin_cos();
    let (xs, ys) = (c * u[0] - s * u[1], s * u[0] + c * u[1]);
    Some([-xs, -ys, u[2]])
}

/// One g, in m/s².
pub const STANDARD_GRAVITY: f64 = 9.80665;

/// As [`up_from_device_gravity`], from Core Motion's gravity (`CMDeviceMotion.gravity`): on the
/// same device axes, but in g and pointing down, toward the ground (lying face up it reads
/// (0, 0, -1)).
pub fn up_from_core_motion_gravity(gravity_g: [f64; 3], screen_angle_deg: f64) -> Option<[f64; 3]> {
    up_from_device_gravity(gravity_g.map(|v| -v * STANDARD_GRAVITY), screen_angle_deg)
}

/// Gravity's share in the screen's plane under which a device is taken as lying too flat to say
/// which way up it is held.
pub const PLAIN_TURN_LEAST_IN_PLANE: f64 = 0.7;
/// How far from a quarter turn gravity in the screen's plane may point for a device to be taken
/// as plainly held at that quarter turn, in degrees.
pub const PLAIN_TURN_MOST_OFF_DEG: f64 = 20.0;

/// The screen angle (as [`up_from_device_gravity`] takes it: 0, 90, 180 or 270) a device is
/// plainly held at, by Core Motion's gravity: its top up 0, turned a quarter counterclockwise
/// (its top to the left) 90. None for a device lying near flat or held near a diagonal, where
/// which way up it is held is not plain.
pub fn plain_turn_from_core_motion_gravity(gravity_g: [f64; 3]) -> Option<f64> {
    let up = gravity_g.map(|v| -v);
    let n = up.iter().map(|v| v * v).sum::<f64>().sqrt();
    let in_plane = up[0].hypot(up[1]);
    if n == 0.0 || in_plane < PLAIN_TURN_LEAST_IN_PLANE * n {
        return None;
    }
    // (Up along the device's +y is 0, along +x is 90: the device's right edge is up once it is turned a quarter
    // counterclockwise.)
    let angle = f64::atan2(up[0], up[1]).to_degrees().rem_euclid(360.0);
    let quarter = (angle / 90.0).round() * 90.0;
    ((angle - quarter).abs() <= PLAIN_TURN_MOST_OFF_DEG).then_some(quarter.rem_euclid(360.0))
}

/// Frames longer than this to their short side are not measured (the input would grow with it).
pub const TILT_MOST_ASPECT: f64 = 3.0;
/// A fit whose diagonal field of view is outside this, in degrees, is no camera's.
pub const TILT_FOV_RANGE: (f64, f64) = (15.0, 160.0);

/// The camera's tilt is measured on this many frames, one each [`TILT_EVERY_NS`] at most, and
/// the measurements taken together ([`CameraTilt::combine`]).
pub const TILT_READS: usize = 3;
pub const TILT_EVERY_NS: i64 = 1_000_000_000;

/// When to measure the camera and what to make of the measurements, for a host that runs the
/// net wherever it likes (a thread, a worker): it asks [`Schedule::send_now`] at each frame,
/// measures the frames it is told to, one at a time, and hands each back to
/// [`Schedule::answered`], which gives the tilt to level by once there are [`TILT_READS`]. A
/// new camera, or the same one started again, gets a new schedule. At a recenter the camera is
/// measured again, as it may have been moved: by a new schedule, or by [`Schedule::restart`]
/// while one is measuring. The centre stays levelled as it was until that is done.
#[derive(Debug, Default)]
pub struct Schedule {
    busy: bool,
    next_ns: i64,
    reads: Vec<CameraTilt>,
    done: bool,
    /// The frame out was sent before a restart, so its measurement is let go.
    stale: bool,
}

impl Schedule {
    /// Whether to measure the frame at `now_ns`: none while one is out, none within
    /// [`TILT_EVERY_NS`] of the last, none once the tilt is measured.
    pub fn send_now(&mut self, now_ns: i64) -> bool {
        if self.done || self.busy || now_ns < self.next_ns {
            return false;
        }
        self.busy = true;
        self.next_ns = now_ns + TILT_EVERY_NS;
        true
    }

    /// The measurement of the frame sent. The tilt to level by, once there are enough.
    pub fn answered(&mut self, read: CameraTilt) -> Option<CameraTilt> {
        assert!(self.busy, "a measurement answers a frame sent");
        self.busy = false;
        if std::mem::take(&mut self.stale) {
            return None;
        }
        self.reads.push(read);
        if self.reads.len() < TILT_READS {
            return None;
        }
        self.done = true;
        Some(CameraTilt::combine(&self.reads))
    }

    /// The frame sent could not be measured: whether that ends the measuring. A frame sent before
    /// a restart does not, as the camera may have been moving then.
    pub fn failed(&mut self) -> bool {
        self.busy = false;
        !std::mem::take(&mut self.stale)
    }

    /// Measures from the start, on frames from now on. A frame out is still answered, and one is
    /// sent as soon as it has been.
    pub fn restart(&mut self) {
        *self = Schedule { busy: self.busy, stale: self.busy, ..Schedule::default() };
    }

    /// The tilt is measured: the net can go.
    pub fn done(&self) -> bool {
        self.done
    }

    /// The frames now turn `clockwise_deg` further ([`CameraTilt::turned`]): the measurements
    /// held so far turn with them, so that later ones are taken together with them.
    pub fn turn(&mut self, clockwise_deg: f64) {
        for read in &mut self.reads {
            *read = read.turned(clockwise_deg);
        }
    }
}

/// Measures the camera from one grey frame. A fit that did not settle on a camera (a spread or
/// a number not finite, a field of view out of [`TILT_FOV_RANGE`]) is an error, not a measurement.
pub async fn measure(net: &mut impl TiltNet, luma: &[u8], width: usize, height: usize) -> Result<CameraTilt, nets::Error> {
    check_frame(width, height)?;
    let (input, iw, ih) = input_from_luma(luma, width, height);
    let f = net.tilt_fields(&input, iw, ih).await?;
    settled(&fit(&Fields { width: iw, height: ih, up: &f.up, up_confidence: &f.up_confidence, latitude: &f.latitude, latitude_confidence: &f.latitude_confidence }), width, height)
}

fn fail(message: String) -> nets::Error {
    nets::Error { model: "the camera tilt net", message }
}

/// Fails for a frame the tilt is not measured on: one more than [`TILT_MOST_ASPECT`] times as
/// long as it is wide, or under [`TILT_MULTIPLE`] pixels across.
pub fn check_frame(width: usize, height: usize) -> Result<(), nets::Error> {
    if width.max(height) as f64 > TILT_MOST_ASPECT * width.min(height) as f64 || width.min(height) < TILT_MULTIPLE {
        return Err(fail(format!("a {width}x{height} frame: the tilt is measured on frames at most {TILT_MOST_ASPECT} times as long as wide, and {TILT_MULTIPLE} pixels or more across")));
    }
    Ok(())
}

/// The camera a [`fit`] of the fields of a `width` by `height` frame's input found, or an error
/// where it did not settle on one (a spread or a number not finite, a field of view out of
/// [`TILT_FOV_RANGE`]). For a host that runs the net and the fit itself, as [`measure`] does.
pub fn settled(t: &Tilt, width: usize, height: usize) -> Result<CameraTilt, nets::Error> {
    let (_, _, scale) = input_size(width, height);
    let diagonal = ((width * width + height * height) as f64).sqrt();
    let measured = CameraTilt {
        up: t.up,
        roll_deg: t.roll_deg,
        pitch_deg: t.pitch_deg,
        fov_deg: t.fov_deg(diagonal, scale),
        roll_sd_deg: t.roll_sd_deg,
        pitch_sd_deg: t.pitch_sd_deg,
        log_focal_sd: t.log_focal_sd,
    };
    let sds = [measured.roll_sd_deg, measured.pitch_sd_deg, measured.log_focal_sd];
    if !measured.up.iter().chain(&sds).all(|v| v.is_finite()) || sds.iter().any(|sd| *sd <= 0.0) {
        return Err(fail(format!("the fit did not settle: {measured:?}")));
    }
    if !(TILT_FOV_RANGE.0..=TILT_FOV_RANGE.1).contains(&measured.fov_deg) {
        return Err(fail(format!("the fit gave a field of view of {:.1} degrees, no camera's: {measured:?}", measured.fov_deg)));
    }
    Ok(measured)
}

/// Up from GeoCalib's roll and pitch (radians).
pub fn up_from_roll_pitch(roll: f64, pitch: f64) -> [f64; 3] {
    let (sr, cr) = roll.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    [-sr * cp, -cr * cp, sp]
}

/// GeoCalib's roll and pitch (radians) of a unit up.
pub fn roll_pitch_from_up(up: [f64; 3]) -> (f64, f64) {
    (f64::atan2(-up[0], -up[1]), up[2].clamp(-1.0, 1.0).asin())
}

/// The input size the network reads a `width` by `height` frame at, and the scale from the
/// frame to it: the frame is scaled so its short side is [`TILT_SHORT_SIDE`], then the long
/// side is cut to a multiple of [`TILT_MULTIPLE`] about the centre.
pub fn input_size(width: usize, height: usize) -> (usize, usize, f64) {
    let short = width.min(height);
    let scale = TILT_SHORT_SIDE as f64 / short as f64;
    // (The short side is TILT_SHORT_SIDE itself: n * scale can fall a hair short of it.)
    let cut = |n: usize| if n == short { TILT_SHORT_SIDE } else { ((n as f64 * scale) as usize) / TILT_MULTIPLE * TILT_MULTIPLE };
    (cut(width), cut(height), scale)
}

/// The network's input from a grey frame: three equal planes in 0..1, `iw` by `ih` (from
/// [`input_size`]), each pixel the mean of the frame's pixels it covers, cut about the centre.
pub fn input_from_luma(luma: &[u8], width: usize, height: usize) -> (Vec<f32>, usize, usize) {
    assert_eq!(luma.len(), width * height, "a frame is width times height bytes");
    let (iw, ih, scale) = input_size(width, height);
    let (sw, sh) = (width as f64 * scale, height as f64 * scale);
    let (ox, oy) = ((sw - iw as f64) / 2.0, (sh - ih as f64) / 2.0);
    let mut plane = vec![0f32; iw * ih];
    for y in 0..ih {
        let y0 = (y as f64 + oy) / scale;
        let y1 = (y as f64 + 1.0 + oy) / scale;
        for x in 0..iw {
            let x0 = (x as f64 + ox) / scale;
            let x1 = (x as f64 + 1.0 + ox) / scale;
            plane[y * iw + x] = box_mean(luma, width, height, x0, x1, y0, y1) as f32 / 255.0;
        }
    }
    let mut out = Vec::with_capacity(3 * iw * ih);
    for _ in 0..3 {
        out.extend_from_slice(&plane);
    }
    (out, iw, ih)
}

/// The mean of the frame over [x0, x1) by [y0, y1) in pixels, each pixel weighted by how much
/// of it the box covers.
fn box_mean(luma: &[u8], width: usize, height: usize, x0: f64, x1: f64, y0: f64, y1: f64) -> f64 {
    let (mut sum, mut area) = (0.0, 0.0);
    let ys = (y0.floor() as usize).min(height - 1)..=((y1.ceil() as usize).saturating_sub(1)).min(height - 1);
    for py in ys {
        let wy = (y1.min(py as f64 + 1.0) - y0.max(py as f64)).max(0.0);
        if wy == 0.0 {
            continue;
        }
        let xs = (x0.floor() as usize).min(width - 1)..=((x1.ceil() as usize).saturating_sub(1)).min(width - 1);
        for px in xs {
            let wx = (x1.min(px as f64 + 1.0) - x0.max(px as f64)).max(0.0);
            sum += wx * wy * luma[py * width + px] as f64;
            area += wx * wy;
        }
    }
    sum / area
}

/// The Huber loss of a squared residual over the scale squared, and its first derivative.
fn huber(x: f64) -> (f64, f64) {
    if x <= 1.0 {
        (x, 1.0)
    } else {
        let s = x.sqrt();
        (2.0 * s - 1.0, 1.0 / s)
    }
}

/// Parameters: roll, pitch (radians) and the log of the focal length.
type Params = [f64; 3];

struct System {
    cost: f64,
    grad: [f64; 3],
    hess: [[f64; 3]; 3],
}

fn system(f: &Fields, p: &Params, with_jacobian: bool) -> System {
    let (w, h) = (f.width, f.height);
    let n = w * h;
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    let focal = p[2].exp();
    let g = up_from_roll_pitch(p[0], p[1]);
    let (sr, cr) = p[0].sin_cos();
    let (sp, cp) = p[1].sin_cos();
    let dg = [[-cr * cp, sr * cp, 0.0], [sr * sp, cr * sp, cp]];
    let a2 = LOSS_SCALE * LOSS_SCALE;
    let mut s = System { cost: 0.0, grad: [0.0; 3], hess: [[0.0; 3]; 3] };
    let mut add = |r: &[f64], j: &[[f64; 3]], conf: f64, cost_n: &mut f64| {
        let e: f64 = r.iter().map(|v| v * v).sum();
        let (loss, d1) = huber(e / a2);
        *cost_n += loss * a2 * conf;
        if !with_jacobian {
            return;
        }
        let wt = d1 * conf;
        for (ri, ji) in r.iter().zip(j) {
            for k in 0..3 {
                s.grad[k] += wt * ji[k] * ri;
                for l in 0..3 {
                    s.hess[k][l] += wt * ji[k] * ji[l];
                }
            }
        }
    };
    let (mut up_cost, mut lat_cost) = (0.0, 0.0);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let (u, v) = ((x as f64 - cx) / focal, (y as f64 - cy) / focal);

            // Up: the image of up at the pixel, (gx, gy) - gz (u, v), normalised.
            let px = g[0] - g[2] * u;
            let py = g[1] - g[2] * v;
            let pn = (px * px + py * py).sqrt();
            let (nx, ny) = (px / pn, py / pn);
            let r_up = [f.up[i] as f64 - nx, f.up[n + i] as f64 - ny];
            // d(normalised p) = (I - n n^T) dp / |p|.
            let dn = |dpx: f64, dpy: f64| {
                let d = nx * dpx + ny * dpy;
                [(dpx - nx * d) / pn, (dpy - ny * d) / pn]
            };
            let mut j_up = [[0.0; 3]; 2];
            if with_jacobian {
                for k in 0..2 {
                    let d = dn(dg[k][0] - dg[k][2] * u, dg[k][1] - dg[k][2] * v);
                    j_up[0][k] = d[0];
                    j_up[1][k] = d[1];
                }
                // d(u, v)/d log f = -(u, v).
                let d = dn(g[2] * u, g[2] * v);
                j_up[0][2] = d[0];
                j_up[1][2] = d[1];
            }
            add(&r_up, &j_up, f.up_confidence[i] as f64, &mut up_cost);

            // Latitude: the sine of the angle of the pixel's ray above the horizon.
            let rn = (u * u + v * v + 1.0).sqrt();
            let ray = [u / rn, v / rn, 1.0 / rn];
            let sin_lat = (ray[0] * g[0] + ray[1] * g[1] + ray[2] * g[2]).clamp(-1.0 + 1e-6, 1.0 - 1e-6);
            let r_lat = [(f.latitude[i] as f64).sin() - sin_lat];
            let mut j_lat = [[0.0; 3]; 1];
            if with_jacobian {
                for k in 0..2 {
                    j_lat[0][k] = ray[0] * dg[k][0] + ray[1] * dg[k][1] + ray[2] * dg[k][2];
                }
                // dr/d log f = (-u, -v, 0); d(ray) = (I - ray ray^T) dr / |r|.
                let dr = [-u, -v, 0.0];
                let rd = ray[0] * dr[0] + ray[1] * dr[1];
                j_lat[0][2] = (0..3).map(|k| g[k] * (dr[k] - ray[k] * rd) / rn).sum();
            }
            add(&r_lat, &j_lat, f.latitude_confidence[i] as f64, &mut lat_cost);
        }
    }
    s.cost = (up_cost + lat_cost) / n as f64;
    s
}

/// Solves the 3x3 symmetric positive definite system by Cholesky, or None if it is not.
fn cholesky_solve(a: &[[f64; 3]; 3], b: &[f64; 3]) -> Option<[f64; 3]> {
    let mut l = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..=i {
            let s: f64 = a[i][j] - (0..j).map(|k| l[i][k] * l[j][k]).sum::<f64>();
            if i == j {
                if s <= 0.0 {
                    return None;
                }
                l[i][i] = s.sqrt();
            } else {
                l[i][j] = s / l[j][j];
            }
        }
    }
    let mut y = [0.0; 3];
    for i in 0..3 {
        y[i] = (b[i] - (0..i).map(|k| l[i][k] * y[k]).sum::<f64>()) / l[i][i];
    }
    let mut x = [0.0; 3];
    for i in (0..3).rev() {
        x[i] = (y[i] - (i + 1..3).map(|k| l[k][i] * x[k]).sum::<f64>()) / l[i][i];
    }
    Some(x)
}

fn inverse_diagonal(a: &[[f64; 3]; 3]) -> Option<[f64; 3]> {
    let mut d = [0.0; 3];
    for k in 0..3 {
        let mut e = [0.0; 3];
        e[k] = 1.0;
        d[k] = cholesky_solve(a, &e)?[k];
    }
    Some(d)
}

/// The camera whose perspective fields are nearest the network's. Panics if the fields'
/// lengths do not match their size.
/// Where the fit starts: roll from the up field's mean direction, pitch from the mean
/// latitude, each weighted by its confidence. (GeoCalib starts at roll 0 and steps gravity on
/// the sphere; stepping roll as a number from 0 instead runs off for a camera rolled past about
/// 150 degrees.)
fn start(f: &Fields) -> (f64, f64) {
    let n = f.width * f.height;
    let (mut ux, mut uy, mut lat, mut w) = (0.0, 0.0, 0.0, 0.0);
    for i in 0..n {
        let c = f64::from(f.up_confidence[i]);
        ux += c * f64::from(f.up[i]);
        uy += c * f64::from(f.up[n + i]);
        let c = f64::from(f.latitude_confidence[i]);
        lat += c * f64::from(f.latitude[i]);
        w += c;
    }
    let roll = if ux == 0.0 && uy == 0.0 { 0.0 } else { f64::atan2(-ux, -uy) };
    (roll, if w > 0.0 { lat / w } else { 0.0 })
}

pub fn fit(f: &Fields) -> Tilt {
    let n = f.width * f.height;
    assert!(n > 0, "fields of no pixels");
    assert!(
        f.up.len() == 2 * n && f.up_confidence.len() == n && f.latitude.len() == n && f.latitude_confidence.len() == n,
        "fields of {}x{} pixels take an up field of 2 planes and three of one",
        f.width,
        f.height
    );
    let (roll, pitch) = start(f);
    let mut p: Params = [roll, pitch, (START_FOCAL * f.width.max(f.height) as f64).ln()];
    let mut lambda = LAMBDA_START;
    let mut prev = system(f, &p, false).cost;
    for _ in 0..STEPS {
        let s = system(f, &p, true);
        let mut a = s.hess;
        for (k, row) in a.iter_mut().enumerate() {
            row[k] += (s.hess[k][k] * lambda).max(DAMPING_EPS);
        }
        let Some(delta) = cholesky_solve(&a, &s.grad) else { break };
        let next = [p[0] + delta[0], p[1] + delta[1], p[2] + delta[2]];
        let cost = system(f, &next, false).cost;
        // GeoCalib keeps every step, and only the damping answers a worse cost.
        p = next;
        lambda = (lambda * if cost > prev { 10.0 } else { 0.1 }).clamp(LAMBDA_MIN, LAMBDA_MAX);
        if (cost - prev).abs() <= 1e-8 + 1e-8 * prev.abs() {
            break;
        }
        prev = cost;
    }
    let s = system(f, &p, true);
    let var = inverse_diagonal(&s.hess).unwrap_or([f64::INFINITY; 3]);
    // The fit's up and its roll and pitch both describe the same vector; roll is taken from
    // up so a pitch past 90 degrees reads as the camera it is.
    let up = up_from_roll_pitch(p[0], p[1]);
    let (roll, pitch) = roll_pitch_from_up(up);
    Tilt {
        up,
        roll_deg: roll.to_degrees(),
        pitch_deg: pitch.to_degrees(),
        focal: p[2].exp(),
        roll_sd_deg: var[0].sqrt().to_degrees(),
        pitch_sd_deg: var[1].sqrt().to_degrees(),
        log_focal_sd: var[2].sqrt(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fields a camera with this roll, pitch and focal length predicts, all confident.
    fn fields_of(w: usize, h: usize, roll: f64, pitch: f64, focal: f64) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        let g = up_from_roll_pitch(roll.to_radians(), pitch.to_radians());
        let n = w * h;
        let (mut up, mut lat) = (vec![0f32; 2 * n], vec![0f32; n]);
        for y in 0..h {
            for x in 0..w {
                let (u, v) = ((x as f64 - w as f64 / 2.0) / focal, (y as f64 - h as f64 / 2.0) / focal);
                let (px, py) = (g[0] - g[2] * u, g[1] - g[2] * v);
                let pn = (px * px + py * py).sqrt();
                up[y * w + x] = (px / pn) as f32;
                up[n + y * w + x] = (py / pn) as f32;
                let rn = (u * u + v * v + 1.0).sqrt();
                lat[y * w + x] = ((u * g[0] + v * g[1] + g[2]) / rn).asin() as f32;
            }
        }
        (up, lat, vec![1.0; n])
    }

    fn fit_of(w: usize, h: usize, roll: f64, pitch: f64, focal: f64) -> Tilt {
        let (up, lat, conf) = fields_of(w, h, roll, pitch, focal);
        fit(&Fields { width: w, height: h, up: &up, up_confidence: &conf, latitude: &lat, latitude_confidence: &conf })
    }

    #[test]
    fn the_fit_finds_the_camera_that_made_the_fields() {
        for (roll, pitch, focal) in [(0.0, 0.0, 300.0), (8.0, -20.0, 420.0), (-12.0, 25.0, 250.0), (3.0, -35.0, 600.0)] {
            let t = fit_of(96, 64, roll, pitch, focal);
            assert!((t.roll_deg - roll).abs() < 0.05, "roll {roll}: {t:?}");
            assert!((t.pitch_deg - pitch).abs() < 0.05, "pitch {pitch}: {t:?}");
            assert!((t.focal / focal - 1.0).abs() < 2e-3, "focal {focal}: {t:?}");
        }
    }

    #[test]
    fn roll_and_pitch_go_to_up_and_back() {
        for (r, p) in [(0.0f64, 0.0f64), (0.3, -0.4), (-1.2, 0.7), (2.5, 0.1)] {
            let (r2, p2) = roll_pitch_from_up(up_from_roll_pitch(r, p));
            assert!((r2 - r).abs() < 1e-12 && (p2 - p).abs() < 1e-12, "{r} {p} -> {r2} {p2}");
        }
        assert_eq!(up_from_roll_pitch(0.0, 0.0), [-0.0, -1.0, 0.0], "a level camera's up is -y");
    }

    #[test]
    fn a_camera_looking_down_has_a_negative_pitch_and_up_leans_back() {
        let up = up_from_roll_pitch(0.0, -20f64.to_radians());
        assert!(up[2] < 0.0, "looking down, up points back toward the camera: {up:?}");
    }

    #[test]
    fn the_input_keeps_the_aspect_cut_to_a_multiple_of_32() {
        assert_eq!(input_size(1280, 720), (544, 320, 0.4444444444444444));
        assert_eq!(input_size(640, 480), (416, 320, 2.0 / 3.0));
        assert_eq!(input_size(480, 640), (320, 416, 2.0 / 3.0));
    }

    #[test]
    fn the_input_is_three_equal_planes_of_the_frame_averaged_down() {
        let (w, h) = (640, 480);
        let luma: Vec<u8> = (0..w * h).map(|i| if (i % w) < w / 2 { 0 } else { 255 }).collect();
        let (input, iw, ih) = input_from_luma(&luma, w, h);
        assert_eq!((iw, ih), (416, 320));
        let n = iw * ih;
        assert_eq!(&input[..n], &input[n..2 * n]);
        assert_eq!(&input[..n], &input[2 * n..]);
        assert_eq!(input[10], 0.0);
        assert_eq!(input[iw - 10], 1.0);
        // The frame's middle column straddles the cut's middle.
        let mid = input[iw / 2 - 1] + input[iw / 2];
        assert!((0.0..=2.0).contains(&mid));
    }

    fn now<F: std::future::Future>(f: F) -> F::Output {
        let mut f = std::pin::pin!(f);
        match std::future::Future::poll(f.as_mut(), &mut std::task::Context::from_waker(std::task::Waker::noop())) {
            std::task::Poll::Ready(out) => out,
            std::task::Poll::Pending => panic!("the synthetic net answers at once"),
        }
    }

    struct Synthetic(f64, f64, f64);

    impl TiltNet for Synthetic {
        async fn tilt_fields(&mut self, _input: &[f32], width: usize, height: usize) -> Result<FieldsOwned, nets::Error> {
            let (up, latitude, conf) = fields_of(width, height, self.0, self.1, self.2);
            Ok(FieldsOwned { up, up_confidence: conf.clone(), latitude, latitude_confidence: conf })
        }
    }

    #[test]
    fn a_camera_rolled_most_of_a_turn_is_still_found() {
        for roll in [160.0, 175.0, -170.0, 179.0] {
            let (w, h) = (96, 64);
            let (up, latitude, conf) = fields_of(w, h, roll, -10.0, 60.0);
            let t = fit(&Fields { width: w, height: h, up: &up, up_confidence: &conf, latitude: &latitude, latitude_confidence: &conf });
            let dr = (t.roll_deg - roll + 540.0).rem_euclid(360.0) - 180.0;
            assert!(dr.abs() < 0.1 && (t.pitch_deg + 10.0).abs() < 0.1 && (t.focal / 60.0 - 1.0).abs() < 0.01, "roll {roll}: {t:?}");
        }
    }

    struct Blank;

    impl TiltNet for Blank {
        async fn tilt_fields(&mut self, _input: &[f32], width: usize, height: usize) -> Result<FieldsOwned, nets::Error> {
            let n = width * height;
            Ok(FieldsOwned { up: vec![0.0; 2 * n], up_confidence: vec![0.0; n], latitude: vec![0.0; n], latitude_confidence: vec![0.0; n] })
        }
    }

    #[test]
    fn a_fit_that_does_not_settle_and_an_odd_frame_are_errors() {
        let e = now(measure(&mut Blank, &vec![0u8; 640 * 480], 640, 480)).unwrap_err();
        assert!(e.message.contains("did not settle") || e.message.contains("no camera's"), "{e}");
        let e = now(measure(&mut Synthetic(0.0, 0.0, 300.0), &vec![0u8; 4000 * 10], 4000, 10)).unwrap_err();
        assert!(e.message.contains("4000x10"), "{e}");
    }

    #[test]
    fn the_short_side_is_always_read_at_320() {
        for n in 32..4321 {
            assert_eq!(input_size(n * 2, n).1, TILT_SHORT_SIDE, "{n}");
            assert_eq!(input_size(n, n * 2).0, TILT_SHORT_SIDE, "{n}");
        }
    }

    #[test]
    fn a_measure_gives_the_frames_diagonal_fov_and_the_trackers_up() {
        let (w, h) = (1280usize, 720usize);
        let luma = vec![128u8; w * h];
        // A 1280x720 frame is read at 544x320, 320/720 of a field pixel to a frame pixel: a
        // field focal of 300 is 675 frame pixels, a diagonal fov of 2 atan(1468.6 / 1350).
        let t = now(measure(&mut Synthetic(5.0, -20.0, 300.0), &luma, w, h)).unwrap();
        assert!((t.roll_deg - 5.0).abs() < 0.05 && (t.pitch_deg + 20.0).abs() < 0.05, "{t:?}");
        let want = (2.0 * (((w * w + h * h) as f64).sqrt() / 1350.0).atan()).to_degrees();
        assert!((t.fov_deg - want).abs() < 0.1, "fov {} want {want}", t.fov_deg);
        let u = t.up_in_tracker();
        assert_eq!(u, [-t.up[0], t.up[1], -t.up[2]]);
    }

    fn read(roll: f64, pitch: f64, fov: f64, sd: f64) -> CameraTilt {
        CameraTilt { up: up_from_roll_pitch(roll.to_radians(), pitch.to_radians()), roll_deg: roll, pitch_deg: pitch, fov_deg: fov, roll_sd_deg: sd, pitch_sd_deg: sd, log_focal_sd: sd / 10.0 }
    }

    #[test]
    fn a_schedule_sends_a_frame_a_second_one_at_a_time_and_levels_after_three() {
        let mut s = Schedule::default();
        assert!(s.send_now(0));
        assert!(!s.send_now(2 * TILT_EVERY_NS), "one out at a time");
        assert_eq!(s.answered(read(1.0, -10.0, 70.0, 1.0)), None);
        assert!(!s.send_now(TILT_EVERY_NS - 1), "a second apart");
        assert!(s.send_now(TILT_EVERY_NS));
        assert_eq!(s.answered(read(1.0, -10.0, 70.0, 1.0)), None);
        assert!(s.send_now(5 * TILT_EVERY_NS));
        let tilt = s.answered(read(1.0, -10.0, 70.0, 1.0)).expect("three reads level");
        assert!((tilt.pitch_deg + 10.0).abs() < 1e-9);
        assert!(s.done() && !s.send_now(9 * TILT_EVERY_NS));
    }

    #[test]
    fn a_schedule_restarted_lets_go_of_what_it_read_before_and_of_the_frame_out() {
        let (old, new) = (read(1.0, -10.0, 70.0, 1.0), read(1.0, 15.0, 70.0, 1.0));
        let mut s = Schedule::default();
        for k in 0..2 {
            assert!(s.send_now(k * TILT_EVERY_NS));
            assert_eq!(s.answered(old), None);
        }
        assert!(s.send_now(2 * TILT_EVERY_NS));
        s.restart();
        s.restart();
        assert!(!s.send_now(2 * TILT_EVERY_NS + 1), "still one out at a time");
        assert_eq!(s.answered(old), None, "the third read is from before the restart");
        for k in 0..2 {
            assert!(s.send_now(2 * TILT_EVERY_NS + 2 + k * TILT_EVERY_NS), "read {k}, the first as soon as the frame out is answered");
            assert_eq!(s.answered(new), None);
        }
        assert!(s.send_now(5 * TILT_EVERY_NS));
        let tilt = s.answered(new).expect("three reads since the restart level");
        assert!((tilt.pitch_deg - 15.0).abs() < 1e-9, "{tilt:?}");
        s.restart();
        assert!(!s.done() && s.send_now(5 * TILT_EVERY_NS + 1), "one that is done measures again");
        s.restart();
        assert!(!s.failed(), "a failure on a frame from before the restart ends nothing");
        assert!(s.send_now(5 * TILT_EVERY_NS + 2));
        assert!(s.failed(), "one on a frame since does");
    }

    #[test]
    fn a_turn_of_the_frames_turns_up_with_them_and_back() {
        // Frames turned a quarter clockwise take their top to the right: up, near -y before,
        // is near +x after.
        let t = read(10.0, -20.0, 70.0, 1.0);
        let q = t.turned(90.0);
        assert!((q.up[0] - (-t.up[1])).abs() < 1e-12 && (q.up[1] - t.up[0]).abs() < 1e-12 && q.up[2] == t.up[2], "{q:?}");
        assert!(q.up[0] > 0.9, "the top went to the right: {q:?}");
        assert!((q.pitch_deg - t.pitch_deg).abs() < 1e-9 && q.fov_deg == t.fov_deg && q.roll_sd_deg == t.roll_sd_deg);
        let back = q.turned(270.0);
        assert!(back.up.iter().zip(t.up).all(|(a, b)| (a - b).abs() < 1e-12) && (back.roll_deg - t.roll_deg).abs() < 1e-9, "{back:?}");
    }

    #[test]
    fn reads_held_turn_with_the_frames_and_combine_with_reads_taken_after() {
        let mut s = Schedule::default();
        assert!(s.send_now(0));
        assert!(s.answered(read(5.0, -20.0, 70.0, 1.0)).is_none());
        s.turn(90.0);
        for k in 1..3 {
            assert!(s.send_now(k * TILT_EVERY_NS));
            if let Some(t) = s.answered(read(-85.0, -20.0, 70.0, 1.0)) {
                assert!((t.roll_deg + 85.0).abs() < 1e-6 && (t.pitch_deg + 20.0).abs() < 1e-6, "{t:?}");
                return;
            }
        }
        panic!("three reads did not level");
    }

    #[test]
    fn a_device_upright_and_lying_face_up_give_a_level_camera_and_one_looking_up() {
        let level = up_from_device_gravity([0.0, 9.81, 0.0], 0.0).unwrap();
        assert!((level[1] + 1.0).abs() < 1e-12 && level[0].abs() < 1e-12 && level[2].abs() < 1e-12, "{level:?}");
        let up = up_from_device_gravity([0.0, 0.0, 9.81], 0.0).unwrap();
        let (_, pitch) = roll_pitch_from_up(up);
        assert!((pitch.to_degrees() - 90.0).abs() < 1e-9, "{up:?}");
        // Tipped back 20 degrees, so the screen and the camera face 20 degrees above the horizon.
        let back = 20f64.to_radians();
        let tipped = up_from_device_gravity([0.0, 9.81 * back.cos(), 9.81 * back.sin()], 0.0).unwrap();
        assert!((roll_pitch_from_up(tipped).1.to_degrees() - 20.0).abs() < 1e-9, "{tipped:?}");
    }

    #[test]
    fn a_device_turned_on_its_side_with_the_screen_turned_too_is_still_level() {
        // Turned a quarter counterclockwise (its top to the left): gravity reads along +x, and
        // the screen's angle is 90. The frames are upright on the screen: a level camera.
        let up = up_from_device_gravity([9.81, 0.0, 0.0], 90.0).unwrap();
        assert!((up[1] + 1.0).abs() < 1e-12 && up[0].abs() < 1e-12, "{up:?}");
        // And clockwise (top to the right), at 270.
        let up = up_from_device_gravity([-9.81, 0.0, 0.0], 270.0).unwrap();
        assert!((up[1] + 1.0).abs() < 1e-12 && up[0].abs() < 1e-12, "{up:?}");
        // Upright, its top leant 10 degrees to the left (counterclockwise as the person sees it,
        // a turn of +10 degrees about z_d, which is the camera's z): the camera is rolled +10
        // degrees about its view axis, and up in its frame leans the other way, to -x.
        let r = 10f64.to_radians();
        let rolled = up_from_device_gravity([9.81 * r.sin(), 9.81 * r.cos(), 0.0], 0.0).unwrap();
        assert!((rolled[0] + r.sin()).abs() < 1e-12 && (rolled[1] + r.cos()).abs() < 1e-12, "{rolled:?}");
        assert!((roll_pitch_from_up(rolled).0.to_degrees() - 10.0).abs() < 1e-9);
        assert_eq!(up_from_device_gravity([0.0, 0.0, 0.5], 0.0), None, "a free fall is no gravity");
    }

    fn assert_up(got: [f64; 3], want: [f64; 3], what: &str) {
        assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9), "{what}: up {got:?}, not {want:?}");
    }

    #[test]
    fn core_motion_gravity_levels_a_camera_held_upright_on_either_side_and_upside_down() {
        // (Core Motion's gravity points at the ground, in g: upright it reads (0, -1, 0).)
        for (gravity, turn, what) in [
            ([0.0, -1.0, 0.0], 0.0, "upright"),
            ([-1.0, 0.0, 0.0], 90.0, "its top to the left"),
            ([0.0, 1.0, 0.0], 180.0, "upside down"),
            ([1.0, 0.0, 0.0], 270.0, "its top to the right"),
        ] {
            assert_eq!(plain_turn_from_core_motion_gravity(gravity), Some(turn), "{what}");
            assert_up(up_from_core_motion_gravity(gravity, turn).unwrap(), [0.0, -1.0, 0.0], what);
        }
    }

    #[test]
    fn core_motion_gravity_of_a_device_tipped_back_pitches_the_camera_up_however_it_is_held() {
        let back = 25f64.to_radians();
        let (c, s) = (back.cos(), back.sin());
        // Tipped back, the screen faces up a little: gravity gains -z on the device's axes.
        for (gravity, what) in [([0.0, -c, -s], "upright"), ([-c, 0.0, -s], "its top to the left"), ([c, 0.0, -s], "its top to the right")] {
            let turn = plain_turn_from_core_motion_gravity(gravity).expect(what);
            let (roll, pitch) = roll_pitch_from_up(up_from_core_motion_gravity(gravity, turn).unwrap());
            assert!(roll.abs() < 1e-9 && (pitch.to_degrees() - 25.0).abs() < 1e-9, "{what}: roll {roll}, pitch {}", pitch.to_degrees());
        }
        // Lying face up, the camera looks straight up.
        let (_, pitch) = roll_pitch_from_up(up_from_core_motion_gravity([0.0, 0.0, -1.0], 0.0).unwrap());
        assert!((pitch.to_degrees() - 90.0).abs() < 1e-9);
    }

    #[test]
    fn core_motion_gravity_is_the_browsers_turned_round_and_in_g() {
        let r = 10f64.to_radians();
        // (Lying face up the browser reads +z and Core Motion -z; held upright, +y and -y.)
        assert_eq!(up_from_core_motion_gravity([0.0, 0.0, -1.0], 0.0), up_from_device_gravity([0.0, 0.0, STANDARD_GRAVITY], 0.0));
        assert_eq!(up_from_core_motion_gravity([0.0, -1.0, 0.0], 90.0), up_from_device_gravity([0.0, STANDARD_GRAVITY, 0.0], 90.0));
        // Upright, its top leant 10 degrees to the left: the camera is rolled +10 degrees, as the browser's test has it.
        let (roll, _) = roll_pitch_from_up(up_from_core_motion_gravity([-r.sin(), -r.cos(), 0.0], 0.0).unwrap());
        assert!((roll.to_degrees() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn a_turn_is_plain_only_off_the_diagonals_and_off_the_flat() {
        let at = |deg: f64, flat_deg: f64| {
            let (a, f) = (deg.to_radians(), flat_deg.to_radians());
            // Up at `deg` in the screen's plane (0 the device's top), tipped `flat_deg` toward lying face up.
            [-(a.sin() * f.cos()), -(a.cos() * f.cos()), -f.sin()]
        };
        assert_eq!(plain_turn_from_core_motion_gravity(at(15.0, 0.0)), Some(0.0));
        assert_eq!(plain_turn_from_core_motion_gravity(at(-18.0, 0.0)), Some(0.0));
        assert_eq!(plain_turn_from_core_motion_gravity(at(105.0, 40.0)), Some(90.0));
        assert_eq!(plain_turn_from_core_motion_gravity(at(255.0, 0.0)), Some(270.0));
        assert_eq!(plain_turn_from_core_motion_gravity(at(45.0, 0.0)), None, "a diagonal");
        assert_eq!(plain_turn_from_core_motion_gravity(at(115.0, 0.0)), None, "nearer a diagonal than a quarter");
        assert_eq!(plain_turn_from_core_motion_gravity(at(0.0, 50.0)), None, "near flat");
        assert_eq!(plain_turn_from_core_motion_gravity([0.0, 0.0, 0.0]), None, "no gravity");
    }

    #[test]
    fn a_combine_leans_to_the_surer_reads() {
        let c = CameraTilt::combine(&[read(-2.5, 1.2, 96.6, 5.0), read(2.0, -6.0, 85.0, 1.0), read(2.2, -6.4, 86.0, 1.0)]);
        assert!((c.pitch_deg + 6.0).abs() < 0.3 && (c.roll_deg - 2.0).abs() < 0.2, "{c:?}");
        assert!((c.fov_deg - 85.6).abs() < 0.5, "{c:?}");
        assert!(c.pitch_sd_deg < 1.0 && c.log_focal_sd < 0.1, "three reads are surer than one: {c:?}");
        let one = read(3.0, -10.0, 70.0, 1.0);
        let alone = CameraTilt::combine(&[one]);
        assert!((alone.roll_deg - 3.0).abs() < 1e-9 && (alone.pitch_deg + 10.0).abs() < 1e-9 && (alone.fov_deg - 70.0).abs() < 1e-9);
        assert!((alone.pitch_sd_deg - 1.0).abs() < 1e-9 && (alone.log_focal_sd - 0.1).abs() < 1e-9, "{alone:?}");
    }

    #[test]
    fn a_fov_is_taken_back_to_the_frame() {
        let t = Tilt { up: [0.0, -1.0, 0.0], roll_deg: 0.0, pitch_deg: 0.0, focal: 160.0, roll_sd_deg: 0.0, pitch_sd_deg: 0.0, log_focal_sd: 0.0 };
        // 320 field pixels at a focal of 160 cover 90 degrees, at any scale of the frame.
        assert!((t.fov_deg(320.0, 1.0) - 90.0).abs() < 1e-9);
        assert!((t.fov_deg(720.0, 320.0 / 720.0) - 90.0).abs() < 1e-9);
    }
}
