// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The camera's tilt through the Vision pipeline's C ABI, as vision/main.swift calls it: a frame
//! asked about, the net's input taken, the net's fields (here a camera's, made up) handed back.

use std::ffi::{c_char, CStr};

use headshot::camera_tilt::{input_from_luma, up_from_roll_pitch, TILT_EVERY_NS};
use headshot_ffi::vision::*;
use serde_json::Value;

const W: usize = 640;
const H: usize = 480;
/// Rows wider than the frame, as a camera's buffer has them.
const STRIDE: usize = 704;

/// A frame's luma in rows `STRIDE` apart, the bytes past each row's width 255.
fn luma() -> Vec<u8> {
    (0..STRIDE * H).map(|i| if i % STRIDE < W { ((i % STRIDE) * 3 / 8 + i / STRIDE / 4) as u8 } else { 255 }).collect()
}

/// The fields a camera with this roll, pitch (degrees) and focal length (field pixels) predicts, all confident.
struct Camera {
    up: Vec<f32>,
    latitude: Vec<f32>,
    confidence: Vec<f32>,
}

fn camera(w: usize, h: usize, roll: f64, pitch: f64, focal: f64) -> Camera {
    let g = up_from_roll_pitch(roll.to_radians(), pitch.to_radians());
    let n = w * h;
    let (mut up, mut latitude) = (vec![0f32; 2 * n], vec![0f32; n]);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = ((x as f64 - w as f64 / 2.0) / focal, (y as f64 - h as f64 / 2.0) / focal);
            let (px, py) = (g[0] - g[2] * u, g[1] - g[2] * v);
            let pn = px.hypot(py);
            up[y * w + x] = (px / pn) as f32;
            up[n + y * w + x] = (py / pn) as f32;
            latitude[y * w + x] = ((u * g[0] + v * g[1] + g[2]) / (u * u + v * v + 1.0).sqrt()).asin() as f32;
        }
    }
    Camera { up, latitude, confidence: vec![1.0; n] }
}

fn fields(c: &Camera, w: usize, h: usize) -> HsTiltFields {
    HsTiltFields { width: w, height: h, up: c.up.as_ptr(), up_confidence: c.confidence.as_ptr(), latitude: c.latitude.as_ptr(), latitude_confidence: c.confidence.as_ptr() }
}

unsafe fn line(s: *mut c_char) -> Option<Value> {
    if s.is_null() {
        return None;
    }
    let v = serde_json::from_str(&CStr::from_ptr(s).to_string_lossy()).unwrap();
    hs_string_free(s);
    Some(v)
}

/// The net's input for a frame sent (copied), its width and height, and the frame's number.
type Sent = (Vec<f32>, usize, usize, u64);

/// A frame asked about at `at`: the input to measure, if it is to be measured, and the line said.
unsafe fn ask(p: *mut Pipeline, luma: &[u8], w: usize, h: usize, stride: usize, at: i64) -> (Option<Sent>, Option<Value>) {
    let mut input = HsTiltInput { data: std::ptr::null(), width: 9, height: 9, sent: 9 };
    let said = line(hs_pipeline_tilt_frame(p, luma.as_ptr(), stride, w, h, at, &mut input));
    let taken = (!input.data.is_null()).then(|| (std::slice::from_raw_parts(input.data, 3 * input.width * input.height).to_vec(), input.width, input.height, input.sent));
    if taken.is_none() {
        assert_eq!((input.width, input.height, input.sent), (0, 0, 0), "an input not to measure is all null");
    }
    (taken, said)
}

/// A camera pitched 15 degrees down and rolled 2, its fields at the input's size.
unsafe fn answer(p: *mut Pipeline, sent: u64, w: usize, h: usize) -> Option<Value> {
    let c = camera(w, h, 2.0, -15.0, 0.9 * w as f64);
    line(hs_pipeline_tilt_answer(p, sent, &fields(&c, w, h)))
}

#[test]
fn nothing_is_measured_before_a_camera_start() {
    unsafe {
        let p = hs_pipeline_new();
        let frame = luma();
        for k in 0..5 {
            assert_eq!(ask(p, &frame, W, H, STRIDE, k * TILT_EVERY_NS), (None, None));
        }
        hs_pipeline_free(p);
    }
}

#[test]
fn three_frames_a_second_apart_are_measured_and_the_centre_levelled_by_them() {
    unsafe {
        let p = hs_pipeline_new();
        hs_pipeline_tilt_start(p);
        let frame = luma();
        let tight: Vec<u8> = (0..H).flat_map(|row| frame[row * STRIDE..row * STRIDE + W].to_vec()).collect();
        let mut tilt = None;
        let mut sent = Vec::new();
        for k in 0..12i64 {
            let at = k * TILT_EVERY_NS / 2;
            let (input, said) = ask(p, &frame, W, H, STRIDE, at);
            assert_eq!(said, None);
            let Some((input, iw, ih, number)) = input else { continue };
            // The core's own input for the frame: three equal planes of 416x320, the rows' padding left out.
            assert_eq!((input.clone(), iw, ih), input_from_luma(&tight, W, H), "frame {k}");
            sent.push((k, number));
            if let Some(line) = answer(p, number, iw, ih) {
                tilt = Some(line);
                break;
            }
        }
        assert_eq!(sent.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 2, 4], "a frame a second, three of them");
        assert!(sent.windows(2).all(|s| s[1].1 > s[0].1), "each sent frame its own number: {sent:?}");
        let tilt = tilt.expect("a camera-tilt line after the third");
        assert_eq!(tilt["type"], "camera-tilt");
        assert!((tilt["pitchDeg"].as_f64().unwrap() + 15.0).abs() < 0.05 && (tilt["rollDeg"].as_f64().unwrap() - 2.0).abs() < 0.05, "{tilt}");
        for key in ["fovDeg", "rollSdDeg", "pitchSdDeg", "logFocalSd"] {
            assert!(tilt[key].as_f64().is_some_and(f64::is_finite), "{key}: {tilt}");
        }
        let up = (*p).publisher.output.calibration.camera_up().expect("the centre levelled by the camera's up");
        let want = up_from_roll_pitch(2f64.to_radians(), -15f64.to_radians());
        assert!((up[0] + want[0]).abs() < 1e-3 && (up[1] - want[1]).abs() < 1e-3 && (up[2] + want[2]).abs() < 1e-3, "up in the tracker's frame: {up:?}");
        // Measured: no more frames are asked for.
        assert_eq!(ask(p, &frame, W, H, STRIDE, 100 * TILT_EVERY_NS), (None, None));

        // A camera started again goes back to its own view of the head and is measured anew.
        hs_pipeline_tilt_start(p);
        assert_eq!((*p).publisher.output.calibration.camera_up(), None);
        assert!(ask(p, &frame, W, H, STRIDE, 101 * TILT_EVERY_NS).0.is_some());
        hs_pipeline_free(p);
    }
}

#[test]
fn a_recenter_measures_the_camera_again_and_keeps_the_centre_levelled_meanwhile() {
    unsafe {
        let p = hs_pipeline_new();
        let recenter = |p: *mut Pipeline| (*p).command("{\"type\":\"recenter\"}", 0).map(|l| serde_json::from_str::<Value>(&l).unwrap());
        assert_eq!(recenter(p), None, "nothing is measured for a camera whose tilt is not");
        let frame = luma();
        assert_eq!(ask(p, &frame, W, H, STRIDE, 0), (None, None));

        hs_pipeline_tilt_start(p);
        let mut at = 0;
        let mut measure = |pitch: f64, reads: usize| {
            let mut said = None;
            for _ in 0..reads {
                at += TILT_EVERY_NS;
                let (_, iw, ih, sent) = ask(p, &frame, W, H, STRIDE, at).0.expect("a frame to measure");
                let c = camera(iw, ih, 0.0, pitch, 0.9 * iw as f64);
                said = line(hs_pipeline_tilt_answer(p, sent, &fields(&c, iw, ih)));
            }
            said.map(|l| l["pitchDeg"].as_f64().unwrap())
        };
        assert!((measure(-15.0, 3).unwrap() + 15.0).abs() < 0.05);
        let levelled = (*p).publisher.output.calibration.camera_up();
        assert!(levelled.is_some());

        assert_eq!(recenter(p), Some(serde_json::json!({ "type": "camera-tilt-measuring" })));
        assert_eq!((*p).publisher.output.calibration.camera_up(), levelled, "levelled as it was until it is measured");
        assert_eq!(measure(10.0, 2), None);
        // Moved again and recentered with two read: only the three after that count.
        assert_eq!(recenter(p), None, "it is being measured already");
        assert_eq!(measure(20.0, 2), None);
        assert!((measure(20.0, 1).unwrap() - 20.0).abs() < 0.05);
        assert_ne!((*p).publisher.output.calibration.camera_up(), levelled);
        hs_pipeline_free(p);
    }
}

#[test]
fn a_frame_from_before_a_recenter_that_fails_does_not_end_the_measuring() {
    unsafe {
        for by_the_net in [true, false] {
            let p = hs_pipeline_new();
            hs_pipeline_tilt_start(p);
            let frame = luma();
            let (_, iw, ih, sent) = ask(p, &frame, W, H, STRIDE, 0).0.unwrap();
            (*p).command("{\"type\":\"recenter\"}", 1);
            assert_eq!(ask(p, &frame, W, H, STRIDE, 1), (None, None), "one frame out at a time");
            let said = if by_the_net {
                line(hs_pipeline_tilt_failed(p, sent, c"a read failed".as_ptr()))
            } else {
                let blank = Camera { up: vec![0.0; 2 * iw * ih], latitude: vec![0.0; iw * ih], confidence: vec![0.0; iw * ih] };
                line(hs_pipeline_tilt_answer(p, sent, &fields(&blank, iw, ih)))
            };
            assert_eq!(said, None);
            let mut measured = None;
            for k in 1..4 {
                let sent = ask(p, &frame, W, H, STRIDE, k * TILT_EVERY_NS).0.expect("still measuring").3;
                measured = answer(p, sent, iw, ih);
            }
            assert!(measured.expect("measured by the three since").get("error").is_none());
            hs_pipeline_free(p);
        }
    }
}

#[test]
fn an_answer_for_a_frame_of_a_camera_started_before_is_let_go() {
    unsafe {
        let p = hs_pipeline_new();
        hs_pipeline_tilt_start(p);
        let frame = luma();
        let (old, _) = ask(p, &frame, W, H, STRIDE, 0);
        let (_, iw, ih, old) = old.unwrap();
        hs_pipeline_tilt_start(p);
        // The new camera's first frame is sent at once, though the old one's is still out.
        let (new, _) = ask(p, &frame, W, H, STRIDE, 1);
        let (_, _, _, new) = new.expect("a new camera's first frame is measured");
        assert_ne!(old, new);
        assert_eq!(answer(p, old, iw, ih), None, "the old camera's answer is let go");
        assert_eq!(line(hs_pipeline_tilt_failed(p, old, c"the old net failed".as_ptr())), None, "and its failure");
        // The new camera's answer is taken, and its next frame sent a second on.
        assert_eq!(answer(p, new, iw, ih), None);
        assert!(ask(p, &frame, W, H, STRIDE, 1 + TILT_EVERY_NS).0.is_some());
        hs_pipeline_free(p);
    }
}

#[test]
fn a_fit_that_does_not_settle_a_failed_net_and_a_frame_too_long_end_the_measuring_with_a_camera_tilt_line() {
    unsafe {
        let frame = luma();

        let p = hs_pipeline_new();
        hs_pipeline_tilt_start(p);
        let (_, iw, ih, sent) = ask(p, &frame, W, H, STRIDE, 0).0.unwrap();
        let blank = Camera { up: vec![0.0; 2 * iw * ih], latitude: vec![0.0; iw * ih], confidence: vec![0.0; iw * ih] };
        let said = line(hs_pipeline_tilt_answer(p, sent, &fields(&blank, iw, ih))).expect("a line for a fit that did not settle");
        assert_eq!(said["type"], "camera-tilt");
        let why = said["error"].as_str().unwrap();
        assert!(why.contains("did not settle") || why.contains("no camera's"), "{said}");
        assert_eq!(said.as_object().unwrap().len(), 2, "only the error: {said}");
        assert_eq!(ask(p, &frame, W, H, STRIDE, 10 * TILT_EVERY_NS), (None, None), "measuring given up");
        assert_eq!((*p).publisher.output.calibration.camera_up(), None);
        hs_pipeline_free(p);

        let p = hs_pipeline_new();
        hs_pipeline_tilt_start(p);
        let (_, _, _, sent) = ask(p, &frame, W, H, STRIDE, 0).0.unwrap();
        let said = line(hs_pipeline_tilt_failed(p, sent, c"the Core ML net did not load".as_ptr())).unwrap();
        assert_eq!(said, serde_json::json!({ "type": "camera-tilt", "error": "the Core ML net did not load" }));
        assert_eq!(ask(p, &frame, W, H, STRIDE, 10 * TILT_EVERY_NS), (None, None), "measuring given up");
        hs_pipeline_free(p);

        let p = hs_pipeline_new();
        hs_pipeline_tilt_start(p);
        let long = vec![128u8; 4000 * 10];
        let (input, said) = ask(p, &long, 4000, 10, 4000, 0);
        assert!(input.is_none());
        let said = said.expect("a line for a frame the tilt is not measured on");
        assert_eq!(said["type"], "camera-tilt");
        assert!(said["error"].as_str().unwrap().contains("4000x10"), "{said}");
        assert_eq!(ask(p, &frame, W, H, STRIDE, 10 * TILT_EVERY_NS), (None, None), "measuring given up");
        hs_pipeline_free(p);
    }
}

#[test]
fn calls_the_caller_got_wrong_are_refused_with_an_error_line() {
    unsafe {
        let p = hs_pipeline_new();
        hs_pipeline_tilt_start(p);
        let frame = luma();
        let refused = |s: *mut c_char, function: &str| {
            let said = line(s).expect("a refusal");
            assert_eq!(said["type"], "error", "{said}");
            assert!(said["message"].as_str().unwrap().starts_with(&format!("{function}: ")), "{said}");
        };
        let mut input = HsTiltInput { data: std::ptr::null(), width: 0, height: 0, sent: 0 };
        refused(hs_pipeline_tilt_frame(p, std::ptr::null(), STRIDE, W, H, 0, &mut input), "hs_pipeline_tilt_frame");
        refused(hs_pipeline_tilt_frame(p, frame.as_ptr(), W - 1, W, H, 0, &mut input), "hs_pipeline_tilt_frame");
        refused(hs_pipeline_tilt_frame(p, frame.as_ptr(), STRIDE, W, H, 0, std::ptr::null_mut()), "hs_pipeline_tilt_frame");
        let (_, iw, ih, sent) = ask(p, &frame, W, H, STRIDE, 0).0.unwrap();
        let c = camera(iw, ih, 0.0, 0.0, 300.0);
        let mut f = fields(&c, iw, ih);
        f.latitude = std::ptr::null();
        refused(hs_pipeline_tilt_answer(p, sent, &f), "hs_pipeline_tilt_answer");
        refused(hs_pipeline_tilt_answer(p, sent, std::ptr::null()), "hs_pipeline_tilt_answer");
        refused(hs_pipeline_tilt_failed(p, sent, std::ptr::null()), "hs_pipeline_tilt_failed");
        // The frame is still out, and its answer of the right size taken.
        assert_eq!(answer(p, sent, iw, ih), None);
        hs_pipeline_free(p);
    }
}

#[test]
fn fields_of_another_size_than_the_input_end_the_measuring_with_a_camera_tilt_line_not_an_error() {
    unsafe {
        let p = hs_pipeline_new();
        hs_pipeline_tilt_start(p);
        let frame = luma();
        let (_, iw, ih, sent) = ask(p, &frame, W, H, STRIDE, 0).0.unwrap();
        let c = camera(iw - 32, ih, 0.0, 0.0, 300.0);
        let said = line(hs_pipeline_tilt_answer(p, sent, &fields(&c, iw - 32, ih))).expect("a line");
        assert_eq!(said["type"], "camera-tilt");
        assert!(said["error"].as_str().unwrap().contains(&format!("{}x{ih} for an input of {iw}x{ih}", iw - 32)), "{said}");
        assert_eq!(ask(p, &frame, W, H, STRIDE, 10 * TILT_EVERY_NS), (None, None), "measuring given up");
        hs_pipeline_free(p);
    }
}
