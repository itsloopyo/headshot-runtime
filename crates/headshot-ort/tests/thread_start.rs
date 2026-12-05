// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

//! FrameNets::load_with_thread_start runs the host's start on every thread the nets start.
//!
//!     HEADSHOT_ORT=<the ONNX Runtime shared library> HEADSHOT_MODELS=<dir> (default ../../models)
//!     cargo test -p headshot-ort --release --test thread_start -- --ignored

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use headshot::nets::PoseNets;
use headshot::preprocess::INPUT;
use headshot_ort::{block_on, Files, FrameNets};

static STARTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn note_start() {
    STARTED.lock().unwrap().push(std::thread::current().name().unwrap_or("").to_string());
}

#[test]
#[ignore = "needs ONNX Runtime: set HEADSHOT_ORT"]
fn every_thread_the_frame_nets_start_runs_the_start_first() {
    let models = std::env::var_os("HEADSHOT_MODELS").map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models"), PathBuf::from);
    let files = Files { onnxruntime: std::env::var_os("HEADSHOT_ORT").expect("HEADSHOT_ORT names the ONNX Runtime library").into(), models };
    let mut nets = FrameNets::load_with_thread_start(&files, note_start).unwrap();
    let input = vec![0f32; INPUT * INPUT];
    // The nets still read with the start in place.
    let reads = block_on(nets.pose(&[input.as_slice(); 7])).unwrap();
    assert_eq!(reads.len(), 7);
    // ONNX Runtime does not wait for its pool thread to start.
    let deadline = Instant::now() + Duration::from_secs(10);
    while STARTED.lock().unwrap().len() < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut started = STARTED.lock().unwrap().clone();
    started.sort();
    // The two-thread pose net's pool has one thread besides the caller's; the one-thread
    // sessions start none.
    assert_eq!(started, ["headshot-onnx", "headshot-pose-a", "headshot-pose-b"]);
}
