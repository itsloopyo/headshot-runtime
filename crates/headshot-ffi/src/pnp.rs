// SPDX-License-Identifier: LicenseRef-Headshot-Runtime AND MIT
// Copyright (c) 2026 itsloopyo
// Copyright (c) 2020 USC Institute for Creative Technologies (MODEL's points, taken from
// ICT-FaceKit's generic neutral mesh; MIT, see THIRD-PARTY-NOTICES.md)

//! The head's turn and place from Vision's landmarks of the face in the picture (its eyes,
//! eyebrows, nose, the nose's crest, the face's middle line and the lips' outline: [`POINTS`] of
//! them), fitted to a rigid face of average shape: the rotation and translation whose
//! projection, at the camera's field of view, lies nearest the points (Levenberg-Marquardt on
//! the reprojection error, with a point far off the rest weighed less, Huber's way, as Vision's
//! landmarks on the far side of a face turned well away are).
//!
//! Frames: the face model's is the camera's view of a face looking straight at it, x to the
//! picture's right (the face's own left), y up, z toward the camera, millimetres. The camera's
//! is x right, y down, z into the scene (the pinhole's), so a face looking straight at it has
//! the rotation `FRONT`.

/// The landmarks fitted, in the order they are given: Vision's regions (revision 3) leftEye (6
/// points), rightEye (6), leftEyebrow (6), rightEyebrow (6), nose (8), noseCrest (6), the first
/// 9 of medianLine (its last is the chin, on the face's outline) and outerLips (14). The face's
/// outline is left out: turned, it is the silhouette, not points on the face; and the pupils
/// and the inner lips, which move on a still head.
pub const POINTS: usize = 61;

/// The face, millimetres, the landmarks in [`POINTS`]'s order. Where Vision puts them on an
/// average face: ICT-FaceKit's generic neutral mesh (MIT; USC Institute for Creative
/// Technologies) drawn looking at the camera, each point taken from the surface under it
/// (`headshot-vision face-model`), then made symmetric (moved across by the face's middle line,
/// 0.7 mm off, and each point averaged with the mirror of its nearest partner, which is not
/// always the point of the same place on the other side, so a few pairs are a few millimetres
/// short of mirrors). The nose's tip
/// (noseCrest's fourth) is the origin. Six points (the nose's tip, the chin, the eyes' and the
/// mouth's corners) fitted on a real face lost the turn past 45 degrees and read a nod as two
/// thirds of it; these many, the far ones weighed less, follow both.
pub const MODEL: [[f64; 3]; POINTS] = [
    // leftEye (6)
    [-42.6, 27.9, -37.9], [-35.2, 30.4, -34.0], [-24.7, 30.5, -35.3], [-20.9, 29.5, -35.8], [-24.7, 26.8, -33.3], [-35.0, 26.0, -33.8],
    // rightEye (6)
    [42.6, 27.9, -37.9], [35.2, 30.4, -34.0], [20.9, 29.5, -35.8], [17.3, 28.4, -36.5], [21.0, 27.6, -34.9], [35.0, 26.0, -33.8],
    // leftEyebrow (6)
    [-54.5, 47.4, -41.6], [-32.1, 52.1, -27.7], [-10.6, 47.0, -23.9], [-11.8, 40.0, -27.6], [-32.3, 44.9, -30.6], [-53.9, 43.2, -41.5],
    // rightEyebrow (6)
    [54.5, 47.4, -41.6], [32.1, 52.1, -27.7], [10.6, 47.0, -23.9], [11.8, 40.0, -27.6], [32.3, 44.9, -30.6], [53.9, 43.2, -41.5],
    // nose (8)
    [0.0, 22.4, -14.7], [-11.5, 1.0, -6.8], [-11.3, -13.1, -19.0], [-2.9, -12.3, -6.3], [0.0, -12.7, -6.4], [8.7, -12.6, -17.1], [11.3, -13.1, -19.0], [11.5, 1.0, -6.8],
    // noseCrest (6)
    [0.0, 33.9, -23.1], [0.0, 22.4, -14.7], [0.0, 10.8, -5.9], [0.0, 0.0, 0.0], [-10.4, -5.0, -5.3], [10.4, -5.0, -5.3],
    // medianLine (9)
    [0.0, 33.9, -23.1], [0.0, 22.4, -14.7], [0.0, 10.8, -5.9], [0.0, 0.0, 0.0], [0.0, -12.7, -6.4], [0.0, -32.6, -12.1], [0.0, -37.3, -14.6], [0.0, -37.5, -15.1], [0.0, -44.7, -14.1],
    // outerLips (14)
    [-17.5, -34.6, -18.6], [-11.2, -32.9, -14.9], [-5.2, -31.5, -12.5], [0.0, -32.6, -12.1], [2.6, -32.1, -12.4], [8.0, -32.2, -13.7], [17.5, -34.6, -18.6], [24.1, -36.7, -24.5], [16.8, -41.1, -20.1], [8.4, -43.8, -14.9], [0.0, -44.7, -14.1], [-8.4, -43.8, -14.9], [-16.8, -41.1, -20.1], [-24.1, -36.7, -24.5],
];

/// The head's centre in the model, millimetres: the eyes' outer corners' midpoint less the core's eye anchor
/// (headshot::output's EYE_UP_CM and EYE_FORWARD_CM), so that the core's anchoring puts the
/// pose back at the eyes as it does the Headshot tracker's.
pub const HEAD_CENTRE: [f64; 3] = [0.0, 27.9 - 35.0, -37.9 - 25.0];

pub type Mat = [[f64; 3]; 3];

/// A face looking straight at the camera.
pub const FRONT: Mat = [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]];

#[derive(Debug, Clone, Copy)]
pub struct Fit {
    /// The model to the camera's frame.
    pub rotation: Mat,
    /// The model's origin (the nose's tip) in the camera's frame, millimetres.
    pub translation: [f64; 3],
    /// The points' root mean square distance from where the fit puts them, pixels.
    pub rms_px: f64,
}

/// The camera: focal lengths and centre, pixels.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
}

impl Camera {
    /// A `w` by `h` picture at this diagonal field of view, as the core's tracker takes it (position_mm).
    pub fn new(w: f64, h: f64, fov_deg: f64) -> Camera {
        let diag = fov_deg.to_radians();
        let fov_w = 2.0 * ((diag / 2.0).tan() / (1.0 + (h / w) * (h / w)).sqrt()).atan();
        let fov_h = 2.0 * ((diag / 2.0).tan() / (1.0 + (w / h) * (w / h)).sqrt()).atan();
        Camera { fx: 0.5 * w / (0.5 * fov_w).tan(), fy: 0.5 * h / (0.5 * fov_h).tan(), cx: 0.5 * w, cy: 0.5 * h }
    }

    pub fn project(&self, p: [f64; 3]) -> [f64; 2] {
        [self.fx * p[0] / p[2] + self.cx, self.fy * p[1] / p[2] + self.cy]
    }
}

pub fn mul(a: &Mat, b: &Mat) -> Mat {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

pub fn apply(m: &Mat, v: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| (0..3).map(|k| m[i][k] * v[k]).sum())
}

/// The rotation by `w` (axis times angle, radians).
pub fn exp(w: [f64; 3]) -> Mat {
    let t = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    if t < 1e-12 {
        return [[1.0, -w[2], w[1]], [w[2], 1.0, -w[0]], [-w[1], w[0], 1.0]];
    }
    let k = [w[0] / t, w[1] / t, w[2] / t];
    let (s, c) = t.sin_cos();
    let v = 1.0 - c;
    [
        [c + k[0] * k[0] * v, k[0] * k[1] * v - k[2] * s, k[0] * k[2] * v + k[1] * s],
        [k[1] * k[0] * v + k[2] * s, c + k[1] * k[1] * v, k[1] * k[2] * v - k[0] * s],
        [k[2] * k[0] * v - k[1] * s, k[2] * k[1] * v + k[0] * s, c + k[2] * k[2] * v],
    ]
}

/// The landmarks of a frame, in [`MODEL`]'s order, in the picture's pixels: None where Vision
/// did not give that one.
pub type Points = [Option<[f64; 2]>; POINTS];

/// Each point's distance from where the pose puts it, pixels (None where it was not given);
/// None when a point falls behind the camera.
fn distances(camera: &Camera, rotation: &Mat, translation: [f64; 3], points: &Points) -> Option<[Option<f64>; POINTS]> {
    let mut d = [None; POINTS];
    for (i, (m, u)) in MODEL.iter().zip(points).enumerate() {
        let Some(u) = u else { continue };
        let p = apply(rotation, *m);
        let p = [p[0] + translation[0], p[1] + translation[1], p[2] + translation[2]];
        if p[2] <= 1.0 {
            return None;
        }
        let q = camera.project(p);
        d[i] = Some((q[0] - u[0]).hypot(q[1] - u[1]));
    }
    Some(d)
}

/// The weighed squared error of a pose (infinite where a point falls behind the camera).
fn cost(camera: &Camera, rotation: &Mat, translation: [f64; 3], points: &Points, weights: &[f64; POINTS]) -> f64 {
    distances(camera, rotation, translation, points).map_or(f64::INFINITY, |d| d.iter().zip(weights).filter_map(|(d, w)| d.map(|d| w * d * d)).sum())
}

/// The points' root mean square distance from where the pose puts them, pixels.
fn rms(camera: &Camera, rotation: &Mat, translation: [f64; 3], points: &Points) -> f64 {
    let Some(d) = distances(camera, rotation, translation, points) else { return f64::INFINITY };
    let n = d.iter().flatten().count();
    (d.iter().flatten().map(|d| d * d).sum::<f64>() / n.max(1) as f64).sqrt()
}

/// How many points were given.
pub fn given(points: &Points) -> usize {
    points.iter().flatten().count()
}

/// Where to start the fit with no fit before: a face at the distance the points' spread in the
/// picture gives against the model's, along the ray to their middle.
pub fn start(camera: &Camera, points: &Points) -> [f64; 3] {
    let pairs = || MODEL.iter().zip(points).filter_map(|(m, u)| u.map(|u| (*m, u)));
    let n = pairs().count().max(1) as f64;
    let (mx, my) = (pairs().map(|p| p.0[0]).sum::<f64>() / n, pairs().map(|p| p.0[1]).sum::<f64>() / n);
    let (ux, uy) = (pairs().map(|p| p.1[0]).sum::<f64>() / n, pairs().map(|p| p.1[1]).sum::<f64>() / n);
    let model = (pairs().map(|p| (p.0[0] - mx).powi(2) + (p.0[1] - my).powi(2)).sum::<f64>() / n).sqrt();
    let seen = (pairs().map(|p| ((p.1[0] - ux) / camera.fx).powi(2) + ((p.1[1] - uy) / camera.fy).powi(2)).sum::<f64>() / n).sqrt();
    let z = model / seen.max(1e-6);
    [(ux - camera.cx) / camera.fx * z, (uy - camera.cy) / camera.fy * z, z]
}

/// The rotation that takes the camera's axis (its +z) onto the ray through pixel (`u`, `v`):
/// a face that looks straight along that ray has the rotation `ray(..) * FRONT`.
pub fn ray(camera: &Camera, u: f64, v: f64) -> Mat {
    let d = [(u - camera.cx) / camera.fx, (v - camera.cy) / camera.fy, 1.0];
    let n = (d[0] * d[0] + d[1] * d[1] + 1.0).sqrt();
    let d = [d[0] / n, d[1] / n, d[2] / n];
    // z x d, of length sin(angle), and the angle.
    let axis = [-d[1], d[0], 0.0];
    let s = (axis[0] * axis[0] + axis[1] * axis[1]).sqrt();
    if s < 1e-12 {
        return exp([0.0; 3]);
    }
    let angle = s.atan2(d[2]);
    exp([axis[0] / s * angle, axis[1] / s * angle, 0.0])
}

/// Fewer points given than this, there is no fit.
const FEWEST: usize = 12;
/// The eyes' points, the first in [`MODEL`]: all of them are needed for a fit.
const EYES: usize = 12;
/// Huber's bound, in multiples of the points' typical distance (their median's, scaled to a
/// standard deviation): a point further off is weighed as far as this and no further.
const HUBER: f64 = 1.5;
/// The typical distance taken is never under this, pixels: on a well fitted face, Vision's own
/// wobble.
const LEAST_SPREAD_PX: f64 = 1.0;

/// The fit from `rotation` and `translation` on: None when it does not settle on a face in
/// front of the camera.
pub fn fit(camera: &Camera, points: &Points, rotation: Mat, translation: [f64; 3]) -> Option<Fit> {
    solve_robust(camera, points, rotation, translation, false)
}

/// The fit of the place alone, the face turned as `rotation`.
pub fn fit_place(camera: &Camera, points: &Points, rotation: Mat, translation: [f64; 3]) -> Option<Fit> {
    solve_robust(camera, points, rotation, translation, true)
}

/// The fit, done again twice with the points weighed by how far the last left them (Huber).
fn solve_robust(camera: &Camera, points: &Points, rotation: Mat, translation: [f64; 3], turn_held: bool) -> Option<Fit> {
    // (Both eyes, besides enough points: without them the points left lie near the face's middle line, which leaves the
    // turn loose.)
    if given(points) < FEWEST || points[..EYES].iter().any(Option::is_none) || !points.iter().flatten().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let mut weights = [1.0; POINTS];
    let (mut rotation, mut translation) = (rotation, translation);
    for pass in 0..3 {
        (rotation, translation) = solve_fit(camera, points, rotation, translation, turn_held, &weights)?;
        if pass == 2 {
            break;
        }
        let d = distances(camera, &rotation, translation, points)?;
        let mut given = [0.0; POINTS];
        let mut len = 0;
        for &d in d.iter().flatten() {
            given[len] = d;
            len += 1;
        }
        let (_, &mut median, _) = given[..len].select_nth_unstable_by(len / 2, f64::total_cmp);
        let bound = HUBER * (1.4826 * median).max(LEAST_SPREAD_PX);
        for (w, d) in weights.iter_mut().zip(d) {
            *w = d.map_or(0.0, |d| if d <= bound { 1.0 } else { bound / d });
        }
    }
    let error = rms(camera, &rotation, translation, points);
    (error.is_finite() && translation[2] > 0.0).then_some(Fit { rotation, translation, rms_px: error })
}

fn solve_fit(camera: &Camera, points: &Points, mut rotation: Mat, mut translation: [f64; 3], turn_held: bool, weights: &[f64; POINTS]) -> Option<(Mat, [f64; 3])> {
    let mut error = cost(camera, &rotation, translation, points, weights);
    let mut lambda = 1e-3;
    for _ in 0..30 {
        // The normal equations of the reprojection error in a small turn (on the left: in the
        // camera's frame) and a shift.
        let mut a = [[0.0f64; 6]; 6];
        let mut b = [0.0f64; 6];
        for ((m, u), w) in MODEL.iter().zip(points).zip(weights) {
            let Some(u) = u else { continue };
            let r = apply(&rotation, *m);
            let p = [r[0] + translation[0], r[1] + translation[1], r[2] + translation[2]];
            if p[2] <= 1.0 {
                return None;
            }
            let q = camera.project(p);
            let residual = [q[0] - u[0], q[1] - u[1]];
            let (iz, iz2) = (1.0 / p[2], 1.0 / (p[2] * p[2]));
            // d(projection)/dp
            let dp = [[camera.fx * iz, 0.0, -camera.fx * p[0] * iz2], [0.0, camera.fy * iz, -camera.fy * p[1] * iz2]];
            // dp/d(turn w) = -[r]x, dp/d(shift) = I
            let skew = [[0.0, r[2], -r[1]], [-r[2], 0.0, r[0]], [r[1], -r[0], 0.0]];
            for row in 0..2 {
                let mut j = [0.0; 6];
                for k in 0..3 {
                    j[k] = (0..3).map(|l| dp[row][l] * skew[l][k]).sum();
                    j[3 + k] = dp[row][k];
                }
                for x in 0..6 {
                    b[x] -= w * j[x] * residual[row];
                    for y in 0..6 {
                        a[x][y] += w * j[x] * j[y];
                    }
                }
            }
        }
        let mut improved = false;
        for _ in 0..8 {
            let mut damped = a;
            for (i, row) in damped.iter_mut().enumerate() {
                row[i] += lambda * a[i][i].max(1e-9);
            }
            if turn_held {
                // (The turn's unknowns pinned at zero.)
                for i in 0..3 {
                    damped[i] = [0.0; 6];
                    damped[i][i] = 1.0;
                    for row in damped.iter_mut().skip(3) {
                        row[i] = 0.0;
                    }
                }
            }
            let mut b = b;
            if turn_held {
                b[..3].fill(0.0);
            }
            let Some(step) = solve(damped, b) else { break };
            let turned = mul(&exp([step[0], step[1], step[2]]), &rotation);
            let shifted = [translation[0] + step[3], translation[1] + step[4], translation[2] + step[5]];
            let e = cost(camera, &turned, shifted, points, weights);
            if e < error {
                (rotation, translation, error) = (turned, shifted, e);
                lambda = (lambda * 0.3).max(1e-7);
                improved = true;
                break;
            }
            lambda *= 10.0;
        }
        if !improved || step_small(error) {
            break;
        }
    }
    (error.is_finite() && translation[2] > 0.0).then_some((rotation, translation))
}

fn step_small(error: f64) -> bool {
    error < 1e-6
}

/// `a x = b` for a 6 by 6 `a`, by Gaussian elimination with partial pivoting.
// (Row operations read one row of the matrix while writing another.)
#[allow(clippy::needless_range_loop)]
fn solve(mut a: [[f64; 6]; 6], mut b: [f64; 6]) -> Option<[f64; 6]> {
    for c in 0..6 {
        let pivot = (c..6).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs()))?;
        if a[pivot][c].abs() < 1e-12 {
            return None;
        }
        a.swap(c, pivot);
        b.swap(c, pivot);
        for r in c + 1..6 {
            let f = a[r][c] / a[c][c];
            for k in c..6 {
                a[r][k] -= f * a[c][k];
            }
            b[r] -= f * b[c];
        }
    }
    let mut x = [0.0; 6];
    for r in (0..6).rev() {
        x[r] = (b[r] - (r + 1..6).map(|k| a[r][k] * x[k]).sum::<f64>()) / a[r][r];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// The rotation for OpenTrack's angles, degrees, in the model's frame (that of the camera's
/// view: x the face's left, y up, z toward the camera): Ry(-yaw) Rx(-pitch) Rz(-roll), as a
/// turn to the face's right takes its look to the picture's left, a turn up takes it up, and a
/// roll to its left takes its top to the picture's right.
pub fn from_angles(yaw: f64, pitch: f64, roll: f64) -> Mat {
    let (a, b, c) = (-yaw.to_radians(), -pitch.to_radians(), -roll.to_radians());
    let ry = [[a.cos(), 0.0, a.sin()], [0.0, 1.0, 0.0], [-a.sin(), 0.0, a.cos()]];
    let rx = [[1.0, 0.0, 0.0], [0.0, b.cos(), -b.sin()], [0.0, b.sin(), b.cos()]];
    let rz = [[c.cos(), -c.sin(), 0.0], [c.sin(), c.cos(), 0.0], [0.0, 0.0, 1.0]];
    mul(&ry, &mul(&rx, &rz))
}

/// OpenTrack's yaw, pitch and roll, degrees, for a rotation in the model's frame (the inverse of [`from_angles`]).
pub fn to_angles(m: &Mat) -> (f64, f64, f64) {
    let b = (-m[1][2].clamp(-1.0, 1.0)).asin();
    let a = m[0][2].atan2(m[2][2]);
    let c = m[1][0].atan2(m[1][1]);
    (-a.to_degrees(), -b.to_degrees(), -c.to_degrees())
}

/// The fit as a raw pose on OpenTrack's axes, as the core's tracker gives one before centring:
/// yaw, pitch, roll in degrees, and the head's centre in centimetres from the camera, x to the
/// picture's right (the face's left), y up, z the distance.
pub fn pose(fit: &Fit) -> [f64; 6] {
    // The turn in the model's frame: from the camera's frame back by FRONT, which is its own inverse.
    let (yaw, pitch, roll) = to_angles(&mul(&FRONT, &fit.rotation));
    let c = apply(&fit.rotation, HEAD_CENTRE);
    let c = [c[0] + fit.translation[0], c[1] + fit.translation[1], c[2] + fit.translation[2]];
    [yaw, pitch, roll, c[0] * 0.1, -c[1] * 0.1, c[2] * 0.1]
}

/// The camera-frame rotation for OpenTrack's angles (the inverse of [`pose`]'s turn).
pub fn rotation_for(yaw: f64, pitch: f64, roll: f64) -> Mat {
    mul(&FRONT, &from_angles(yaw, pitch, roll))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(camera: &Camera, rotation: &Mat, translation: [f64; 3]) -> Points {
        std::array::from_fn(|i| {
            let p = apply(rotation, MODEL[i]);
            Some(camera.project([p[0] + translation[0], p[1] + translation[1], p[2] + translation[2]]))
        })
    }

    /// The model's points: the nose's tip, the eyes' outer corners.
    const TIP: usize = 35;
    const EYE_L: usize = 0;
    const EYE_R: usize = 6;
    const P: fn(&Points, usize) -> [f64; 2] = |pts, i| pts[i].unwrap();

    #[test]
    fn angles_go_there_and_back() {
        for (y, p, r) in [(0.0, 0.0, 0.0), (20.0, -10.0, 5.0), (-35.0, 15.0, -12.0), (5.0, 30.0, 25.0)] {
            let (y2, p2, r2) = to_angles(&from_angles(y, p, r));
            assert!((y - y2).abs() < 1e-9 && (p - p2).abs() < 1e-9 && (r - r2).abs() < 1e-9, "{y} {p} {r} -> {y2} {p2} {r2}");
        }
    }

    #[test]
    fn a_turn_right_takes_the_nose_to_the_pictures_left() {
        let camera = Camera::new(1280.0, 720.0, 56.0);
        let t = [0.0, 0.0, 600.0];
        let ahead = picture(&camera, &rotation_for(0.0, 0.0, 0.0), t);
        let right = picture(&camera, &rotation_for(20.0, 0.0, 0.0), t);
        let up = picture(&camera, &rotation_for(0.0, 15.0, 0.0), t);
        let rolled = picture(&camera, &rotation_for(0.0, 0.0, 15.0), t);
        // The nose's tip stands out from the face: it moves most.
        let (nose_x, eyes_x) = (P(&right, TIP)[0] - P(&ahead, TIP)[0], (P(&right, EYE_L)[0] + P(&right, EYE_R)[0] - P(&ahead, EYE_L)[0] - P(&ahead, EYE_R)[0]) / 2.0);
        assert!(nose_x < eyes_x, "a turn to the face's right puts its nose to the picture's left of its eyes: {nose_x} {eyes_x}");
        // (The nose's tip is the model's origin, which a turn does not move: it is seen against the eyes.)
        let above = |pts: &Points| P(pts, TIP)[1] - (P(pts, EYE_L)[1] + P(pts, EYE_R)[1]) / 2.0;
        assert!(above(&up) < above(&ahead) - 1.0, "a turn up raises the nose against the eyes in the picture (y down): {} {}", above(&up), above(&ahead));
        // Rolled to its own left, which is the picture's right: the eye on the picture's right goes down.
        assert!(P(&rolled, EYE_R)[1] > P(&rolled, EYE_L)[1] + 1.0, "{rolled:?}");
        // The face's own left is the picture's right, OpenTrack's +x.
        let moved = pose(&Fit { rotation: rotation_for(0.0, 0.0, 0.0), translation: [50.0, 0.0, 600.0], rms_px: 0.0 });
        assert!(moved[3] > 4.9 && moved[3] < 5.1, "{moved:?}");
    }

    #[test]
    fn the_fit_finds_the_pose_it_was_made_from() {
        let camera = Camera::new(1280.0, 720.0, 56.0);
        for (y, p, r, t) in [(0.0, 0.0, 0.0, [0.0, 0.0, 600.0]), (25.0, -10.0, 8.0, [60.0, -40.0, 550.0]), (-30.0, 12.0, -15.0, [-80.0, 30.0, 700.0]), (10.0, 25.0, 0.0, [0.0, 20.0, 450.0])] {
            let truth = rotation_for(y, p, r);
            let points = picture(&camera, &truth, t);
            let guess = start(&camera, &points);
            let got = fit(&camera, &points, rotation_for(0.0, 0.0, 0.0), guess).expect("a fit");
            let want = pose(&Fit { rotation: truth, translation: t, rms_px: 0.0 });
            let have = pose(&got);
            for i in 0..6 {
                assert!((want[i] - have[i]).abs() < 0.05, "axis {i}: want {want:?} got {have:?} (rms {})", got.rms_px);
            }
        }
    }

    #[test]
    fn a_still_face_read_with_a_pixel_of_noise_holds_within_a_degree_or_so() {
        let camera = Camera::new(1280.0, 720.0, 56.0);
        let truth = rotation_for(5.0, -5.0, 2.0);
        let t = [20.0, 0.0, 600.0];
        let clean = picture(&camera, &truth, t);
        // A fixed spread of a pixel either way on each point.
        let mut spread = [0.0f64; 3];
        let mut last = (truth, t);
        for k in 0..50 {
            let noisy: Points = std::array::from_fn(|i| {
                let n = ((k * 7 + i * 13) % 11) as f64 / 5.0 - 1.0;
                let m = ((k * 5 + i * 3) % 7) as f64 / 3.0 - 1.0;
                Some([P(&clean, i)[0] + n, P(&clean, i)[1] + m])
            });
            let got = fit(&camera, &noisy, last.0, last.1).expect("a fit");
            last = (got.rotation, got.translation);
            let have = pose(&got);
            let want = pose(&Fit { rotation: truth, translation: t, rms_px: 0.0 });
            for i in 0..3 {
                spread[i] = spread[i].max((have[i] - want[i]).abs());
            }
        }
        assert!(spread.iter().all(|s| *s < 3.0), "{spread:?}");
    }
}
