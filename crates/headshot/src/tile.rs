// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Sub-frame regions the localizer is run on. The localizer sees the whole frame squeezed into 288x224, so a head
//! far from the camera arrives smaller than anything it was trained on; a tile keeps the
//! head's pixel size.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Tile {
    /// A tile `fraction` of the frame on each side about (cx, cy), kept inside the frame.
    /// None when it would be degenerate or the whole frame.
    pub fn around(frame_w: usize, frame_h: usize, fraction: f32, cx: f32, cy: f32) -> Option<Tile> {
        let width = (frame_w as f32 * fraction) as usize;
        let height = (frame_h as f32 * fraction) as usize;
        if width < 2 || height < 2 || width >= frame_w || height >= frame_h {
            return None;
        }
        let x = ((cx - width as f32 * 0.5) as i64).clamp(0, (frame_w - width) as i64) as usize;
        let y = ((cy - height as f32 * 0.5) as i64).clamp(0, (frame_h - height) as i64) as usize;
        Some(Tile { x, y, width, height })
    }

    /// The tiles a lost head is searched for in: a third and a fifth of the frame, about
    /// where the head was last seen and about the frame's centre, without repeats.
    pub fn recovery(frame_w: usize, frame_h: usize, head: Option<(f32, f32)>) -> Vec<Tile> {
        let centres: Vec<(f32, f32)> = head.into_iter().chain([(frame_w as f32 * 0.5, frame_h as f32 * 0.5)]).collect();
        let mut out: Vec<Tile> = Vec::new();
        for fraction in [0.33, 0.20] {
            for &(cx, cy) in &centres {
                if let Some(t) = Tile::around(frame_w, frame_h, fraction, cx, cy) {
                    if !out.contains(&t) {
                        out.push(t);
                    }
                }
            }
        }
        out
    }

    /// The gain that brings a small head's interior to a usable brightness, from a 16x16
    /// sample of the middle half of the head, so a bright background around it cannot set
    /// it. 1 to 3.
    pub fn exposure_gain(luma: &[u8], frame_w: usize, frame_h: usize, cx: f32, cy: f32, head_size: f32) -> f32 {
        let mut hist = [0u32; 256];
        for y in 0..16 {
            let sy = ((cy + ((y as f32 + 0.5) / 16.0 - 0.5) * head_size * 0.5) as i64).clamp(0, frame_h as i64 - 1) as usize;
            for x in 0..16 {
                let sx = ((cx + ((x as f32 + 0.5) / 16.0 - 0.5) * head_size * 0.5) as i64).clamp(0, frame_w as i64 - 1) as usize;
                hist[luma[sy * frame_w + sx] as usize] += 1;
            }
        }
        let mut median = 0;
        let mut count = hist[0];
        while count <= 128 {
            median += 1;
            count += hist[median];
        }
        (192.0 / median.max(5) as f32).clamp(1.0, 3.0)
    }
}
