// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

//! data/fill-cases.json: the poses the page's fill (packages/headshot/src/fill.ts) draws
//! between frames, which packages/headshot/scripts/fill.test.mjs writes and checks. The Rust
//! port draws the same.

use headshot::fill::FrameFill;
use headshot::pose::Pose;
use headshot::quat::Quat;
use serde_json::Value;

fn pose(v: &Value) -> (Pose, bool) {
    let f = |k: &str| v[k].as_f64().unwrap_or_else(|| panic!("{k} in {v}"));
    let ms = f("captureMs");
    assert_eq!(ms.fract(), 0.0, "the cases' times are whole milliseconds, so they are the same in nanoseconds");
    (Pose { x: f("x"), y: f("y"), z: f("z"), yaw: f("yaw"), pitch: f("pitch"), roll: f("roll"), quat: Quat::IDENTITY, capture_ns: ms as i64 * 1_000_000 }, v["recentered"].as_bool().unwrap())
}

#[test]
fn poses_are_drawn_between_frames_as_the_page_draws_them() {
    let cases: Value = serde_json::from_str(include_str!("data/fill-cases.json")).unwrap();
    let mut fill = FrameFill::new();
    let mut drawn = 0;
    for (i, op) in cases["ops"].as_array().unwrap().iter().enumerate() {
        if let Some(take) = op.get("take") {
            let given = (!take.is_null()).then(|| pose(take));
            fill.take(given.as_ref().map(|(p, _)| p), given.is_some_and(|(_, r)| r));
        } else if op.get("restart").is_some() {
            fill.restart();
        } else if op.get("stop").is_some() {
            fill.stop();
        } else {
            let at = op["at"].as_f64().unwrap();
            let got = fill.at(at as i64 * 1_000_000);
            match (&op["want"], got) {
                (Value::Null, None) => {}
                (want, Some(got)) if !want.is_null() => {
                    drawn += 1;
                    let (p, recentered) = pose(want);
                    assert_eq!(got.recentered, recentered, "op {i}");
                    assert_eq!(got.pose.capture_ns, p.capture_ns, "op {i}");
                    for (k, w, g) in [("x", p.x, got.pose.x), ("y", p.y, got.pose.y), ("z", p.z, got.pose.z), ("yaw", p.yaw, got.pose.yaw), ("pitch", p.pitch, got.pose.pitch), ("roll", p.roll, got.pose.roll)] {
                        assert!((w - g).abs() < 1e-9, "op {i}: {k} {g}, the page's {w}");
                    }
                    // (The core's quaternion is in f32.)
                    let q = got.pose.quat;
                    for (k, g) in [("qw", q.w), ("qx", q.x), ("qy", q.y), ("qz", q.z)] {
                        let w = want[k].as_f64().unwrap();
                        assert!((w - f64::from(g)).abs() < 1e-6, "op {i}: {k} {g}, the page's {w}");
                    }
                }
                (want, got) => panic!("op {i}: drew {got:?}, the page {want}"),
            }
        }
    }
    assert!(drawn > 800, "{drawn} poses drawn");
}

/// Where the view is drawn each 8 ms for a head turning at 60 degrees a second that comes to a stop at 60 degrees over
/// `stop_ms`, read by a camera every 33 ms, each pose coming `delay_ms` after its capture. Gives how long after the
/// stop the view was last half a degree off, and how far it swung past.
fn drawn_at_a_stop(stop_ms: f64, delay_ms: i64) -> (i64, f64) {
    let stopped = 2000.0;
    let yaw_at = |ms: i64| {
        let left = stopped - ms as f64;
        if left <= 0.0 {
            60.0
        } else if left < stop_ms {
            60.0 - 60.0 * left * left / (2.0 * stop_ms) / 1000.0
        } else {
            60.0 - 60.0 * (left - stop_ms / 2.0) / 1000.0
        }
    };
    let mut fill = FrameFill::new();
    let (mut rest_ms, mut past) = (0, 0.0_f64);
    for now in delay_ms..3000 {
        let capture = now - delay_ms;
        if capture % 33 == 0 {
            let p = Pose { x: 0.0, y: 0.0, z: 0.0, yaw: yaw_at(capture), pitch: 0.0, roll: 0.0, quat: Quat::IDENTITY, capture_ns: capture * 1_000_000 };
            fill.take(Some(&p), false);
        }
        if now % 8 == 0 {
            if let Some(drawn) = fill.at(now * 1_000_000) {
                past = past.max(drawn.pose.yaw - 60.0);
                if now >= 2000 && (drawn.pose.yaw - 60.0).abs() > 0.5 {
                    rest_ms = now - 2000;
                }
            }
        }
    }
    (rest_ms, past)
}

/// Eased at 12 a second the view was still gliding long after the head had stopped.
#[test]
fn the_view_comes_to_rest_soon_after_a_turn_stops() {
    let (rest_ms, past) = drawn_at_a_stop(0.0, 0);
    println!("at rest {rest_ms} ms after the stop, {past:.2} degrees past it");
    assert!(rest_ms < 130, "the view took {rest_ms} ms to come to rest");
}

/// Eased quicker, the view shows more of a pose carried on past a stop.
#[test]
fn the_view_hardly_swings_past_a_stop_seen_late() {
    let (rest_ms, past) = drawn_at_a_stop(60.0, 30);
    println!("at rest {rest_ms} ms after the stop, {past:.2} degrees past it");
    assert!(past < 0.5, "the view swung {past} degrees past the stop");
}
