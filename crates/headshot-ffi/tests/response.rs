// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The response curves' C ABI as an app calls it.

use std::mem::{offset_of, size_of};

use std::ffi::CStr;

use headshot::response::{Axis, Curve, Kind, Point, Points, Preset, Side};
use headshot_ffi::*;

const R: i32 = HEADSHOT_RESPONSE_ROTATION;
const P: i32 = HEADSHOT_RESPONSE_POSITION;
const NEG: i32 = HEADSHOT_RESPONSE_NEG;
const POS: i32 = HEADSHOT_RESPONSE_POS;

fn p(x: f64, y: f64) -> HeadshotResponsePoint {
    HeadshotResponsePoint { x, y }
}

fn make(linked: bool, pos: &[HeadshotResponsePoint], neg: &[HeadshotResponsePoint]) -> HeadshotResponseCurve {
    let mut out = headshot_response_identity();
    assert!(unsafe { headshot_response_make(linked, pos.as_ptr(), pos.len(), neg.as_ptr(), neg.len(), &mut out) });
    out
}

fn stored(curve: &HeadshotResponseCurve, side: i32) -> Vec<HeadshotResponsePoint> {
    let mut out = [p(0.0, 0.0); HEADSHOT_RESPONSE_MAX_POINTS];
    let count = unsafe { headshot_response_stored(curve, side, out.as_mut_ptr()) };
    out[..usize::try_from(count).expect("a side")].to_vec()
}

fn core(curve: &HeadshotResponseCurve) -> Curve {
    Curve { linked: curve.linked, pos: Points::from_stored(&stored(curve, POS)).unwrap(), neg: Points::from_stored(&stored(curve, NEG)).unwrap() }
}

#[test]
fn the_structs_are_laid_out_as_the_header_declares_them() {
    assert_eq!(size_of::<HeadshotResponsePoint>(), 16);
    assert_eq!((offset_of!(HeadshotResponsePoint, x), offset_of!(HeadshotResponsePoint, y)), (0, 8));
    assert_eq!(size_of::<HeadshotResponseCurve>(), 176);
    assert_eq!(offset_of!(HeadshotResponseCurve, linked), 0);
    assert_eq!(offset_of!(HeadshotResponseCurve, pos_count), 4);
    assert_eq!(offset_of!(HeadshotResponseCurve, neg_count), 8);
    assert_eq!(offset_of!(HeadshotResponseCurve, pos), 16);
    assert_eq!(offset_of!(HeadshotResponseCurve, neg), 96);
    assert_eq!(size_of::<HeadshotResponseLimits>(), 56);
}

#[test]
fn the_header_s_numbers_are_the_library_s() {
    let header = include_str!("../include/headshot.h");
    for (name, value) in [
        ("HEADSHOT_RESPONSE_MAX_POINTS", HEADSHOT_RESPONSE_MAX_POINTS as i32),
        ("HEADSHOT_RESPONSE_ROTATION", HEADSHOT_RESPONSE_ROTATION),
        ("HEADSHOT_RESPONSE_POSITION", HEADSHOT_RESPONSE_POSITION),
        ("HEADSHOT_RESPONSE_NEG", HEADSHOT_RESPONSE_NEG),
        ("HEADSHOT_RESPONSE_POS", HEADSHOT_RESPONSE_POS),
        ("HEADSHOT_RESPONSE_AXIS_YAW", HEADSHOT_RESPONSE_AXIS_YAW),
        ("HEADSHOT_RESPONSE_AXIS_PITCH", HEADSHOT_RESPONSE_AXIS_PITCH),
        ("HEADSHOT_RESPONSE_AXIS_ROLL", HEADSHOT_RESPONSE_AXIS_ROLL),
        ("HEADSHOT_RESPONSE_AXIS_X", HEADSHOT_RESPONSE_AXIS_X),
        ("HEADSHOT_RESPONSE_AXIS_Y", HEADSHOT_RESPONSE_AXIS_Y),
        ("HEADSHOT_RESPONSE_AXIS_Z", HEADSHOT_RESPONSE_AXIS_Z),
        ("HEADSHOT_RESPONSE_AXES", HEADSHOT_RESPONSE_AXES as i32),
        ("HEADSHOT_RESPONSE_VALID", HEADSHOT_RESPONSE_VALID),
        ("HEADSHOT_RESPONSE_TOO_MANY_POINTS", HEADSHOT_RESPONSE_TOO_MANY_POINTS),
        ("HEADSHOT_RESPONSE_NOT_FINITE", HEADSHOT_RESPONSE_NOT_FINITE),
        ("HEADSHOT_RESPONSE_X_NOT_INCREASING", HEADSHOT_RESPONSE_X_NOT_INCREASING),
        ("HEADSHOT_RESPONSE_Y_NOT_POSITIVE", HEADSHOT_RESPONSE_Y_NOT_POSITIVE),
        ("HEADSHOT_RESPONSE_Y_DECREASING", HEADSHOT_RESPONSE_Y_DECREASING),
    ] {
        assert!(header.contains(&format!("#define {name} {value}\n")), "{name} is {value}");
    }
}

#[test]
fn the_identity_is_linked_with_no_points_and_gives_its_input_back() {
    let curve = headshot_response_identity();
    assert!(curve.linked);
    assert_eq!((curve.pos_count, curve.neg_count), (0, 0));
    for v in [0.0, -0.0, 0.3, -12.345, 180.0] {
        assert_eq!(unsafe { headshot_response_respond(&curve, v) }.to_bits(), v.to_bits());
    }
}

#[test]
fn a_curve_goes_in_and_out_of_arrays() {
    let curve = make(false, &[p(10.0, 5.0), p(30.0, 120.0)], &[p(25.0, 75.0)]);
    assert!(!curve.linked);
    assert_eq!(stored(&curve, POS), [p(10.0, 5.0), p(30.0, 120.0)]);
    assert_eq!(stored(&curve, NEG), [p(25.0, 75.0)]);
    let linked = make(true, &[p(20.0, 40.0)], &[p(25.0, 75.0)]);
    assert_eq!(stored(&linked, NEG), [p(25.0, 75.0)]);

    let six = [p(1.0, 1.0); 6];
    let mut out = curve;
    assert!(!unsafe { headshot_response_make(true, six.as_ptr(), 6, std::ptr::null(), 0, &mut out) });
    assert_eq!(out, curve);
    assert!(unsafe { headshot_response_make(true, std::ptr::null(), 0, std::ptr::null(), 0, &mut out) });
    assert_eq!(out, headshot_response_identity());
    assert_eq!(unsafe { headshot_response_stored(&curve, 2, [p(0.0, 0.0); 5].as_mut_ptr()) }, -1);
}

#[test]
fn respond_is_the_crate_s() {
    let curve = make(false, &[p(20.0, 40.0)], &[p(8.0, 4.0), p(25.0, 75.0)]);
    let same = core(&curve);
    for v in [-60.0, -25.0, -12.5, -3.0, 0.0, 3.0, 19.999, 20.0, 44.0] {
        assert_eq!(unsafe { headshot_response_respond(&curve, v) }, same.respond(v));
    }
}

#[test]
fn a_stored_side_is_checked() {
    let fault = |points: &[HeadshotResponsePoint]| unsafe { headshot_response_side_fault(points.as_ptr(), points.len()) };
    assert_eq!(fault(&[]), HEADSHOT_RESPONSE_VALID);
    assert_eq!(unsafe { headshot_response_side_fault(std::ptr::null(), 0) }, HEADSHOT_RESPONSE_VALID);
    assert_eq!(fault(&[p(10.0, 5.0), p(30.0, 120.0)]), HEADSHOT_RESPONSE_VALID);
    assert_eq!(fault(&[p(1.0, 1.0), p(2.0, 2.0), p(3.0, 3.0), p(4.0, 4.0), p(5.0, 5.0), p(6.0, 6.0)]), HEADSHOT_RESPONSE_TOO_MANY_POINTS);
    assert_eq!(fault(&[p(f64::NAN, 5.0)]), HEADSHOT_RESPONSE_NOT_FINITE);
    assert_eq!(fault(&[p(10.0, 5.0), p(10.0, 6.0)]), HEADSHOT_RESPONSE_X_NOT_INCREASING);
    assert_eq!(fault(&[p(10.0, 0.0)]), HEADSHOT_RESPONSE_Y_NOT_POSITIVE);
    assert_eq!(fault(&[p(10.0, 5.0), p(20.0, 4.0)]), HEADSHOT_RESPONSE_Y_DECREASING);
}

#[test]
fn the_limits_are_the_crate_s() {
    for (code, kind) in [(R, Kind::Rotation), (P, Kind::Position)] {
        let mut out = HeadshotResponseLimits { input: 0.0, output: 0.0, spacing: 0.0, single_point_min: 0.0, default_handle: 0.0, measure_min: 0.0, min_output: 0.0 };
        assert!(unsafe { headshot_response_limits(code, &mut out) });
        let l = kind.limits();
        assert_eq!((out.input, out.output, out.spacing, out.single_point_min, out.default_handle, out.measure_min, out.min_output), (l.input, l.output, l.spacing, l.single_point_min, l.default_handle, l.measure_min, l.min_output));
        assert!(!unsafe { headshot_response_limits(2, &mut out) });
    }
}

#[test]
fn the_handles_are_the_side_s_points_or_one_on_the_line() {
    let mut out = [p(0.0, 0.0); HEADSHOT_RESPONSE_MAX_POINTS];
    let even = headshot_response_identity();
    assert_eq!(unsafe { headshot_response_handles(&even, R, NEG, out.as_mut_ptr()) }, 1);
    assert_eq!(out[0], p(30.0, 30.0));
    assert_eq!(unsafe { headshot_response_handles(&even, P, POS, out.as_mut_ptr()) }, 1);
    assert_eq!(out[0], p(10.0, 10.0));
    let curve = make(true, &[p(10.0, 5.0), p(30.0, 120.0)], &[]);
    assert_eq!(unsafe { headshot_response_handles(&curve, R, NEG, out.as_mut_ptr()) }, 2);
    assert_eq!(out[..2], [p(10.0, 5.0), p(30.0, 120.0)]);
    assert_eq!(unsafe { headshot_response_handles(&curve, 7, NEG, out.as_mut_ptr()) }, -1);
    assert_eq!(unsafe { headshot_response_handles(&curve, R, -1, out.as_mut_ptr()) }, -1);
}

#[test]
fn each_edit_is_the_crate_s_and_is_written_in_place() {
    let start = make(false, &[p(10.0, 5.0), p(20.0, 40.0), p(30.0, 120.0)], &[p(25.0, 75.0)]);
    let was = core(&start);
    unsafe {
        let mut c = start;
        assert!(headshot_response_move_point(&mut c, R, POS, 1, 26.0, 200.0, 2.0));
        assert_eq!(core(&c), was.move_point(Kind::Rotation, Side::Pos, 1, Some(26.0), Some(200.0), 2.0));

        let mut c = start;
        assert!(headshot_response_move_point(&mut c, R, POS, 1, f64::NAN, 60.0, 2.0));
        assert_eq!(core(&c), was.move_point(Kind::Rotation, Side::Pos, 1, None, Some(60.0), 2.0));

        let mut c = start;
        assert!(headshot_response_move_point(&mut c, R, POS, 1, 15.0, f64::NAN, f64::NAN));
        assert_eq!(core(&c), was.move_point(Kind::Rotation, Side::Pos, 1, Some(15.0), None, 1.0));

        let mut c = start;
        assert!(headshot_response_set_reach(&mut c, R, NEG, 40.0));
        assert_eq!(core(&c), was.set_reach(Kind::Rotation, Side::Neg, 40.0));

        let mut c = start;
        assert!(headshot_response_set_look(&mut c, R, NEG, 150.0, 1.5));
        assert_eq!(core(&c), was.set_look(Kind::Rotation, Side::Neg, 150.0, 1.5));

        let mut c = start;
        assert!(headshot_response_set_linked(&mut c, true));
        assert_eq!(core(&c), was.set_linked(true));

        let mut c = make(true, &[p(20.0, 40.0)], &[]);
        assert!(headshot_response_set_linked(&mut c, false));
        assert_eq!((stored(&c, NEG), c.linked), (vec![p(20.0, 40.0)], false));

        let mut c = start;
        assert!(headshot_response_make_even(&mut c, POS));
        assert_eq!(core(&c), was.make_even(Side::Pos));

        let mut c = start;
        assert!(headshot_response_look_preset(&mut c, R, POS, 150.0, 2.5));
        assert_eq!(core(&c), was.look_preset(Kind::Rotation, Side::Pos, 150.0, 2.5));

        let mut c = start;
        assert!(headshot_response_can_add_point(&c, R, POS));
        assert_eq!(headshot_response_add_point(&mut c, R, POS), 0);
        assert_eq!(core(&c), was.add_point(Kind::Rotation, Side::Pos).unwrap().0);

        let mut c = start;
        assert!(headshot_response_can_remove_point(&c, POS));
        assert_eq!(headshot_response_remove_point(&mut c, POS, 0), 1);
        assert_eq!(core(&c), was.remove_point(Side::Pos, 0).unwrap().0);

        let mut c = start;
        assert!(headshot_response_measure_both(&mut c, R, 36.0, 40.0));
        assert_eq!(core(&c), was.measure_both(Kind::Rotation, 36.0, 40.0));

        let mut c = start;
        assert!(headshot_response_measure_each(&mut c, R, 20.0, 40.0));
        assert_eq!(core(&c), was.measure_each(Kind::Rotation, 20.0, 40.0));
    }
}

#[test]
fn an_edit_on_an_even_side_stores_its_handle() {
    let mut c = headshot_response_identity();
    assert!(unsafe { headshot_response_move_point(&mut c, P, POS, 0, 12.0, f64::NAN, 1.0) });
    assert_eq!((stored(&c, POS), c.pos_count), (vec![p(12.0, 10.0)], 1));
}

#[test]
fn a_refused_edit_leaves_the_curve_as_it_was() {
    let start = make(true, &[p(30.0, 120.0)], &[]);
    unsafe {
        let mut c = start;
        assert!(!headshot_response_move_point(&mut c, 2, POS, 0, 20.0, f64::NAN, 1.0));
        assert!(!headshot_response_move_point(&mut c, R, 2, 0, 20.0, f64::NAN, 1.0));
        assert!(!headshot_response_move_point(&mut c, R, POS, 1, 20.0, f64::NAN, 1.0));
        assert!(!headshot_response_move_point(&mut c, R, POS, -1, 20.0, f64::NAN, 1.0));
        assert!(!headshot_response_move_point(&mut c, R, POS, 0, 20.0, 90.0, 0.0));
        assert!(!headshot_response_move_point(&mut c, R, POS, 0, 20.0, 90.0, f64::NAN));
        assert!(!headshot_response_set_reach(&mut c, R, POS, f64::NAN));
        assert!(!headshot_response_set_look(&mut c, R, POS, 90.0, 0.0));
        assert!(!headshot_response_set_look(&mut c, R, POS, 90.0, f64::INFINITY));
        assert!(!headshot_response_set_look(&mut c, R, POS, f64::NAN, 1.0));
        assert!(!headshot_response_make_even(&mut c, 5));
        assert!(!headshot_response_look_preset(&mut c, R, POS, 0.0, 1.0));
        assert!(!headshot_response_look_preset(&mut c, R, POS, 90.0, -1.0));
        assert!(!headshot_response_can_remove_point(&c, POS));
        assert_eq!(headshot_response_remove_point(&mut c, POS, 0), -1);
        assert!(!headshot_response_measure_both(&mut c, R, 0.0, 30.0));
        assert!(!headshot_response_measure_both(&mut c, R, 30.0, f64::NAN));
        assert!(!headshot_response_measure_each(&mut c, R, 30.0, -4.0));
        assert!(!headshot_response_measure_each(&mut c, R, 30.0, 4.9));
        assert!(!headshot_response_measure_both(&mut c, R, f64::INFINITY, 30.0));
        assert!(!headshot_response_measure_each(&mut c, 9, 30.0, 30.0));
        assert_eq!(c, start);

        let mut two = make(true, &[p(10.0, 5.0), p(30.0, 120.0)], &[]);
        let before = two;
        assert_eq!(headshot_response_remove_point(&mut two, POS, 2), -1);
        assert_eq!(headshot_response_remove_point(&mut two, POS, -1), -1);
        assert_eq!(two, before);

        let mut full = make(true, &[p(5.0, 2.0), p(12.0, 10.0), p(20.0, 30.0), p(30.0, 70.0), p(45.0, 180.0)], &[]);
        let before = full;
        assert!(!headshot_response_can_add_point(&full, R, POS));
        assert_eq!(headshot_response_add_point(&mut full, R, POS), -1);
        assert_eq!(full, before);
    }
}

#[test]
fn a_curve_with_a_count_out_of_range_is_refused_and_never_read_past_its_arrays() {
    let mut bad = headshot_response_identity();
    bad.pos_count = 6;
    let mut out = [p(0.0, 0.0); HEADSHOT_RESPONSE_MAX_POINTS];
    unsafe {
        assert!(headshot_response_respond(&bad, 10.0).is_nan());
        assert_eq!(headshot_response_handles(&bad, R, POS, out.as_mut_ptr()), -1);
        assert!(!headshot_response_set_reach(&mut bad, R, POS, 20.0));
        assert_eq!(headshot_response_add_point(&mut bad, R, POS), -1);
        assert!(!headshot_response_sample(&bad, R, 1.0, out.as_mut_ptr(), out.len()));
        bad.pos_count = 0;
        bad.neg_count = -1;
        assert!(!headshot_response_set_linked(&mut bad, false));
    }
}

#[test]
fn a_look_that_is_not_finite_is_stored_finite() {
    let mut c = make(true, &[p(30.0, 120.0)], &[]);
    assert!(unsafe { headshot_response_set_look(&mut c, R, POS, f64::INFINITY, 1.0) });
    assert_eq!(unsafe { headshot_response_side_fault(c.pos.as_ptr(), 1) }, HEADSHOT_RESPONSE_VALID);
}

#[test]
fn a_measurement_is_used_once_each_side_has_reached_far_enough() {
    assert!(headshot_response_measured_enough(R, 5.0, 5.0));
    assert!(!headshot_response_measured_enough(R, 4.0, 30.0));
    assert!(headshot_response_measured_enough(P, 2.0, 2.0));
    assert!(!headshot_response_measured_enough(4, 30.0, 30.0));
}

#[test]
fn the_samples_are_the_crate_s() {
    let curve = make(false, &[p(20.0, 40.0)], &[p(25.0, 75.0)]);
    let mut out = [p(0.0, 0.0); 91];
    assert!(unsafe { headshot_response_sample(&curve, R, 1.5, out.as_mut_ptr(), out.len()) });
    let mut same = [Point::default(); 91];
    core(&curve).sample(Kind::Rotation, 1.5, &mut same);
    assert_eq!(out, same);
    assert_eq!((out[0], out[45].x, out[90].x), (p(-45.0, 180.0), 0.0, 45.0));
    assert!(!unsafe { headshot_response_sample(&curve, R, 1.5, out.as_mut_ptr(), 1) });
    assert!(!unsafe { headshot_response_sample(&curve, 3, 1.5, out.as_mut_ptr(), out.len()) });
    for gain in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(!unsafe { headshot_response_sample(&curve, R, gain, out.as_mut_ptr(), out.len()) }, "{gain}");
    }
}

const AXES: [i32; 6] = [HEADSHOT_RESPONSE_AXIS_YAW, HEADSHOT_RESPONSE_AXIS_PITCH, HEADSHOT_RESPONSE_AXIS_ROLL, HEADSHOT_RESPONSE_AXIS_X, HEADSHOT_RESPONSE_AXIS_Y, HEADSHOT_RESPONSE_AXIS_Z];

fn preset_curves(index: i32) -> [HeadshotResponseCurve; 6] {
    AXES.map(|axis| {
        let mut out = make(false, &[p(1.0, 1.0)], &[p(1.0, 1.0)]);
        assert!(unsafe { headshot_response_preset_curve(index, axis, &mut out) });
        out
    })
}

#[test]
fn the_axes_are_the_crate_s_in_its_order() {
    assert_eq!(AXES, [0, 1, 2, 3, 4, 5]);
    assert_eq!(HEADSHOT_RESPONSE_AXES, Axis::ALL.len());
    for (code, axis) in AXES.into_iter().zip(Axis::ALL) {
        assert_eq!(code as usize, axis.index());
        let kind = if axis.kind() == Kind::Rotation { R } else { P };
        assert_eq!(headshot_response_axis_kind(code), kind);
    }
    assert_eq!(headshot_response_axis_kind(6), -1);
    assert_eq!(headshot_response_axis_kind(-1), -1);
}

#[test]
fn the_presets_are_the_crate_s_with_their_pinned_ids() {
    assert_eq!(headshot_response_preset_count(), 3);
    let ids: Vec<&str> = (0..3).map(|index| unsafe { CStr::from_ptr(headshot_response_preset_id(index)) }.to_str().unwrap()).collect();
    assert_eq!(ids, ["even", "cockpit", "look-behind"]);
    assert_eq!(ids, Preset::ALL.map(Preset::id));
    assert!(headshot_response_preset_id(3).is_null());
    assert!(headshot_response_preset_id(-1).is_null());

    for (index, preset) in Preset::ALL.into_iter().enumerate() {
        let curves = preset_curves(index as i32);
        for (curve, axis) in curves.iter().zip(Axis::ALL) {
            assert_eq!(core(curve), preset.curve(axis), "{preset:?} {axis:?}");
            assert_eq!(unsafe { headshot_response_side_fault(curve.pos.as_ptr(), curve.pos_count as usize) }, HEADSHOT_RESPONSE_VALID);
        }
    }
    assert_eq!(preset_curves(0), [headshot_response_identity(); 6]);
}

#[test]
fn a_preset_or_axis_that_is_not_one_is_refused() {
    let mut out = headshot_response_identity();
    out.linked = false;
    let before = out;
    unsafe {
        assert!(!headshot_response_preset_curve(3, HEADSHOT_RESPONSE_AXIS_YAW, &mut out));
        assert!(!headshot_response_preset_curve(-1, HEADSHOT_RESPONSE_AXIS_YAW, &mut out));
        assert!(!headshot_response_preset_curve(1, 6, &mut out));
        assert!(!headshot_response_preset_curve(1, -1, &mut out));
    }
    assert_eq!(out, before);
}

#[test]
fn six_curves_are_matched_to_their_preset_and_edited_ones_to_none() {
    for index in 0..headshot_response_preset_count() {
        let curves = preset_curves(index);
        assert_eq!(unsafe { headshot_response_preset_matching(curves.as_ptr()) }, index);
        for axis in 0..6 {
            let mut edited = curves;
            assert!(unsafe { headshot_response_set_reach(&mut edited[axis], headshot_response_axis_kind(axis as i32), POS, 17.0) });
            assert_eq!(unsafe { headshot_response_preset_matching(edited.as_ptr()) }, -1);
        }
    }
    let mut apart = preset_curves(1);
    assert!(unsafe { headshot_response_set_linked(&mut apart[0], false) });
    assert_eq!((apart[0].linked, apart[0].neg_count), (false, 1));
    assert_eq!(unsafe { headshot_response_preset_matching(apart.as_ptr()) }, 1);
    assert!(unsafe { headshot_response_set_reach(&mut apart[0], R, NEG, 40.0) });
    assert_eq!(unsafe { headshot_response_preset_matching(apart.as_ptr()) }, -1);
    assert!(unsafe { headshot_response_set_linked(&mut apart[0], true) });
    assert_eq!(unsafe { headshot_response_preset_matching(apart.as_ptr()) }, 1);
    // What lies past a side's count is not part of the curve.
    let mut padded = preset_curves(1);
    padded[0].pos[4] = p(9.0, 9.0);
    padded[3].neg[0] = p(9.0, 9.0);
    assert_eq!(unsafe { headshot_response_preset_matching(padded.as_ptr()) }, 1);
    let mut bad = preset_curves(0);
    bad[5].neg_count = 6;
    assert_eq!(unsafe { headshot_response_preset_matching(bad.as_ptr()) }, -1);
}
