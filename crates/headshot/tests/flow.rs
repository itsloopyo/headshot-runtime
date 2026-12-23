// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::flow::Registrar;

const W: usize = 320;
const H: usize = 240;

/// A smooth random texture, the same every run.
fn texture() -> Vec<f32> {
    let mut seed = 12345u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as f32 / (1u64 << 31) as f32
    };
    let mut img: Vec<f32> = (0..W * H).map(|_| next() * 255.0).collect();
    // Blurred a few times, so it has the gradients of a face rather than of sensor noise.
    for _ in 0..4 {
        let src = img.clone();
        for y in 1..H - 1 {
            for x in 1..W - 1 {
                let i = y * W + x;
                img[i] = (src[i] * 4.0 + src[i - 1] + src[i + 1] + src[i - W] + src[i + W]) / 8.0;
            }
        }
    }
    img
}

/// `img` seen after the face moved: a point at `p` in the first frame is at
/// centre + (1 + scale) R(turn) (p - centre) + shift in the second.
fn moved(img: &[f32], shift: (f32, f32), scale: f32, turn: f32) -> Vec<u8> {
    let (cx, cy) = (W as f32 / 2.0, H as f32 / 2.0);
    let (c, s) = (turn.cos(), turn.sin());
    let mut out = vec![0u8; W * H];
    for y in 0..H {
        for x in 0..W {
            // The inverse map: where this pixel came from.
            let (px, py) = (x as f32 - cx - shift.0, y as f32 - cy - shift.1);
            let (px, py) = (px / (1.0 + scale), py / (1.0 + scale));
            let (sx, sy) = (c * px + s * py + cx, -s * px + c * py + cy);
            let (x0, y0) = (sx.floor().clamp(0.0, (W - 2) as f32) as usize, sy.floor().clamp(0.0, (H - 2) as f32) as usize);
            let (ax, ay) = (sx - x0 as f32, sy - y0 as f32);
            let i = y0 * W + x0;
            let top = img[i] + (img[i + 1] - img[i]) * ax;
            let bot = img[i + W] + (img[i + W + 1] - img[i + W]) * ax;
            out[y * W + x] = (top + (bot - top) * ay).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

const SIDE: f32 = 200.0;

#[test]
fn a_shift_scale_and_turn_are_read_back() {
    let img = texture();
    let prev = moved(&img, (0.0, 0.0), 0.0, 0.0);
    for (shift, scale, turn) in [((1.3, -0.7), 0.0, 0.0), ((-4.2, 2.5), 0.0, 0.0), ((0.0, 0.0), 0.02, 0.0), ((0.0, 0.0), 0.0, 0.02), ((2.0, 1.0), -0.015, -0.01)] {
        let cur = moved(&img, shift, scale, turn);
        let f = Registrar::default().register(&prev, &cur, W, H, W as f32 / 2.0, H as f32 / 2.0, SIDE).expect("a textured patch registers");
        let (dx, dy) = (f.dx * SIDE as f64, f.dy * SIDE as f64);
        assert!((dx - shift.0 as f64).abs() < 0.1 && (dy - shift.1 as f64).abs() < 0.1, "shift {shift:?} read as ({dx:.3}, {dy:.3}) px");
        assert!((f.log_scale - (1.0 + scale as f64).ln()).abs() < 0.002, "scale {scale} read as {:.4}", f.log_scale.exp() - 1.0);
        assert!((f.turn - turn as f64).abs() < 0.002, "turn {turn} read as {:.4}", f.turn);
    }
}

#[test]
fn a_still_picture_registers_as_still() {
    let img = texture();
    let frame = moved(&img, (0.0, 0.0), 0.0, 0.0);
    let f = Registrar::default().register(&frame, &frame, W, H, W as f32 / 2.0, H as f32 / 2.0, SIDE).unwrap();
    assert!(f.dx.abs() < 1e-4 && f.dy.abs() < 1e-4 && f.log_scale.abs() < 1e-5 && f.turn.abs() < 1e-5, "{f:?}");
}

#[test]
fn a_blank_patch_or_one_that_changed_does_not_register() {
    let flat = vec![128u8; W * H];
    assert_eq!(Registrar::default().register(&flat, &flat, W, H, W as f32 / 2.0, H as f32 / 2.0, SIDE), None, "a patch with no texture has nothing to register");
    let img = texture();
    let a = moved(&img, (0.0, 0.0), 0.0, 0.0);
    // Another texture altogether: something passed in front of the face.
    let b: Vec<u8> = a.iter().rev().copied().collect();
    assert_eq!(Registrar::default().register(&a, &b, W, H, W as f32 / 2.0, H as f32 / 2.0, SIDE), None);
}

#[test]
fn a_shift_too_large_to_read_is_refused_not_misread() {
    // At this side a cell is 2.5 pixels. Shifts of 4 to 10 cells: each is read within a tenth of
    // a pixel or not at all.
    let img = texture();
    let prev = moved(&img, (0.0, 0.0), 0.0, 0.0);
    for shift in [(10.0f32, 0.0f32), (15.0, -9.0), (20.0, -12.0), (0.0, 25.0)] {
        let cur = moved(&img, shift, 0.0, 0.0);
        if let Some(f) = Registrar::default().register(&prev, &cur, W, H, W as f32 / 2.0, H as f32 / 2.0, SIDE) {
            let (dx, dy) = (f.dx * SIDE as f64, f.dy * SIDE as f64);
            assert!((dx - shift.0 as f64).abs() < 0.1 && (dy - shift.1 as f64).abs() < 0.1, "shift {shift:?} misread as ({dx:.3}, {dy:.3}) px");
        }
    }
}

#[test]
fn a_crop_that_is_no_face_in_the_frame_does_not_register() {
    let frame = moved(&texture(), (0.0, 0.0), 0.0, 0.0);
    let (cx, cy) = (W as f32 / 2.0, H as f32 / 2.0);
    let mut r = Registrar::default();
    for (cx, cy, side) in [(cx, cy, f32::INFINITY), (cx, cy, f32::NAN), (f32::INFINITY, cy, SIDE), (cx, f32::NAN, SIDE), (cx, cy, 1e6)] {
        assert_eq!(r.register(&frame, &frame, W, H, cx, cy, side), None, "({cx}, {cy}) side {side}");
    }
    assert_eq!(r.register(&[], &[], 0, H, cx, cy, SIDE), None, "a frame with no width");
    assert!(r.register(&frame, &frame, W, H, cx, cy, 2.0 * W as f32).is_some(), "a face filling the frame and more still registers");
}
