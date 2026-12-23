// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Sessions through the C functions, as a plugin drives them: a recording's frames pushed in
//! give the lines the tracker program gave for it (headshot-native's tests/data/shake-golden.json),
//! a session freed while it loads or opens its camera lets the next one load, and the camera
//! (the recording, with the replay feature) starts, stops and starts again.
//!
//!     HEADSHOT_REPLAY_HCR=<the golden's clip, a .hcr that tools/record_hcr.py recorded> HEADSHOT_ORT=<the ONNX Runtime library>
//!     cargo test --release -p headshot-engine --features replay --test session -- --ignored --nocapture

#![cfg(feature = "replay")]

use std::ffi::{c_char, CStr, CString};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use headshot_engine::*;
use serde_json::{json, Value};

/// One session at a time in a process, so one test at a time.
static ONE: Mutex<()> = Mutex::new(());

struct Paths {
    models: CString,
    ort: CString,
}

fn paths() -> Paths {
    let models = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models");
    Paths { models: CString::new(models.to_str().unwrap()).unwrap(), ort: CString::new(std::env::var("HEADSHOT_ORT").expect("HEADSHOT_ORT names the ONNX Runtime library")).unwrap() }
}

fn last_error() -> String {
    let mut buf = [0 as c_char; 1024];
    unsafe { headshot_engine_last_error(buf.as_mut_ptr(), buf.len()) };
    unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, OK, "{}", last_error());
}

fn new(paths: &Paths, camera_tilt: i32) -> *mut Session {
    let config = HeadshotConfig {
        size: std::mem::size_of::<HeadshotConfig>() as u32,
        backend: 0,
        models_dir: paths.models.as_ptr(),
        coreml_dir: std::ptr::null(),
        onnxruntime_path: paths.ort.as_ptr(),
        fov_deg: 0.0,
        normal_priority: 0,
        pose_reads: 0,
        camera_tilt,
    };
    let mut session = std::ptr::null_mut();
    ok(unsafe { headshot_session_new(&config, &mut session) });
    // (Not OpenTrack's port: a sender on the machine or the network would take over from the camera.)
    ok(unsafe { headshot_session_set_opentrack_port(session, 0) });
    session
}

fn poll(session: *mut Session) -> HeadshotPoll {
    let mut out = HeadshotPoll { size: std::mem::size_of::<HeadshotPoll>() as u32, ..HeadshotPoll::default() };
    ok(unsafe { headshot_session_poll(session, &mut out) });
    out
}

/// The source, the field of view in use and the one measured, as headshot_session_fov gives them.
fn fov(session: *mut Session) -> (i32, f64, f64) {
    let (mut fov_deg, mut measured) = (-1.0, -1.0);
    let source = unsafe { headshot_session_fov(session, &mut fov_deg, &mut measured) };
    (source, fov_deg, measured)
}

/// The oldest event waiting, as (type, message).
fn next(session: *mut Session) -> Option<(i32, String)> {
    let mut out = HeadshotEvent { size: std::mem::size_of::<HeadshotEvent>() as u32, ..HeadshotEvent::default() };
    let mut message = [0 as c_char; 2048];
    match unsafe { headshot_session_next_event(session, &mut out, message.as_mut_ptr(), message.len()) } {
        0 => None,
        1 => Some((out.kind, unsafe { CStr::from_ptr(message.as_ptr()) }.to_string_lossy().into_owned())),
        e => panic!("next_event: {e} {}", last_error()),
    }
}

/// The events waiting.
fn events(session: *mut Session) -> Vec<(i32, String)> {
    std::iter::from_fn(|| next(session)).collect()
}

/// Takes events until one of this type, failing on a FAILED one or after `within`; the events before it.
fn wait_for(session: *mut Session, kind: i32, within: Duration) -> Vec<(i32, String)> {
    let until = Instant::now() + within;
    let mut seen = Vec::new();
    while Instant::now() < until {
        match next(session) {
            Some(e) if e.0 == kind => return seen,
            Some(e) => {
                assert_ne!(e.0, EVENT_FAILED, "the session failed: {}", e.1);
                seen.push(e);
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    panic!("no event {kind} within {within:?}; saw {seen:?}");
}

fn steady(p: &HeadshotPoll, centre: Option<&str>, kept: bool) -> Value {
    let r = |v: f64| (v * 1000.0).round() / 1000.0;
    let pose = (p.has_pose == 1).then(|| {
        let q = &p.pose;
        json!({ "x": r(q.x), "y": r(q.y), "z": r(q.z), "yaw": r(q.yaw), "pitch": r(q.pitch), "roll": r(q.roll), "recentered": q.recentered == 1 })
    });
    json!({ "read": true, "tracking": p.tracking == 1, "centre": centre, "kept": kept, "pose": pose })
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn frames_pushed_in_give_what_the_tracker_program_gave() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let paths = paths();
    let session = new(&paths, CAMERA_TILT_OFF);
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    assert_eq!(poll(session).state, STATE_READY);
    let off = CString::new("off").unwrap();
    ok(unsafe { headshot_session_set_smoothing(session, off.as_ptr(), 0.0, 0.0, 0.0, std::ptr::null()) });

    let clip = std::env::var("HEADSHOT_REPLAY_HCR").expect("HEADSHOT_REPLAY_HCR names a .hcr clip");
    let mut input = BufReader::with_capacity(1 << 20, File::open(&clip).unwrap());
    let mut word = [0u8; 4];
    let mut int = |input: &mut BufReader<File>| {
        input.read_exact(&mut word).unwrap();
        i32::from_be_bytes(word) as usize
    };
    assert_eq!(int(&mut input), 0x4843_5231);
    let _count = int(&mut input);
    let (w, h) = (int(&mut input), int(&mut input));
    let mut luma = vec![0u8; w * h];
    let gap = Duration::from_millis(230);
    let began = Instant::now();
    let t0 = headshot_engine_now_ns();
    let mut frames = Vec::new();
    let mut kept_first: Option<CString> = None;
    let mut refused = 0;
    let mut centred = false;
    // (The tracker program, given the first 90 frames by its replay camera, read 89: the recording's end, told of as
    // its last frame came, let that frame go unread.)
    for i in 0..89u32 {
        let mut stamp = [0u8; 16];
        input.read_exact(&mut stamp).unwrap();
        input.read_exact(&mut luma).unwrap();
        if let Some(wait) = (began + gap * i).checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        let read_before = poll(session).frames_read;
        ok(unsafe { headshot_session_push_frame(session, luma.as_ptr(), w, w as u32, h as u32, t0 + gap.as_nanos() as i64 * i64::from(i)) });
        // (A frame the tracker lets go, as the same as the last, gives no line: it is waited for no longer than this.)
        let until = Instant::now() + Duration::from_millis(200);
        let mut p = poll(session);
        while p.frames_read == read_before && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
            p = poll(session);
        }
        let mut centre = None;
        let mut kept = false;
        for (kind, message) in events(session) {
            match kind {
                EVENT_CENTRE_TAKEN => {
                    (centre, kept) = (Some("taken"), true);
                    if kept_first.is_none() {
                        let mut buf = vec![0 as c_char; 4096];
                        let len = unsafe { headshot_session_kept(session, buf.as_mut_ptr(), buf.len()) };
                        assert!(len > 0 && (len as usize) < buf.len(), "{len} {}", last_error());
                        kept_first = Some(unsafe { CStr::from_ptr(buf.as_ptr()) }.to_owned());
                    }
                }
                EVENT_CENTRE_MISSED => centre = Some("missed"),
                EVENT_CENTRE_REFUSED => refused += 1,
                other => panic!("an event the test does not expect: {other} {message}"),
            }
        }
        if p.frames_read == read_before {
            continue;
        }
        centred |= centre == Some("taken");
        assert_eq!(p.lock_on == 1.0, centred, "frame {}: lock_on {}", frames.len(), p.lock_on);
        frames.push(steady(&p, centre, kept));
        match frames.len() {
            10 | 45 => ok(unsafe { headshot_session_recenter(session) }),
            35 => {
                ok(unsafe { headshot_session_set_fov(session, 62.0) });
                centred = false;
            }
            55 => ok(unsafe { headshot_session_set_centre(session, kept_first.as_ref().expect("a centre kept at the first recenter").as_ptr()) }),
            _ => {}
        }
    }
    // (The last refusal is told of after the frame it was asked at.)
    std::thread::sleep(Duration::from_millis(300));
    refused += events(session).iter().filter(|e| e.0 == EVENT_CENTRE_REFUSED).count();
    unsafe { headshot_session_free(session) };
    let golden: Value = serde_json::from_str(include_str!("../../headshot-native/tests/data/shake-golden.json")).unwrap();
    assert_eq!(refused, 1, "the kept centre at the wrong field of view");
    let want = golden["frames"].as_array().unwrap();
    for (i, (w, g)) in want.iter().zip(&frames).enumerate() {
        let close = match (w["pose"].as_object(), g["pose"].as_object()) {
            (Some(wp), Some(gp)) => wp.iter().all(|(k, v)| match (v, &gp[k]) {
                (Value::Number(a), Value::Number(b)) => (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() <= 0.002,
                (a, b) => a == b,
            }),
            (None, None) => true,
            _ => false,
        };
        let rest = |v: &Value| json!([v["read"], v["tracking"], v["centre"], v["kept"]]);
        assert!(close && rest(w) == rest(g), "frame {i}: the tracker program wrote {w}, the session gave {g}");
    }
    assert_eq!(frames.len(), want.len());
    println!("{} frames as the tracker program read them", frames.len());
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn one_session_at_a_time_and_one_freed_while_loading_lets_the_next_load() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let paths = paths();
    let first = new(&paths, CAMERA_TILT_OFF);
    let config = HeadshotConfig { size: std::mem::size_of::<HeadshotConfig>() as u32, backend: 0, models_dir: paths.models.as_ptr(), coreml_dir: std::ptr::null(), onnxruntime_path: paths.ort.as_ptr(), fov_deg: 0.0, normal_priority: 0, pose_reads: 0, camera_tilt: CAMERA_TILT_OFF };
    let mut second = std::ptr::null_mut();
    assert_eq!(unsafe { headshot_session_new(&config, &mut second) }, ERR_BUSY);
    assert!(last_error().contains("one at a time"), "{}", last_error());
    // Freed at once, while it loads.
    let freed = Instant::now();
    unsafe { headshot_session_free(first) };
    assert!(freed.elapsed() < Duration::from_millis(50), "free waited {:?}", freed.elapsed());
    let next = new(&paths, CAMERA_TILT_OFF);
    assert_eq!(poll(next).state, STATE_LOADING);
    wait_for(next, EVENT_READY, Duration::from_secs(60));
    assert_eq!(poll(next).state, STATE_READY);
    unsafe { headshot_session_free(next) };
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn the_camera_starts_stops_and_starts_again_and_a_session_freed_while_it_opens_lets_it_go() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let paths = paths();
    let session = new(&paths, CAMERA_TILT_OFF);
    // Asked while loading: it starts once loaded.
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    assert_eq!(unsafe { headshot_session_start(session, std::ptr::null()) }, ERR_STATE);
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    assert_eq!(poll(session).state, STATE_STARTED);
    let mut id = [0 as c_char; 256];
    let mut label = [0 as c_char; 1024];
    ok(unsafe { headshot_session_camera(session, id.as_mut_ptr(), id.len(), label.as_mut_ptr(), label.len()) });
    assert_eq!(unsafe { CStr::from_ptr(id.as_ptr()) }.to_str().unwrap(), "replay");
    assert_eq!(unsafe { headshot_session_push_frame(session, [0u8; 4].as_ptr(), 2, 2, 2, 0) }, ERR_STATE, "no frames pushed beside the camera's");
    // Frames read, a head followed, and poses drawn between them.
    let until = Instant::now() + Duration::from_secs(60);
    while poll(session).poses < 5 {
        assert!(Instant::now() < until, "no poses: {:?}", events(session));
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut drawn = HeadshotPose { size: std::mem::size_of::<HeadshotPose>() as u32, ..HeadshotPose::default() };
    assert_eq!(unsafe { headshot_session_pose_at(session, headshot_engine_now_ns(), &mut drawn) }, 1, "{}", last_error());
    assert!(drawn.yaw.is_finite() && drawn.capture_ns > 0);
    ok(unsafe { headshot_session_stop(session) });
    wait_for(session, EVENT_CAMERA_CLOSED, Duration::from_secs(10));
    let p = poll(session);
    assert_eq!((p.state, p.tracking), (STATE_READY, 0));
    assert_eq!(unsafe { headshot_session_pose_at(session, headshot_engine_now_ns(), &mut drawn) }, 0, "nothing drawn with the camera closed");
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    // Freed with the camera open: the next session opens it again.
    unsafe { headshot_session_free(session) };
    let next = new(&paths, CAMERA_TILT_OFF);
    ok(unsafe { headshot_session_start(next, std::ptr::null()) });
    wait_for(next, EVENT_STARTED, Duration::from_secs(60));
    unsafe { headshot_session_free(next) };
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn a_centre_goes_with_another_camera_and_a_field_of_view_and_stays_through_the_same_cameras_next_start() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let session = new(&paths(), CAMERA_TILT_OFF);
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    let start = |id: &CStr| {
        ok(unsafe { headshot_session_start(session, id.as_ptr()) });
        wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    };
    let stop = || {
        ok(unsafe { headshot_session_stop(session) });
        wait_for(session, EVENT_CAMERA_CLOSED, Duration::from_secs(10));
    };
    let recenter = || {
        let end = Instant::now() + Duration::from_secs(10);
        while poll(session).lock_on < 1.0 {
            assert!(Instant::now() < end, "no centre was taken");
            ok(unsafe { headshot_session_recenter(session) });
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    start(c"one");
    assert_eq!(poll(session).lock_on, 0.0);
    recenter();
    stop();
    start(c"one");
    assert_eq!(poll(session).lock_on, 1.0);
    stop();
    start(c"two");
    assert!(poll(session).lock_on < 1.0);
    recenter();
    ok(unsafe { headshot_session_set_fov(session, 61.0) });
    // (Not 1 again on a frame read before the field of view was taken up.)
    for _ in 0..40 {
        assert!(poll(session).lock_on < 1.0);
        std::thread::sleep(Duration::from_millis(5));
    }
    unsafe { headshot_session_free(session) };
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn the_field_of_view_already_in_use_set_again_keeps_the_centre() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let session = new(&paths(), CAMERA_TILT_OFF);
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    ok(unsafe { headshot_session_start(session, c"one".as_ptr()) });
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    let end = Instant::now() + Duration::from_secs(10);
    while poll(session).lock_on < 1.0 {
        assert!(Instant::now() < end, "no centre was taken");
        ok(unsafe { headshot_session_recenter(session) });
        std::thread::sleep(Duration::from_millis(100));
    }
    events(session);
    ok(unsafe { headshot_session_set_measured_fov(session, 80.0) });
    for asked in [80.0, 0.0, 80.0] {
        ok(unsafe { headshot_session_set_fov(session, asked) });
        let before = poll(session).frames_read;
        while poll(session).frames_read < before + 4 {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(poll(session).lock_on, 1.0, "set to {asked}");
        // (With the tilt off it is never levelled.)
        let before = wait_for(session, EVENT_CENTRE_LEVELLED, Duration::from_secs(5));
        assert!(before.iter().all(|e| e.0 == EVENT_CENTRE_TAKEN || e.0 == EVENT_CENTRE_MISSED), "{before:?}");
        assert!(unsafe { headshot_session_kept(session, std::ptr::null_mut(), 0) } > 0);
    }
    assert_eq!(fov(session).0, FOV_ASKED);
    ok(unsafe { headshot_session_set_fov(session, 80.0) });
    std::thread::sleep(Duration::from_millis(400));
    assert!(events(session).is_empty(), "the same one asked for again is nothing new to keep");
    unsafe { headshot_session_free(session) };
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn a_camera_of_the_games_own_is_named_with_the_field_of_view_kept_for_it() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let session = new(&paths(), CAMERA_TILT_ON);
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    assert_eq!(fov(session), (FOV_UNKNOWN, 0.0, 0.0));
    ok(unsafe { headshot_session_set_pushed_camera(session, c"A camera".as_ptr()) });
    ok(unsafe { headshot_session_set_measured_fov(session, 80.0) });
    assert_eq!(unsafe { headshot_session_set_measured_fov(session, 180.0) }, ERR_ARGUMENT);
    let luma: Vec<u8> = (0..640 * 480).map(|i| (i % 251) as u8).collect();
    ok(unsafe { headshot_session_push_frame(session, luma.as_ptr(), 640, 640, 480, headshot_engine_now_ns()) });
    let end = Instant::now() + Duration::from_secs(10);
    while poll(session).frames_read == 0 {
        assert!(Instant::now() < end, "the frame was not read");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fov(session), (FOV_MEASURED, 80.0, 80.0));
    ok(unsafe { headshot_session_set_pushed_camera(session, c"A camera".as_ptr()) });
    assert_eq!(fov(session).2, 80.0);
    ok(unsafe { headshot_session_set_pushed_camera(session, c"Another".as_ptr()) });
    assert_eq!(fov(session).2, 0.0, "the last camera's is not given as this one's");
    ok(unsafe { headshot_session_measure_tilt(session) });
    ok(unsafe { headshot_session_recenter(session) });
    wait_for(session, EVENT_CENTRE_MISSED, Duration::from_secs(5));

    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    assert_eq!(unsafe { headshot_session_set_pushed_camera(session, c"A camera".as_ptr()) }, ERR_STATE);
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    unsafe { headshot_session_free(session) };
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn a_session_freed_while_its_camera_is_asked_for_lets_it_go_once_it_opens() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let paths = paths();
    // (The replay camera opens two seconds after it is asked, as one the player is asked about.)
    std::env::set_var("HEADSHOT_REPLAY_OPEN_MS", "2000");
    let session = new(&paths, CAMERA_TILT_OFF);
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(poll(session).state, STATE_STARTING);
    let freed = Instant::now();
    unsafe { headshot_session_free(session) };
    assert!(freed.elapsed() < Duration::from_millis(50), "free waited {:?}", freed.elapsed());
    std::env::set_var("HEADSHOT_REPLAY_OPEN_MS", "0");
    // The next waits for the last to open and let go of the camera, then loads and opens it.
    let next = new(&paths, CAMERA_TILT_OFF);
    ok(unsafe { headshot_session_start(next, std::ptr::null()) });
    let waited = Instant::now();
    wait_for(next, EVENT_STARTED, Duration::from_secs(60));
    assert!(waited.elapsed() > Duration::from_millis(1500), "the next session started {:?} after, before the last let the camera go", waited.elapsed());
    unsafe { headshot_session_free(next) };
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn by_default_the_centre_taken_is_levelled_by_the_tilt_measured_from_frames_pushed_in() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let paths = paths();
    let session = new(&paths, CAMERA_TILT_DEFAULT);
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    let clip = std::env::var("HEADSHOT_REPLAY_HCR").expect("HEADSHOT_REPLAY_HCR names a .hcr clip");
    let mut input = BufReader::with_capacity(1 << 20, File::open(&clip).unwrap());
    let mut word = [0u8; 4];
    let mut int = |input: &mut BufReader<File>| {
        input.read_exact(&mut word).unwrap();
        i32::from_be_bytes(word) as usize
    };
    assert_eq!(int(&mut input), 0x4843_5231);
    let count = int(&mut input);
    let (w, h) = (int(&mut input), int(&mut input));
    let mut luma = vec![0u8; w * h];
    let frames = input.stream_position().unwrap();
    let mut read = 0;
    // The clip again from its start once it ends: how long a measurement takes is up to the machine.
    let mut push = || {
        if read == count {
            input.seek(SeekFrom::Start(frames)).unwrap();
            read = 0;
        }
        read += 1;
        input.read_exact(&mut [0u8; 16]).unwrap();
        input.read_exact(&mut luma).unwrap();
        ok(unsafe { headshot_session_push_frame(session, luma.as_ptr(), w, w as u32, h as u32, headshot_engine_now_ns()) });
    };
    let gap = Duration::from_millis(100);
    const PUSHES: usize = 600;
    let kept = |session| {
        let mut buf = vec![0 as c_char; 4096];
        let len = unsafe { headshot_session_kept(session, buf.as_mut_ptr(), buf.len()) };
        assert!(len > 0 && (len as usize) < buf.len(), "{len} {}", last_error());
        unsafe { CStr::from_ptr(buf.as_ptr()) }.to_str().unwrap().to_owned()
    };
    let (mut taken, mut levelled) = (None, None);
    for i in 0..PUSHES {
        push();
        std::thread::sleep(gap);
        if i == 10 {
            ok(unsafe { headshot_session_recenter(session) });
        }
        for (kind, message) in events(session) {
            match kind {
                EVENT_CENTRE_TAKEN => taken = Some(kept(session)),
                EVENT_CENTRE_LEVELLED => levelled = Some(kept(session)),
                other => panic!("an event the test does not expect: {other} {message}"),
            }
        }
        if levelled.is_some() {
            break;
        }
    }
    let taken = taken.expect("a centre taken at the recenter");
    let levelled = levelled.expect("the centre levelled once the tilt was measured");
    assert!(taken.starts_with("{\"version\":3,"), "taken before the tilt was known: {taken}");
    assert!(levelled.starts_with("{\"version\":4,"), "{levelled}");
    // A recenter once it is measured: the centre taken then is levelled already, and levelled again by a new measurement.
    ok(unsafe { headshot_session_recenter(session) });
    let (mut taken_again, mut levelled_again) = (None, None);
    for _ in 0..PUSHES {
        push();
        std::thread::sleep(gap);
        for (kind, message) in events(session) {
            match kind {
                EVENT_CENTRE_TAKEN => taken_again = Some(kept(session)),
                EVENT_CENTRE_LEVELLED => levelled_again = Some(kept(session)),
                other => panic!("an event the test does not expect: {other} {message}"),
            }
        }
        if levelled_again.is_some() {
            break;
        }
    }
    assert!(taken_again.expect("a centre taken at the second recenter").starts_with("{\"version\":4,"), "levelled as it was until then");
    let levelled = levelled_again.expect("the tilt measured again after the recenter");
    assert!(levelled.starts_with("{\"version\":4,"), "{levelled}");
    let levelled = CString::new(levelled).unwrap();
    ok(unsafe { headshot_session_set_centre(session, levelled.as_ptr()) });
    // (A kept centre is taken up with the next frame.)
    push();
    assert!(kinds_after(session, Duration::from_millis(500)).contains(&EVENT_CENTRE_SET), "a levelled centre is taken back up");
    unsafe { headshot_session_free(session) };
}

/// The kept centre at the next CENTRE_LEVELLED event, failing on a FAILED one or after `within`.
fn levelled_kept(session: *mut Session, within: Duration) -> String {
    wait_for(session, EVENT_CENTRE_LEVELLED, within);
    let mut buf = vec![0 as c_char; 4096];
    let len = unsafe { headshot_session_kept(session, buf.as_mut_ptr(), buf.len()) };
    assert!(len > 0 && (len as usize) < buf.len(), "{len} {}", last_error());
    unsafe { CStr::from_ptr(buf.as_ptr()) }.to_str().unwrap().to_owned()
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn a_camera_started_again_tells_of_the_centre_only_once_it_is_levelled_again() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let paths = paths();
    let session = new(&paths, CAMERA_TILT_DEFAULT);
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    let until = Instant::now() + Duration::from_secs(240);
    while poll(session).poses < 5 {
        assert!(Instant::now() < until, "no poses: {:?}", events(session));
        std::thread::sleep(Duration::from_millis(20));
    }
    ok(unsafe { headshot_session_recenter(session) });
    let first = levelled_kept(session, Duration::from_secs(240));
    assert!(first.starts_with("{\"version\":4,"), "{first}");
    ok(unsafe { headshot_session_stop(session) });
    wait_for(session, EVENT_CAMERA_CLOSED, Duration::from_secs(10));
    // (The start unlevels the centre until the tilt is measured again, and that is not told of as a levelled centre.)
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    let again = levelled_kept(session, Duration::from_secs(240));
    assert!(again.starts_with("{\"version\":4,"), "{again}");
    unsafe { headshot_session_free(session) };
}

#[test]
fn bad_calls_fail_with_a_code_and_say_why() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut session = std::ptr::null_mut();
    assert_eq!(unsafe { headshot_session_new(std::ptr::null(), &mut session) }, ERR_NULL);
    let short = HeadshotConfig { size: 4, backend: 0, models_dir: std::ptr::null(), coreml_dir: std::ptr::null(), onnxruntime_path: std::ptr::null(), fov_deg: 0.0, normal_priority: 0, pose_reads: 0, camera_tilt: 0 };
    assert_eq!(unsafe { headshot_session_new(&short, &mut session) }, ERR_SIZE);
    assert!(last_error().contains("sizeof"), "{}", last_error());
    let models = CString::new("m").unwrap();
    let full = HeadshotConfig { size: std::mem::size_of::<HeadshotConfig>() as u32, models_dir: models.as_ptr(), onnxruntime_path: models.as_ptr(), ..short };
    assert_eq!(unsafe { headshot_session_new(&HeadshotConfig { fov_deg: 190.0, ..full }, &mut session) }, ERR_ARGUMENT);
    assert_eq!(unsafe { headshot_session_new(&HeadshotConfig { backend: 9, ..full }, &mut session) }, ERR_ARGUMENT);
    assert_eq!(unsafe { headshot_session_new(&HeadshotConfig { models_dir: std::ptr::null(), ..full }, &mut session) }, ERR_NULL);
    assert_eq!(unsafe { headshot_session_new(&HeadshotConfig { camera_tilt: 7, ..full }, &mut session) }, ERR_ARGUMENT);
    assert!(last_error().contains("camera_tilt"), "{}", last_error());
    assert!(session.is_null());
    assert_eq!(unsafe { headshot_session_poll(std::ptr::null_mut(), std::ptr::null_mut()) }, ERR_NULL);
    assert_eq!(headshot_engine_abi_version(), ABI_VERSION);
    let mut v = [0 as c_char; 32];
    let len = unsafe { headshot_engine_version(v.as_mut_ptr(), v.len()) };
    assert_eq!(unsafe { CStr::from_ptr(v.as_ptr()) }.to_str().unwrap().len(), len);
}

/// The types of the events waiting, after `settle` for any still on their way.
fn kinds_after(session: *mut Session, settle: Duration) -> Vec<i32> {
    std::thread::sleep(settle);
    events(session).into_iter().map(|e| e.0).collect()
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn a_start_and_stop_asked_while_loading_never_open_the_camera_and_a_failed_start_can_be_asked_again() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let paths = paths();
    let session = new(&paths, CAMERA_TILT_OFF);
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    ok(unsafe { headshot_session_stop(session) });
    assert_eq!(poll(session).state, STATE_LOADING);
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    assert_eq!(kinds_after(session, Duration::from_millis(500)), [EVENT_START_FAILED, EVENT_CAMERA_CLOSED], "turned down, never opened");
    assert_eq!(poll(session).state, STATE_READY);
    // A start that fails leaves the session ready to be asked again.
    let hcr = std::env::var("HEADSHOT_REPLAY_HCR").unwrap();
    std::env::set_var("HEADSHOT_REPLAY_HCR", "no such recording");
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    wait_for(session, EVENT_START_FAILED, Duration::from_secs(10));
    std::env::set_var("HEADSHOT_REPLAY_HCR", hcr);
    assert_eq!(poll(session).state, STATE_READY);
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    assert_eq!(poll(session).state, STATE_STARTED);
    unsafe { headshot_session_free(session) };
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn a_start_after_a_stop_whose_camera_is_still_opening_ends_with_the_camera_open_and_stoppable() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let paths = paths();
    let session = new(&paths, CAMERA_TILT_OFF);
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    std::env::set_var("HEADSHOT_REPLAY_OPEN_MS", "500");
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    std::thread::sleep(Duration::from_millis(100));
    ok(unsafe { headshot_session_stop(session) });
    assert_eq!(poll(session).state, STATE_READY, "what was asked last");
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    assert_eq!(poll(session).state, STATE_STARTING);
    // The first opens and is closed, then the second opens; only the last answer is the state.
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    assert_eq!(poll(session).state, STATE_STARTING, "the first camera's opening is not the last start's");
    wait_for(session, EVENT_CAMERA_CLOSED, Duration::from_secs(10));
    assert_eq!(poll(session).state, STATE_STARTING);
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    std::env::set_var("HEADSHOT_REPLAY_OPEN_MS", "0");
    assert_eq!(poll(session).state, STATE_STARTED);
    ok(unsafe { headshot_session_stop(session) });
    wait_for(session, EVENT_CAMERA_CLOSED, Duration::from_secs(10));
    assert_eq!(poll(session).state, STATE_READY);
    unsafe { headshot_session_free(session) };
}

/// The oldest event waiting, as (type, count, message).
fn next_counted(session: *mut Session) -> Option<(i32, u64, String)> {
    let mut out = HeadshotEvent { size: std::mem::size_of::<HeadshotEvent>() as u32, ..HeadshotEvent::default() };
    let mut message = [0 as c_char; 2048];
    match unsafe { headshot_session_next_event(session, &mut out, message.as_mut_ptr(), message.len()) } {
        0 => None,
        1 => Some((out.kind, out.count, unsafe { CStr::from_ptr(message.as_ptr()) }.to_string_lossy().into_owned())),
        e => panic!("next_event: {e} {}", last_error()),
    }
}

/// Takes events until a SOURCE one, failing after `within`; its count.
fn wait_for_source(session: *mut Session, within: Duration) -> u64 {
    let until = Instant::now() + within;
    let mut seen = Vec::new();
    while Instant::now() < until {
        match next_counted(session) {
            Some((EVENT_SOURCE, count, _)) => return count,
            Some(e) => {
                assert_ne!(e.0, EVENT_FAILED, "the session failed: {}", e.2);
                seen.push(e);
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    panic!("no source event within {within:?}; saw {seen:?}");
}

/// Sends OpenTrack packets with this yaw to the port, at 100 Hz for `for_`.
fn send(port: u16, yaw: f64, for_: Duration) {
    send_to(std::net::Ipv4Addr::LOCALHOST, port, yaw, for_);
}

/// Sends OpenTrack packets with this yaw to the port on this address of this machine, from that address.
fn send_to(address: std::net::Ipv4Addr, port: u16, yaw: f64, for_: Duration) {
    let socket = std::net::UdpSocket::bind((address, 0)).unwrap();
    let until = Instant::now() + for_;
    while Instant::now() < until {
        let packet: Vec<u8> = [1.0, 2.0, 3.0, yaw, 0.0, 0.0f64].iter().flat_map(|v| v.to_le_bytes()).collect();
        socket.send_to(&packet, (address, port)).unwrap();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// This machine's address on the network it would reach the internet by (a UDP socket's connect sends nothing).
fn network_address() -> std::net::Ipv4Addr {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    socket.connect("192.0.2.1:9").expect("a network to reach other machines by");
    match socket.local_addr().unwrap().ip() {
        std::net::IpAddr::V4(a) if !a.is_loopback() && !a.is_unspecified() => a,
        other => panic!("no network address of this machine's: {other}"),
    }
}

fn frames_read_for(session: *mut Session, wait: Duration) -> u64 {
    let before = poll(session).frames_read;
    std::thread::sleep(wait);
    poll(session).frames_read - before
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn an_opentrack_sender_takes_over_from_the_camera_while_it_sends_and_gives_it_back() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let paths = paths();
    let session = new(&paths, CAMERA_TILT_OFF);
    ok(unsafe { headshot_session_set_opentrack_port(session, i32::from(port)) });
    assert_eq!(unsafe { headshot_session_set_opentrack_port(session, 70_000) }, ERR_ARGUMENT);
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    assert!(frames_read_for(session, Duration::from_millis(500)) > 0, "the camera's frames are read");
    assert_eq!(unsafe { headshot_session_source(session) }, SOURCE_WEBCAM);

    // The sender's poses are taken as sent; the camera is let go while the sender sends.
    std::thread::scope(|s| {
        s.spawn(|| {
            send(port, 30.0, Duration::from_millis(300));
            send(port, 40.0, Duration::from_millis(1200));
        });
        assert_eq!(wait_for_source(session, Duration::from_secs(2)), SOURCE_OPENTRACK as u64);
        assert_eq!(unsafe { headshot_session_source(session) }, SOURCE_OPENTRACK);
        std::thread::sleep(Duration::from_millis(500));
        let p = poll(session);
        assert_eq!((p.state, p.tracking, p.has_pose), (STATE_STARTED, 1, 1));
        assert!((p.pose.yaw - 40.0).abs() < 0.01 && (p.pose.x - 1.0).abs() < 1e-9 && p.pose.recentered == 0, "as sent: {:?}", p.pose);
        let mut drawn = HeadshotPose { size: std::mem::size_of::<HeadshotPose>() as u32, ..HeadshotPose::default() };
        assert_eq!(unsafe { headshot_session_pose_at(session, headshot_engine_now_ns(), &mut drawn) }, 1, "{}", last_error());
        assert!((drawn.yaw - 40.0).abs() < 0.5, "drawn eased to the sender's: {drawn:?}");
        assert_eq!(frames_read_for(session, Duration::from_millis(300)), 0, "the camera is let go");
        events(session);
        ok(unsafe { headshot_session_recenter(session) });
        std::thread::sleep(Duration::from_millis(100));
        let told: Vec<_> = events(session).into_iter().filter(|e| e.0 == EVENT_RECENTER_EXTERNAL).collect();
        assert!(told.len() == 1 && !told[0].1.is_empty(), "the recenter is told to go to the sender: {told:?}");
        assert!((poll(session).pose.yaw - 40.0).abs() < 0.01, "and the sender's poses are untouched");
    });

    // Silent for a second: the camera opens again and its poses are the session's.
    assert_eq!(wait_for_source(session, Duration::from_secs(3)), SOURCE_WEBCAM as u64);
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    assert!(frames_read_for(session, Duration::from_millis(1000)) > 0, "the camera's frames are read again");

    // Tracking off: the port is let go, and a sender changes nothing.
    ok(unsafe { headshot_session_stop(session) });
    wait_for(session, EVENT_CAMERA_CLOSED, Duration::from_secs(10));
    std::thread::sleep(Duration::from_millis(200));
    let held = std::net::UdpSocket::bind(("0.0.0.0", port));
    assert!(held.is_ok(), "the port is free with tracking off: {held:?}");
    drop(held);
    send(port, 50.0, Duration::from_millis(300));
    assert!(events(session).iter().all(|e| e.0 != EVENT_SOURCE));
    assert_eq!(poll(session).state, STATE_READY);
    unsafe { headshot_session_free(session) };
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn a_followed_sender_is_let_go_when_the_port_moves_to_one_that_cannot_be_listened_on() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let paths = paths();
    let session = new(&paths, CAMERA_TILT_OFF);
    ok(unsafe { headshot_session_set_opentrack_port(session, i32::from(port)) });
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));
    std::thread::scope(|s| {
        s.spawn(|| send(port, 30.0, Duration::from_millis(500)));
        assert_eq!(wait_for_source(session, Duration::from_secs(2)), SOURCE_OPENTRACK as u64);
    });
    // Another program holds the port moved to: no socket, so the silence has to be seen without one.
    let held = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    let taken = held.local_addr().unwrap().port();
    ok(unsafe { headshot_session_set_opentrack_port(session, i32::from(taken)) });
    assert_eq!(wait_for_source(session, Duration::from_secs(3)), SOURCE_WEBCAM as u64);
    assert_eq!(unsafe { headshot_session_source(session) }, SOURCE_WEBCAM);
    drop(held);
    ok(unsafe { headshot_session_stop(session) });
    wait_for(session, EVENT_CAMERA_CLOSED, Duration::from_secs(10));
    unsafe { headshot_session_free(session) };
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn opentrack_on_this_machine_alone_hears_no_other_address_until_it_is_turned_off() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let network = network_address();
    let paths = paths();
    let session = new(&paths, CAMERA_TILT_OFF);
    ok(unsafe { headshot_session_set_opentrack_port(session, i32::from(port)) });
    assert_eq!(unsafe { headshot_session_set_opentrack_local_only(session, 2) }, ERR_ARGUMENT);
    ok(unsafe { headshot_session_set_opentrack_local_only(session, 1) });
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    wait_for(session, EVENT_READY, Duration::from_secs(60));
    wait_for(session, EVENT_STARTED, Duration::from_secs(10));

    // A sender to the machine's network address is not heard.
    send_to(network, port, 30.0, Duration::from_millis(1000));
    assert!(events(session).iter().all(|e| e.0 != EVENT_SOURCE), "a sender to {network} was heard");
    assert_eq!(unsafe { headshot_session_source(session) }, SOURCE_WEBCAM);

    // One on this machine is.
    std::thread::scope(|s| {
        s.spawn(|| send(port, 30.0, Duration::from_millis(500)));
        assert_eq!(wait_for_source(session, Duration::from_secs(2)), SOURCE_OPENTRACK as u64);
    });
    assert_eq!(wait_for_source(session, Duration::from_secs(3)), SOURCE_WEBCAM as u64);

    // Turned off with tracking on: the port is listened on again on every network, and the same sender is heard.
    ok(unsafe { headshot_session_set_opentrack_local_only(session, 0) });
    std::thread::scope(|s| {
        s.spawn(|| send_to(network, port, 30.0, Duration::from_millis(1000)));
        assert_eq!(wait_for_source(session, Duration::from_secs(3)), SOURCE_OPENTRACK_REMOTE as u64);
    });
    ok(unsafe { headshot_session_stop(session) });
    wait_for(session, EVENT_CAMERA_CLOSED, Duration::from_secs(10));
    unsafe { headshot_session_free(session) };
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn opentrack_on_this_machine_alone_is_told_the_port_is_held_by_a_program_on_every_network() {
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let held = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let paths = paths();
    let session = new(&paths, CAMERA_TILT_OFF);
    ok(unsafe { headshot_session_set_opentrack_port(session, i32::from(port)) });
    ok(unsafe { headshot_session_set_opentrack_local_only(session, 1) });
    ok(unsafe { headshot_session_start(session, std::ptr::null()) });
    // (The listener says, as an error, that the port could not be listened on: before the nets are ready, or after.)
    let before = wait_for(session, EVENT_READY, Duration::from_secs(60));
    if !before.iter().any(|e| e.0 == EVENT_ERROR && e.1.contains(&port.to_string())) {
        wait_for(session, EVENT_ERROR, Duration::from_secs(10));
    }
    send(port, 30.0, Duration::from_millis(500));
    assert_eq!(unsafe { headshot_session_source(session) }, SOURCE_WEBCAM, "a sender on the held port was taken from its program");
    ok(unsafe { headshot_session_stop(session) });
    wait_for(session, EVENT_CAMERA_CLOSED, Duration::from_secs(10));
    unsafe { headshot_session_free(session) };
}
