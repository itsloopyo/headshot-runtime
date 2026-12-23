// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! How much the picture inside a box moved between two frames, to tell a head that is moving
//! from a still thing the pose net reads differently every frame.

/// Blocks a side; the box is split into this many squared.
const BLOCKS: usize = 16;
/// The smallest block side, pixels: below it a block's mean still carries the sensor's noise.
const MIN_BLOCK_PX: usize = 3;

/// The change inside `rect` from `prev` to `cur`: the mean absolute difference of the
/// boxes' 16x16 block means, each box first divided by its own mean, so a change of
/// brightness over the whole box (flicker, an exposure step, a monitor lighting the room)
/// is not counted. Averaging each block leaves the sensor's noise out, so a still thing
/// reads near zero. NaN when there is no previous frame of the same size, or the box, once
/// clipped to the frame, is too small to average.
pub fn image_change(prev: &[u8], cur: &[u8], w: usize, h: usize, rect: [f32; 4]) -> f32 {
    if prev.len() != cur.len() || cur.len() != w * h || w == 0 {
        return f32::NAN;
    }
    let [left, top, right, bottom] = rect;
    let x0 = left.clamp(0.0, w as f32) as usize;
    let x1 = right.clamp(0.0, w as f32) as usize;
    let y0 = top.clamp(0.0, h as f32) as usize;
    let y1 = bottom.clamp(0.0, h as f32) as usize;
    if x1 < x0 + BLOCKS * MIN_BLOCK_PX || y1 < y0 + BLOCKS * MIN_BLOCK_PX {
        return f32::NAN;
    }
    let mut a = [0f32; BLOCKS * BLOCKS];
    let mut b = [0f32; BLOCKS * BLOCKS];
    for j in 0..BLOCKS {
        let (ya, yb) = (y0 + (y1 - y0) * j / BLOCKS, y0 + (y1 - y0) * (j + 1) / BLOCKS);
        for i in 0..BLOCKS {
            let (xa, xb) = (x0 + (x1 - x0) * i / BLOCKS, x0 + (x1 - x0) * (i + 1) / BLOCKS);
            let (mut sa, mut sb) = (0u32, 0u32);
            for y in ya..yb {
                let row = y * w;
                for x in xa..xb {
                    sa += prev[row + x] as u32;
                    sb += cur[row + x] as u32;
                }
            }
            let n = ((yb - ya) * (xb - xa)) as f32;
            a[j * BLOCKS + i] = sa as f32 / n;
            b[j * BLOCKS + i] = sb as f32 / n;
        }
    }
    let (ma, mb) = (a.iter().sum::<f32>() / a.len() as f32, b.iter().sum::<f32>() / b.len() as f32);
    if ma < 1.0 || mb < 1.0 {
        return f32::NAN;
    }
    a.iter().zip(&b).map(|(a, b)| (a / ma - b / mb).abs()).sum::<f32>() / a.len() as f32
}
