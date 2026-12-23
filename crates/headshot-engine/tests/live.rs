// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! This machine's real camera through the C functions: it opens on the session's own thread,
//! gives frames, and closes; on Windows the caller's thread is left as it was (no COM apartment
//! of the library's on it). It turns the camera on for a few seconds.
//!
//!     HEADSHOT_ORT=<the ONNX Runtime library> [HEADSHOT_LIVE_CAMERA=<part of a camera's name>]
//!     cargo test --release -p headshot-engine --test live -- --ignored --nocapture
//!
//! HEADSHOT_LIVE_CAMERA picks the first camera whose name has it in, unset the system's default.

#![cfg(not(feature = "replay"))]

use std::ffi::{c_char, CStr, CString};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use headshot_engine::*;

fn last_error() -> String {
    let mut buf = [0 as c_char; 1024];
    unsafe { headshot_engine_last_error(buf.as_mut_ptr(), buf.len()) };
    unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned()
}

fn wait_for(session: *mut Session, kind: i32, within: Duration) {
    let until = Instant::now() + within;
    while Instant::now() < until {
        let mut out = HeadshotEvent { size: std::mem::size_of::<HeadshotEvent>() as u32, ..HeadshotEvent::default() };
        let mut message = [0 as c_char; 2048];
        match unsafe { headshot_session_next_event(session, &mut out, message.as_mut_ptr(), message.len()) } {
            1 => {
                let message = unsafe { CStr::from_ptr(message.as_ptr()) }.to_string_lossy().into_owned();
                println!("event {} {message} {}x{} at {} fps", out.kind, out.width, out.height, out.fps);
                assert!(!matches!(out.kind, EVENT_FAILED | EVENT_START_FAILED | EVENT_ENDED), "{message}");
                if out.kind == kind {
                    return;
                }
            }
            0 => std::thread::sleep(Duration::from_millis(5)),
            e => panic!("{e}: {}", last_error()),
        }
    }
    panic!("no event {kind} within {within:?}");
}

#[test]
#[ignore = "turns this machine's camera on, and needs ONNX Runtime: set HEADSHOT_ORT"]
fn the_real_camera_opens_on_the_sessions_thread_and_gives_frames() {
    let models = CString::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models").to_str().unwrap()).unwrap();
    let ort = CString::new(std::env::var("HEADSHOT_ORT").expect("HEADSHOT_ORT names the ONNX Runtime library")).unwrap();
    let config = HeadshotConfig { size: std::mem::size_of::<HeadshotConfig>() as u32, backend: 0, models_dir: models.as_ptr(), coreml_dir: std::ptr::null(), onnxruntime_path: ort.as_ptr(), fov_deg: 0.0, normal_priority: 0, pose_reads: 0, camera_tilt: CAMERA_TILT_DEFAULT };
    let mut session = std::ptr::null_mut();
    assert_eq!(unsafe { headshot_session_new(&config, &mut session) }, OK, "{}", last_error());
    assert_eq!(unsafe { headshot_session_list_cameras(session) }, OK);
    wait_for(session, EVENT_CAMERAS, Duration::from_secs(60));
    let count = unsafe { headshot_session_camera_count(session) };
    println!("{count} cameras");
    assert!(count > 0);
    let mut chosen: Option<CString> = None;
    for i in 0..count as u32 {
        let (mut id, mut label) = ([0 as c_char; 512], [0 as c_char; 512]);
        assert_eq!(unsafe { headshot_session_camera_at(session, i, id.as_mut_ptr(), id.len(), label.as_mut_ptr(), label.len()) }, OK);
        let label = unsafe { CStr::from_ptr(label.as_ptr()) }.to_string_lossy().into_owned();
        println!("camera {i}: {label}");
        if chosen.is_none() && std::env::var("HEADSHOT_LIVE_CAMERA").is_ok_and(|want| label.contains(&want)) {
            chosen = Some(unsafe { CStr::from_ptr(id.as_ptr()) }.to_owned());
        }
    }
    assert!(chosen.is_some() || std::env::var_os("HEADSHOT_LIVE_CAMERA").is_none(), "no camera's name has HEADSHOT_LIVE_CAMERA in it");
    assert_eq!(unsafe { headshot_session_start(session, chosen.as_ref().map_or(std::ptr::null(), |id| id.as_ptr())) }, OK, "{}", last_error());
    wait_for(session, EVENT_STARTED, Duration::from_secs(30));
    let until = Instant::now() + Duration::from_secs(10);
    let mut poll = HeadshotPoll { size: std::mem::size_of::<HeadshotPoll>() as u32, ..HeadshotPoll::default() };
    loop {
        assert_eq!(unsafe { headshot_session_poll(session, &mut poll) }, OK);
        if poll.frames_read >= 30 || Instant::now() > until {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("{} frames read, {} poses, {:.1} Hz, camera {:.1} Hz, tracking {}", poll.frames_read, poll.poses, poll.rate_hz, poll.camera_hz, poll.tracking);
    assert!(poll.frames_read >= 30, "{} frames read in 10 s", poll.frames_read);
    #[cfg(windows)]
    {
        extern "system" {
            fn CoInitializeEx(reserved: *mut std::ffi::c_void, flags: u32) -> i32;
            fn CoUninitialize();
        }
        const COINIT_APARTMENTTHREADED: u32 = 2;
        // S_OK: the library made no apartment on this thread (one it had made multithreaded would give RPC_E_CHANGED_MODE,
        // and S_FALSE would mean one of this thread's own was there).
        let hr = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
        assert_eq!(hr, 0, "CoInitializeEx on the caller's thread gave {hr:#x}");
        unsafe { CoUninitialize() };
    }
    assert_eq!(unsafe { headshot_session_stop(session) }, OK);
    wait_for(session, EVENT_CAMERA_CLOSED, Duration::from_secs(10));
    unsafe { headshot_session_free(session) };
}
