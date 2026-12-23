// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Drives the Android bridge's session as the app does, live: a recording's frames at their own
//! pace, stamped on CLOCK_BOOTTIME as the camera stamps them, each pose smoothed after it is
//! read, and a restart halfway, as a phone turned end over end makes.
//!
//!     HEADSHOT_REPLAY_HCR=<a clip with a face in every frame> HEADSHOT_ORT=<the ONNX Runtime shared library>
//!     HEADSHOT_MODELS=<dir> (default ../../models) HEADSHOT_POSE_READS=all|spread|four|two|one (default four)
//!     cargo test -p headshot-jni --release --test session -- --ignored --nocapture

use std::fs::File;
use std::io::{BufReader, Read as _};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use headshot_jni::boottime_ns;
use headshot_jni::session::{Files, Read, Session};

fn read_i32(r: &mut impl std::io::Read) -> i32 {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).unwrap();
    i32::from_be_bytes(b)
}

fn read_i64(r: &mut impl std::io::Read) -> i64 {
    let mut b = [0u8; 8];
    r.read_exact(&mut b).unwrap();
    i64::from_be_bytes(b)
}

#[derive(Default)]
struct Count {
    shed: u32,
    no_pose: u32,
    poses: u32,
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn live_session_on_a_recording() {
    let clip = std::env::var("HEADSHOT_REPLAY_HCR").expect("HEADSHOT_REPLAY_HCR names a .hcr clip");
    let models = std::env::var_os("HEADSHOT_MODELS").map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models"), PathBuf::from);
    let files = Files { onnxruntime: std::env::var_os("HEADSHOT_ORT").expect("HEADSHOT_ORT names the ONNX Runtime library").into(), models };
    let mut input = BufReader::with_capacity(1 << 20, File::open(&clip).unwrap());
    assert_eq!(read_i32(&mut input), 0x48435231, "not an .hcr recording");
    let count = read_i32(&mut input) as usize;
    let (w, h) = (read_i32(&mut input) as usize, read_i32(&mut input) as usize);

    let session = Session::open(&files, boottime_ns, 56.0).unwrap();
    if let Ok(name) = std::env::var("HEADSHOT_POSE_READS") {
        session.set_pose_reads(&name).unwrap();
    }
    assert!(session.set_pose_reads("most").is_err());
    assert!(session.set_smoothing("loud", "one-euro", 0.5, 0.5, 0.5).is_err());
    assert!(session.set_smoothing("headlock", "one-euro", f64::NAN, 0.5, 0.5).is_err());
    assert!(session.set_fov(0.0).is_err());
    session.set_smoothing("headlock", "one-euro", 0.5, 0.5, 0.5).unwrap();

    let mut halves = [Count::default(), Count::default()];
    let mut luma = vec![0u8; w * h];
    let mut first_ts = None;
    let started = Instant::now();
    for index in 0..count {
        let ts = read_i64(&mut input);
        let focal = f64::from_bits(read_i64(&mut input) as u64);
        input.read_exact(&mut luma).unwrap();
        let since = Duration::from_nanos((ts - *first_ts.get_or_insert(ts)) as u64);
        if let Some(wait) = since.checked_sub(started.elapsed()) {
            std::thread::sleep(wait);
        }
        if index == count / 2 {
            session.restart();
            assert!(!serde_json::from_str::<serde_json::Value>(&session.status()).unwrap()["tracking"].as_bool().unwrap());
        }
        let diag = ((w * w + h * h) as f64).sqrt();
        session.set_fov((2.0 * (diag / (2.0 * focal)).atan()).to_degrees()).unwrap();
        let half = &mut halves[usize::from(index >= count / 2)];
        match session.frame(&luma, w, h, boottime_ns()).unwrap() {
            Read::Shed => half.shed += 1,
            Read::NoPose => half.no_pose += 1,
            Read::Pose(pose) => {
                half.poses += 1;
                let smoothed = session.smooth(&pose).unwrap();
                assert!([smoothed.x, smoothed.y, smoothed.z, smoothed.yaw, smoothed.pitch, smoothed.roll].iter().all(|v| v.is_finite()));
            }
        }
    }
    let status: serde_json::Value = serde_json::from_str(&session.status()).unwrap();
    for (name, c) in ["before the restart", "after"].iter().zip(&halves) {
        println!("{name}: {} poses, {} frames read with none, {} shed", c.poses, c.no_pose, c.shed);
    }
    println!("status: {status}");
    session.close().unwrap();
    for c in &halves {
        assert!(c.poses > c.no_pose, "a face on every frame of the clip, tracked on under half the frames read");
    }
}
