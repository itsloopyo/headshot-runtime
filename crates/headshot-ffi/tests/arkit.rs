// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The C ABI as an app calls it.

use headshot_ffi::*;

const FRAME_NS: i64 = 16_666_667;
const START_NS: i64 = 5_000_000_000;

fn identity_at([x, y, z]: [f32; 3]) -> [f32; 16] {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0]
}

/// One frame of a face at `face` (ARKit's metres), the camera at the world's origin.
unsafe fn frame(handle: *mut HeadshotArkit, face: [f32; 3], n: i64) -> HeadshotArkitStep {
    let at = START_NS + n * FRAME_NS;
    headshot_arkit_set_device(handle, identity_at([0.0; 3]).as_ptr());
    let raw = headshot_arkit_face_pose(identity_at(face).as_ptr());
    headshot_arkit_step(handle, &raw, at, at)
}

#[test]
fn a_session_is_centred_on_its_first_frame_then_guided_to_a_recenter() {
    unsafe {
        let handle = headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.33);
        assert!(!handle.is_null());

        let first = frame(handle, [0.02, 0.0, 0.4], 0);
        assert_eq!((first.taken, first.taken_reason, first.pending), (HEADSHOT_TAKEN_SILENTLY, HEADSHOT_REASON_NONE, HEADSHOT_REASON_NONE));
        assert!(first.pose.x.abs() < 1e-6 && first.pose.z.abs() < 1e-6, "{:?}", first.pose);
        assert_eq!(headshot_arkit_pending(handle), HEADSHOT_REASON_NONE);

        // The session's own recenter is asked for a second and a half in, and taken once the
        // head has been still through its grace and its hold.
        let (mut asked_at, mut taken_at) = (None, None);
        for n in 1..600 {
            let step = frame(handle, [0.02, 0.0, 0.4], n);
            if asked_at.is_none() && step.pending == HEADSHOT_REASON_TRACKING_START {
                asked_at = Some(n);
            }
            if step.taken == HEADSHOT_TAKEN_FOR_REASON {
                assert_eq!((step.taken_reason, step.pending), (HEADSHOT_REASON_TRACKING_START, HEADSHOT_REASON_NONE));
                taken_at = Some(n);
                break;
            }
        }
        let (asked_s, taken_s) = (asked_at.unwrap() as f64 / 60.0, taken_at.unwrap() as f64 / 60.0);
        assert!((1.5..1.6).contains(&asked_s), "asked {asked_s} s in");
        assert!((taken_s - asked_s - 2.0).abs() < 0.1, "taken {} s after it was asked for", taken_s - asked_s);

        headshot_arkit_free(handle);
    }
}

#[test]
fn a_recenter_asked_for_is_pending_until_taken() {
    unsafe {
        let handle = headshot_arkit_new(HEADSHOT_ENGINE_ONE_EURO, 0.5);
        headshot_arkit_set_session_start_recenter(handle, false);
        frame(handle, [0.0, 0.0, 0.4], 0);

        assert!(headshot_arkit_recenter(handle, HEADSHOT_REASON_MANUAL, START_NS));
        assert_eq!(headshot_arkit_pending(handle), HEADSHOT_REASON_MANUAL);

        // The head a few centimetres over from where the session was centred: once the
        // recenter is taken there, there is the centre.
        let mut taken = false;
        for n in 1..300 {
            let step = frame(handle, [0.05, 0.0, 0.4], n);
            if step.taken == HEADSHOT_TAKEN_FOR_REASON {
                assert_eq!(step.taken_reason, HEADSHOT_REASON_MANUAL);
                assert!(step.pose.x.abs() < 1e-6, "{:?}", step.pose);
                taken = true;
                break;
            }
            assert_eq!(step.pending, HEADSHOT_REASON_MANUAL);
        }
        assert!(taken);
        assert_eq!(headshot_arkit_pending(handle), HEADSHOT_REASON_NONE);

        headshot_arkit_turned(handle, START_NS + 300 * FRAME_NS);
        assert_eq!(headshot_arkit_pending(handle), HEADSHOT_REASON_ROTATION);
        headshot_arkit_free(handle);
    }
}

#[test]
fn a_session_reset_centres_on_the_next_frame() {
    unsafe {
        let handle = headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.33);
        headshot_arkit_set_session_start_recenter(handle, false);
        assert_eq!(frame(handle, [0.0, 0.0, 0.4], 0).taken, HEADSHOT_TAKEN_SILENTLY);
        assert_eq!(frame(handle, [0.0, 0.0, 0.4], 1).taken, HEADSHOT_TAKEN_NO);
        headshot_arkit_session_reset(handle);
        let step = frame(handle, [0.1, 0.0, 0.5], 2);
        assert_eq!(step.taken, HEADSHOT_TAKEN_SILENTLY);
        assert!(step.pose.x.abs() < 1e-6 && step.pose.z.abs() < 1e-6, "{:?}", step.pose);
        headshot_arkit_free(handle);
    }
}

#[test]
fn the_pose_moves_as_the_face_does_on_opentracks_axes() {
    unsafe {
        let handle = headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.0);
        headshot_arkit_set_session_start_recenter(handle, false);
        frame(handle, [0.0, 0.0, 0.4], 0);
        // Three centimetres along ARKit's +x, two up, five along its +z.
        let step = frame(handle, [0.03, 0.02, 0.45], 1);
        assert!((step.pose.x + 3.0).abs() < 1e-4 && (step.pose.y - 2.0).abs() < 1e-4 && (step.pose.z + 5.0).abs() < 1e-4, "{:?}", step.pose);
        assert!(headshot_arkit_set_smoothing(handle, HEADSHOT_ENGINE_ONE_EURO, 0.4));
        headshot_arkit_free(handle);
    }
}

#[test]
fn a_frame_asked_for_is_the_centre_and_no_recenter_follows() {
    unsafe {
        let handle = headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.33);
        headshot_arkit_set_session_start_recenter(handle, false);
        frame(handle, [0.0, 0.0, 0.4], 0);
        headshot_arkit_take_next_frame(handle);
        let step = frame(handle, [0.06, 0.0, 0.4], 1);
        assert_eq!((step.taken, step.pending), (HEADSHOT_TAKEN_SILENTLY, HEADSHOT_REASON_NONE));
        assert!(step.pose.x.abs() < 1e-6, "{:?}", step.pose);
        for n in 2..300 {
            let step = frame(handle, [0.06, 0.0, 0.4], n);
            assert_eq!((step.taken, step.pending), (HEADSHOT_TAKEN_NO, HEADSHOT_REASON_NONE));
        }
        headshot_arkit_free(handle);
    }
}

#[test]
fn filters_set_by_hand_are_the_ones_run() {
    unsafe {
        // The same step through a light and a heavy Accela, by numbers and at one knob.
        let after = |rotation_smoothing: f64| {
            let handle = headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.33);
            headshot_arkit_set_session_start_recenter(handle, false);
            let filters = HeadshotArkitFilters {
                accela_rotation_deadzone: 0.03,
                accela_position_deadzone: 0.02,
                accela_rotation_smoothing: rotation_smoothing,
                accela_position_smoothing: rotation_smoothing,
                one_euro_rot_min_cutoff: 1.2,
                one_euro_rot_beta: 0.1,
                one_euro_pos_min_cutoff: 1.0,
                one_euro_pos_beta: 0.02,
                one_euro_lead_ms: 0.0,
            };
            assert!(headshot_arkit_set_filters(handle, HEADSHOT_ENGINE_ACCELA, 0.33, &filters));
            assert!(!headshot_arkit_set_filters(handle, HEADSHOT_ENGINE_HEADLOCK, 0.33, &filters), "headlock takes no filter numbers");
            assert!(!headshot_arkit_set_filters(handle, 0, 0.33, &filters));
            frame(handle, [0.0, 0.0, 0.4], 0);
            frame(handle, [0.0, 0.0, 0.4], 1);
            let x = frame(handle, [-0.002, 0.0, 0.4], 2).pose.x;
            headshot_arkit_free(handle);
            x
        };
        let (light, heavy) = (after(0.3), after(4.0));
        assert!(heavy > 0.0 && heavy < light && light <= 0.2, "two millimetres, a frame on: {light} lightly, {heavy} heavily");
    }
}

#[test]
fn codes_that_are_not_engines_or_reasons_are_refused() {
    unsafe {
        assert!(headshot_arkit_new(0, 0.5).is_null());
        assert!(headshot_arkit_new(4, 0.5).is_null());
        let handle = headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.5);
        assert!(!headshot_arkit_set_smoothing(handle, 9, 0.5));
        assert!(!headshot_arkit_recenter(handle, HEADSHOT_REASON_NONE, START_NS));
        assert!(!headshot_arkit_recenter(handle, 8, START_NS));
        assert_eq!(headshot_arkit_pending(handle), HEADSHOT_REASON_NONE);
        headshot_arkit_free(handle);
    }
}

#[test]
fn the_header_declares_what_the_library_gives() {
    let header = include_str!("../include/headshot.h");
    let source = include_str!("../src/lib.rs");
    let mut functions = 0;
    for line in source.lines().filter(|l| l.starts_with("pub ") && l.contains("extern \"C\" fn ")) {
        let name = line.split("fn ").nth(1).unwrap().split('(').next().unwrap();
        assert!(header.contains(&format!("{name}(")), "headshot.h does not declare {name}");
        functions += 1;
    }
    assert_eq!(functions, 35);
    for line in source.lines().filter(|l| l.starts_with("pub const HEADSHOT_")) {
        let (name, value) = line.trim_start_matches("pub const ").trim_end_matches(';').split_once(": i32 = ").unwrap();
        assert!(header.contains(&format!("#define {name} {value}\n")), "headshot.h does not define {name} as {value}");
    }
}

/// An app's filter numbers come from its settings: one that is NaN, infinite or below 0 is refused, not carried in
/// the filters on every pose after.
#[test]
fn filter_numbers_that_are_not_finite_and_0_or_more_are_refused() {
    let good = HeadshotArkitFilters {
        accela_rotation_deadzone: 0.03,
        accela_position_deadzone: 0.02,
        accela_rotation_smoothing: 1.0,
        accela_position_smoothing: 1.0,
        one_euro_rot_min_cutoff: 1.2,
        one_euro_rot_beta: 0.1,
        one_euro_pos_min_cutoff: 1.0,
        one_euro_pos_beta: 0.02,
        one_euro_lead_ms: 0.0,
    };
    let fields: [fn(&mut HeadshotArkitFilters) -> &mut f64; 9] = [
        |f| &mut f.accela_rotation_deadzone,
        |f| &mut f.accela_position_deadzone,
        |f| &mut f.accela_rotation_smoothing,
        |f| &mut f.accela_position_smoothing,
        |f| &mut f.one_euro_rot_min_cutoff,
        |f| &mut f.one_euro_rot_beta,
        |f| &mut f.one_euro_pos_min_cutoff,
        |f| &mut f.one_euro_pos_beta,
        |f| &mut f.one_euro_lead_ms,
    ];
    unsafe {
        let handle = headshot_arkit_new(HEADSHOT_ENGINE_ONE_EURO, 0.5);
        headshot_arkit_set_session_start_recenter(handle, false);
        frame(handle, [0.0, 0.0, 0.4], 0);
        for (k, field) in fields.iter().enumerate() {
            for bad in [f64::NAN, f64::INFINITY, -0.5] {
                let mut filters = good;
                *field(&mut filters) = bad;
                assert!(!headshot_arkit_set_filters(handle, HEADSHOT_ENGINE_ONE_EURO, 0.5, &filters), "field {k} at {bad}");
            }
        }
        for n in 1..10 {
            let pose = frame(handle, [0.01, 0.0, 0.4], n).pose;
            assert!(pose.x.is_finite() && pose.yaw.is_finite(), "frame {n}: {pose:?}");
        }
        assert!(headshot_arkit_set_filters(handle, HEADSHOT_ENGINE_ONE_EURO, 0.5, &good));
        for knob in [f64::NAN, f64::INFINITY] {
            assert!(!headshot_arkit_set_filters(handle, HEADSHOT_ENGINE_ONE_EURO, knob, &good), "knob {knob}");
        }
        let still_rot = HeadshotArkitFilters { one_euro_rot_min_cutoff: 0.0, one_euro_rot_beta: 0.0, ..good };
        let still_pos = HeadshotArkitFilters { one_euro_pos_min_cutoff: 0.0, one_euro_pos_beta: 0.0, ..good };
        assert!(!headshot_arkit_set_filters(handle, HEADSHOT_ENGINE_ONE_EURO, 0.5, &still_rot), "a One Euro that never moves");
        assert!(!headshot_arkit_set_filters(handle, HEADSHOT_ENGINE_ONE_EURO, 0.5, &still_pos), "a One Euro that never moves");
        assert!(headshot_arkit_set_filters(handle, HEADSHOT_ENGINE_ONE_EURO, 0.5, &HeadshotArkitFilters { one_euro_rot_min_cutoff: 0.0, ..good }), "a beta alone still moves it");
        headshot_arkit_free(handle);
    }
}

#[test]
fn a_knob_that_is_not_finite_is_refused() {
    unsafe {
        assert!(headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, f64::NAN).is_null());
        assert!(headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, f64::INFINITY).is_null());
        let handle = headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.5);
        assert!(!headshot_arkit_set_smoothing(handle, HEADSHOT_ENGINE_ACCELA, f64::NAN));
        assert!(headshot_arkit_set_smoothing(handle, HEADSHOT_ENGINE_ACCELA, 0.0));
        headshot_arkit_free(handle);
    }
}

fn default_smoothing() -> HeadshotSmoothing {
    let mut s = HeadshotSmoothing { engine: 0, knob: -1.0, moves: -1.0, after_engine: 0, after_headlock: -1.0 };
    unsafe { headshot_default_smoothing(&mut s) };
    s
}

#[test]
fn the_default_smoothing_is_the_runtime_s() {
    let w = headshot::output::WEBCAM_SMOOTHING;
    let after_engine = match w.after_engine {
        headshot::smoothing::Engine::Accela => HEADSHOT_ENGINE_ACCELA,
        headshot::smoothing::Engine::OneEuro => HEADSHOT_ENGINE_ONE_EURO,
        other => panic!("the filter after Headlock is Accela or One Euro, not {other:?}"),
    };
    assert_eq!(default_smoothing(), HeadshotSmoothing { engine: HEADSHOT_ENGINE_HEADLOCK, knob: w.knob, moves: w.moves, after_engine, after_headlock: w.after_headlock });
}

/// A face that turns, stops and sits with a little noise on it, for 3 s, through `handle`.
unsafe fn turn_and_stop(handle: *mut HeadshotArkit) -> Vec<HeadshotPose> {
    headshot_arkit_set_session_start_recenter(handle, false);
    let poses = (0..180)
        .map(|n| {
            let wobble = if n % 2 == 0 { 0.0005 } else { -0.0005 };
            let x = if n < 60 { n as f32 * 0.001 } else { 0.06 + wobble };
            frame(handle, [x, 0.0, -0.5], n).pose
        })
        .collect();
    headshot_arkit_free(handle);
    poses
}

#[test]
fn nothing_asked_and_the_default_smoothing_asked_smooth_alike() {
    let d = default_smoothing();
    unsafe {
        let untouched = turn_and_stop(headshot_arkit_new(d.engine, d.knob));
        let set = headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.9);
        assert!(headshot_arkit_set_all_smoothing(set, &d));
        // (A new engine starts its filters again, as a new handle's do.)
        assert_eq!(untouched, turn_and_stop(set));
        let after_one_euro = headshot_arkit_new(HEADSHOT_ENGINE_ONE_EURO, 0.9);
        assert!(headshot_arkit_set_smoothing(after_one_euro, HEADSHOT_ENGINE_HEADLOCK, d.knob));
        assert_eq!(untouched, turn_and_stop(after_one_euro));
    }
}

#[test]
fn smoothing_settings_out_of_range_are_refused() {
    let d = default_smoothing();
    unsafe {
        let handle = headshot_arkit_new(d.engine, d.knob);
        for bad in [
            HeadshotSmoothing { engine: 9, ..d },
            HeadshotSmoothing { after_engine: HEADSHOT_ENGINE_HEADLOCK, ..d },
            HeadshotSmoothing { after_engine: 0, ..d },
            HeadshotSmoothing { knob: 1.5, ..d },
            HeadshotSmoothing { moves: f64::NAN, ..d },
            HeadshotSmoothing { after_headlock: -0.1, ..d },
        ] {
            assert!(!headshot_arkit_set_all_smoothing(handle, &bad), "{bad:?}");
        }
        assert!(headshot_arkit_set_all_smoothing(handle, &HeadshotSmoothing { after_engine: HEADSHOT_ENGINE_ACCELA, ..d }));
        headshot_arkit_free(handle);
    }
}

fn filters_for(knob: f64, vision: bool) -> Option<HeadshotArkitFilters> {
    let mut out = HeadshotArkitFilters {
        accela_rotation_deadzone: -1.0,
        accela_position_deadzone: -1.0,
        accela_rotation_smoothing: -1.0,
        accela_position_smoothing: -1.0,
        one_euro_rot_min_cutoff: -1.0,
        one_euro_rot_beta: -1.0,
        one_euro_pos_min_cutoff: -1.0,
        one_euro_pos_beta: -1.0,
        one_euro_lead_ms: -1.0,
    };
    unsafe { headshot_arkit_filters_for(knob, vision, &mut out) }.then_some(out)
}

#[test]
fn the_filters_for_a_knob_are_those_the_knob_sets() {
    for (knob, vision) in [(0.0, false), (0.5, false), (0.33, true), (1.0, true)] {
        let f = filters_for(knob, vision).unwrap();
        let p = if vision { headshot::smoothing::SmoothingParams::vision(knob) } else { headshot::smoothing::SmoothingParams::arkit(knob) };
        assert_eq!(
            [f.accela_rotation_deadzone, f.accela_position_deadzone, f.accela_rotation_smoothing, f.accela_position_smoothing, f.one_euro_rot_min_cutoff, f.one_euro_rot_beta, f.one_euro_pos_min_cutoff, f.one_euro_pos_beta],
            [p.accela_rotation_deadzone, p.accela_position_deadzone, p.accela_rotation_smoothing, p.accela_position_smoothing, p.one_euro_rot_min_cutoff, p.one_euro_rot_beta, p.one_euro_pos_min_cutoff, p.one_euro_pos_beta]
        );
        assert_eq!(f.one_euro_lead_ms, headshot::smoothing::ARKIT_ONE_EURO_LEAD_S * 1000.0);
    }
    assert!(filters_for(f64::NAN, false).is_none());
    assert!(filters_for(f64::INFINITY, true).is_none());

    // Those set by hand are taken back as they are.
    unsafe {
        let handle = headshot_arkit_new(HEADSHOT_ENGINE_ONE_EURO, 0.33);
        let f = filters_for(0.33, true).unwrap();
        assert!(headshot_arkit_set_filters(handle, HEADSHOT_ENGINE_ONE_EURO, 0.33, &f));
        headshot_arkit_free(handle);
    }
}

/// headcam-ios's Settings.applySmoothing before it moved here (30a2180): Accela's smoothing on
/// ridges through 3.0 and 3.4 on a device with no TrueDepth camera, scaled as about 1.4 and 1.6.
#[test]
fn vision_s_filters_are_headcam_ios_s() {
    let ridge = |t: f64, lo: f64, mid: f64, hi: f64| if t <= 0.5 { (lo.ln() + (mid.ln() - lo.ln()) * (t / 0.5)).exp() } else { (mid.ln() + (hi.ln() - mid.ln()) * ((t - 0.5) / 0.5)).exp() };
    for t in [0.0, 0.2, 0.33, 0.5, 0.8, 1.0] {
        let (v, a) = (filters_for(t, true).unwrap(), filters_for(t, false).unwrap());
        let close = |x: f64, y: f64| (x - y).abs() < 1e-12 * y.max(1.0);
        assert!(close(v.accela_rotation_smoothing, ridge(t, 3.0 * (0.3 / 1.4), 3.0, 3.0 * (4.0 / 1.4))), "{t}");
        assert!(close(v.accela_position_smoothing, ridge(t, 3.4 * (0.3 / 1.6), 3.4, 3.4 * (4.0 / 1.6))), "{t}");
        assert!(close(a.accela_rotation_smoothing, ridge(t, 0.3, 1.4, 4.0)), "{t}");
        assert_eq!(
            (v.accela_rotation_deadzone, v.accela_position_deadzone, v.one_euro_rot_min_cutoff, v.one_euro_rot_beta, v.one_euro_pos_min_cutoff, v.one_euro_pos_beta, v.one_euro_lead_ms),
            (a.accela_rotation_deadzone, a.accela_position_deadzone, a.one_euro_rot_min_cutoff, a.one_euro_rot_beta, a.one_euro_pos_min_cutoff, a.one_euro_pos_beta, a.one_euro_lead_ms)
        );
    }
}

#[test]
fn a_head_that_is_not_finite_is_handed_back_and_taken_by_nothing() {
    unsafe {
        let handle = headshot_arkit_new(HEADSHOT_ENGINE_ACCELA, 0.33);
        frame(handle, [0.02, 0.0, 0.4], 0);
        let mut bad = headshot_arkit_face_pose(identity_at([0.02, 0.0, 0.4]).as_ptr());
        bad.x = f64::NAN;
        let step = headshot_arkit_step(handle, &bad, START_NS + FRAME_NS, START_NS + FRAME_NS);
        assert!(step.pose.x.is_nan() && step.taken == HEADSHOT_TAKEN_NO, "{step:?}");
        let after = frame(handle, [0.02, 0.0, 0.4], 2);
        assert!(after.pose.x.abs() < 1e-6 && after.pose.qw.is_finite(), "the filters and the centre never took the NaN: {:?}", after.pose);
        headshot_arkit_free(handle);
    }
}

#[test]
fn an_engine_s_label_is_the_runtime_s() {
    use headshot::smoothing::Engine;
    for (code, engine) in [(HEADSHOT_ENGINE_ACCELA, Engine::Accela), (HEADSHOT_ENGINE_ONE_EURO, Engine::OneEuro), (HEADSHOT_ENGINE_HEADLOCK, Engine::Headlock)] {
        let label = unsafe { std::ffi::CStr::from_ptr(headshot_engine_label(code)) };
        assert_eq!(label.to_str(), Ok(engine.label()));
    }
    assert!(headshot_engine_label(0).is_null());
}
