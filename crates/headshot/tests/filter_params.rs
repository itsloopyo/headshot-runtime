// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::headlock::Signals;
use headshot::output::Output;
use headshot::pose::Pose;
use headshot::quat::from_euler_yxz;
use headshot::smoothing::{Engine, SmoothingParams};

const FRAME_NS: i64 = 33_333_333;
const STILL: Signals = Signals { motion: 0.0, flow: None, distance_cm: Some(80.0) };

fn yaws(o: &mut Output) -> Vec<f64> {
    (0..60)
        .map(|k| {
            let yaw = if k < 20 { 0.0 } else { 30.0 };
            let p = Pose { yaw, x: yaw / 10.0, z: 60.0, quat: from_euler_yxz(yaw, 0.0, 0.0), capture_ns: k * FRAME_NS, ..Pose::ZERO };
            let out = o.smooth(&p, &STILL);
            out.yaw + out.x
        })
        .collect()
}

#[test]
fn parameters_set_one_by_one_filter_as_the_knob_that_gives_them() {
    for engine in [Engine::Accela, Engine::OneEuro] {
        let mut by_knob = Output::new(None, engine, 0.2, 0.0, 0.5);
        let mut by_params = Output::new(None, engine, 0.9, 0.0, 0.5);
        by_params.set_filter_params(SmoothingParams::from_knob(0.2), 0.0);
        assert_eq!(yaws(&mut by_knob), yaws(&mut by_params), "{engine:?}");
    }
}

#[test]
fn a_lead_moves_one_euro_ahead_on_a_turn() {
    let mut plain = Output::new(None, Engine::OneEuro, 0.5, 0.0, 0.5);
    let mut led = Output::new(None, Engine::OneEuro, 0.5, 0.0, 0.5);
    led.set_filter_params(SmoothingParams::from_knob(0.5), 0.05);
    let (plain, led) = (yaws(&mut plain), yaws(&mut led));
    assert_eq!(plain[..20], led[..20], "a still head is not led");
    assert!(led[21] > plain[21], "led {} and plain {} a frame into the turn", led[21], plain[21]);
}

#[test]
fn the_knob_set_again_puts_its_parameters_back() {
    let mut by_knob = Output::new(None, Engine::OneEuro, 0.3, 0.0, 0.5);
    let mut reset = Output::new(None, Engine::OneEuro, 0.3, 0.0, 0.5);
    reset.set_filter_params(SmoothingParams::from_knob(1.0), 0.0);
    reset.set_knobs(0.3, 0.0, 0.5);
    assert_eq!(yaws(&mut by_knob), yaws(&mut reset));
}

#[test]
fn accela_at_no_smoothing_follows_the_head_as_at_the_least() {
    let set = |smoothing: f64| {
        let mut o = Output::new(None, Engine::Accela, 0.5, 0.0, 0.5);
        o.set_filter_params(SmoothingParams { accela_rotation_smoothing: smoothing, accela_position_smoothing: smoothing, ..SmoothingParams::from_knob(0.5) }, 0.0);
        yaws(&mut o)
    };
    let (none, least) = (set(0.0), set(0.001));
    assert_eq!(none, least);
    assert!((none[59] - 33.0).abs() < 0.5, "at no smoothing the turn ends at {}, not near 33", none[59]);
}
