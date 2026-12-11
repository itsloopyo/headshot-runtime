// SPDX-License-Identifier: MIT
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
