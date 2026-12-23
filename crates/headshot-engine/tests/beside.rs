// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! A session given no onnxruntime_path loads ONNX Runtime from beside the code that holds the engine
//! (here the test program, linked to it), as an engine plugin's does from beside headshot_engine.
//! Its own program, because a process loads ONNX Runtime once.
//!
//!     HEADSHOT_ORT=<the ONNX Runtime library>
//!     cargo test --release -p headshot-engine --test beside -- --ignored

use std::ffi::{c_char, CStr, CString};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use headshot_engine::*;

fn last_error() -> String {
    let mut buf = [0 as c_char; 1024];
    unsafe { headshot_engine_last_error(buf.as_mut_ptr(), buf.len()) };
    unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned()
}

#[test]
#[ignore = "needs HEADSHOT_ORT"]
fn no_onnxruntime_path_loads_the_one_beside_this_program() {
    let ort = PathBuf::from(std::env::var("HEADSHOT_ORT").expect("HEADSHOT_ORT names the ONNX Runtime library"));
    let beside = std::env::current_exe().unwrap().parent().unwrap().join(ort.file_name().unwrap());
    std::fs::copy(&ort, &beside).unwrap();
    let models = CString::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models").to_str().unwrap()).unwrap();
    let config = HeadshotConfig {
        size: std::mem::size_of::<HeadshotConfig>() as u32,
        backend: 0,
        models_dir: models.as_ptr(),
        coreml_dir: std::ptr::null(),
        onnxruntime_path: std::ptr::null(),
        fov_deg: 0.0,
        normal_priority: 0,
        pose_reads: 0,
        camera_tilt: CAMERA_TILT_OFF,
    };
    let mut session = std::ptr::null_mut();
    assert_eq!(unsafe { headshot_session_new(&config, &mut session) }, OK, "{}", last_error());
    let until = Instant::now() + Duration::from_secs(60);
    let mut ready = false;
    while !ready && Instant::now() < until {
        let mut out = HeadshotEvent { size: std::mem::size_of::<HeadshotEvent>() as u32, ..HeadshotEvent::default() };
        let mut message = [0 as c_char; 2048];
        match unsafe { headshot_session_next_event(session, &mut out, message.as_mut_ptr(), message.len()) } {
            0 => std::thread::sleep(Duration::from_millis(5)),
            1 => {
                assert_ne!(out.kind, EVENT_FAILED, "{}", unsafe { CStr::from_ptr(message.as_ptr()) }.to_string_lossy());
                ready = out.kind == EVENT_READY;
            }
            e => panic!("next_event: {e} {}", last_error()),
        }
    }
    unsafe { headshot_session_free(session) };
    assert!(ready, "not ready within a minute");
}
