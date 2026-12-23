// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Runs the tracker over a recording (.hcr) in lockstep:
//! every frame is read, the clock is the frames' capture times, and each lane job runs after
//! the frame that made it, its answer applied `HEADSHOT_LANE_DELAY` frames later (0 when
//! unset: before the next frame). Writes every frame's pose and crop loop state as CSV.
//!
//!     HEADSHOT_REPLAY_HCR=<clip.hcr> HEADSHOT_REPLAY_OUT=<out.csv>
//!     HEADSHOT_ORT=<the ONNX Runtime shared library> HEADSHOT_MODELS=<dir> (default ../../models)
//!     HEADSHOT_POSE_READS=all|spread|four|two|one (default four)
//!     cargo test -p headshot-ort --release --test replay -- --ignored --nocapture

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::PathBuf;

use headshot::pose::Pose;
use headshot::tracker::{Frame, Lane, LaneJob, PoseReads, Tracker};
use headshot_ort::{block_on, now_ns, Files, FrameNets, LaneNets};

fn read_i32(r: &mut impl Read) -> i32 {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).unwrap();
    i32::from_be_bytes(b)
}

fn read_i64(r: &mut impl Read) -> i64 {
    let mut b = [0u8; 8];
    r.read_exact(&mut b).unwrap();
    i64::from_be_bytes(b)
}

fn opt<T: std::fmt::Debug>(v: Option<T>) -> String {
    v.map_or("NaN".into(), |v| format!("{v:?}"))
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR, HEADSHOT_REPLAY_OUT and HEADSHOT_ORT"]
fn replay_recording() {
    let clip = std::env::var("HEADSHOT_REPLAY_HCR").expect("HEADSHOT_REPLAY_HCR names a .hcr clip");
    let out = std::env::var("HEADSHOT_REPLAY_OUT").expect("HEADSHOT_REPLAY_OUT names the CSV to write");
    let delay: u64 = std::env::var("HEADSHOT_LANE_DELAY").map_or(0, |d| d.parse().expect("HEADSHOT_LANE_DELAY is a frame count"));
    let models = std::env::var_os("HEADSHOT_MODELS").map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models"), PathBuf::from);
    let files = Files { onnxruntime: std::env::var_os("HEADSHOT_ORT").expect("HEADSHOT_ORT names the ONNX Runtime library").into(), models };

    let mut input = BufReader::with_capacity(1 << 20, File::open(&clip).unwrap());
    assert_eq!(read_i32(&mut input), 0x48435231, "not an .hcr recording");
    let count = read_i32(&mut input) as usize;
    let (w, h) = (read_i32(&mut input) as usize, read_i32(&mut input) as usize);
    let mut tracker = Tracker::new(FrameNets::load(&files).unwrap(), now_ns, 56.0);
    if let Ok(name) = std::env::var("HEADSHOT_POSE_READS") {
        tracker.set_pose_reads(PoseReads::from_name(&name).expect("HEADSHOT_POSE_READS is all, spread, four, two or one"));
    }
    let mut lane = Lane::new(LaneNets::load(&files).unwrap(), now_ns);
    // The harness's clock reads 0 when its tracker starts.
    tracker.replay_from(0);
    // Jobs wait on frames read, which a repeated frame is not.
    let mut deferred: VecDeque<(u64, LaneJob)> = VecDeque::new();
    let mut read = 0u64;
    let mut csv = BufWriter::new(File::create(&out).unwrap());
    writeln!(csv, "frame,published,x,y,z,yaw,pitch,roll,qw,qx,qy,qz,roi_w,roi_x,roi_y,loc_w,vis,track_vis,reading_z").unwrap();
    let mut luma = vec![0u8; w * h];
    let mut last = Pose::ZERO;
    let mut published_count = 0;
    let started = std::time::Instant::now();
    for index in 0..count as u64 {
        let ts = read_i64(&mut input);
        let focal = f64::from_bits(read_i64(&mut input) as u64);
        input.read_exact(&mut luma).unwrap();
        // The diagonal field of view from the focal length.
        let diag = ((w * w + h * h) as f64).sqrt();
        tracker.set_fov((2.0 * (diag / (2.0 * focal)).atan()).to_degrees());
        let mut published = None;
        if tracker.admit(&Frame { luma: &luma, width: w, height: h, capture_ns: ts }).unwrap() {
            if let Some(job) = tracker.take_lane_job() {
                deferred.push_back((read + delay, job));
            }
            published = block_on(tracker.track()).unwrap();
            while deferred.front().is_some_and(|(due, _)| *due <= read) {
                let (_, job) = deferred.pop_front().expect("checked above");
                tracker.lane_answer(block_on(lane.run(job)));
            }
            read += 1;
        }
        if let Some(p) = published {
            last = p;
            published_count += 1;
        }
        let d = tracker.diagnostics();
        let q = last.quat;
        writeln!(
            csv,
            "{index},{},{:?},{:?},{:?},{:?},{:?},{:?},{:?},{:?},{:?},{:?},{},{},{},{},{:?},{:?},{}",
            published.is_some() as u8,
            last.x,
            last.y,
            last.z,
            last.yaw,
            last.pitch,
            last.roll,
            q.w,
            q.x,
            q.y,
            q.z,
            opt(d.roi.map(|r| r.width())),
            opt(d.roi.map(|r| r.center_x())),
            opt(d.roi.map(|r| r.center_y())),
            opt(d.localizer.map(|r| r.width())),
            d.landmark_visibility,
            d.track_visibility,
            opt(d.reading_z),
        )
        .unwrap();
    }
    drop(csv);
    println!("{clip}: {published_count} of {count} frames published in {:.1} s", started.elapsed().as_secs_f64());
}
