// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::coherence::MOTION_FLOOR;
use headshot::motion::image_change;

const W: usize = 320;
const H: usize = 240;

/// A textured frame: a face-sized blob over a gradient, shifted right by `dx` pixels.
fn frame(dx: i32, brightness: f32, noise_seed: u64) -> Vec<u8> {
    let mut seed = noise_seed;
    (0..W * H)
        .map(|i| {
            let (x, y) = ((i % W) as i32 - dx, (i / W) as i32);
            let blob = if (x - 160).pow(2) + (y - 120).pow(2) < 50 * 50 { 80.0 } else { 0.0 };
            let stripes = if (x / 6) % 2 == 0 { 20.0 } else { 0.0 };
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let noise = ((seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 8.0;
            ((60.0 + blob + stripes + 0.1 * y as f32) * brightness + noise).clamp(0.0, 255.0) as u8
        })
        .collect()
}

const BOX: [f32; 4] = [90.0, 50.0, 230.0, 190.0];

#[test]
fn a_still_picture_with_sensor_noise_reads_well_under_the_floor() {
    let m = image_change(&frame(0, 1.0, 1), &frame(0, 1.0, 2), W, H, BOX);
    assert!(m < 0.25 * MOTION_FLOOR, "{m}");
}

#[test]
fn a_brightness_step_over_the_whole_box_is_not_motion() {
    // The room lit brighter by the monitor, short of clipping.
    let m = image_change(&frame(0, 1.0, 1), &frame(0, 1.3, 2), W, H, BOX);
    assert!(m < 0.25 * MOTION_FLOOR, "{m}");
}

#[test]
fn a_head_moving_reads_over_the_floor() {
    let m = image_change(&frame(0, 1.0, 1), &frame(12, 1.0, 2), W, H, BOX);
    assert!(m > 2.0 * MOTION_FLOOR, "{m}");
}

#[test]
fn a_box_too_small_to_average_or_without_a_previous_frame_is_unknown() {
    let (a, b) = (frame(0, 1.0, 1), frame(12, 1.0, 2));
    assert!(image_change(&a, &b, W, H, [100.0, 100.0, 140.0, 140.0]).is_nan());
    assert!(image_change(&[], &b, W, H, BOX).is_nan());
    // Clipped by the frame's edge to a sliver.
    assert!(image_change(&a, &b, W, H, [300.0, 0.0, 400.0, 100.0]).is_nan());
}
