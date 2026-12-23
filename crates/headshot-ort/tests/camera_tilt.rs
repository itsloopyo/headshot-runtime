// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Measures the camera on frames of a recording (.hcr) with the shipped tilt net, and prints
//! each measurement as CSV: frame, roll, pitch, diagonal fov, the recording's own diagonal fov
//! (from the focal length it carries, NaN where it has none), and the fit's spreads.
//!
//!     HEADSHOT_TILT_HCR=<clip.hcr> HEADSHOT_TILT_EVERY=<frames, default 30>
//!     HEADSHOT_ORT=<the ONNX Runtime shared library> HEADSHOT_MODELS=<dir> (default ../../models)
//!     cargo test -p headshot-ort --release --test camera_tilt -- --ignored --nocapture

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::PathBuf;

use headshot::camera_tilt::measure;
use headshot_ort::{block_on, Files, TiltSession};

fn read_i32(r: &mut impl Read) -> i32 {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).unwrap();
    i32::from_be_bytes(b)
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_TILT_HCR and HEADSHOT_ORT"]
fn measure_recording() {
    let clip = std::env::var("HEADSHOT_TILT_HCR").expect("HEADSHOT_TILT_HCR names a .hcr clip");
    let every: usize = std::env::var("HEADSHOT_TILT_EVERY").map_or(30, |n| n.parse().expect("HEADSHOT_TILT_EVERY is a frame count"));
    let models = std::env::var_os("HEADSHOT_MODELS").map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models"), PathBuf::from);
    let files = Files { onnxruntime: std::env::var_os("HEADSHOT_ORT").expect("HEADSHOT_ORT names the ONNX Runtime library").into(), models };
    let mut net = TiltSession::load(&files, 4).unwrap();

    let mut input = BufReader::with_capacity(1 << 20, File::open(&clip).unwrap());
    assert_eq!(read_i32(&mut input), 0x48435231, "not an .hcr recording");
    let count = read_i32(&mut input) as usize;
    let (w, h) = (read_i32(&mut input) as usize, read_i32(&mut input) as usize);
    let mut luma = vec![0u8; w * h];
    println!("frame,roll_deg,pitch_deg,fov_deg,true_fov_deg,roll_sd_deg,pitch_sd_deg,log_focal_sd,ms");
    for i in 0..count {
        let mut head = [0u8; 16];
        input.read_exact(&mut head).unwrap();
        let focal = f64::from_bits(u64::from_be_bytes(head[8..].try_into().unwrap()));
        input.read_exact(&mut luma).unwrap();
        if i % every != 0 {
            continue;
        }
        let t0 = std::time::Instant::now();
        let t = block_on(measure(&mut net, &luma, w, h)).unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        let diagonal = ((w * w + h * h) as f64).sqrt();
        let true_fov = if focal > 0.0 { (2.0 * (diagonal / (2.0 * focal)).atan()).to_degrees() } else { f64::NAN };
        println!("{i},{:.2},{:.2},{:.2},{true_fov:.2},{:.2},{:.2},{:.4},{ms:.0}", t.roll_deg, t.pitch_deg, t.fov_deg, t.roll_sd_deg, t.pitch_sd_deg, t.log_focal_sd);
    }
}
