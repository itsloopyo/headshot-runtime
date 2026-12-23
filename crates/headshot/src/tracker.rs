// SPDX-License-Identifier: LicenseRef-Headshot-Runtime AND ISC
// Copyright (c) 2026 itsloopyo
// Copyright (c) 2021 Michael Welter <michael@welter-4d.de> (the parts from opentrack's
// tracker-neuralnet; ISC, see THIRD-PARTY-NOTICES.md)

//! The webcam tracker: the localizer, run on a lane of its own, finds and polices the head;
//! the pose net reads every frame through a crop fed back from its own last answer; the
//! landmark net verifies there is a face. Its ROI tracking and world-pose maths derive from
//! opentrack's tracker-neuralnet (ISC; see THIRD-PARTY-NOTICES.md).
//!
//! It began as a port of a phone tracker. The webcam's own rules are the landmark net's two
//! bars, the [`Coherence`] check on what is published, the depth, which is measured against
//! keyframes of the face ([`KeyedDepth`]), and a new lock starting its reacquire and
//! watchdog counts at nothing. Paths for pose-net outputs the shipped model does not have (a
//! refined box, head presence) are left out: headshot-ort refuses a model whose outputs
//! differ.
//!
//! The phone's 1:1 output correction is the identity for this model (all unit gains and zero
//! tables); only its rebuilding of the rotation from the angles is kept, since that is not
//! exact in float. The camera is un-mirrored and upright.
//!
//! The tracker owns no threads and reads no clock of its own, so it runs the same natively
//! and in a browser. The host runs the nets ([`crate::nets`]), runs the lane's jobs beside
//! the frame loop ([`Lane`]) and gives the clock ([`Clock`]). A frame goes in through
//! [`Tracker::admit`], which may make a lane job for [`Tracker::take_lane_job`], and is read
//! by [`Tracker::track`].

mod lane;

use serde::Serialize;

use crate::coherence::{self, Coherence, Verdict};
use crate::flow::{Flow, Registrar};
use crate::fmath;
use crate::headlock::Signals;
use crate::jump_gate::{Held, JumpGate};
use crate::keyed_depth::KeyedDepth;
use crate::latency::{LatencyWindow, ReadRate};
use crate::motion;
use crate::pace::Pace;
use crate::nets::{self, Landmarks, PoseNets};
use crate::pose::Pose;
use crate::preprocess::{self, AreaResizer, INPUT, PATCH_MULT};
use crate::quat::{self, geodesic_deg, Quat};
use crate::rect::Rect;
use crate::roi::{follow_centre, RoiAccela, RoiAnchorStability, RoiSize};
use crate::steady::Steady;

pub use crate::pace::INFERENCE_TARGET_HZ;
pub use lane::{Lane, LaneAnswer, LaneJob};

/// Nanoseconds on one monotonic clock, which a live frame's capture time is on too.
pub type Clock = fn() -> i64;

/// Vertical head size the depth is recovered from, millimetres: the one the pose net's size labels
/// were made with.
const HEAD_SIZE_MM: f32 = 206.7;
/// The upright depth crop is read on every this many frames the jump gate admits and whose
/// pose is not a repeat ([`coherence::HELD_FRAME_SPREAD_DEG`]), and skipped when that frame's
/// depth is held (see [`crate::keyed_depth::Source`]).
const UPRIGHT_EVERY: u32 = 4;
/// The upright depth crop is sized within this factor, either way, of the tracking crop's own
/// reading of the head. Sized by the depth alone, a depth gone far off cut a crop so small that
/// the net read the head smaller still: from a head tipped 75 degrees down, a recording's depth
/// ran from 0.9 m to over 200 and stayed there with the head level again. On eight
/// recordings the two sizes were otherwise between 0.58 and 1.43 of each other.
const UPRIGHT_MAX_RATIO: f32 = 1.5;
pub use crate::camera_fov::DEFAULT_FOV_DEG;

/// The tracking crop's windows, in the net's pixels from the crop's centre.
const POSE_WINDOWS: [(i32, i32); 9] = [(0, 0), (-4, 0), (4, 0), (0, -4), (0, 4), (-4, -4), (4, -4), (-4, 4), (4, 4)];
/// The windows the spread is measured over: the centre and the four straight shifts, the
/// set [`crate::coherence`]'s spread limits were measured on, or with [`PoseReads::Four`] the
/// centre and the two sideways shifts it reads. The diagonals only steady the average, by 10
/// to 20% on a still head.
const SPREAD_WINDOWS: usize = 5;
/// Each window is read twice, as cut and mirrored, and the mirrored read mirrored back. The
/// net's errors on a face and on its mirror image are largely independent, so the average of all
/// eighteen is quieter than of the nine: on the owner's recordings the rotation's noise fell by
/// about a fifth, still and moving. On a held-out recording with marker-measured head poses (the pose net v0.0.3 ran) the median
/// rotation error was 3.41 degrees with the mirrored reads and 3.69 without. The pose step
/// takes about 3.5 ms longer.
const POSE_READS: usize = 2 * POSE_WINDOWS.len();
/// The pose net's reads in a tracked frame with [`PoseReads::All`]: the narrow crop and
/// [`POSE_READS`] windows.
pub const POSE_READS_PER_FRAME: usize = 1 + POSE_READS;

/// Which of the pose net's reads a tracked frame takes. [`PoseReads::Four`] unless set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PoseReads {
    /// The narrow crop and every window, cut and mirrored: [`POSE_READS_PER_FRAME`] reads.
    All,
    /// The narrow crop and the windows the spread is measured over, not mirrored: six reads,
    /// for a device that cannot afford all of them every frame. On a held-out recording with marker-measured head poses
    /// the median rotation error was 3.73 degrees with the pose net v0.0.3 ran, against 3.41 with all of
    /// them.
    Spread,
    /// The narrow crop and the centre, left and right windows, not mirrored: four reads. With
    /// the pose net v0.0.3 ran, on a held-out recording with marker-measured head poses, the median rotation error was 3.76
    /// degrees against 3.41 with all of them. On the owner's recording the shake
    /// above about 3 Hz after the steady filter, averaged over yaw, pitch and roll, was 1.8
    /// times all of them while nodding, 1.3 times while turning and 1.2 times sitting still. On ONNX Runtime on x86 the pose
    /// step took 3.0 ms a frame against 10, and 6.7 ms of CPU against 26.5.
    #[default]
    Four,
    /// The narrow crop and the centre window, not mirrored, the rotation the mean of the two:
    /// two reads, for a phone four leave short of the camera's frame rate. A lock is judged as
    /// with [`PoseReads::One`], on the narrow read and with no spread. Replayed through the
    /// tracker with pose-c4 int8 on three phone recordings against AirPods (frames four, two and
    /// one all published), the median / 90th percentile rotation error was 3.30 / 6.40 degrees
    /// against four's 3.30 / 6.42 and one's 3.70 / 6.59, and the error's step between frames
    /// 0.84 degrees against 0.79 and 1.06; owner1's shake was 0.162 against 0.158 and 0.206.
    /// On the empty-room, empty-chair, fast-motion and hard-shake recordings it published the
    /// same frame counts as one. On an A54 (Samsung SM-A546U1), the tracker replaying a 1280x720
    /// phone recording through headshot-ort took 25.1 ms a frame and 42 ms of CPU, against four's
    /// 35.1 and 71 and one's 22.3 and 30.
    Two,
    /// The narrow crop alone, its position as the other sets read it and its rotation from the
    /// same read, for a device that cannot read four inside the camera's frame time. With no
    /// windows there is no spread, so no frame's pose is held back as a guess
    /// ([`coherence::HELD_FRAME_SPREAD_DEG`]) and [`crate::coherence`] judges the head on its misses alone:
    /// a new lock publishes after about 24 misses (0.9 s at 30 Hz) where four take about 8, a lock
    /// that drifts onto something moving is dropped only by the verifier's timeout (2 s), and so
    /// is a hard shake that hides the face from the verifier for longer. On a held-out recording with marker-measured head poses
    /// its median rotation error was 3.97 degrees.
    One,
}

impl PoseReads {
    /// "all", "spread", "four", "two" or "one".
    pub fn from_name(name: &str) -> Option<PoseReads> {
        match name {
            "all" => Some(PoseReads::All),
            "spread" => Some(PoseReads::Spread),
            "four" => Some(PoseReads::Four),
            "two" => Some(PoseReads::Two),
            "one" => Some(PoseReads::One),
            _ => None,
        }
    }

    /// The windows read, each cut and, for [`PoseReads::All`], mirrored too.
    fn windows(self) -> usize {
        match self {
            PoseReads::All => POSE_WINDOWS.len(),
            PoseReads::Spread => SPREAD_WINDOWS,
            PoseReads::Four => 3,
            PoseReads::Two => 1,
            PoseReads::One => 0,
        }
    }

    fn mirrored(self) -> bool {
        self == PoseReads::All
    }

    /// The pose net's reads in a tracked frame.
    pub fn per_frame(self) -> usize {
        1 + self.windows() * if self.mirrored() { 2 } else { 1 }
    }
}

const WINDOW_SHIFT: usize = 4;
/// The rotation windows are cut this much wider than the tracking crop, the position crop
/// this much narrower. For the pose net v0.0.3 ran, on a held-out recording with marker-measured head poses (the clip's
/// rotation offset removed, four reads), the median error was within 0.1 degrees from 1.0 to
/// 1.35; 0.9 and 0.95 read worse past 45 degrees from facing the camera (5.57 and 5.21 against
/// 1.05's 4.97), and 1.15 and 1.25 read better there (4.68) but worse under 30 degrees, with
/// more depth steps and a narrower margin on the empty-chair logo. Empty-chair and shake
/// recordings published the same frames at every scale. A position crop of 0.85 reads depth
/// as well as 1.0 (4.21% against 4.22% median error) with fewer depth steps (8 against 12 past
/// 1%), and 0.75 reads it worse. The crop loop follows the narrow read, whose centre and size
/// hold steadiest when it is centred on its own last answer. The upright depth crop is cut
/// narrow too: at 1.0 its depth error is lower (3.70%) but its depth steps nearly double.
const ROTATION_SCALE: f32 = 1.05;
/// The pose net's yaw is scaled by this before the camera's ray to the face is added: one
/// over tch_a's yaw slope, 0.984, against its labels on the stock video clips held out of its
/// training. With the pose net v0.0.3 ran, on a held-out recording with marker-measured head poses, a gain of 1.0 read
/// within about 0.1 degrees of it, median and past 45 degrees from facing the camera alike.
const YAW_GAIN: f64 = 1.016;
const POSITION_SCALE: f32 = 0.85;

const LOCALIZER_INTERVAL: u32 = 4;
const ROI_ANCHOR_IOU: f32 = 0.55;
const ROI_ANCHOR_WEIGHT: f32 = 0.5;
const ROI_ANCHOR_MIN_SCORE: f32 = 0.9;
const ROI_ANCHOR_MAX_CENTER_DIST: f32 = 1.2;
const REACQUIRE_MIN_SCORE: f32 = 0.9;
const REACQUIRE_MAX_IOU: f32 = 0.2;
const REACQUIRE_HITS: u32 = 3;
const WATCHDOG_WINDOW: u32 = 12;
const WATCHDOG_HITS: u32 = 8;
const WATCHDOG_IOU: f32 = 0.35;
const NO_FACE_DROP_RUNS: u32 = 8;

// The phone's bars were 0.66 and 0.59. A seated webcam user's face read 0.48 to 0.73
// (LifeCam Studio, 2026-11-06), so the phone's bars dropped them every few seconds; a
// blank wall read 0.27 to 0.51. Phantoms are caught by `Coherence` instead.
const LMK_VIS_ACQUIRE: f32 = 0.50;
const LMK_VIS_HOLD: f32 = 0.45;
const LMK_VIS_STRONG: f32 = 0.75;
const ACQ_MAX_HEAD_FRAC: f32 = 0.55;
const ACQ_MAX_HEAD_FRAC_WITNESSED: f32 = 0.9;
const LMK_LOC_SCORE_MIN: f32 = 0.90;
const VERIFY_FRESH_NS: i64 = 2_500_000_000;
const VERIFY_ABSENT_DROP_NS: i64 = 2_000_000_000;
const VERIFY_ABSENT_DROP_EXTREME_NS: i64 = 4_000_000_000;
/// The longest a head seen moving keeps a lock the verifier has lost. The owner's hard
/// shake hid the face from it for up to 1.1 s with these crops and for over the 2 s budget
/// with a crop a quarter wider, which dropped the lock (shake1.hcr, 2026-11-07); three times
/// the budget leaves room for a harder or longer shake.
const VERIFY_ABSENT_MOVING_MAX_NS: i64 = 6_000_000_000;
const VERIFY_MIN_IOU: f32 = 0.15;
/// The published yaw and pitch, in degrees, past which the verifier does not see a face well.
const VERIFIER_SEES_YAW_DEG: f32 = 30.0;
const VERIFIER_SEES_PITCH_DEG: f32 = 22.0;
/// Of this many localizer runs in a row, the first has the landmark net verify the
/// localizer's box and the second has it check the tracked crop.
const PROBE_CYCLE: u32 = 3;

/// The phone scales the fed-back crop and the localizer box in the anchor's overlap test by
/// these. Both are 1, which still moves an edge by an ulp in float, and the phone's INT8
/// pose net can turn an ulp into a different answer, so they are applied as the phone
/// applies them: a replay run with that net can then match the phone frame for frame.
const ROI_ZOOM: f32 = 1.0;
const ROI_ANCHOR_IOU_LOC_SCALE: f32 = 1.0;
const ROI_MAX_FRAC: f32 = 0.62;

const LOCALIZER_SCORE_THRESHOLD: f32 = 0.5;
const MIN_FACE_PX: f32 = 32.0;

/// Whether the localizer should search tiles: when its full-frame pass found nothing, was
/// unsure while the verifier has gone quiet, or framed something the landmarks reject.
pub fn should_search_tile(score: f32, visibility: Option<f32>, tracking: bool, verification_age_ns: i64) -> bool {
    score <= LOCALIZER_SCORE_THRESHOLD
        || (score < LMK_LOC_SCORE_MIN && (!tracking || verification_age_ns >= VERIFY_ABSENT_DROP_NS / 2))
        || visibility.is_some_and(|v| v <= if tracking { LMK_VIS_HOLD } else { LMK_VIS_ACQUIRE })
}

/// Whether `b` could be the same head as `a`: centres within 1.2 mean head sizes.
pub fn same_head(a: &Rect, b: &Rect) -> bool {
    let (dx, dy) = (a.center_x() - b.center_x(), a.center_y() - b.center_y());
    let mean = 0.25 * (a.width() + a.height() + b.width() + b.height());
    mean > 0.0 && (dx * dx + dy * dy).sqrt() <= ROI_ANCHOR_MAX_CENTER_DIST * mean
}

/// `a` moved `w` of the way towards `b`'s centre, keeping `a`'s size: the localizer's size
/// is its worst output and the pose net's its best.
pub fn blend_centre(a: &Rect, b: &Rect, w: f32) -> Rect {
    let (hw, hh) = (0.5 * a.width(), 0.5 * a.height());
    let (acx, acy) = (a.left + hw, a.top + hh);
    let (cx, cy) = (acx + (b.mid_x() - acx) * w, acy + (b.mid_y() - acy) * w);
    Rect::new(cx - hw, cy - hh, cx + hw, cy + hh)
}

/// A grey frame, the camera's luma plane, with its capture time.
pub struct Frame<'a> {
    pub luma: &'a [u8],
    pub width: usize,
    pub height: usize,
    pub capture_ns: i64,
}

/// Scratch for one crop through the 129x129 contract preprocessing.
#[derive(Default)]
struct CropBufs {
    crop: Vec<u8>,
    resized: Vec<u8>,
    input: Vec<f32>,
    resizer: AreaResizer,
}

impl CropBufs {
    /// The contract crop of `roi` (1.05 x its longer side, centre clamped into the frame).
    fn prepare(&mut self, luma: &[u8], w: usize, h: usize, roi: &Rect) -> Option<()> {
        let patch = (roi.size() * PATCH_MULT) as i64;
        // (A box far past the frame, which a pose net's size can give, would ask for its side squared in memory.)
        if patch <= 0 || patch > 2 * w.max(h) as i64 {
            return None;
        }
        let patch = patch as usize;
        let cx = roi.mid_x().clamp(0.0, w as f32);
        let cy = roi.mid_y().clamp(0.0, h as f32);
        self.crop.resize(patch * patch, 0);
        self.resized.resize(INPUT * INPUT, 0);
        self.input.resize(INPUT * INPUT, 0.0);
        preprocess::subpixel_crop(luma, w, h, cx, cy, patch, &mut self.crop);
        self.resizer.resize(&self.crop, patch, patch, &mut self.resized, INPUT, INPUT);
        preprocess::normalize_brightness(&self.resized, &mut self.input);
        Some(())
    }
}

/// The landmark net's mean visibility on the contract crop of `roi`.
async fn landmark_visibility(net: &mut impl Landmarks, bufs: &mut CropBufs, luma: &[u8], w: usize, h: usize, roi: &Rect) -> Result<f32, nets::Error> {
    if bufs.prepare(luma, w, h, roi).is_none() {
        return Ok(0.0);
    }
    nets::mean_visibility(net, &bufs.input).await
}

/// What the pose net read off one crop, in frame pixels.
#[derive(Debug, Clone, Copy)]
struct Face {
    rotation: Quat,
    /// The rotation read through the crop's centre window alone, which on a face-like thing
    /// that is not a head shimmers as a lone crop does; the windows' average does not.
    single_rotation: Quat,
    /// The centre and four straight windows' mean angle from their own average, degrees; NaN
    /// from one crop.
    spread: f32,
    /// A square of side twice the half-height.
    rect: Rect,
    cx: f32,
    cy: f32,
    /// Half the head's vertical extent.
    size: f32,
}

impl Face {
    /// A face read at `(cx, cy)` with half-height `size`, in frame pixels.
    fn at(cx: f32, cy: f32, size: f32, rotation: Quat, single_rotation: Quat, spread: f32) -> Face {
        Face { rotation, single_rotation, spread, rect: Rect::new(cx - size, cy - size, cx + size, cy + size), cx, cy, size }
    }

    fn usable(&self) -> bool {
        self.size > 0.0 && self.size.is_finite() && self.cx.is_finite() && self.cy.is_finite() && self.rotation.is_finite() && self.rect.is_finite()
    }
}

/// The mean of `qs`, each taken on the first one's side of the double cover.
fn mean_rotation(qs: &[Quat]) -> Quat {
    let mut sum = [0.0f32; 4];
    for q in qs {
        let sign = if qs[0].dot(*q) < 0.0 { -1.0 } else { 1.0 };
        for (s, v) in sum.iter_mut().zip([q.w, q.x, q.y, q.z]) {
            *s += sign * v;
        }
    }
    Quat::new(sum[0], sum[1], sum[2], sum[3]).normalize()
}

/// The localizer lane's latest answer, as the frame being read sees it.
#[derive(Clone, Copy)]
struct Located {
    /// The answer landed since the last frame, so the rules that count runs apply it now.
    fresh: bool,
    /// There is an answer, it scored as a face and its box is big enough to be one.
    valid: bool,
    score: f32,
    rect: Rect,
    tiled: bool,
    /// The landmark visibility the lane last read on a localizer box.
    lmk_vis: f32,
}

/// What the tracker is doing, for the window.
#[derive(Debug, Clone, Serialize, Default)]
pub struct Status {
    pub tracking: bool,
    pub frame_width: usize,
    pub frame_height: usize,
    /// The diagonal field of view depth is recovered at, in degrees.
    pub fov_deg: f64,
    /// The crop the next frame is read through.
    pub roi: Option<Rect>,
    /// The localizer's last box and its score.
    pub localizer: Option<Rect>,
    pub localizer_score: f32,
    /// The head's centre as the pose net read it.
    pub head: Option<(f32, f32)>,
    /// The head's box as the pose net read it: a square about the head's centre, as tall as the head.
    pub head_box: Option<Rect>,
    /// The head's rotation as the pose net read it, in the net's frame (x right, y down, z
    /// forward), as w, x, y, z: the windows' average, before the camera's ray is added.
    pub head_rotation: Option<[f32; 4]>,
    /// Frames the tracker read in the last second.
    pub rate_hz: f32,
    /// The rate the tracker paces itself to.
    pub pace_hz: f32,
    pub pose_ms: f32,
    pub localizer_ms: f32,
    /// Capture to published pose, median and 95th percentile over the last 120 frames.
    pub latency_p50_ms: f32,
    pub latency_p95_ms: f32,
}

/// The crop loop's inner state, for comparing replays.
#[derive(Debug, Clone, Copy)]
pub struct Diagnostics {
    /// The crop the next frame is read through.
    pub roi: Option<Rect>,
    /// The localizer's latest box, valid or not.
    pub localizer: Option<Rect>,
    pub landmark_visibility: f32,
    pub track_visibility: f32,
    /// The last published pose before [`crate::steady`], and the picture change it was
    /// filtered with.
    pub unsteadied: Option<Pose>,
    pub motion: f32,
    pub flow: Option<Flow>,
    /// The depth, in centimetres, the upright net reading alone gave on the last published
    /// frame, when one was taken.
    pub reading_z: Option<f64>,
}

/// The localizer lane's latest answer, as [`LaneAnswer`]s left it.
#[derive(Debug, Clone, Copy)]
struct LocResult {
    score: f32,
    rect: Rect,
    tiled: bool,
    seq: u64,
}

/// What the localizer lane has told the frame loop.
#[derive(Default)]
struct LaneState {
    /// Bumped by a reset; an answer from a job made before it is in other coordinates.
    generation: u64,
    seq: u64,
    cached: Option<LocResult>,
    last_verify_box: Option<Rect>,
    last_face_seen_ns: i64,
    last_lmk_vis: f32,
    last_track_vis: f32,
    loc_ms: f32,
    /// A job was made and its answer has not come back.
    busy: bool,
    /// The job made by the last [`Tracker::admit`], until the host takes it.
    job: Option<LaneJob>,
    error: Option<nets::Error>,
    /// The last job's frame buffer, for the next job's copy of the frame.
    spare_luma: Option<Vec<u8>>,
}

pub struct Tracker<N> {
    nets: N,
    clock: Clock,
    lane: LaneState,
    verifier_epoch_ns: i64,
    bufs: CropBufs,
    /// Scratch for [`Tracker::upright_size`]'s turned crop.
    depth_bufs: CropBufs,
    window_crop: Vec<u8>,
    window_canvas: Vec<u8>,
    window_resizer: AreaResizer,
    window_inputs: [Vec<f32>; POSE_READS],
    pose_reads: PoseReads,
    luma: Vec<u8>,
    prev_luma: Vec<u8>,
    skipped_repeat: bool,
    /// How much the picture in the head's box changed on the frame being read.
    motion: f32,
    /// When a head judged coherent, its windows agreeing, was last seen moving. Motion blur
    /// in a hard shake hides the face from the verifier; this keeps the lock for up to
    /// [`VERIFY_ABSENT_MOVING_MAX_NS`] past the verifier's last sight of it.
    moving_head_ns: i64,
    w: usize,
    h: usize,
    capture_ns: i64,
    fov_deg: f64,

    tracking: bool,
    /// Whether the last pose published was that frame's own reading, not an older pose repeated
    /// while the windows disagreed or the gate weighed a jump.
    published_reading: bool,
    last_roi: Option<Rect>,
    last_loc_box: Option<Rect>,
    last_pose_box: Option<Rect>,
    /// The pose net's rotation of the head in [`Tracker::last_pose_box`], in the net's frame.
    last_head_rotation: Quat,
    last_pose_box_ns: i64,
    roi_size: RoiSize,
    roi_center_ema: Option<(f32, f32)>,
    roi_accela: RoiAccela,
    roi_anchor_offset: Option<Rect>,
    roi_anchor_stability: RoiAnchorStability,
    localizer_skip: u32,
    verify_tick: u32,
    applied_seq: Option<u64>,
    reacquire_hits: u32,
    watchdog_count: u32,
    watchdog_hits: u32,
    no_face_runs: u32,
    jump_gate: JumpGate,
    /// [`crate::steady`] on the published pose, for the hosts' Steady and Headlock engines; None
    /// while the host smooths by another engine or not at all, which get the pose as read.
    steady: Option<Steady>,
    unsteadied: Option<Pose>,
    reading_z: Option<f64>,
    /// Registers the face between frames only for [`crate::headlock`], which alone reads it.
    registrar: Option<Registrar>,
    /// The face's registered motion on the frame being read, in the crop it was read through.
    flow: Option<Flow>,
    depth: KeyedDepth,
    depth_frame: u32,
    last_out_yaw_abs: f32,
    last_out_pitch_abs: f32,
    last_loc_score: f32,
    coherence: Coherence,

    pace: Pace,
    replay: Option<i64>,
    /// A frame was admitted and is waiting for [`Tracker::track`].
    admitted: bool,
    /// When the frame being read was admitted, on the clock.
    frame_t0_ns: i64,
    pose_ms: f32,
    rate: ReadRate,
    latency: LatencyWindow,
}

impl<N: PoseNets> Tracker<N> {
    pub fn new(nets: N, clock: Clock, fov_deg: f64) -> Tracker<N> {
        Tracker {
            nets,
            clock,
            lane: LaneState::default(),
            verifier_epoch_ns: clock(),
            bufs: CropBufs::default(),
            depth_bufs: CropBufs { resized: vec![0; INPUT * INPUT], input: vec![0.0; INPUT * INPUT], ..CropBufs::default() },
            window_crop: Vec::new(),
            window_canvas: Vec::new(),
            window_resizer: AreaResizer::default(),
            window_inputs: std::array::from_fn(|_| vec![0.0; INPUT * INPUT]),
            pose_reads: PoseReads::default(),
            luma: Vec::new(),
            prev_luma: Vec::new(),
            skipped_repeat: false,
            motion: f32::NAN,
            moving_head_ns: 0,
            w: 0,
            h: 0,
            capture_ns: 0,
            fov_deg,
            tracking: false,
            published_reading: false,
            last_roi: None,
            last_loc_box: None,
            last_pose_box: None,
            last_head_rotation: Quat::IDENTITY,
            last_pose_box_ns: 0,
            roi_size: RoiSize::default(),
            roi_center_ema: None,
            roi_accela: RoiAccela::default(),
            roi_anchor_offset: None,
            roi_anchor_stability: RoiAnchorStability::default(),
            localizer_skip: 0,
            verify_tick: 0,
            applied_seq: None,
            reacquire_hits: 0,
            watchdog_count: 0,
            watchdog_hits: 0,
            no_face_runs: 0,
            jump_gate: JumpGate::default(),
            steady: Some(Steady::default()),
            unsteadied: None,
            reading_z: None,
            registrar: None,
            flow: None,
            depth: KeyedDepth::default(),
            depth_frame: 0,
            last_out_yaw_abs: 0.0,
            last_out_pitch_abs: 0.0,
            last_loc_score: 0.0,
            coherence: Coherence::default(),
            pace: Pace::new(),
            replay: None,
            admitted: false,
            frame_t0_ns: 0,
            pose_ms: 0.0,
            rate: ReadRate::default(),
            latency: LatencyWindow::new(),
        }
    }

    /// Replays a recording deterministically: every frame is read and the clock is the frames' capture times starting from
    /// `epoch_ns`. The host runs each lane job between frames rather than beside them, and
    /// hands its answer back before the next frame (or a set number of frames later, as the
    /// live lane's lands when it is slow).
    pub fn replay_from(&mut self, epoch_ns: i64) {
        self.replay = Some(epoch_ns);
        self.verifier_epoch_ns = epoch_ns;
    }

    /// Drops everything in frame coordinates, as a change of frame size does: for a host whose
    /// frames are turned another way at the same size, such as a phone turned end over end.
    /// A lane job already taken is still answered, and its answer is dropped.
    pub fn restart(&mut self) {
        self.reset();
    }

    fn clock(&self) -> i64 {
        if self.replay.is_some() { self.capture_ns } else { (self.clock)() }
    }

    /// A new field of view puts the position on another scale, so crate::steady starts afresh and
    /// the pose the jump gate holds moves to it.
    pub fn set_fov(&mut self, fov_deg: f64) {
        if fov_deg != self.fov_deg {
            self.jump_gate.move_to_fov(self.fov_deg, fov_deg);
            self.reset_steady();
        }
        self.fov_deg = fov_deg;
    }

    pub fn fov_deg(&self) -> f64 {
        self.fov_deg
    }

    fn reset_steady(&mut self) {
        if let Some(steady) = self.steady.as_mut() {
            steady.reset();
        }
    }

    /// [`PoseReads::Four`] unless set. A change forgets the windows' spreads the lock was
    /// judged on, which were read with the old reads ([`PoseReads::One`] and [`PoseReads::Two`] read none).
    pub fn set_pose_reads(&mut self, reads: PoseReads) {
        if reads != self.pose_reads {
            self.pose_reads = reads;
            self.coherence.forget_spreads();
        }
    }

    /// Whether the published pose goes through [`crate::steady`]: on unless set. A host sets it
    /// from its engine ([`crate::smoothing::Engine::steadies`]). Turned on, it starts afresh.
    pub fn set_steadying(&mut self, on: bool) {
        if on != self.steady.is_some() {
            self.steady = on.then(Steady::default);
        }
    }

    /// Whether the face is registered between frames, for [`Tracker::signals`]'s flow.
    pub fn set_registering(&mut self, on: bool) {
        if on != self.registrar.is_some() {
            self.registrar = on.then(Registrar::default);
            self.flow = None;
        }
    }

    pub fn tracking(&self) -> bool {
        self.tracking
    }

    /// What the last published pose's frame showed of the face's motion, for [`crate::headlock`].
    pub fn signals(&self) -> Signals {
        Signals { motion: self.motion, flow: self.flow, distance_cm: self.unsteadied.map(|p| p.z) }
    }

    pub fn diagnostics(&self) -> Diagnostics {
        let lane = &self.lane;
        Diagnostics {
            roi: self.last_roi,
            localizer: lane.cached.map(|c| c.rect),
            landmark_visibility: lane.last_lmk_vis,
            track_visibility: lane.last_track_vis,
            unsteadied: self.unsteadied,
            reading_z: self.reading_z,
            motion: self.motion,
            flow: self.flow,
        }
    }

    pub fn status(&self) -> Status {
        let lane = &self.lane;
        Status {
            tracking: self.tracking,
            frame_width: self.w,
            frame_height: self.h,
            fov_deg: self.fov_deg,
            roi: self.last_roi,
            localizer: self.last_loc_box,
            localizer_score: self.last_loc_score,
            head: self.last_pose_box.map(|b| (b.center_x(), b.center_y())),
            head_box: self.last_pose_box,
            head_rotation: self.last_pose_box.map(|_| {
                let q = self.last_head_rotation;
                [q.w, q.x, q.y, q.z]
            }),
            rate_hz: self.rate.hz,
            pace_hz: self.pace.hz(),
            pose_ms: self.pose_ms,
            localizer_ms: lane.loc_ms,
            latency_p50_ms: self.latency.p50_ms,
            latency_p95_ms: self.latency.p95_ms,
        }
    }

    /// Takes one camera frame. False when the frame is shed, a repeat or ahead of the pacing,
    /// and [`Tracker::track`] is not to be called for it. True when it is to be read: the
    /// frame may have made a lane job, which the host takes with [`Tracker::take_lane_job`]
    /// before reading it, so the lane runs beside the read. A lane job's failure, handed back
    /// to [`Tracker::lane_answer`], is returned here.
    pub fn admit(&mut self, frame: &Frame) -> Result<bool, nets::Error> {
        if let Some(e) = self.lane.error.take() {
            return Err(e);
        }
        assert!(!self.admitted, "a frame was admitted and never tracked");
        assert!(frame.width > 0 && frame.height > 0 && frame.width.checked_mul(frame.height) == Some(frame.luma.len()), "a frame is width times height bytes, and neither is 0: {}x{} in {} bytes", frame.width, frame.height, frame.luma.len());
        // A camera short of light can send each frame twice; a copy holds nothing new, and
        // read again it would look like a head that stops dead every other frame. Only one
        // copy in a row is skipped, so a picture that never changes is still read.
        let repeat = frame.width == self.w && frame.height == self.h && frame.luma == &self.luma[..];
        if repeat && !self.skipped_repeat {
            self.skipped_repeat = true;
            return Ok(false);
        }
        self.skipped_repeat = false;
        if self.replay.is_none() && !self.pace.admit(frame.capture_ns / 1000) {
            return Ok(false);
        }
        self.frame_t0_ns = (self.clock)();
        if frame.width != self.w || frame.height != self.h {
            self.reset();
            self.w = frame.width;
            self.h = frame.height;
        }
        std::mem::swap(&mut self.luma, &mut self.prev_luma);
        self.luma.clear();
        self.luma.extend_from_slice(frame.luma);
        self.capture_ns = frame.capture_ns;
        self.request_localizer();
        self.admitted = true;
        Ok(true)
    }

    /// The lane job the last admitted frame made, if it made one. It is for the host to run
    /// on a [`Lane`] and hand the answer back to [`Tracker::lane_answer`]; no other job is
    /// made until then.
    pub fn take_lane_job(&mut self) -> Option<LaneJob> {
        self.lane.job.take()
    }

    /// A lane job's answer, applied on the next frame: an answer to a job made before the
    /// frame size changed is dropped. A failed job's error is returned by the next
    /// [`Tracker::admit`].
    pub fn lane_answer(&mut self, answer: Result<LaneAnswer, nets::Error>) {
        assert!(self.lane.busy, "a lane answer came back for no job");
        self.lane.busy = false;
        let a = match answer {
            Ok(a) => a,
            Err(e) => {
                self.lane.error = Some(e);
                return;
            }
        };
        let s = &mut self.lane;
        s.spare_luma = Some(a.luma);
        // Everything in the answer is in the coordinates of the frame snapshotted; a reset
        // since makes it wrong.
        if a.generation != s.generation {
            return;
        }
        if let Some((rect, at_ns)) = a.verified {
            s.last_verify_box = Some(rect);
            s.last_face_seen_ns = at_ns;
        }
        if let Some(v) = a.selected_vis {
            s.last_lmk_vis = v;
        }
        if let Some(v) = a.track_vis {
            s.last_track_vis = v;
        }
        s.seq += 1;
        s.cached = Some(LocResult { score: a.score, rect: a.rect, tiled: a.tiled, seq: s.seq });
        s.loc_ms = a.loc_ms;
    }

    /// Reads the frame [`Tracker::admit`] took. Returns the pose when the frame published
    /// one; None when no head is tracked. The future is to be run to the end: one dropped
    /// part way leaves the tracker's state half updated.
    pub async fn track(&mut self) -> Result<Option<Pose>, nets::Error> {
        assert!(std::mem::take(&mut self.admitted), "track was called with no frame admitted");
        let published = self.detect().await?;
        if published.is_some() {
            self.latency.record(((self.clock)() - self.capture_ns) as f32 / 1e6);
        }
        self.rate.count((self.clock)());
        Ok(published)
    }

    /// Drops everything in frame coordinates.
    fn reset(&mut self) {
        // A job the host has not taken is in the old coordinates; one it has comes back to a
        // new generation and is dropped.
        if self.lane.job.take().is_some() {
            self.lane.busy = false;
        }
        let s = &mut self.lane;
        s.generation += 1;
        s.cached = None;
        s.last_verify_box = None;
        s.last_lmk_vis = 0.0;
        s.last_track_vis = 0.0;
        self.applied_seq = None;
        self.last_roi = None;
        self.last_loc_box = None;
        self.last_pose_box = None;
        self.localizer_skip = 0;
        self.reacquire_hits = 0;
        self.watchdog_count = 0;
        self.watchdog_hits = 0;
        self.no_face_runs = 0;
        self.clear_roi_loop();
        self.jump_gate.reset();
        self.reset_steady();
        self.reset_coherence();
        self.tracking = false;
    }

    fn reset_coherence(&mut self) {
        self.coherence.reset();
        self.moving_head_ns = 0;
    }

    /// Forgets the crop loop's smoothing state.
    fn clear_roi_loop(&mut self) {
        self.roi_size.clear();
        self.depth.reset();
        self.depth_frame = 0;
        self.roi_center_ema = None;
        self.roi_accela.reset();
        self.roi_anchor_offset = None;
        self.roi_anchor_stability.reset();
    }

    fn drop_lock(&mut self) {
        self.last_roi = None;
        self.reacquire_hits = 0;
        self.watchdog_count = 0;
        self.watchdog_hits = 0;
        self.roi_size.end_release();
        self.lane.last_track_vis = 0.0;
        self.last_pose_box = None;
    }

    fn verifier_agrees(&self, b: &Rect) -> bool {
        let s = &self.lane;
        if self.clock() - s.last_face_seen_ns > VERIFY_FRESH_NS {
            return false;
        }
        s.last_verify_box.is_some_and(|v| b.iou(&v) > VERIFY_MIN_IOU)
    }

    /// The verifier has seen no face for too long. Slower outside the angles where it
    /// sees well, so a held extreme pose is not dropped, while a phantom still dies; and
    /// held off while a coherent head is seen moving, up to [`VERIFY_ABSENT_MOVING_MAX_NS`].
    fn verifier_absent_too_long(&self) -> bool {
        let outside = self.last_out_yaw_abs > VERIFIER_SEES_YAW_DEG || self.last_out_pitch_abs > VERIFIER_SEES_PITCH_DEG;
        let budget = if outside { VERIFY_ABSENT_DROP_EXTREME_NS } else { VERIFY_ABSENT_DROP_NS };
        let now = self.clock();
        let seen = self.lane.last_face_seen_ns.max(self.verifier_epoch_ns);
        now - seen > budget && (now - self.moving_head_ns > budget || now - seen > VERIFY_ABSENT_MOVING_MAX_NS)
    }

    fn request_localizer(&mut self) {
        let cached = self.lane.cached;
        let cached_tiled = cached.is_some_and(|c| c.tiled);
        let request = self.last_roi.is_none() || cached.is_none() || self.localizer_skip == 0;
        self.localizer_skip = (self.localizer_skip + 1) % LOCALIZER_INTERVAL;
        if !request || self.lane.busy {
            return;
        }
        self.lane.busy = true;
        let verify = self.verify_tick % PROBE_CYCLE == 0 || cached_tiled;
        let health = self.verify_tick % PROBE_CYCLE == 1;
        self.verify_tick += 1;
        let now = self.clock();
        let s = &mut self.lane;
        let pose = self.last_pose_box.filter(|_| now - self.last_pose_box_ns <= VERIFY_FRESH_NS);
        let search_box = pose.or(s.last_verify_box.filter(|_| now - s.last_face_seen_ns <= VERIFY_FRESH_NS));
        let mut luma = s.spare_luma.take().unwrap_or_default();
        luma.clear();
        luma.extend_from_slice(&self.luma);
        s.job = Some(LaneJob {
            luma,
            w: self.w,
            h: self.h,
            have_track: self.last_roi.is_some(),
            pose_box: self.last_pose_box,
            search_box,
            verify,
            health,
            generation: s.generation,
            verifier_epoch_ns: self.verifier_epoch_ns,
            last_face_seen_ns: s.last_face_seen_ns,
            clock_ns: self.replay.map(|_| now),
        });
    }

    async fn detect(&mut self) -> Result<Option<Pose>, nets::Error> {
        let (loc, last_track_vis) = self.read_localizer();
        let acquiring = self.last_roi.is_none();
        if acquiring {
            self.acquire(&loc).await?;
        } else if loc.fresh {
            self.drop_a_lost_face(loc.valid);
        }
        // A lock taken on this frame has no judgement of its own yet: the one read before it was the last lock's.
        let last_track_vis = if self.last_roi.is_some() && !acquiring { last_track_vis } else { 0.0 };
        if let (Some(current), true) = (self.last_roi, loc.fresh) {
            self.police_lock(current, &loc, last_track_vis);
        }

        let Some(roi) = self.last_roi else {
            self.tracking = false;
            self.clear_roi_loop();
            // After a full loss the next pose is a fresh acquisition, not a jump to confirm.
            self.jump_gate.reset();
            self.reset_steady();
            self.reset_coherence();
            return Ok(None);
        };

        self.flow = self.registrar.as_mut().and_then(|r| r.register(&self.prev_luma, &self.luma, self.w, self.h, roi.mid_x(), roi.mid_y(), roi.size()));
        let t0 = (self.clock)();
        let face = self.run_pose_windows(&roi).await?;
        self.pose_ms = ((self.clock)() - t0) as f32 / 1e6;
        let Some(face) = face.filter(Face::usable) else {
            self.last_roi = None;
            self.clear_roi_loop();
            self.reset_coherence();
            self.tracking = false;
            return Ok(None);
        };

        if loc.fresh {
            self.last_loc_box = loc.valid.then_some(loc.rect);
        }
        self.last_pose_box = Some(face.rect);
        self.last_head_rotation = face.rotation;
        self.last_pose_box_ns = self.clock();
        let anchored = self.anchor(&face.rect, &loc, last_track_vis);
        let centre = *self.roi_center_ema.get_or_insert((anchored.center_x(), anchored.center_y()));
        let (cx, cy) = follow_centre(centre, &anchored);
        self.roi_center_ema = Some((cx, cy));
        let localizer_size = (loc.fresh && loc.valid && loc.score >= ROI_ANCHOR_MIN_SCORE).then(|| loc.rect.size());
        let size = self.roi_size.follow(anchored.size(), ROI_MAX_FRAC * self.w.min(self.h) as f32, localizer_size, loc.lmk_vis < LMK_VIS_ACQUIRE);
        self.last_roi = Some(self.roi_accela.filter(Rect::square(cx, cy, size)).expand(ROI_ZOOM));

        // The localizer and the landmark net both pass some face-like things; the pose
        // net's rotation on them does not hold together from frame to frame.
        let motion = motion::image_change(&self.prev_luma, &self.luma, self.w, self.h, [face.rect.left, face.rect.top, face.rect.right, face.rect.bottom]);
        self.motion = motion;
        let verdict = self.coherence.push(face.single_rotation, self.capture_ns, motion, face.spread);
        match verdict {
            Verdict::Head => {
                if self.coherence.judged_with_agreeing_windows() && motion > coherence::MOTION_FLOOR {
                    self.moving_head_ns = self.clock();
                }
                self.publish(&face).await
            }
            Verdict::Undecided => {
                self.tracking = false;
                Ok(None)
            }
            Verdict::NotAHead => {
                self.drop_lock();
                self.clear_roi_loop();
                self.reset_coherence();
                self.tracking = false;
                Ok(None)
            }
        }
    }

    /// The lane's latest answer, and the landmark visibility it last read on the tracked crop.
    fn read_localizer(&mut self) -> (Located, f32) {
        let LaneState { cached, last_lmk_vis, last_track_vis, .. } = self.lane;
        // A finished search is applied on the first frame after it lands.
        let fresh = cached.is_some_and(|c| Some(c.seq) != self.applied_seq);
        self.applied_seq = cached.map(|c| c.seq);
        let score = cached.map_or(0.0, |c| c.score);
        let rect = cached.map_or(Rect::default(), |c| c.rect);
        self.last_loc_score = score;
        let valid = cached.is_some() && score > LOCALIZER_SCORE_THRESHOLD && rect.height() > MIN_FACE_PX && rect.width() > MIN_FACE_PX;
        (Located { fresh, valid, score, rect, tiled: cached.is_some_and(|c| c.tiled), lmk_vis: last_lmk_vis }, last_track_vis)
    }

    /// With no lock, takes one where the localizer is confident, the verifier agrees with its
    /// box and the pose net settles on a face there.
    async fn acquire(&mut self, loc: &Located) -> Result<(), nets::Error> {
        let acquire_ok = self.verifier_agrees(&loc.rect) && loc.lmk_vis > LMK_VIS_ACQUIRE;
        if !(loc.valid && loc.score >= LMK_LOC_SCORE_MIN && acquire_ok) {
            return Ok(());
        }
        let Some(seeded) = self.select_acquisition_roi(&loc.rect).await? else {
            return Ok(());
        };
        // (A lock lost to an unusable face or a snap the verifier refused leaves its runs as they
        // were: a new lock counts its own.)
        self.drop_lock();
        self.last_roi = Some(seeded);
        self.depth.reset();
        self.depth_frame = 0;
        self.roi_accela.reset();
        self.roi_anchor_offset = None;
        self.roi_anchor_stability.reset();
        self.no_face_runs = 0;
        Ok(())
    }

    /// On a fresh localizer run, drops the lock once the localizer has found no face for
    /// [`NO_FACE_DROP_RUNS`] runs or the verifier has seen none for too long.
    fn drop_a_lost_face(&mut self, loc_valid: bool) {
        if loc_valid {
            self.no_face_runs = 0;
        } else {
            self.no_face_runs += 1;
        }
        if self.no_face_runs >= NO_FACE_DROP_RUNS || self.verifier_absent_too_long() {
            self.no_face_runs = 0;
            self.drop_lock();
        }
    }

    /// On a fresh localizer run, checks the crop `current` is still on the face the localizer
    /// sees, and moves it or drops it when it is not.
    fn police_lock(&mut self, current: Rect, loc: &Located, last_track_vis: f32) {
        // A confident face well away from the crop, three runs running, means the crop
        // is on the wrong thing: snap to it where the verifier agrees, otherwise go quiet.
        if !self.roi_size.released() && last_track_vis <= LMK_VIS_HOLD && loc.valid && loc.score >= REACQUIRE_MIN_SCORE && current.iou(&loc.rect) < REACQUIRE_MAX_IOU {
            self.reacquire_hits += 1;
            if self.reacquire_hits >= REACQUIRE_HITS {
                self.snap_to_localizer(loc.rect);
            }
        } else {
            self.reacquire_hits = 0;
        }
        // The stuck-box watchdog: a majority of disagreeing runs over the window snaps.
        if self.last_roi.is_some() {
            self.watchdog_count += 1;
            if !self.roi_size.released() && last_track_vis <= LMK_VIS_HOLD && loc.valid && loc.score >= ROI_ANCHOR_MIN_SCORE && current.iou(&loc.rect) < WATCHDOG_IOU {
                self.watchdog_hits += 1;
            }
            if self.watchdog_count >= WATCHDOG_WINDOW {
                if self.watchdog_hits >= WATCHDOG_HITS {
                    self.snap_to_localizer(loc.rect);
                }
                self.watchdog_count = 0;
                self.watchdog_hits = 0;
            }
        }
    }

    /// Moves the crop onto the localizer's box where the verifier agrees with it, and
    /// otherwise lets the lock go.
    fn snap_to_localizer(&mut self, loc_roi: Rect) {
        if self.verifier_agrees(&loc_roi) {
            self.last_roi = Some(loc_roi);
            self.clear_roi_loop();
            self.reset_coherence();
        } else {
            self.last_roi = None;
        }
        self.reacquire_hits = 0;
    }

    /// The pose net's face box pulled toward the localizer's, where the localizer is confident
    /// of a box that is the same head and overlaps the pose net's too little. A box that has
    /// held still is followed on every frame. One that has not pulls the crop on the frame it
    /// arrives, unless the landmarks pass on the track and the last frame read published its
    /// own reading.
    fn anchor(&mut self, face_rect: &Rect, loc: &Located, last_track_vis: f32) -> Rect {
        let track_healthy = last_track_vis > LMK_VIS_HOLD;
        let anchor_eligible = (!track_healthy || loc.tiled)
            && !self.roi_size.released()
            && loc.valid
            && loc.score >= ROI_ANCHOR_MIN_SCORE
            && face_rect.iou(&loc.rect.expand(ROI_ANCHOR_IOU_LOC_SCALE)) < ROI_ANCHOR_IOU
            && same_head(face_rect, &loc.rect);
        if loc.fresh {
            let stable = if loc.valid {
                self.roi_anchor_stability.update(loc.rect)
            } else {
                self.roi_anchor_stability.reset();
                false
            };
            // A settled detector's correction is spread over the frames between runs, as an
            // offset from the pose box, so it neither jolts nor drags behind a moving head.
            self.roi_anchor_offset = (anchor_eligible && stable).then(|| {
                let t = blend_centre(face_rect, &loc.rect, ROI_ANCHOR_WEIGHT / LOCALIZER_INTERVAL as f32);
                Rect::new(t.left - face_rect.left, t.top - face_rect.top, t.right - face_rect.right, t.bottom - face_rect.bottom)
            });
        }
        match self.roi_anchor_offset {
            Some(o) => Rect::new(face_rect.left + o.left, face_rect.top + o.top, face_rect.right + o.right, face_rect.bottom + o.bottom),
            // The search about a tracked head gave a box of 300 px that moved 19 px at the
            // median and up to 155 between runs on a still head, and each pull put the next
            // frame's reading a degree and 0.75 cm off its neighbours
            // (swivel-20261201-2029.hcr, 2026-12-02). Passing landmarks alone do not spare a
            // track: they passed a Christmas tree at 0.58 (s16-25.hcr), which published nothing.
            None if loc.fresh && anchor_eligible && !(track_healthy && self.tracking && self.published_reading) => blend_centre(face_rect, &loc.rect, ROI_ANCHOR_WEIGHT),
            None => *face_rect,
        }
    }

    /// Settles the pose net from three seeds (the localizer's box, a head-sized box in its
    /// upper third, and a shrunk centre box) and lets the landmark net pick, so a torso-sized
    /// localizer box does not lock the crop onto clothing.
    async fn select_acquisition_roi(&mut self, loc: &Rect) -> Result<Option<Rect>, nets::Error> {
        let (lcx, lcy, lsz) = (loc.mid_x(), loc.mid_y(), loc.size());
        let min_side = self.w.min(self.h) as f32;
        let mut raw_settle = None;
        let mut best: Option<(Rect, f32)> = None;
        let seeds = [(lcx, lcy, lsz), (lcx, loc.top + 0.33 * lsz, 0.55 * lsz), (lcx, lcy, 0.6 * lsz)];
        for (i, (sx, sy, ss)) in seeds.into_iter().enumerate() {
            let Some(face) = self.run_pose(&Rect::square(sx, sy, ss)).await? else { continue };
            let settled = face.rect;
            if i == 0 {
                raw_settle = Some(settled);
            }
            if settled.size() > ACQ_MAX_HEAD_FRAC * min_side {
                continue;
            }
            let vis = landmark_visibility(&mut self.nets, &mut self.bufs, &self.luma, self.w, self.h, &settled).await?;
            if vis >= LMK_VIS_ACQUIRE && !best.is_some_and(|(_, b)| vis <= b) {
                best = Some((settled, vis));
            }
            if best.is_some_and(|(_, b)| b >= LMK_VIS_STRONG) {
                break;
            }
        }
        if let Some((b, _)) = best {
            return Ok(Some(b));
        }
        // A real head close to a webcam can fill more than 0.55 of the frame: admitted up to
        // 0.9 when the landmarks pass and the settle stayed on the localizer's centre.
        let Some(settled) = raw_settle else { return Ok(None) };
        let full = settled.size();
        if full <= ACQ_MAX_HEAD_FRAC * min_side || full > ACQ_MAX_HEAD_FRAC_WITNESSED * min_side {
            return Ok(None);
        }
        if landmark_visibility(&mut self.nets, &mut self.bufs, &self.luma, self.w, self.h, &settled).await? < LMK_VIS_ACQUIRE {
            return Ok(None);
        }
        if fmath::hypot(settled.mid_x() - lcx, settled.mid_y() - lcy) > 0.5 * full {
            return Ok(None);
        }
        Ok(Some(settled))
    }

    /// The pose net on `roi`: the head's position and size from one narrow crop, its
    /// rotation from the [`POSE_WINDOWS`] that [`PoseReads`] takes on a wide one, shifted a few
    /// pixels apart, each cut and perhaps mirrored, and all averaged, as the net's answer moves
    /// with the crop's exact placement and the average holds still where one crop would shimmer.
    async fn run_pose_windows(&mut self, roi: &Rect) -> Result<Option<Face>, nets::Error> {
        let (w, h) = (self.w, self.h);
        let (cx, cy) = (roi.mid_x().clamp(0.0, w as f32), roi.mid_y().clamp(0.0, h as f32));
        let narrow = roi.expand(POSITION_SCALE);
        if self.bufs.prepare(&self.luma, w, h, &narrow).is_none() {
            return Ok(None);
        }
        let half = 0.5 * (narrow.size() * PATCH_MULT) as i64 as f32;
        if self.pose_reads == PoseReads::One {
            // The narrow read alone: its position as the other sets have it, its rotation too.
            return self.read_prepared(cx, cy, half).await.map(Some);
        }
        if self.cut_pose_windows(roi, cx, cy).is_none() {
            return Ok(None);
        }
        let (narrow_read, quats) = self.read_pose_windows().await?;
        let ps = narrow_read.pos_size;
        let reads = self.pose_reads.per_frame() - 1;
        let (out_cx, out_cy, out_size) = (cx + half * ps[0], cy + half * ps[1], half * ps[2]);
        // A horizontal flip is the reflection diag(-1, 1, 1) in the net's frame (x right, y down,
        // z forward), which takes a rotation's (x, y, z, w) to (x, -y, -z, w).
        let windows_rot: [Quat; POSE_READS] = std::array::from_fn(|k| {
            let q = quats[k];
            let m = if k < POSE_WINDOWS.len() { 1.0 } else { -1.0 };
            Quat::new(q[3], q[0], m * q[1], m * q[2]).normalize()
        });
        if self.pose_reads == PoseReads::Two {
            // Judged on the narrow read, as One is: on the window's, a cushion that One never
            // takes for a head was published for 671 of a.hcr's 738 frames.
            let q = narrow_read.quat;
            let narrow_rot = Quat::new(q[3], q[0], q[1], q[2]).normalize();
            let rotation = mean_rotation(&[narrow_rot, windows_rot[0]]);
            return Ok(Some(Face::at(out_cx, out_cy, out_size, rotation, narrow_rot, f32::NAN)));
        }
        let rotation = mean_rotation(&windows_rot[..reads]);
        let cross = &windows_rot[..SPREAD_WINDOWS.min(self.pose_reads.windows())];
        let cross_mean = mean_rotation(cross);
        let spread = cross.iter().map(|q| geodesic_deg(*q, cross_mean) as f32).sum::<f32>() / cross.len() as f32;
        Ok(Some(Face::at(out_cx, out_cy, out_size, rotation, windows_rot[0], spread)))
    }

    /// Cuts [`POSE_WINDOWS`] out of a wide crop of `roi` about (`cx`, `cy`) into
    /// `window_inputs`, each as cut and, where [`PoseReads`] mirrors, mirrored. Only the windows
    /// [`PoseReads`] takes are cut. None for a crop with no pixels.
    fn cut_pose_windows(&mut self, roi: &Rect, cx: f32, cy: f32) -> Option<()> {
        let (w, h) = (self.w, self.h);
        let patch = (roi.size() * PATCH_MULT * ROTATION_SCALE) as i64;
        if patch <= 0 {
            return None;
        }
        let patch = patch as f32;
        const CANVAS: usize = INPUT + 2 * WINDOW_SHIFT;
        let source = (patch * CANVAS as f32 / INPUT as f32).round() as usize;
        self.window_crop.resize(source * source, 0);
        self.window_canvas.resize(CANVAS * CANVAS, 0);
        preprocess::subpixel_crop(&self.luma, w, h, cx, cy, source, &mut self.window_crop);
        self.window_resizer.resize(&self.window_crop, source, source, &mut self.window_canvas, CANVAS, CANVAS);
        for (k, &(dx, dy)) in POSE_WINDOWS.iter().enumerate().take(self.pose_reads.windows()) {
            let (ox, oy) = ((WINDOW_SHIFT as i32 + dx) as usize, (WINDOW_SHIFT as i32 + dy) as usize);
            for row in 0..INPUT {
                let src = (oy + row) * CANVAS + ox;
                self.bufs.resized[row * INPUT..(row + 1) * INPUT].copy_from_slice(&self.window_canvas[src..src + INPUT]);
            }
            preprocess::normalize_brightness(&self.bufs.resized, &mut self.window_inputs[k]);
            if !self.pose_reads.mirrored() {
                continue;
            }
            let (cut, mirrored) = self.window_inputs.split_at_mut(POSE_WINDOWS.len());
            for (row, out) in cut[k].chunks_exact(INPUT).zip(mirrored[k].chunks_exact_mut(INPUT)) {
                out.copy_from_slice(row);
                out.reverse();
            }
        }
        Some(())
    }

    /// Runs the pose net on the narrow crop in `bufs` and on the windows in `window_inputs`
    /// that [`PoseReads`] takes. Returns the narrow read, and the windows' quaternions, the ones
    /// not read left at zero.
    async fn read_pose_windows(&mut self) -> Result<(nets::PoseRead, [[f32; 4]; POSE_READS]), nets::Error> {
        // One call, the narrow read first, so the host can run the independent reads at once.
        // The cut windows come before the mirrored, so a set without mirrors is a prefix.
        let n = self.pose_reads.per_frame();
        let inputs: [&[f32]; POSE_READS_PER_FRAME] = std::array::from_fn(|k| if k == 0 { self.bufs.input.as_slice() } else { self.window_inputs[k - 1].as_slice() });
        let reads = self.nets.pose(&inputs[..n]).await?;
        Ok((reads[0], std::array::from_fn(|k| if 1 + k < n { reads[1 + k].quat } else { [0.0; 4] })))
    }

    /// The pose net on the contract crop of `roi`.
    async fn run_pose(&mut self, roi: &Rect) -> Result<Option<Face>, nets::Error> {
        let (w, h) = (self.w, self.h);
        let patch = (roi.size() * PATCH_MULT) as i64;
        if self.bufs.prepare(&self.luma, w, h, roi).is_none() {
            return Ok(None);
        }
        let (cx, cy) = (roi.mid_x().clamp(0.0, w as f32), roi.mid_y().clamp(0.0, h as f32));
        self.read_prepared(cx, cy, 0.5 * patch as f32).await.map(Some)
    }

    /// The pose net on the crop `bufs` holds, cut about (`cx`, `cy`) with a half-side of `half`
    /// frame pixels: the face it reads there, its rotation from that one read.
    async fn read_prepared(&mut self, cx: f32, cy: f32, half: f32) -> Result<Face, nets::Error> {
        let nets::PoseRead { pos_size: ps, quat: q } = self.nets.pose(&[&self.bufs.input]).await?[0];
        let rotation = Quat::new(q[3], q[0], q[1], q[2]).normalize();
        Ok(Face::at(cx + half * ps[0], cy + half * ps[1], half * ps[2], rotation, rotation, f32::NAN))
    }

    /// The pose net's head half-height on a second crop turned upright, since the tracking
    /// crop's size reading is distorted by roll. The crop is sized from `expected`, the
    /// keyed depth's size this frame, rather than from the reading itself: a crop sized by
    /// the reading it produces lets the reading wander. It stays within [`UPRIGHT_MAX_RATIO`]
    /// of `face`'s size.
    async fn upright_size(&mut self, face: &Face, expected: f32) -> Result<f32, nets::Error> {
        let (w, h) = (self.w, self.h);
        let r = face.rotation;
        let roll = fmath::atan2(-2.0 * (r.x * r.y - r.z * r.w), 1.0 - 2.0 * (r.x * r.x + r.z * r.z));
        let expected = expected.clamp(face.size / UPRIGHT_MAX_RATIO, face.size * UPRIGHT_MAX_RATIO);
        let patch = ((expected * 2.0 * PATCH_MULT * POSITION_SCALE) as i64).clamp(1, 2 * w.max(h) as i64) as usize;
        let bufs = &mut self.depth_bufs;
        bufs.crop.resize(patch * patch, 0);
        preprocess::rotated_subpixel_crop(&self.luma, w, h, face.cx, face.cy, patch, roll, &mut bufs.crop);
        bufs.resizer.resize(&bufs.crop, patch, patch, &mut bufs.resized, INPUT, INPUT);
        preprocess::normalize_brightness(&bufs.resized, &mut bufs.input);
        let p = self.nets.pose(&[&self.depth_bufs.input]).await?[0].pos_size;
        Ok(0.5 * patch as f32 * p[2])
    }

    /// opentrack neuralnet's transform_to_world_pose: the model's ray-relative rotation
    /// reassembled about the camera-to-face ray, in the net's body frame.
    fn world_rotation(&self, face: &Face) -> Quat {
        let [xpos, ypos, zpos] = self.position_mm(face);
        // image_to_world: swap x and z, then negate x, y and z.
        let q = face.rotation;
        let model = Quat::new(q.w, -q.z, -q.y, -q.x).normalize();
        // The net's own yaw scaled in the frame publish reads its angles in. The gain fades
        // out toward the pitch pole, where yaw is not defined, and past 90 degrees of yaw, so
        // a turn through 180 does not step.
        let upright = Quat::new(model.w, model.z, -model.y, model.x);
        let fade = quat::yxz_pole_fade(upright);
        let model = if fade > 0.0 {
            let (yaw, pitch, roll) = quat::to_euler_yxz(upright);
            let wrap_fade = ((180.0 - yaw.abs()) / 90.0).clamp(0.0, 1.0);
            let u = quat::from_euler_yxz(yaw * (1.0 + (YAW_GAIN - 1.0) * fade * wrap_fade), pitch, roll);
            Quat::new(u.w, u.z, -u.y, u.x)
        } else {
            model
        };
        // The ray is built un-mirrored, as training built it.
        let ray_z = -zpos;
        (quat::rotation_from_two_vectors([-1.0, 0.0, 0.0], [xpos, ypos, ray_z]) * model).normalize()
    }

    /// The head's position from the pinhole camera and the assumed head size, mm as [depth,
    /// vertical, horizontal].
    fn position_mm(&self, face: &Face) -> [f32; 3] {
        let (w, h) = (self.w as f64, self.h as f64);
        let diag = self.fov_deg.to_radians();
        let fov_w = 2.0 * ((diag / 2.0).tan() / (1.0 + (h / w) * (h / w)).sqrt()).atan();
        let fov_h = 2.0 * ((diag / 2.0).tan() / (1.0 + (w / h) * (w / h)).sqrt()).atan();
        let f_w = 1.0 / (0.5 * fov_w).tan();
        let f_h = 1.0 / (0.5 * fov_h).tan();
        let (wf, hf) = (self.w as f32, self.h as f32);
        let head_vertical = 2.0 * face.size;
        let xpos = -(f_w * w * 0.5) as f32 / head_vertical * HEAD_SIZE_MM;
        // The camera image is un-mirrored, so screen horizontal is flipped against the
        // user's own left and right: mirrored for position.
        let zpos = -(face.cx / wf * 2.0 - 1.0) * xpos / f_w as f32;
        let ypos = (face.cy / hf * 2.0 - 1.0) * xpos / f_h as f32;
        [xpos, ypos, zpos]
    }

    async fn publish(&mut self, raw: &Face) -> Result<Option<Pose>, nets::Error> {
        // The rotation does not depend on the size, so it is settled, and the jump gate
        // asked about it, before any depth is measured.
        let world_rot = self.world_rotation(raw);
        // From the net's body frame (X forward, Y up, Z right) to X right, Y up, Z forward,
        // as a permutation, which has no Euler pole.
        let consistent = Quat::new(world_rot.w, world_rot.z, -world_rot.y, world_rot.x);
        let (yaw, pitch, roll) = quat::to_euler_yxz(consistent);
        // The phone's output correction, whose shipped fit is the identity: the angles pass
        // through unchanged and the rotation is rebuilt from them away from the pitch pole.
        let out_q = if quat::yxz_pole_fade(consistent) > 0.0 { quat::from_euler_yxz(yaw, pitch, roll) } else { consistent };
        // Windows too far apart are the net guessing at the head, so the frame repeats the last
        // frame's pose, as a jump the gate holds back does; when the last frame gave none
        // there is nothing to repeat. The guess is kept from the gate too: offered to it while
        // it weighed a jump, three guesses in a row were taken for a turn.
        let disagreeing = self.coherence.holds_last_frame();
        if disagreeing && !self.tracking {
            return Ok(None);
        }
        let admitted = !disagreeing && self.jump_gate.admits(out_q);
        self.reading_z = None;
        let (tx, ty, tz) = if admitted {
            // Keyframes are matched on the net's own rotation, which is relative to the
            // camera's ray to the face: that, not the world rotation, decides how the face
            // looks in the picture.
            let (mut size, source) = self.depth.track(&self.luma, self.w, self.h, raw.cx, raw.cy, raw.size, raw.rotation, self.capture_ns);
            if self.depth_frame == 0 && source.takes_reading() {
                let measured = self.upright_size(raw, size).await?;
                if !(measured.is_finite() && measured > 0.0) {
                    self.tracking = false;
                    return Ok(None);
                }
                self.reading_z = Some((-self.position_mm(&Face { size: measured, ..*raw })[0] * 0.1) as f64);
                size = self.depth.measure(measured);
            }
            self.depth_frame = (self.depth_frame + 1) % UPRIGHT_EVERY;
            let pos_mm = self.position_mm(&Face { size, ..*raw });
            // OpenTrack's axes: X sway, Y heave, Z surge, in centimetres.
            ((pos_mm[2] * 0.1) as f64, (pos_mm[1] * 0.1) as f64, (-pos_mm[0] * 0.1) as f64)
        } else {
            // While the gate weighs a jump, or the windows disagree, the depth is left alone:
            // a flip's crop is turned by a wrong roll. A jump the gate confirms is admitted
            // from the next frame on.
            let held = self.jump_gate.held();
            (held.x, held.y, held.z)
        };
        // A jump the gate held and has now confirmed is a real fast turn: it is published as
        // read, not eased in.
        if !disagreeing && self.jump_gate.accept(Held { quat: out_q, yaw, pitch, roll, x: tx, y: ty, z: tz }) && !admitted {
            self.reset_steady();
        }
        let pose = self.jump_gate.held().pose(self.capture_ns);
        if !pose.is_finite() {
            self.tracking = false;
            return Ok(None);
        }
        self.last_out_yaw_abs = pose.yaw.abs() as f32;
        self.last_out_pitch_abs = pose.pitch.abs() as f32;
        let now_ns = (self.clock)();
        self.pace.adapt((now_ns - self.frame_t0_ns) as f32 / 1e6, now_ns / 1_000_000);
        // A head published again after a loss, a new lock or a judgement still pending starts
        // the filter afresh.
        if !self.tracking {
            self.reset_steady();
        }
        self.tracking = true;
        self.published_reading = admitted;
        self.unsteadied = Some(pose);
        Ok(Some(match self.steady.as_mut() {
            Some(steady) => steady.filter(&pose, self.motion),
            None => pose,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nets::{Landmarks, PoseRead, LANDMARKS};

    /// A head straight on at the middle of every crop, every landmark seen.
    struct StillHead;

    impl Landmarks for StillHead {
        async fn landmark_visibility(&mut self, _: &[f32]) -> Result<[f32; LANDMARKS], nets::Error> {
            Ok([1.0; LANDMARKS])
        }
    }

    impl PoseNets for StillHead {
        async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, nets::Error> {
            Ok(inputs.iter().map(|_| PoseRead { pos_size: [0.0, 0.0, 0.3], quat: [0.0, 0.0, 0.0, 1.0] }).collect())
        }
    }

    /// Runs a future whose nets answer at once.
    fn now<F: std::future::Future>(f: F) -> F::Output {
        let mut f = std::pin::pin!(f);
        match std::future::Future::poll(f.as_mut(), &mut std::task::Context::from_waker(std::task::Waker::noop())) {
            std::task::Poll::Ready(out) => out,
            std::task::Poll::Pending => panic!("the fake nets answer at once"),
        }
    }

    #[test]
    fn a_new_lock_does_not_inherit_the_last_ones_judgement_runs() {
        fn clock() -> i64 {
            1_000_000_000
        }
        let mut t = Tracker::new(StillHead, clock, 56.0);
        (t.w, t.h) = (640, 480);
        t.luma = vec![128; 640 * 480];
        let face = Rect::square(320.0, 240.0, 120.0);
        t.lane.last_face_seen_ns = clock();
        t.lane.last_verify_box = Some(face);
        // As a lock lost to an unusable face leaves them.
        (t.reacquire_hits, t.watchdog_count, t.watchdog_hits) = (2, 3, 3);
        let loc = Located { fresh: true, valid: true, score: 0.99, rect: face, tiled: false, lmk_vis: 0.9 };
        now(t.acquire(&loc)).unwrap();
        assert!(t.last_roi.is_some(), "the head was acquired");
        assert_eq!((t.reacquire_hits, t.watchdog_count, t.watchdog_hits), (0, 0, 0));
    }

    /// A tile search's confident box of the same head, half the face box's width to its right.
    fn tiled_box_to_the_right(face: &Rect) -> Located {
        Located { fresh: true, valid: true, score: 0.99, rect: Rect::square(face.center_x() + 60.0, face.center_y(), 170.0), tiled: true, lmk_vis: 0.9 }
    }

    /// A tracker whose last frame published its own reading, or published nothing.
    fn tracker(published: bool) -> Tracker<StillHead> {
        let mut t = Tracker::new(StillHead, || 0, 56.0);
        t.tracking = published;
        t.published_reading = published;
        t
    }

    #[test]
    fn an_unsettled_localizer_box_does_not_pull_the_crop_of_a_track_that_publishes_its_readings_and_the_landmarks_pass() {
        let face = Rect::square(320.0, 240.0, 120.0);
        let loc = tiled_box_to_the_right(&face);
        let half_way = (350.0, 240.0, 120.0);
        let centre = |r: Rect| (r.center_x(), r.center_y(), r.size());
        assert_eq!(tracker(true).anchor(&face, &loc, LMK_VIS_HOLD + 0.1), face);
        assert_eq!(centre(tracker(true).anchor(&face, &loc, LMK_VIS_HOLD)), half_way, "the landmarks do not pass");
        assert_eq!(centre(tracker(false).anchor(&face, &loc, LMK_VIS_HOLD + 0.1)), half_way, "the last frame published nothing");
        let mut repeating = tracker(true);
        repeating.published_reading = false;
        assert_eq!(centre(repeating.anchor(&face, &loc, LMK_VIS_HOLD + 0.1)), half_way, "the last frame repeated an older pose");
        let mut t = tracker(false);
        t.anchor(&face, &loc, LMK_VIS_HOLD + 0.1);
        let stale = Located { fresh: false, ..loc };
        assert_eq!(t.anchor(&face, &stale, LMK_VIS_HOLD + 0.1), face, "the pull lasts the frame the box arrives on");
    }

    #[test]
    fn a_settled_localizer_box_is_followed_on_a_track_that_publishes_its_readings_and_the_landmarks_pass() {
        let face = Rect::square(320.0, 240.0, 120.0);
        let loc = tiled_box_to_the_right(&face);
        let mut t = tracker(true);
        for run in 0..4 {
            assert_eq!(t.anchor(&face, &loc, LMK_VIS_HOLD + 0.1), face, "run {run}: the box has not yet held still");
        }
        let step = 60.0 * ROI_ANCHOR_WEIGHT / LOCALIZER_INTERVAL as f32;
        assert_eq!(t.anchor(&face, &loc, LMK_VIS_HOLD + 0.1).center_x(), 320.0 + step, "a share of the way on the frame it settles");
        let stale = Located { fresh: false, ..loc };
        assert_eq!(t.anchor(&face, &stale, LMK_VIS_HOLD + 0.1).center_x(), 320.0 + step, "and between the localizer's runs");
    }

    /// Reads the head as twice the lit square on black at the crop's middle, and as three
    /// tenths of the crop when the square fills it.
    struct LitSquare;

    impl Landmarks for LitSquare {
        async fn landmark_visibility(&mut self, _: &[f32]) -> Result<[f32; LANDMARKS], nets::Error> {
            Ok([1.0; LANDMARKS])
        }
    }

    impl PoseNets for LitSquare {
        async fn pose(&mut self, inputs: &[&[f32]]) -> Result<Vec<PoseRead>, nets::Error> {
            let read = |input: &&[f32]| {
                let black = input.iter().fold(f32::MAX, |a, &v| a.min(v));
                let lit = input[INPUT / 2 * INPUT..][..INPUT].iter().filter(|&&v| v > black + 0.1).count();
                let size = if input[INPUT / 2 * INPUT] > black + 0.1 || lit == 0 { 0.3 } else { 2.0 * lit as f32 / INPUT as f32 };
                PoseRead { pos_size: [0.0, 0.0, size], quat: [0.0, 0.0, 0.0, 1.0] }
            };
            Ok(inputs.iter().map(read).collect())
        }
    }

    /// The pose held while the gate weighs a jump is on the new field of view, as the centre is.
    #[test]
    fn a_pose_held_as_the_field_of_view_changes_moves_to_it() {
        let (net, flipped) = (quat::from_euler_yxz(12.0, -20.0, 7.0), quat::from_euler_yxz(110.0, 0.0, 0.0));
        let tracker = |fov_deg: f64| {
            let mut t = Tracker::new(StillHead, || 0, fov_deg);
            (t.w, t.h) = (640, 480);
            t.luma = vec![128; 640 * 480];
            t
        };
        let seen = Face::at(130.0, 390.0, 60.0, net, net, 0.0);
        let flip = Face::at(130.0, 390.0, 60.0, flipped, flipped, 0.0);
        let mut t = tracker(50.0);
        now(t.publish(&seen)).unwrap().expect("published");
        t.set_fov(90.0);
        let held = now(t.publish(&flip)).unwrap().expect("the pose held");
        let at_90 = now(tracker(90.0).publish(&seen)).unwrap().expect("published");
        assert!((held.z - at_90.z).abs() < 1e-3 && (held.x - at_90.x).abs() < 1e-3, "{held:?} {at_90:?}");
        assert!(quat::geodesic_deg(held.quat, at_90.quat) < 0.01 && (held.yaw - at_90.yaw).abs() < 0.01 && (held.pitch - at_90.pitch).abs() < 0.01 && (held.roll - at_90.roll).abs() < 0.01, "{held:?} {at_90:?}");
    }

    /// A centre moved to another field of view is the one the tracker would have taken there.
    #[test]
    fn a_centre_moves_to_another_field_of_view_as_the_trackers_own_pose_does() {
        use crate::calibration::{Calibration, Centre};
        use crate::output::{EYE_FORWARD_CM, EYE_UP_CM};
        let net = quat::from_euler_yxz(12.0, -20.0, 7.0);
        let face = Face::at(130.0, 390.0, 60.0, net, net, 0.0);
        let centre = |fov_deg: f64| -> Centre {
            let mut t = Tracker::new(StillHead, || 0, fov_deg);
            (t.w, t.h) = (640, 480);
            t.luma = vec![128; 640 * 480];
            let pose = now(t.publish(&face)).unwrap().expect("published");
            let mut c = Calibration::new(None);
            c.press(0);
            c.tick(Some(&pose.eye_anchored(EYE_UP_CM, EYE_FORWARD_CM)), 0);
            c.centre().cloned().expect("taken")
        };
        let numbers = |c: &Centre| -> Vec<f64> {
            let v = serde_json::to_value(c).unwrap();
            let quat = ["w", "x", "y", "z"].map(|k| v["mounting"][k].as_f64().unwrap());
            v["position"].as_array().unwrap().iter().map(|p| p.as_f64().unwrap()).chain(quat).collect()
        };
        let off = |a: &Centre, b: &Centre| numbers(a).iter().zip(numbers(b)).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        let (narrow, wide) = (centre(50.0), centre(90.0));
        assert!(off(&narrow, &wide) > 10.0, "the field of view moves the centre");
        assert!(off(&narrow.at_fov(50.0, 90.0), &wide) < 1e-3, "{:?} {:?}", numbers(&narrow.at_fov(50.0, 90.0)), numbers(&wide));
        assert!(off(&wide.at_fov(90.0, 50.0), &narrow) < 1e-3);
    }

    #[test]
    fn a_depth_gone_far_off_comes_back_while_the_tracking_crop_has_the_head() {
        const SIZE: f32 = 60.0;
        let mut t = Tracker::new(LitSquare, || 0, 56.0);
        (t.w, t.h) = (640, 480);
        t.luma = vec![0; 640 * 480];
        for y in 210..270 {
            for x in 290..350 {
                t.luma[y * 640 + x] = (130.0 + 30.0 * ((x as f32 * 0.21).sin() + (y as f32 * 0.17).cos() + (0.013 * (x * y % 640) as f32).sin())) as u8;
            }
        }
        let face = Face::at(320.0, 240.0, SIZE, Quat::IDENTITY, Quat::IDENTITY, 0.0);
        let publish = |t: &mut Tracker<LitSquare>| {
            t.capture_ns += 33_333_333;
            now(t.publish(&face)).unwrap().expect("a still head is published").z
        };
        for _ in 0..20 {
            publish(&mut t);
        }
        let right = publish(&mut t);
        for _ in 0..40 {
            t.depth.track(&t.luma, t.w, t.h, face.cx, face.cy, SIZE, face.rotation, t.capture_ns);
            t.depth.measure(SIZE / 10.0);
        }
        let off = publish(&mut t);
        assert!(off > 1.2 * right, "the depth was put far off: {off:.0} cm against {right:.0}");
        for _ in 0..300 {
            publish(&mut t);
        }
        let z = publish(&mut t);
        assert!((z / right - 1.0).abs() < 0.05, "the depth is {z:.0} cm, ten seconds after it was {right:.0} and was put far off");
    }
}
