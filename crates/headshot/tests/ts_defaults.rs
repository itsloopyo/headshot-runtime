// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The npm package's DEFAULT_SMOOTHING is the runtime's WEBCAM_SMOOTHING: what an app reads as
//! the default is what the tracker runs when it is given none.

use headshot::output::WEBCAM_SMOOTHING;
use headshot::smoothing::Engine;

const INDEX: &str = include_str!("../../../packages/headshot/src/index.ts");

/// The value after `<name>: ` in DEFAULT_SMOOTHING's object, quotes taken off.
fn default_of(name: &str) -> &'static str {
    let object = &INDEX[INDEX.find("export const DEFAULT_SMOOTHING").expect("index.ts exports DEFAULT_SMOOTHING")..];
    const OPEN: &str = "Object.freeze({";
    let object = &object[object.find(OPEN).expect("DEFAULT_SMOOTHING is a frozen object") + OPEN.len()..];
    let object = &object[..object.find('}').expect("DEFAULT_SMOOTHING's object closes")];
    let field = format!("{name}: ");
    let rest = &object[object.find(&field).unwrap_or_else(|| panic!("DEFAULT_SMOOTHING has no {name}")) + field.len()..];
    rest[..rest.find(',').unwrap_or(rest.len())].trim().trim_matches('\'')
}

#[test]
fn the_package_s_default_smoothing_is_the_runtime_s() {
    let w = WEBCAM_SMOOTHING;
    assert_eq!(Engine::from_name(default_of("filter")), Ok(w.engine));
    assert_eq!(default_of("amount").parse::<f64>().unwrap(), w.knob);
    assert_eq!(default_of("headlockMoves").parse::<f64>().unwrap(), w.moves);
    assert_eq!(default_of("afterHeadlock").parse::<f64>().unwrap(), w.after_headlock);
    assert_eq!(Engine::after_headlock_from_name(Some(default_of("afterHeadlockFilter"))), Ok(w.after_engine));
}

#[test]
fn the_package_s_filter_labels_are_the_runtime_s() {
    let checks = include_str!("../../../packages/headshot/src/checks.ts");
    for (name, shown) in [("headlock", "headlock"), ("one-euro", "'one-euro'"), ("accela", "accela"), ("steady", "steady"), ("off", "off")] {
        let label = Engine::from_name(name).unwrap().label();
        assert!(checks.contains(&format!("{shown}: '{label}'")), "{name} is {label}");
    }
}

#[test]
fn headlock_goes_by_its_old_name_too() {
    assert_eq!(Engine::from_name("hold"), Ok(Engine::Headlock));
    assert_eq!(serde_json::from_str::<Engine>("\"hold\"").unwrap(), Engine::Headlock);
}

/// What follows `<declaration> = ` in `source`, to the `;`.
fn value_of(source: &'static str, declaration: &str) -> &'static str {
    let field = format!("{declaration} = ");
    let rest = &source[source.find(&field).unwrap_or_else(|| panic!("no {declaration}")) + field.len()..];
    rest[..rest.find(';').unwrap()].trim().trim_matches('\'')
}

#[test]
fn the_package_s_other_defaults_are_the_runtime_s() {
    const CHECKS: &str = include_str!("../../../packages/headshot/src/checks.ts");
    assert_eq!(value_of(INDEX, "export const DEFAULT_FOV_DEG").parse::<f64>().unwrap(), headshot::tracker::DEFAULT_FOV_DEG);
    assert_eq!(headshot::tracker::PoseReads::from_name(value_of(CHECKS, "export const DEFAULT_POSE_READS: PoseReads")), Some(headshot::tracker::PoseReads::default()));
}
