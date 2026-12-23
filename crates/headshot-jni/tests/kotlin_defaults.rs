// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The Kotlin bridge's Smoothing() is the runtime's WEBCAM_SMOOTHING: an app that builds its
//! settings from it gets the tracker's own defaults, with no native library loaded.

use headshot::output::WEBCAM_SMOOTHING;
use headshot::smoothing::Engine;

const KOTLIN: &str = include_str!("../../../android/kotlin/com/itsloopyo/headshot/HeadshotTracker.kt");

/// The default after `val <name>: <Type> = ` in the Smoothing data class.
fn default_of(name: &str) -> &'static str {
    let class = &KOTLIN[KOTLIN.find("data class Smoothing(").expect("HeadshotTracker.kt has a Smoothing data class")..];
    let class = &class[..class.find(')').expect("the Smoothing class's parameters close")];
    let field = format!("val {name}: ");
    let at = class.find(&field).unwrap_or_else(|| panic!("Smoothing has no {name}"));
    let rest = &class[at + field.len()..];
    let value = &rest[rest.find("= ").unwrap_or_else(|| panic!("Smoothing's {name} has no default")) + 2..];
    value[..value.find(',').unwrap_or_else(|| panic!("Smoothing's {name} ends in a comma"))].trim()
}

fn kotlin_engine(e: Engine) -> &'static str {
    match e {
        Engine::Off => "Engine.OFF",
        Engine::Accela => "Engine.ACCELA",
        Engine::OneEuro => "Engine.ONE_EURO",
        Engine::Steady => "Engine.STEADY",
        Engine::Headlock => "Engine.HEADLOCK",
    }
}

fn kotlin_after(e: Engine) -> &'static str {
    match e {
        Engine::OneEuro => "AfterHeadlock.ONE_EURO",
        Engine::Accela => "AfterHeadlock.ACCELA",
        other => panic!("{other:?} does not run after Headlock"),
    }
}

#[test]
fn the_kotlin_smoothing_defaults_are_the_runtime_s() {
    let w = WEBCAM_SMOOTHING;
    assert_eq!(default_of("engine"), kotlin_engine(w.engine));
    assert_eq!(default_of("knob").parse::<f64>().unwrap(), w.knob);
    assert_eq!(default_of("moves").parse::<f64>().unwrap(), w.moves);
    assert_eq!(default_of("afterHeadlock").parse::<f64>().unwrap(), w.after_headlock);
    assert_eq!(default_of("afterHeadlockEngine"), kotlin_after(w.after_engine));
}

#[test]
fn the_kotlin_engine_labels_are_the_runtime_s() {
    for name in ["off", "accela", "one-euro", "steady", "headlock"] {
        let label = Engine::from_name(name).unwrap().label();
        assert!(KOTLIN.contains(&format!("(\"{name}\", \"{label}\")")), "{name} is {label}");
    }
}

const SMOOTHER: &str = include_str!("../../../android/kotlin/com/itsloopyo/headshot/HeadshotSmoother.kt");

/// What follows `<declaration> = ` in `source`, to the line's end.
fn value_of(source: &'static str, declaration: &str) -> &'static str {
    let field = format!("{declaration} = ");
    let at = source.find(&field).unwrap_or_else(|| panic!("no {declaration}"));
    let rest = &source[at + field.len()..];
    rest[..rest.find('\n').unwrap()].trim()
}

#[test]
fn the_kotlin_smoother_and_field_of_view_defaults_are_the_runtime_s() {
    // (headshot-jni's smoother runs One Euro at DEFAULT_KNOB until told otherwise: its own test.)
    assert_eq!(value_of(SMOOTHER, "val DEFAULT_ENGINE"), format!("HeadshotTracker.{}", kotlin_engine(Engine::OneEuro)));
    assert_eq!(value_of(SMOOTHER, "const val DEFAULT_KNOB").parse::<f64>().unwrap(), headshot::smoothing::DEFAULT_KNOB);
    assert_eq!(value_of(KOTLIN, "const val DEFAULT_FOV_DEG").parse::<f64>().unwrap(), headshot::tracker::DEFAULT_FOV_DEG);
}

const RESPONSE: &str = include_str!("../../../android/kotlin/com/itsloopyo/headshot/HeadshotResponse.kt");

#[test]
fn the_kotlin_response_curve_s_numbers_are_the_runtime_s() {
    use headshot_jni::response::{side_fault, CURVE_VALUES, KIND_POSITION, KIND_ROTATION, LIMITS_VALUES, SIDE_NEG, SIDE_POS};
    assert_eq!(value_of(RESPONSE, "const val MAX_POINTS").parse::<usize>().unwrap(), headshot::response::MAX_POINTS);
    assert_eq!(value_of(RESPONSE, "const val CURVE_VALUES").parse::<usize>().unwrap(), CURVE_VALUES);
    assert_eq!(value_of(RESPONSE, "const val LIMITS_VALUES").parse::<usize>().unwrap(), LIMITS_VALUES);
    for (name, wire) in [("ROTATION", KIND_ROTATION), ("POSITION", KIND_POSITION), ("NEG", SIDE_NEG), ("POS", SIDE_POS)] {
        assert!(RESPONSE.contains(&format!("    {name}({wire})")), "{name} is {wire}");
    }
    // Kotlin reads a fault's number as its place in the Fault enum, counted from 1.
    let faults = &RESPONSE[RESPONSE.find("enum class Fault {").expect("HeadshotResponse.kt has a Fault enum")..];
    let faults: Vec<&str> = faults[..faults.find('}').unwrap()].lines().skip(1).map(|line| line.trim().trim_end_matches(',')).filter(|line| !line.is_empty()).collect();
    assert_eq!(faults, ["TOO_MANY_POINTS", "NOT_FINITE", "X_NOT_INCREASING", "Y_NOT_POSITIVE", "Y_DECREASING"]);
    let six = [1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 5.0, 5.0, 6.0, 6.0];
    for (place, side) in [&six[..], &[f64::NAN, 1.0], &[0.0, 1.0], &[1.0, 0.0], &[1.0, 2.0, 2.0, 1.0]].into_iter().enumerate() {
        assert_eq!(side_fault(side), Ok(place as i32 + 1), "{}", faults[place]);
    }
}

#[test]
fn the_kotlin_axes_and_presets_are_the_runtime_s() {
    use headshot::response::{Axis, Kind, Preset};
    /// The constants of `enum class <name>(` in HeadshotResponse.kt, in order, as they are written.
    fn constants(name: &str) -> Vec<&'static str> {
        let body = &RESPONSE[RESPONSE.find(&format!("enum class {name}(")).unwrap_or_else(|| panic!("no {name} enum"))..];
        let body = &body[body.find('{').unwrap() + 1..];
        body.lines()
            .map(str::trim)
            .take_while(|line| !line.starts_with("fun ") && *line != "}")
            .filter(|line| line.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && line.contains('('))
            .map(|line| line.trim_end_matches([',', ';']))
            .collect()
    }
    let axes: Vec<String> = Axis::ALL.iter().map(|axis| format!("{}({}, Kind.{})", format!("{axis:?}").to_uppercase(), axis.index(), if axis.kind() == Kind::Rotation { "ROTATION" } else { "POSITION" })).collect();
    assert_eq!(constants("Axis"), axes);
    let presets: Vec<String> = Preset::ALL.iter().enumerate().map(|(place, preset)| format!("{}({place}, \"{}\")", preset.id().to_uppercase().replace('-', "_"), preset.id())).collect();
    assert_eq!(constants("Preset"), presets);
    assert_eq!(presets, ["EVEN(0, \"even\")", "COCKPIT(1, \"cockpit\")", "LOOK_BEHIND(2, \"look-behind\")"]);
}
