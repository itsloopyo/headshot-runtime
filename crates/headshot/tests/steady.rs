// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::pose::Pose;
use headshot::quat;
use headshot::steady::Steady;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
    }
}

const FRAME_NS: i64 = 33_333_333;

fn pose_at(frame: i64, yaw: f64, pitch: f64, z: f64) -> Pose {
    Pose { yaw, pitch, roll: 0.0, x: 0.0, y: 0.0, z, quat: quat::from_euler_yxz(yaw, pitch, 0.0), capture_ns: frame * FRAME_NS }
}

/// Frame-to-frame noise: the RMS of second differences over sqrt(6).
fn noise(v: &[f64]) -> f64 {
    let d2: Vec<f64> = v.windows(3).map(|w| w[2] - 2.0 * w[1] + w[0]).collect();
    (d2.iter().map(|d| d * d).sum::<f64>() / d2.len() as f64 / 6.0).sqrt()
}

#[test]
fn a_still_head_s_noise_is_averaged_out_while_the_picture_is_still() {
    let mut s = Steady::default();
    let mut r = Lcg(1);
    let (mut raw, mut out) = (Vec::new(), Vec::new());
    for i in 0..300 {
        let yaw = 10.0 + 0.6 * r.next();
        raw.push(yaw);
        out.push(s.filter(&pose_at(i, yaw, -5.0, 60.0), 0.004).yaw);
    }
    assert!(noise(&out[30..]) < 0.3 * noise(&raw[30..]), "{} vs {}", noise(&out[30..]), noise(&raw[30..]));
    assert!((out[299] - 10.0).abs() < 0.3);
}

#[test]
fn a_fast_turn_the_picture_shows_is_followed_closely() {
    // 40 degrees in 200 ms (a glance), the picture moving as a shake's did.
    let mut s = Steady::default();
    for i in 0..60 {
        s.filter(&pose_at(i, 0.0, 0.0, 60.0), 0.004);
    }
    let mut worst = 0.0f64;
    for i in 60..80 {
        let t = ((i - 60) as f64 / 6.0).min(1.0);
        let yaw = 40.0 * t * t * (3.0 - 2.0 * t);
        let out = s.filter(&pose_at(i, yaw, 0.0, 60.0), if i < 67 { 0.08 } else { 0.004 });
        worst = worst.max((out.yaw - yaw).abs());
    }
    assert!(worst < 2.5, "{worst}");
}

#[test]
fn a_slow_pan_the_picture_hardly_shows_is_followed_without_a_standing_lag() {
    // 10 degrees a second for two seconds with the picture reading still throughout.
    let mut s = Steady::default();
    let mut r = Lcg(2);
    let mut errors = Vec::new();
    for i in 0..120 {
        let truth = if i < 30 { 0.0 } else { 10.0 * (i - 30) as f64 / 30.0 };
        let out = s.filter(&pose_at(i, truth + 0.35 * r.next(), 0.0, 60.0), 0.004);
        if i >= 75 {
            errors.push(out.yaw - truth);
        }
    }
    let mean = errors.iter().sum::<f64>() / errors.len() as f64;
    assert!(mean.abs() < 0.5, "{mean}");
}

#[test]
fn yaw_across_180_is_taken_the_short_way() {
    let mut s = Steady::default();
    for i in 0..30 {
        s.filter(&pose_at(i, 178.0, 0.0, 60.0), 0.004);
    }
    let out = s.filter(&pose_at(30, -179.0, 0.0, 60.0), 0.004);
    assert!(out.yaw > 170.0 || out.yaw < -170.0, "{}", out.yaw);
}

#[test]
fn an_unknown_picture_change_passes_the_pose_through() {
    let mut s = Steady::default();
    s.filter(&pose_at(0, 0.0, 0.0, 60.0), 0.004);
    let out = s.filter(&pose_at(1, 20.0, 0.0, 60.0), f32::NAN);
    assert_eq!(out.yaw, 20.0);
}

#[test]
fn reset_starts_from_the_next_pose() {
    let mut s = Steady::default();
    s.filter(&pose_at(0, 0.0, 0.0, 60.0), 0.004);
    s.reset();
    let out = s.filter(&pose_at(1, 30.0, 0.0, 60.0), 0.004);
    assert_eq!(out.yaw, 30.0);
}
