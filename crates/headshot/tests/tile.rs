// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::tile::Tile;

fn tile(x: usize, y: usize, width: usize, height: usize) -> Tile {
    Tile { x, y, width, height }
}

fn near(expected: f32, actual: f32, tol: f32) {
    assert!((expected - actual).abs() <= tol, "expected ~{expected} actual {actual} (tol {tol})");
}

#[test]
fn exposure_uses_the_head_interior_rather_than_the_bright_background() {
    let mut image = vec![255u8; 64 * 48];
    for y in 18..30 {
        for x in 26..38 {
            image[y * 64 + x] = 80;
        }
    }
    near(2.4, Tile::exposure_gain(&image, 64, 48, 32.0, 24.0, 20.0), 0.0001);
}

#[test]
fn exposure_keeps_bright_faces_and_bounds_black_frame_amplification() {
    assert_eq!(1.0, Tile::exposure_gain(&vec![220u8; 64 * 48], 64, 48, 32.0, 24.0, 20.0));
    assert_eq!(3.0, Tile::exposure_gain(&vec![0u8; 64 * 48], 64, 48, 32.0, 24.0, 20.0));
}

#[test]
fn exposure_samples_remain_inside_the_frame_at_every_corner() {
    let image = vec![96u8; 64 * 48];
    for (x, y) in [(0.0, 0.0), (64.0, 0.0), (0.0, 48.0), (64.0, 48.0)] {
        assert_eq!(2.0, Tile::exposure_gain(&image, 64, 48, x, y, 20.0), "corner ({x}, {y})");
    }
}

#[test]
fn acquisition_searches_both_scales_at_the_frame_centre() {
    assert_eq!(vec![tile(322, 241, 316, 237), tile(384, 288, 192, 144)], Tile::recovery(960, 720, None));
}

#[test]
fn recovery_keeps_existing_searches_ahead_of_the_tighter_scale() {
    assert_eq!(
        vec![tile(284, 61, 211, 158), tile(214, 161, 211, 158), tile(326, 92, 128, 96), tile(256, 192, 128, 96)],
        Tile::recovery(640, 480, Some((390.0, 140.0)))
    );
}

#[test]
fn a_centred_track_does_not_repeat_the_same_inference() {
    assert_eq!(Tile::recovery(960, 720, None), Tile::recovery(960, 720, Some((480.0, 360.0))));
}

#[test]
fn both_recovery_scales_stay_inside_portrait_and_landscape_frames() {
    for (w, h) in [(960, 720), (720, 960), (640, 480), (480, 640)] {
        for head in [(0.0, 0.0), (w as f32, h as f32)] {
            let tiles = Tile::recovery(w, h, Some(head));
            assert_eq!(4, tiles.len(), "{w}x{h} head {head:?}");
            for t in tiles {
                assert!(t.x + t.width <= w, "{t:?} in {w}x{h}");
                assert!(t.y + t.height <= h, "{t:?} in {w}x{h}");
            }
        }
    }
}

#[test]
fn vga_tile_can_be_upsampled() {
    assert_eq!(Some(tile(214, 161, 211, 158)), Tile::around(640, 480, 0.33, 320.0, 240.0));
}

#[test]
fn search_follows_head_outside_centre_tile() {
    let t = Tile::around(640, 480, 0.33, 390.0, 140.0).unwrap();
    assert_eq!(tile(284, 61, 211, 158), t);
    assert!(140.0 < Tile::around(640, 480, 0.33, 320.0, 240.0).unwrap().y as f32);
    assert!(140.0 > t.y as f32 && 140.0 < (t.y + t.height) as f32);
}

#[test]
fn frame_edges_shift_the_tile_without_shrinking_it() {
    for (cx, cy) in [(0.0, 0.0), (640.0, 0.0), (0.0, 480.0), (640.0, 480.0)] {
        let t = Tile::around(640, 480, 0.33, cx, cy).unwrap();
        assert_eq!(211, t.width);
        assert_eq!(158, t.height);
        assert_eq!(if cx == 0.0 { 0 } else { 429 }, t.x);
        assert_eq!(if cy == 0.0 { 0 } else { 322 }, t.y);
    }
}

#[test]
fn portrait_and_higher_resolution_keep_the_head_inside_the_tile() {
    for (w, h) in [(480usize, 640usize), (1280, 960), (960, 1280), (1280, 720)] {
        let cx = w as f32 * 0.7;
        let cy = h as f32 * 0.3;
        let t = Tile::around(w, h, 0.33, cx, cy).unwrap();
        assert!(cx >= t.x as f32 && cx < (t.x + t.width) as f32, "{t:?} in {w}x{h}");
        assert!(cy >= t.y as f32 && cy < (t.y + t.height) as f32, "{t:?} in {w}x{h}");
        assert!(t.x + t.width <= w && t.y + t.height <= h, "{t:?} in {w}x{h}");
    }
}

#[test]
fn unusable_tiles_are_rejected() {
    assert_eq!(None, Tile::around(640, 480, 0.0, 320.0, 240.0));
    assert_eq!(None, Tile::around(640, 480, 1.0, 320.0, 240.0));
    assert_eq!(None, Tile::around(4, 4, 0.33, 2.0, 2.0));
}
