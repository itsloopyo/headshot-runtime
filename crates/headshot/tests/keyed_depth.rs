// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::keyed_depth::{KeyedDepth, Source, FOLD, KEY_TURN_DEG, MAX_KEYS, NEW_KEY_AFTER};
use headshot::quat::Quat;

/// A [`KeyedDepth`] fed frames 30 a second apart, unless a test says otherwise.
#[derive(Default)]
struct Timed {
    depth: KeyedDepth,
    ns: i64,
    frame_ns: Option<i64>,
}

impl Timed {
    #[allow(clippy::too_many_arguments)]
    fn track(&mut self, luma: &[u8], w: usize, h: usize, cx: f32, cy: f32, raw_size: f32, rotation: Quat) -> (f32, Source) {
        self.ns += self.frame_ns.unwrap_or(33_333_333);
        self.depth.track(luma, w, h, cx, cy, raw_size, rotation, self.ns)
    }
}

impl std::ops::Deref for Timed {
    type Target = KeyedDepth;
    fn deref(&self) -> &KeyedDepth {
        &self.depth
    }
}

impl std::ops::DerefMut for Timed {
    fn deref_mut(&mut self) -> &mut KeyedDepth {
        &mut self.depth
    }
}

const W: usize = 320;
const H: usize = 240;
const CX: f32 = 160.0;
const CY: f32 = 120.0;
/// The head's half-height in the base image.
const SIZE: f32 = 50.0;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// A smooth random texture, the stand-in for a face: noise box-blurred three times.
fn texture() -> Vec<f32> {
    let mut rng = Rng(0x2545F4914F6CDD1D);
    let mut img: Vec<f32> = (0..W * H).map(|_| rng.next()).collect();
    for _ in 0..3 {
        let mut out = vec![0.0; W * H];
        for y in 0..H {
            for x in 0..W {
                let mut acc = 0.0;
                let mut n = 0.0;
                for dy in -3i32..=3 {
                    for dx in -3i32..=3 {
                        let (xx, yy) = (x as i32 + dx, y as i32 + dy);
                        if xx >= 0 && yy >= 0 && (xx as usize) < W && (yy as usize) < H {
                            acc += img[yy as usize * W + xx as usize];
                            n += 1.0;
                        }
                    }
                }
                out[y * W + x] = acc / n;
            }
        }
        img = out;
    }
    let (lo, hi) = img.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    img.iter().map(|v| 30.0 + 200.0 * (v - lo) / (hi - lo)).collect()
}

/// The texture scaled by `s` about the head's centre, with sensor noise of sd `noise`.
fn frame(base: &[f32], s: f32, noise: f32, rng: &mut Rng) -> Vec<u8> {
    let mut out = vec![0u8; W * H];
    for y in 0..H {
        for x in 0..W {
            let fx = (CX + (x as f32 - CX) / s).clamp(0.0, (W - 2) as f32);
            let fy = (CY + (y as f32 - CY) / s).clamp(0.0, (H - 2) as f32);
            let (xi, yi) = (fx as usize, fy as usize);
            let (ax, ay) = (fx - xi as f32, fy - yi as f32);
            let p = |c: usize, r: usize| base[r * W + c];
            let top = p(xi, yi) + (p(xi + 1, yi) - p(xi, yi)) * ax;
            let bot = p(xi, yi + 1) + (p(xi + 1, yi + 1) - p(xi, yi + 1)) * ax;
            let n = noise * (rng.next() + rng.next() + rng.next() - 1.5) * 2.0;
            out[y * W + x] = (top + (bot - top) * ay + n).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

fn turned(deg: f32) -> Quat {
    Quat::from_axis_angle(deg.to_radians(), 0.0, 1.0, 0.0)
}

#[test]
fn a_zoom_reads_as_the_size_it_is() {
    let base = texture();
    let mut rng = Rng(7);
    let mut d = Timed::default();
    let (s0, src) = d.track(&frame(&base, 1.0, 0.0, &mut rng), W, H, CX, CY, SIZE, Quat::IDENTITY);
    assert_eq!(src, Source::NewKey);
    assert_eq!(s0, SIZE);
    for s in [1.02f32, 1.06, 0.97, 0.92, 1.0] {
        // The raw size the net would give is off by 3%: registration does not use it.
        let (size, src) = d.track(&frame(&base, s, 0.0, &mut rng), W, H, CX, CY, SIZE * s * 1.03, Quat::IDENTITY);
        assert!(matches!(src, Source::Registered { .. }), "zoom {s}: {src:?}");
        let err = size / (SIZE * s) - 1.0;
        assert!(err.abs() < 0.002, "zoom {s}: size {size}, {:.3}% off", 100.0 * err);
    }
}

#[test]
fn a_still_head_with_noisy_readings_holds_still() {
    let base = texture();
    let mut rng = Rng(11);
    let mut d = Timed::default();
    let mut out = Vec::new();
    let mut readings = Vec::new();
    for i in 0..900 {
        let img = frame(&base, 1.0, 2.0, &mut rng);
        // Net readings with a 2% spread around the truth.
        let reading = SIZE * (1.0 + 0.04 * (rng.next() - 0.5));
        let (mut size, _) = d.track(&img, W, H, CX + 0.3 * (rng.next() - 0.5), CY, reading, Quat::IDENTITY);
        if i % 4 == 0 {
            size = d.measure(reading);
            readings.push(reading);
        }
        out.push(size);
    }
    // Past the first few dozen readings the output is their running mean: far steadier
    // than any one of them.
    let settled = &out[240..];
    let sd = |v: &[f32]| {
        let m = v.iter().sum::<f32>() / v.len() as f32;
        (v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / v.len() as f32).sqrt()
    };
    let (out_sd, reading_sd) = (sd(settled), sd(&readings));
    assert!(out_sd < 0.25 * reading_sd, "output sd {out_sd:.4} px against readings' {reading_sd:.4} px");
    assert_eq!(d.key_count(), 1);
}

#[test]
fn the_first_keyframe_takes_its_size_from_the_readings() {
    let base = texture();
    let mut rng = Rng(3);
    let mut d = Timed::default();
    // The keyframe starts 10% big from the net's size; the readings say SIZE.
    d.track(&frame(&base, 1.0, 1.0, &mut rng), W, H, CX, CY, SIZE * 1.1, Quat::IDENTITY);
    let mut size = 0.0;
    for _ in 0..40 {
        d.track(&frame(&base, 1.0, 1.0, &mut rng), W, H, CX, CY, SIZE, Quat::IDENTITY);
        size = d.measure(SIZE);
    }
    assert!((size / SIZE - 1.0).abs() < 0.01, "size {size}");
}

#[test]
fn turning_away_makes_a_keyframe_and_turning_back_reuses_the_first() {
    let base = texture();
    let mut rng = Rng(5);
    let mut d = Timed::default();
    let img = frame(&base, 1.0, 0.0, &mut rng);
    d.track(&img, W, H, CX, CY, SIZE, Quat::IDENTITY);
    let (_, src) = d.track(&img, W, H, CX, CY, SIZE, turned(KEY_TURN_DEG as f32 * 0.5));
    assert!(matches!(src, Source::Registered { .. }), "{src:?}");
    let (_, src) = d.track(&img, W, H, CX, CY, SIZE, turned(KEY_TURN_DEG as f32 * 3.0));
    assert_eq!(src, Source::NewKey);
    assert_eq!(d.key_count(), 2);
    let (_, src) = d.track(&img, W, H, CX, CY, SIZE, Quat::IDENTITY);
    assert!(matches!(src, Source::Registered { .. }), "{src:?}");
    assert_eq!(d.key_count(), 2);
}

#[test]
fn a_different_picture_is_not_registered() {
    let base = texture();
    let mut rng = Rng(9);
    let mut d = Timed::default();
    d.track(&frame(&base, 1.0, 0.0, &mut rng), W, H, CX, CY, SIZE, Quat::IDENTITY);
    let other: Vec<u8> = (0..W * H).map(|_| (rng.next() * 255.0) as u8).collect();
    for _ in 1..NEW_KEY_AFTER {
        let (_, src) = d.track(&other, W, H, CX, CY, SIZE, Quat::IDENTITY);
        assert_eq!(src, Source::Held);
    }
    let (_, src) = d.track(&other, W, H, CX, CY, SIZE, Quat::IDENTITY);
    assert_eq!(src, Source::NewKey);
    assert_eq!(d.key_count(), 2);
}

#[test]
fn the_bank_holds_at_most_max_keys() {
    let base = texture();
    let mut rng = Rng(13);
    let mut d = Timed::default();
    let img = frame(&base, 1.0, 0.0, &mut rng);
    for i in 0..MAX_KEYS + 4 {
        d.track(&img, W, H, CX, CY, SIZE, turned(i as f32 * 3.0 * KEY_TURN_DEG as f32));
    }
    assert_eq!(d.key_count(), MAX_KEYS);
}

#[test]
fn reset_forgets_the_keyframes() {
    let base = texture();
    let mut rng = Rng(17);
    let mut d = Timed::default();
    d.track(&frame(&base, 1.0, 0.0, &mut rng), W, H, CX, CY, SIZE, Quat::IDENTITY);
    d.reset();
    assert_eq!(d.key_count(), 0);
    let (size, src) = d.track(&frame(&base, 1.0, 0.0, &mut rng), W, H, CX, CY, SIZE * 1.2, Quat::IDENTITY);
    assert_eq!(src, Source::NewKey);
    assert_eq!(size, SIZE * 1.2);
}

#[test]
fn a_blink_at_rest_is_held_and_makes_no_keyframe() {
    let base = texture();
    let mut rng = Rng(19);
    let mut d = Timed::default();
    let img = frame(&base, 1.0, 1.0, &mut rng);
    d.track(&img, W, H, CX, CY, SIZE, Quat::IDENTITY);
    d.measure(SIZE);
    // A frame like no other registers against nothing: it is held, and the frame after it
    // registers again however far the net's size has jumped.
    let blink: Vec<u8> = (0..W * H).map(|_| (rng.next() * 255.0) as u8).collect();
    let (size, src) = d.track(&blink, W, H, CX, CY, SIZE, Quat::IDENTITY);
    assert_eq!(src, Source::Held);
    assert!(!src.takes_reading());
    assert!((size / SIZE - 1.0).abs() < 1e-6, "size {size}");
    let (size, src) = d.track(&frame(&base, 1.0, 1.0, &mut rng), W, H, CX, CY, SIZE * 1.08, Quat::IDENTITY);
    assert!(matches!(src, Source::Registered { .. }), "{src:?}");
    assert!((size / SIZE - 1.0).abs() < 0.002, "size {size}");
    assert_eq!(d.key_count(), 1);
}

#[test]
fn a_new_keyframe_during_a_lean_starts_at_the_registered_size() {
    let base = texture();
    let mut rng = Rng(23);
    let mut d = Timed { frame_ns: Some(1_000_000_000), ..Timed::default() };
    d.track(&frame(&base, 1.0, 0.0, &mut rng), W, H, CX, CY, SIZE, Quat::IDENTITY);
    d.measure(SIZE);
    // The head turns slowly past the keyframe while leaning in 4%; the net's size is 3% off. The
    // shown size settles on the new keyframe's start.
    let s = 1.04;
    let img = frame(&base, s, 0.0, &mut rng);
    let (_, src) = d.track(&img, W, H, CX, CY, SIZE * s * 1.03, turned(KEY_TURN_DEG as f32 * 2.0));
    assert_eq!(src, Source::NewKey);
    let mut size = 0.0;
    for _ in 0..80 {
        (size, _) = d.track(&img, W, H, CX, CY, SIZE * s * 1.03, turned(KEY_TURN_DEG as f32 * 2.0));
    }
    let err = size / (SIZE * s) - 1.0;
    assert!(err.abs() < 0.002, "size {size}, {:.3}% off", 100.0 * err);
}

#[test]
fn a_lean_with_the_head_turning_fast_is_shown_over_frames() {
    let base = texture();
    let mut rng = Rng(47);
    let mut d = Timed::default();
    d.track(&frame(&base, 1.0, 0.0, &mut rng), W, H, CX, CY, SIZE, Quat::IDENTITY);
    d.measure(SIZE);
    // Turned 3 degrees in a frame, inside the keyframe's reach, and 4% nearer.
    let (size, src) = d.track(&frame(&base, 1.04, 0.0, &mut rng), W, H, CX, CY, SIZE, turned(3.0));
    assert!(matches!(src, Source::Registered { .. }), "{src:?}");
    let shown = (size / SIZE).ln() / 1.04f32.ln();
    assert!((shown as f64 - FOLD).abs() < 0.05, "{:.0}% of the lean shown at once", 100.0 * shown);
}

#[test]
fn at_15_frames_a_second_a_reading_is_shown_as_far_in_a_frame_as_in_two_at_30() {
    let base = texture();
    let mut rng = Rng(53);
    let mut d = Timed { frame_ns: Some(66_666_667), ..Timed::default() };
    let img = frame(&base, 1.0, 0.0, &mut rng);
    d.track(&img, W, H, CX, CY, SIZE, Quat::IDENTITY);
    d.measure(SIZE);
    d.track(&img, W, H, CX, CY, SIZE, Quat::IDENTITY);
    let first = d.measure(SIZE * 1.04) / SIZE - 1.0;
    let two_at_30 = 1.0 - (1.0 - FOLD) * (1.0 - FOLD);
    assert!((first as f64 - 0.02 * two_at_30).abs() < 0.0005, "the view moved {:.3}% on the reading", 100.0 * first);
}

#[test]
fn at_15_frames_a_second_a_turn_takes_as_much_of_a_lean_as_the_same_turn_at_30() {
    let shown = |frame_ns: i64, turn_deg: f32| {
        let base = texture();
        let mut rng = Rng(47);
        let mut d = Timed { frame_ns: Some(frame_ns), ..Timed::default() };
        d.track(&frame(&base, 1.0, 0.0, &mut rng), W, H, CX, CY, SIZE, Quat::IDENTITY);
        d.measure(SIZE);
        let (size, src) = d.track(&frame(&base, 1.04, 0.0, &mut rng), W, H, CX, CY, SIZE, turned(turn_deg));
        assert!(matches!(src, Source::Registered { .. }), "{src:?}");
        (size / SIZE).ln() / 1.04f32.ln()
    };
    // 30 degrees a second: a degree a frame at 30, two at 15, half way through the turns that
    // take a lean's registered step.
    let (at_30, at_15) = (shown(33_333_333, 1.0), shown(66_666_667, 2.0));
    let fold_15 = 1.0 - (1.0 - FOLD) * (1.0 - FOLD);
    let step = |shown: f32, fold: f64| (shown as f64 - fold) / (1.0 - fold);
    assert!((step(at_30, FOLD) - step(at_15, fold_15)).abs() < 0.05, "the turn took {:.2} of the step at 30 and {:.2} at 15", step(at_30, FOLD), step(at_15, fold_15));
    assert!((step(at_30, FOLD) - (2.0 / 3.0)).abs() < 0.08, "30 degrees a second took {:.2} of the step", step(at_30, FOLD));
}

#[test]
fn a_reading_off_the_keyframe_is_shown_over_frames() {
    let base = texture();
    let mut rng = Rng(53);
    let mut d = Timed::default();
    let img = frame(&base, 1.0, 0.0, &mut rng);
    d.track(&img, W, H, CX, CY, SIZE, Quat::IDENTITY);
    d.measure(SIZE);
    // A second reading 4% big moves the keyframe half way, 2%; the view takes a tenth of
    // that a frame.
    d.track(&img, W, H, CX, CY, SIZE, Quat::IDENTITY);
    let first = d.measure(SIZE * 1.04) / SIZE - 1.0;
    assert!((first as f64 - 0.02 * FOLD).abs() < 0.0005, "the view moved {:.3}% on the reading", 100.0 * first);
    let mut size = 0.0;
    for _ in 0..60 {
        (size, _) = d.track(&img, W, H, CX, CY, SIZE, Quat::IDENTITY);
    }
    assert!((size / SIZE - 1.02).abs() < 0.001, "the view settled at {size}, not the keyframe's {}", SIZE * 1.02);
}

#[test]
fn a_keyframe_that_disagrees_with_its_readings_is_let_converge_quickly() {
    let base = texture();
    let mut rng = Rng(29);
    let mut d = Timed::default();
    let img = frame(&base, 1.0, 0.0, &mut rng);
    for _ in 0..200 {
        d.track(&img, W, H, CX, CY, SIZE, Quat::IDENTITY);
        d.measure(SIZE);
    }
    // At its full weight the keyframe would move a sixth of the way in 20 readings. The view
    // then settles on it.
    for _ in 0..20 {
        d.track(&img, W, H, CX, CY, SIZE * 1.1, Quat::IDENTITY);
        d.measure(SIZE * 1.1);
    }
    let mut size = 0.0;
    for _ in 0..60 {
        (size, _) = d.track(&img, W, H, CX, CY, SIZE * 1.1, Quat::IDENTITY);
    }
    assert!((size / (SIZE * 1.1) - 1.0).abs() < 0.015, "size {size}");
}

#[test]
fn a_full_bank_drops_the_least_recently_used_keyframe() {
    let base = texture();
    let mut rng = Rng(31);
    let mut d = Timed::default();
    let img = frame(&base, 1.0, 0.0, &mut rng);
    let angle = |i: usize| turned(i as f32 * 3.0 * KEY_TURN_DEG as f32);
    for i in 0..MAX_KEYS {
        d.track(&img, W, H, CX, CY, SIZE, angle(i));
    }
    let (_, src) = d.track(&img, W, H, CX, CY, SIZE, angle(0));
    assert!(matches!(src, Source::Registered { .. }), "{src:?}");
    let (_, src) = d.track(&img, W, H, CX, CY, SIZE, angle(MAX_KEYS));
    assert_eq!(src, Source::NewKey);
    assert_eq!(d.key_count(), MAX_KEYS);
    let (_, src) = d.track(&img, W, H, CX, CY, SIZE, angle(0));
    assert!(matches!(src, Source::Registered { .. }), "the keyframe used last was kept: {src:?}");
    let (_, src) = d.track(&img, W, H, CX, CY, SIZE, angle(1));
    assert_eq!(src, Source::NewKey, "the keyframe used longest ago was dropped");
}

#[test]
fn a_face_off_the_edge_of_the_picture_follows_the_net() {
    let base = texture();
    let mut rng = Rng(37);
    let mut d = Timed::default();
    let img = frame(&base, 1.0, 0.0, &mut rng);
    let (size, src) = d.track(&img, W, H, 20.0, CY, SIZE, Quat::IDENTITY);
    assert_eq!(src, Source::Keyless);
    assert!((size / SIZE - 1.0).abs() < 1e-6, "size {size}");
    let measured = d.measure(SIZE * 1.05);
    assert!((measured / (SIZE * 1.05) - 1.0).abs() < 1e-6, "measured {measured}");
    assert_eq!(d.key_count(), 0);
}

#[test]
fn a_keyframe_reached_through_an_unregistered_frame_takes_its_size_from_the_readings() {
    let base = texture();
    let mut rng = Rng(41);
    let mut d = Timed::default();
    let img = frame(&base, 1.0, 0.0, &mut rng);
    for _ in 0..200 {
        d.track(&img, W, H, CX, CY, SIZE, Quat::IDENTITY);
        d.measure(SIZE);
    }
    // A frame neither the keyframe nor the frame before registers: carried by the net's
    // size ratio, here 10% off.
    let other: Vec<u8> = (0..W * H).map(|_| (rng.next() * 255.0) as u8).collect();
    let (_, src) = d.track(&other, W, H, CX, CY, SIZE * 1.1, Quat::IDENTITY);
    assert_eq!(src, Source::Held);
    // The next frame turns past the keyframe and registers against that one.
    let (_, src) = d.track(&other, W, H, CX, CY, SIZE * 1.1, turned(KEY_TURN_DEG as f32 * 2.0));
    assert_eq!(src, Source::NewKey);
    let size = d.measure(SIZE);
    assert!((size / SIZE - 1.0).abs() < 1e-4, "size {size}: the keyframe kept its wrong start");
}

#[test]
fn a_keyframe_made_on_a_fast_turn_does_not_start_from_the_turns_false_change_of_scale() {
    let base = texture();
    let mut rng = Rng(59);
    let mut d = Timed::default();
    d.track(&frame(&base, 1.0, 0.0, &mut rng), W, H, CX, CY, SIZE, Quat::IDENTITY);
    d.measure(SIZE);
    // A head turning 180 degrees a second whose outline registers 1% bigger a frame, at one
    // distance: every frame past the last keyframe's reach, and one reading, of the first.
    let mut size = 0.0;
    for k in 1..=8 {
        let s = 1.01f32.powi(k);
        let src;
        (size, src) = d.track(&frame(&base, s, 0.0, &mut rng), W, H, CX, CY, SIZE, turned(6.0 * k as f32));
        assert_eq!(src, Source::NewKey, "frame {k}");
    }
    assert!((size / SIZE - 1.0).abs() < 0.005, "the turn alone moved the size {:.2}%", 100.0 * (size / SIZE - 1.0));
    // And the next reading counts for more than the start it was carried to.
    d.measure(SIZE * 1.04);
    for _ in 0..80 {
        (size, _) = d.track(&frame(&base, 1.01f32.powi(8), 0.0, &mut rng), W, H, CX, CY, SIZE, turned(48.0));
    }
    assert!(size / SIZE > 1.03, "a reading 4% big moved the keyframe {:.2}%", 100.0 * (size / SIZE - 1.0));
}

#[test]
fn a_lean_made_on_a_fast_turn_after_a_still_spell_is_soon_shown_whole() {
    let base = texture();
    let mut rng = Rng(61);
    let mut d = Timed::default();
    let still = frame(&base, 1.0, 0.0, &mut rng);
    for k in 0..300 {
        d.track(&still, W, H, CX, CY, SIZE, Quat::IDENTITY);
        if k % 4 == 0 {
            d.measure(SIZE);
        }
    }
    // Four frames of a turn of 180 degrees a second, leaning in 1.3% a frame, then still, with
    // a right reading every fourth frame.
    let (mut s, mut size) = (1.0f32, 0.0);
    for k in 0..34 {
        if k < 4 {
            s *= 1.013;
        }
        let img = frame(&base, s, 0.0, &mut rng);
        (size, _) = d.track(&img, W, H, CX, CY, SIZE * s, turned(6.0 * (k + 1).min(4) as f32));
        if k % 4 == 0 {
            size = d.measure(SIZE * s);
        }
    }
    let err = size / (SIZE * s) - 1.0;
    assert!(err.abs() < 0.008, "a second after the turn the size was still {:.2}% off", 100.0 * err);
}

#[test]
fn a_new_keyframe_shows_the_same_share_of_a_lean_as_a_kept_one() {
    let base = texture();
    let shown = |turn_deg: f32, frame_ns: i64| {
        let mut rng = Rng(67);
        let mut d = Timed { frame_ns: Some(frame_ns), ..Timed::default() };
        d.track(&frame(&base, 1.0, 0.0, &mut rng), W, H, CX, CY, SIZE, Quat::IDENTITY);
        d.measure(SIZE);
        let (size, src) = d.track(&frame(&base, 1.04, 0.0, &mut rng), W, H, CX, CY, SIZE, turned(turn_deg));
        ((size / SIZE).ln() / 1.04f32.ln(), src)
    };
    // 37.5 degrees a second, half way through the turns that take a lean's registered step:
    // half of it goes into the new keyframe's start and half is shown, so folding moves nothing.
    let (share, src) = shown(5.0, 133_333_333);
    assert_eq!(src, Source::NewKey);
    assert!((share - 0.5).abs() < 0.02, "{share:.3} of the lean shown");
}
