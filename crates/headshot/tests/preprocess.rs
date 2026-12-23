// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::preprocess::{
    brightness_alpha, intensity_quantile, normalize_brightness, resize_area, rotated_subpixel_crop, subpixel_crop, AreaResizer, INPUT,
};
use std::f32::consts::PI;

const BRIGHTNESS_PERCENTILE: f32 = 90.0;

#[test]
fn zero_rotation_matches_subpixel_crop_at_fractional_centers_and_borders() {
    let src: Vec<u8> = (0..35).map(|i| (i * 7) as u8).collect();
    for (cx, cy) in [(3.25, 2.125), (0.25, 0.125), (6.0, 4.0)] {
        let mut expected = [0u8; 25];
        let mut actual = [0u8; 25];
        subpixel_crop(&src, 7, 5, cx, cy, 5, &mut expected);
        rotated_subpixel_crop(&src, 7, 5, cx, cy, 5, 0.0, &mut actual);
        assert_eq!(expected, actual, "centre ({cx}, {cy})");
    }
}

#[test]
fn quarter_turns_preserve_scale_and_use_counter_clockwise_image_rotation() {
    let src: Vec<u8> = (0..9).collect();
    let mut actual = [0u8; 9];
    rotated_subpixel_crop(&src, 3, 3, 1.0, 1.0, 3, PI / 2.0, &mut actual);
    assert_eq!([2, 5, 8, 1, 4, 7, 0, 3, 6], actual);
    rotated_subpixel_crop(&src, 3, 3, 1.0, 1.0, 3, -PI / 2.0, &mut actual);
    assert_eq!([6, 3, 0, 7, 4, 1, 8, 5, 2], actual);
}

#[test]
fn diagonal_rotation_interpolates_without_changing_center_or_scale() {
    let src: Vec<u8> = (0..25).map(|i| (10 * (i % 5) + 40 * (i / 5)) as u8).collect();
    let mut actual = [0u8; 9];
    rotated_subpixel_crop(&src, 5, 5, 2.0, 2.0, 3, PI / 4.0, &mut actual);
    assert_eq!([43, 79, 114, 65, 100, 135, 86, 121, 157], actual);
}

#[test]
fn rotated_crop_replicates_the_image_border() {
    let src: Vec<u8> = (0..9).collect();
    let mut actual = [0u8; 9];
    rotated_subpixel_crop(&src, 3, 3, 0.0, 0.0, 3, PI / 2.0, &mut actual);
    assert_eq!([1, 1, 4, 0, 0, 3, 0, 0, 3], actual);
}

struct Case {
    cx: f32,
    cy: f32,
    size: usize,
    quantile: i32,
    alpha: f64,
    resized: Vec<u8>,
}

struct Golden {
    w: usize,
    h: usize,
    src: Vec<u8>,
    cases: Vec<Case>,
}

fn load_golden() -> Golden {
    let mut t = include_str!("data/preprocess_golden.txt").split_ascii_whitespace();
    let mut next = || t.next().expect("preprocess_golden.txt ended early");
    let w: usize = next().parse().unwrap();
    let h: usize = next().parse().unwrap();
    let src: Vec<u8> = (0..w * h).map(|_| next().parse::<i32>().unwrap() as u8).collect();
    let n: usize = next().parse().unwrap();
    let cases = (0..n)
        .map(|_| Case {
            cx: next().parse::<f64>().unwrap() as f32,
            cy: next().parse::<f64>().unwrap() as f32,
            size: next().parse().unwrap(),
            quantile: next().parse().unwrap(),
            alpha: next().parse().unwrap(),
            resized: (0..INPUT * INPUT).map(|_| next().parse::<i32>().unwrap() as u8).collect(),
        })
        .collect();
    Golden { w, h, src, cases }
}

#[test]
fn crop_resize_matches_contract_within_one_lsb() {
    let g = load_golden();
    assert!(!g.cases.is_empty());
    for c in &g.cases {
        let mut crop = vec![0u8; c.size * c.size];
        subpixel_crop(&g.src, g.w, g.h, c.cx, c.cy, c.size, &mut crop);
        let mut resized = vec![0u8; INPUT * INPUT];
        resize_area(&crop, c.size, c.size, &mut resized, INPUT, INPUT);
        let max_diff = resized.iter().zip(&c.resized).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
        assert!(max_diff <= 1, "crop+resize for size={} drifted {max_diff} LSB from the contract", c.size);
    }
}

#[test]
fn brightness_quantile_and_alpha_match_contract() {
    let g = load_golden();
    for c in &g.cases {
        let q = intensity_quantile(&c.resized, BRIGHTNESS_PERCENTILE);
        assert_eq!(c.quantile, q, "quantile for size={}", c.size);
        let alpha = brightness_alpha(q);
        assert!((c.alpha - alpha).abs() <= 1e-9, "alpha for size={}: expected {} got {alpha}", c.size, c.alpha);
    }
}

#[test]
fn normalize_produces_contract_range() {
    let g = load_golden();
    let c = &g.cases[0];
    let mut out = vec![0f32; INPUT * INPUT];
    normalize_brightness(&c.resized, &mut out);
    let alpha = c.alpha as f32;
    for (i, (&px, &got)) in c.resized.iter().zip(&out).enumerate() {
        let expected = px as f32 * alpha - 0.5;
        assert!((expected - got).abs() <= 1e-5, "pixel {i}: expected {expected} got {got}");
    }
}

/// The two-dimensional INTER_AREA the separable one replaced.
fn resize_area_2d(src: &[u8], src_w: usize, src_h: usize, dst: &mut [u8], dst_w: usize, dst_h: usize) {
    let (sx, sy) = (src_w as f64 / dst_w as f64, src_h as f64 / dst_h as f64);
    for oy in 0..dst_h {
        let (y0, y1) = (oy as f64 * sy, (oy + 1) as f64 * sy);
        for ox in 0..dst_w {
            let (x0, x1) = (ox as f64 * sx, (ox + 1) as f64 * sx);
            let mut acc = 0.0;
            for iy in y0.floor() as usize..(y1.ceil() as usize).min(src_h) {
                let wy = (iy as f64 + 1.0).min(y1) - (iy as f64).max(y0);
                for ix in x0.floor() as usize..(x1.ceil() as usize).min(src_w) {
                    let wx = (ix as f64 + 1.0).min(x1) - (ix as f64).max(x0);
                    if wx > 0.0 && wy > 0.0 {
                        acc += src[iy * src_w + ix] as f64 * wx * wy;
                    }
                }
            }
            dst[oy * dst_w + ox] = ((acc / (sx * sy) + 0.5) as i32).clamp(0, 255) as u8;
        }
    }
}

#[test]
fn separable_area_resize_matches_the_two_dimensional_one() {
    let mut seed = 1u64;
    let mut differ = 0;
    let mut total = 0;
    // Every source side up to 450 against each output side: up, down, equal and the ratios
    // whose scaled edge rounds past the source; and non-square.
    let sizes = (1..=450).flat_map(|n| [(n, n, 73, 73), (n, n, 129, 129), (n, n, 137, 137)]).chain([(640, 360, 129, 73), (360, 640, 73, 129)]);
    for (sw, sh, dw, dh) in sizes {
        let src: Vec<u8> = (0..sw * sh)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (seed >> 56) as u8
            })
            .collect();
        let (mut a, mut b) = (vec![0u8; dw * dh], vec![0u8; dw * dh]);
        resize_area(&src, sw, sh, &mut a, dw, dh);
        resize_area_2d(&src, sw, sh, &mut b, dw, dh);
        for (x, y) in a.iter().zip(&b) {
            assert!((*x as i32 - *y as i32).abs() <= 1, "{sw}x{sh} to {dw}x{dh}");
            differ += (x != y) as usize;
        }
        total += a.len();
    }
    // Only a mean that lands on a half exactly can round the other way.
    assert!(differ * 1000 < total, "{differ} of {total} differ");
}

#[test]
fn a_kept_resizer_gives_what_a_fresh_one_does_as_the_sizes_change() {
    let mut seed = 7u64;
    let mut kept = AreaResizer::default();
    let sizes: [(usize, usize, usize, usize); 7] =
        [(200, 200, 129, 129), (200, 200, 129, 129), (201, 200, 129, 129), (90, 90, 129, 129), (300, 150, 137, 73), (40, 300, 137, 73), (200, 200, 129, 129)];
    for (sw, sh, dw, dh) in sizes {
        let src: Vec<u8> = (0..sw * sh)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (seed >> 56) as u8
            })
            .collect();
        let (mut a, mut b) = (vec![0u8; dw * dh], vec![0u8; dw * dh]);
        kept.resize(&src, sw, sh, &mut a, dw, dh);
        resize_area(&src, sw, sh, &mut b, dw, dh);
        assert_eq!(a, b, "{sw}x{sh} to {dw}x{dh}");
    }
}
