// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The tracker program end to end on a recording played as its camera, held to the lines it
//! wrote for the same recording before (tests/data/shake-golden.json): a recenter, a field of
//! view, a second recenter and a kept centre at the wrong field of view, asked at set frames,
//! with smoothing off.
//!
//!     HEADSHOT_REPLAY_HCR=<the golden's clip, a .hcr that tools/record_hcr.py recorded> HEADSHOT_ORT=<the ONNX Runtime library>
//!     cargo test --release -p headshot-native --features replay --test golden -- --ignored --nocapture
//!
//! (In release: a debug build reads a tracked frame in more than the 230 ms between frames.)
//!
//! HEADSHOT_GOLDEN_WRITE=1 writes the golden from this run instead.

#![cfg(feature = "replay")]

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

/// What a frame line says that does not hang on the machine's timing.
pub fn steady(line: &Value) -> Value {
    let pose = line["pose"].as_object().map(|p| {
        let r = |k: &str| (p[k].as_f64().expect("a number") * 1000.0).round() / 1000.0;
        json!({ "x": r("x"), "y": r("y"), "z": r("z"), "yaw": r("yaw"), "pitch": r("pitch"), "roll": r("roll"), "recentered": p["recentered"] })
    });
    json!({ "read": line["read"], "tracking": line["tracking"], "centre": line["centre"], "kept": !line["kept"].is_null(), "pose": pose })
}

/// Fails, saying where, unless `got` is `want` with each pose number within `within`.
pub fn same(want: &[Value], got: &[Value], within: f64) {
    let close = |a: &Value, b: &Value| match (a, b) {
        (Value::Number(a), Value::Number(b)) => (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() <= within,
        _ => a == b,
    };
    for (i, (w, g)) in want.iter().zip(got).enumerate() {
        let alike = match (w["pose"].as_object(), g["pose"].as_object()) {
            (Some(wp), Some(gp)) => wp.iter().all(|(k, v)| close(v, &gp[k])),
            (None, None) => true,
            _ => false,
        };
        let rest = |v: &Value| json!([v["read"], v["tracking"], v["centre"], v["kept"]]);
        assert!(alike && rest(w) == rest(g), "frame line {i}: wanted {w}, got {g}");
    }
    assert_eq!(want.len(), got.len(), "frame lines");
}

/// The app waits on a `missed` in a frame's line: there is no other line for it.
#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn a_recenter_missed_while_the_camera_stalls_is_said_by_the_next_frames_line() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_headshot-tracker"))
        .args(["--onnxruntime", &std::env::var("HEADSHOT_ORT").expect("HEADSHOT_ORT names the ONNX Runtime library"), "--models"])
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models"))
        // (Longer than a recenter waits for a frame, and not long enough for the camera to be closed.)
        .env("HEADSHOT_REPLAY_MS", "4000")
        .env("HEADSHOT_REPLAY_FRAMES", "4")
        .env("HEADSHOT_CAMERA_TILT", "off")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the tracker starts");
    let mut input = child.stdin.take().unwrap();
    let mut centres = Vec::new();
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let line: Value = serde_json::from_str(&line.unwrap()).unwrap();
        match line["type"].as_str().unwrap() {
            "ready" => writeln!(input, "{}", json!({ "type": "start", "cameraId": null })).unwrap(),
            "frame" => {
                centres.push(line["centre"].clone());
                if centres.len() == 1 {
                    writeln!(input, "{}", json!({ "type": "recenter" })).unwrap();
                }
                if centres.len() == 3 {
                    break;
                }
            }
            "started" => {}
            other => panic!("a line the test does not expect ({other}): {line}"),
        }
    }
    drop(input);
    child.wait().unwrap();
    assert_eq!(centres, [json!(null), json!("missed"), json!(null)]);
}

#[test]
#[ignore = "needs a recording and ONNX Runtime: set HEADSHOT_REPLAY_HCR and HEADSHOT_ORT"]
fn the_tracker_writes_what_it_wrote_before() {
    let ort = std::env::var("HEADSHOT_ORT").expect("HEADSHOT_ORT names the ONNX Runtime library");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let models = root.join("../../models");
    let mut child = Command::new(env!("CARGO_BIN_EXE_headshot-tracker"))
        .args(["--onnxruntime", &ort, "--models"])
        .arg(&models)
        // (A frame every 230 ms: a release build on a busy machine reads every one, and the lane's answer
        // is back before the next, so what is read does not hang on the machine's speed.)
        .env("HEADSHOT_REPLAY_MS", "230")
        // (A clip with no frame the same as the one before: the tracker lets a repeated frame go or reads it as time
        // goes, which would move every line after it.)
        .env("HEADSHOT_REPLAY_FRAMES", "90")
        // (The tilt lands after as many frames as the machine takes to measure it, and every pose after it moves.)
        .env("HEADSHOT_CAMERA_TILT", "off")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the tracker starts");
    let mut input = child.stdin.take().unwrap();
    let mut send = |line: Value| writeln!(input, "{line}").expect("the tracker reads");
    let mut frames = Vec::new();
    let mut events = Vec::new();
    let mut kept = None;
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let line: Value = serde_json::from_str(&line.unwrap()).unwrap();
        match line["type"].as_str().unwrap() {
            "ready" => {
                // (Smoothing off: the filters run on the clock, so their poses hang on when each frame happened to be read.)
                send(json!({ "type": "smoothing", "filter": "off", "amount": 0, "headlockMoves": 0, "afterHeadlock": 0 }));
                send(json!({ "type": "start", "cameraId": null }));
            }
            "frame" => {
                if kept.is_none() && !line["kept"].is_null() {
                    kept = Some(line["kept"].as_str().unwrap().to_string());
                }
                frames.push(steady(&line));
                match frames.len() {
                    10 | 45 => send(json!({ "type": "recenter" })),
                    35 => send(json!({ "type": "fov", "fovDeg": 62.0 })),
                    55 => send(json!({ "type": "centre", "centre": kept.clone().expect("a centre kept at the first recenter") })),
                    _ => {}
                }
            }
            "ended" => {
                events.push(json!({ "type": "ended", "message": line["message"] }));
                send(json!({ "type": "stop" }));
            }
            "started" => events.push(json!({ "type": "started", "width": line["width"], "height": line["height"] })),
            "centre-set" | "centre-refused" => events.push(json!({ "type": line["type"] })),
            other => panic!("a line the test does not expect ({other}): {line}"),
        }
    }
    assert!(child.wait().unwrap().success());
    let got = json!({ "events": events, "frames": frames });
    let golden = root.join("tests/data/shake-golden.json");
    if std::env::var_os("HEADSHOT_GOLDEN_WRITE").is_some() {
        std::fs::write(&golden, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap();
        println!("wrote {}: {} frame lines", golden.display(), frames.len());
        return;
    }
    let want: Value = serde_json::from_str(&std::fs::read_to_string(&golden).unwrap()).unwrap();
    assert_eq!(want["events"], got["events"]);
    same(want["frames"].as_array().unwrap(), &frames, 0.002);
}
