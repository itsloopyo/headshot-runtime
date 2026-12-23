// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The localizer's lane: the localizer and the landmark probes, which find the head and keep
//! verifying that the tracked crop holds a face. The tracker hands out a [`LaneJob`] and takes
//! back its [`LaneAnswer`]; the host runs the job beside the frame loop (a thread natively, a
//! worker in a browser), so its answers are a frame or two stale by design. On the phone the
//! lane blew the frame budget when it ran inline.

use crate::fmath;
use crate::nets::{self, LocalizerNets, LOC_H, LOC_W};
use crate::preprocess;
use crate::rect::Rect;
use crate::tile::Tile;

use super::{landmark_visibility, should_search_tile, Clock, CropBufs, LMK_LOC_SCORE_MIN, LMK_VIS_ACQUIRE, LMK_VIS_HOLD, LOCALIZER_SCORE_THRESHOLD, MIN_FACE_PX};

const LOCALIZER_MIRROR_ACCEPT: f32 = 0.95;
const LOCALIZER_TILE_ACCEPT: f32 = 0.90;
/// The shorter side of the tile searched about a tracked head, in head sizes.
const FOCUS_TILE_HEADS: f32 = 2.5;

/// A localizer score and its box.
type Sighting = (f32, Rect);

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + fmath::exp(-x))
}

/// The localizer on a whole frame or tile: its score and box in that image's pixels.
async fn run_localizer(net: &mut impl LocalizerNets, input: &mut [f32], luma: &[u8], w: usize, h: usize, mirror: bool, gain: f32) -> Result<(f32, Rect), nets::Error> {
    preprocess::letterbox_to_float(luma, w, h, input, LOC_W, LOC_H, gain / 255.0, -0.5);
    if gain > 1.0 {
        for v in input.iter_mut() {
            *v = v.min(0.5);
        }
    }
    if mirror {
        for row in input.chunks_mut(LOC_W) {
            row.reverse();
        }
    }
    let raw = net.localizer(input).await?;
    let score = sigmoid(raw[0]);
    let unnorm = |v: f32| 0.5 * (v + 1.0);
    let fit = (LOC_W as f32 / w as f32).min(LOC_H as f32 / h as f32);
    let pad_x = (LOC_W as f32 - w as f32 * fit) * 0.5;
    let pad_y = (LOC_H as f32 - h as f32 * fit) * 0.5;
    let map_x = |v: f32| (unnorm(v) * LOC_W as f32 - pad_x) / fit;
    let map_y = |v: f32| (unnorm(v) * LOC_H as f32 - pad_y) / fit;
    let (xa, ya, xb, yb) = (map_x(raw[1]), map_y(raw[2]), map_x(raw[3]), map_y(raw[4]));
    let (mut x0, y0, mut x1, y1) = (xa.min(xb), ya.min(yb), xa.max(xb), ya.max(yb));
    if mirror {
        (x0, x1) = (w as f32 - x1, w as f32 - x0);
    }
    let (wf, hf) = (w as f32, h as f32);
    Ok((score, Rect::new(x0.clamp(0.0, wf), y0.clamp(0.0, hf), x1.clamp(0.0, wf), y1.clamp(0.0, hf))))
}

async fn run_localizer_tile(net: &mut impl LocalizerNets, input: &mut [f32], tile_buf: &mut Vec<u8>, luma: &[u8], frame_w: usize, tile: &Tile, gain: f32) -> Result<(f32, Rect), nets::Error> {
    tile_buf.resize(tile.width * tile.height, 0);
    for row in 0..tile.height {
        let src = (tile.y + row) * frame_w + tile.x;
        tile_buf[row * tile.width..(row + 1) * tile.width].copy_from_slice(&luma[src..src + tile.width]);
    }
    let (score, b) = run_localizer(net, input, tile_buf, tile.width, tile.height, false, gain).await?;
    Ok((score, b.offset(tile.x as f32, tile.y as f32)))
}

fn big_enough(b: &Rect) -> bool {
    b.width() > MIN_FACE_PX && b.height() > MIN_FACE_PX
}

/// One run of the lane over a snapshot of a frame, made by [`super::Tracker::take_lane_job`].
pub struct LaneJob {
    pub(super) luma: Vec<u8>,
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) have_track: bool,
    pub(super) pose_box: Option<Rect>,
    pub(super) search_box: Option<Rect>,
    pub(super) verify: bool,
    pub(super) health: bool,
    pub(super) generation: u64,
    pub(super) verifier_epoch_ns: i64,
    /// When the verifier last saw a face, as the tracker knew it when the job was made. Only
    /// the lane moves it, and the lane runs one job at a time.
    pub(super) last_face_seen_ns: i64,
    /// The clock to stamp the answer with; the lane's own when None.
    pub(super) clock_ns: Option<i64>,
}

/// What a [`LaneJob`] found, for [`super::Tracker::lane_answer`].
pub struct LaneAnswer {
    /// The job's frame buffer, handed back for the next job's copy of a frame.
    pub(super) luma: Vec<u8>,
    pub(super) generation: u64,
    pub(super) score: f32,
    pub(super) rect: Rect,
    pub(super) tiled: bool,
    /// A box the landmarks verified as a face, and when.
    pub(super) verified: Option<(Rect, i64)>,
    /// The landmark visibility read on the localizer's box.
    pub(super) selected_vis: Option<f32>,
    /// The landmark visibility read on the tracked crop.
    pub(super) track_vis: Option<f32>,
    pub(super) loc_ms: f32,
}

/// The localizer and the landmark probes over their own nets, with their scratch.
pub struct Lane<L> {
    nets: L,
    clock: Clock,
    input: Vec<f32>,
    tile_buf: Vec<u8>,
    bufs: CropBufs,
}

impl<L: LocalizerNets> Lane<L> {
    pub fn new(nets: L, clock: Clock) -> Lane<L> {
        Lane { nets, clock, input: vec![0f32; LOC_W * LOC_H], tile_buf: Vec::new(), bufs: CropBufs::default() }
    }

    pub async fn run(&mut self, job: LaneJob) -> Result<LaneAnswer, nets::Error> {
        let Lane { nets, clock, input, tile_buf, bufs } = self;
        let clock = *clock;
        let now = |job: &LaneJob| job.clock_ns.unwrap_or_else(clock);
        let (luma, w, h) = (&job.luma[..], job.w, job.h);
        let t0 = clock();
        let focused = search_about_head(nets, input, tile_buf, bufs, &job).await?;
        let mut visibility = focused.map(|(_, vis)| vis);
        let mut tiled = focused.is_some();
        let mut res = match focused {
            Some((c, _)) => c,
            None => run_localizer(nets, input, luma, w, h, false, 1.0).await?,
        };
        // The localizer is unstable on some profiles one way round; a confident mirrored
        // answer is taken.
        if res.0 <= LOCALIZER_SCORE_THRESHOLD {
            let flipped = run_localizer(nets, input, luma, w, h, true, 1.0).await?;
            if flipped.0 >= LOCALIZER_MIRROR_ACCEPT {
                res = flipped;
            }
        }
        let full_score = res.0;
        if !tiled {
            visibility = if job.verify && full_score >= LMK_LOC_SCORE_MIN && big_enough(&res.1) {
                Some(landmark_visibility(nets, bufs, luma, w, h, &res.1).await?)
            } else {
                None
            };
        }
        let mut verified: Option<Rect> = None;
        let verification_age = now(&job) - job.last_face_seen_ns.max(job.verifier_epoch_ns);
        if !tiled && should_search_tile(full_score, visibility, job.have_track, verification_age) {
            for tile in Tile::recovery(w, h, job.search_box.map(|b| (b.center_x(), b.center_y()))) {
                let c = run_localizer_tile(nets, input, tile_buf, luma, w, &tile, 1.0).await?;
                if !(c.0 >= LOCALIZER_TILE_ACCEPT && big_enough(&c.1)) {
                    continue;
                }
                let tile_vis = landmark_visibility(nets, bufs, luma, w, h, &c.1).await?;
                if tile_vis <= LMK_VIS_ACQUIRE {
                    continue;
                }
                // A track scoring 0.5 to 0.9 full-frame cannot be moved by the anchor,
                // watchdog or reacquire; caching the tile's 0.9+ box would hand them one, so it
                // only keeps the verifier fresh.
                if job.have_track && full_score > LOCALIZER_SCORE_THRESHOLD && full_score < LMK_LOC_SCORE_MIN {
                    verified = Some(c.1);
                    break;
                }
                res = c;
                visibility = Some(tile_vis);
                tiled = true;
                break;
            }
        }
        let loc_ms = (clock() - t0) as f32 / 1e6;
        let selected_vis = visibility;
        if selected_vis.is_some_and(|v| v > LMK_VIS_HOLD) {
            verified = Some(res.1);
        }
        let mut track_vis = None;
        if let (true, true, Some(pose_box)) = (job.health, job.have_track, job.pose_box) {
            let vis = landmark_visibility(nets, bufs, luma, w, h, &pose_box).await?;
            track_vis = Some(vis);
            // A verified tracked face outlives a misplaced full-frame box.
            if vis > LMK_VIS_ACQUIRE {
                verified = Some(pose_box);
            }
        }
        let verified = verified.map(|v| (v, now(&job)));
        Ok(LaneAnswer { generation: job.generation, score: res.0, rect: res.1, tiled, verified, selected_vis, track_vis, loc_ms, luma: job.luma })
    }
}

/// While tracking, the localizer on a tile about the head, brightened for a small face: its
/// answer and the landmark visibility on its box, when both pass.
async fn search_about_head(loc: &mut impl LocalizerNets, input: &mut [f32], tile_buf: &mut Vec<u8>, bufs: &mut CropBufs, job: &LaneJob) -> Result<Option<(Sighting, f32)>, nets::Error> {
    let (luma, w, h) = (&job.luma[..], job.w, job.h);
    if !job.have_track {
        return Ok(None);
    }
    let Some(head) = job.search_box else {
        return Ok(None);
    };
    let Some(tile) = Tile::around(w, h, FOCUS_TILE_HEADS * head.size() / w.min(h) as f32, head.center_x(), head.center_y()) else {
        return Ok(None);
    };
    let gain = Tile::exposure_gain(luma, w, h, head.center_x(), head.center_y(), head.size());
    let c = run_localizer_tile(loc, input, tile_buf, luma, w, &tile, gain).await?;
    if !(c.0 >= LOCALIZER_TILE_ACCEPT && big_enough(&c.1)) {
        return Ok(None);
    }
    let vis = landmark_visibility(loc, bufs, luma, w, h, &c.1).await?;
    Ok((vis > LMK_VIS_ACQUIRE).then_some((c, vis)))
}
