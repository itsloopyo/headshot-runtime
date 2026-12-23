// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use headshot::pose::Pose;
use headshot::quat::{from_euler_yxz, Quat};
use headshot::response::{measured_enough, shape, Axis, AxisResponse, Curve, Fault, Invalid, Kind, Point, Points, Preset, Response, Side, MAX_POINTS};
use serde::Deserialize;

const VECTORS: &str = include_str!("data/response-curve-vectors.json");

#[derive(Deserialize)]
struct Vectors {
    tolerance: f64,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    linked: bool,
    pos: Vec<Point>,
    neg: Vec<Point>,
    samples: Vec<[f64; 2]>,
}

fn vectors() -> Vectors {
    serde_json::from_str(VECTORS).expect("the vectors parse")
}

fn curve_of(case: &Case) -> Curve {
    Curve::from_stored(case.linked, &case.pos, &case.neg).unwrap_or_else(|e| panic!("{}: {e}", case.name))
}

fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn side(points: &[(f64, f64)]) -> Points {
    let points: Vec<Point> = points.iter().map(|&(x, y)| p(x, y)).collect();
    Points::from_stored(&points).expect("a valid side")
}

fn linked(points: &[(f64, f64)]) -> Curve {
    Curve { linked: true, pos: side(points), neg: Points::default() }
}

fn each(neg: &[(f64, f64)], pos: &[(f64, f64)]) -> Curve {
    Curve { linked: false, pos: side(pos), neg: side(neg) }
}

fn xy(points: &Points) -> Vec<(f64, f64)> {
    points.iter().map(|p| (p.x, p.y)).collect()
}

/// A curve a rule gave is one storage would take.
fn valid(curve: Curve) -> Curve {
    Curve::from_stored(curve.linked, &curve.pos, &curve.neg).unwrap_or_else(|e| panic!("{curve:?}: {e}"))
}

const R: Kind = Kind::Rotation;
const P: Kind = Kind::Position;

#[test]
fn every_vector_is_met_to_the_file_s_tolerance() {
    let vectors = vectors();
    assert_eq!(vectors.tolerance, 1e-9);
    assert_eq!(vectors.cases.len(), 13);
    for case in &vectors.cases {
        let curve = curve_of(case);
        assert!(!case.samples.is_empty(), "{}", case.name);
        for &[input, expected] in &case.samples {
            let got = curve.respond(input);
            assert!((got - expected).abs() <= vectors.tolerance, "{}: respond({input}) is {got}, not {expected}", case.name);
        }
    }
}

#[test]
fn the_default_curve_is_the_identity_bit_for_bit() {
    let curve = Curve::default();
    assert_eq!(curve, Curve { linked: true, pos: Points::default(), neg: Points::default() });
    for v in [0.0, -0.0, 1e-300, -1e-300, 0.001, -0.001, 0.1, -0.3, 1.0, -1.0, 12.345, -29.9, 45.0, -45.0, 179.999, -180.0, 1e6, -1e6, f64::MAX, f64::MIN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(curve.respond(v).to_bits(), v.to_bits(), "{v}");
    }
    assert!(curve.respond(f64::NAN).is_nan());
}

#[test]
fn an_even_side_of_a_curve_that_is_not_linked_is_the_identity_bit_for_bit() {
    let curve = each(&[], &[(30.0, 90.0)]);
    for v in [-1e-300, -0.3, -12.345, -180.0] {
        assert_eq!(curve.respond(v).to_bits(), v.to_bits(), "{v}");
    }
}

/// The cubic's four terms are each rounded, so along a flat stretch the sum can come out a few
/// parts in 1e16 under the stretch's own height ("flat middle" gives 19.999999999999996 after
/// 20). That is the spec's formula as written; anything past rounding is a curve turning back.
const ROUNDING: f64 = 1e-12;

#[test]
fn no_vector_curve_ever_turns_back() {
    for case in &vectors().cases {
        let curve = curve_of(case);
        for sign in [1.0, -1.0] {
            let mut before = 0.0;
            for step in 0..=20_000 {
                let input = f64::from(step) * 0.01;
                let out = sign * curve.respond(sign * input);
                assert!(out >= before - ROUNDING, "{}: {} gives {out} after {before}", case.name, sign * input);
                before = before.max(out);
            }
        }
    }
}

#[test]
fn small_moves_are_as_they_were_with_no_curve() {
    let curve = linked(&[(30.0, 120.0)]);
    let slope = curve.respond(1e-6) / 1e-6;
    assert!((slope - 1.0).abs() < 1e-4, "the slope at the centre is {slope}");
}

#[test]
fn a_stored_side_is_refused_with_what_is_wrong() {
    let fault = |points: &[Point]| Points::from_stored(points).unwrap_err();
    assert_eq!(fault(&[p(1.0, 1.0), p(2.0, 2.0), p(3.0, 3.0), p(4.0, 4.0), p(5.0, 5.0), p(6.0, 6.0)]), Fault::TooManyPoints(6));
    assert_eq!(fault(&[p(f64::NAN, 1.0)]), Fault::NotFinite(0));
    assert_eq!(fault(&[p(1.0, 1.0), p(2.0, f64::INFINITY)]), Fault::NotFinite(1));
    assert_eq!(fault(&[p(0.0, 1.0)]), Fault::XNotIncreasing(0));
    assert_eq!(fault(&[p(-3.0, 1.0)]), Fault::XNotIncreasing(0));
    assert_eq!(fault(&[p(10.0, 1.0), p(10.0, 2.0)]), Fault::XNotIncreasing(1));
    assert_eq!(fault(&[p(10.0, 1.0), p(9.0, 2.0)]), Fault::XNotIncreasing(1));
    assert_eq!(fault(&[p(10.0, 0.0)]), Fault::YNotPositive(0));
    assert_eq!(fault(&[p(10.0, -5.0)]), Fault::YNotPositive(0));
    assert_eq!(fault(&[p(10.0, 5.0), p(20.0, 4.0)]), Fault::YDecreasing(1));
}

#[test]
fn a_stored_side_that_is_valid_is_taken_as_it_is() {
    assert!(Points::from_stored(&[]).unwrap().is_empty());
    let flat = [p(10.0, 20.0), p(20.0, 20.0), p(35.0, 90.0)];
    assert_eq!(&*Points::from_stored(&flat).unwrap(), &flat);
    let full = [p(5.0, 2.0), p(12.0, 10.0), p(20.0, 30.0), p(30.0, 70.0), p(45.0, 180.0)];
    assert_eq!(Points::from_stored(&full).unwrap().len(), MAX_POINTS);
}

#[test]
fn a_stored_curve_names_the_side_at_fault_and_a_side_that_is_not_used_is_still_checked() {
    let good = [p(30.0, 90.0)];
    let bad = [p(30.0, 90.0), p(20.0, 95.0)];
    assert_eq!(Curve::from_stored(true, &bad, &good), Err(Invalid { side: Side::Pos, fault: Fault::XNotIncreasing(1) }));
    let neg = Curve::from_stored(true, &good, &bad).unwrap_err();
    assert_eq!(neg, Invalid { side: Side::Neg, fault: Fault::XNotIncreasing(1) });
    assert_eq!(neg.to_string(), "a response curve's negative side: point 1's x is not above the x before it (0 before the first)");
    assert_eq!(Curve::from_stored(false, &good, &[]).unwrap(), each(&[], &[(30.0, 90.0)]));
}

#[test]
fn a_curve_is_kept_as_json_and_checked_when_read() {
    let curve = each(&[(25.0, 75.0)], &[(10.0, 5.0), (30.0, 120.0)]);
    let json = serde_json::to_string(&curve).unwrap();
    assert_eq!(json, r#"{"linked":false,"pos":[{"x":10.0,"y":5.0},{"x":30.0,"y":120.0}],"neg":[{"x":25.0,"y":75.0}]}"#);
    assert_eq!(serde_json::from_str::<Curve>(&json).unwrap(), curve);
    assert_eq!(serde_json::from_str::<Curve>("{}").unwrap(), Curve::default());
    assert_eq!(serde_json::from_str::<Curve>(r#"{"pos":[{"x":30,"y":90}]}"#).unwrap(), linked(&[(30.0, 90.0)]));
    let refused = serde_json::from_str::<Curve>(r#"{"linked":true,"pos":[{"x":30,"y":-1}],"neg":[]}"#).unwrap_err();
    assert!(refused.to_string().contains("positive side: point 0's y is not above 0"), "{refused}");
}

#[test]
fn the_limits_are_the_spec_s() {
    let r = R.limits();
    assert_eq!((r.input, r.output, r.spacing, r.single_point_min, r.default_handle, r.measure_min), (45.0, 180.0, 3.0, 10.0, 30.0, 5.0));
    let c = P.limits();
    assert_eq!((c.input, c.output, c.spacing, c.single_point_min, c.default_handle, c.measure_min), (20.0, 60.0, 1.0, 5.0, 10.0, 2.0));
    assert_eq!((r.min_output, c.min_output), (0.1, 0.1));
}

#[test]
fn an_even_side_shows_one_handle_on_the_line_and_a_side_with_points_shows_them() {
    let even = Curve::default();
    assert_eq!(xy(&even.handles(R, Side::Pos)), [(30.0, 30.0)]);
    assert_eq!(xy(&even.handles(P, Side::Neg)), [(10.0, 10.0)]);
    assert_eq!(even.handle(R, Side::Neg), p(30.0, 30.0));
    let curve = linked(&[(10.0, 5.0), (30.0, 120.0)]);
    assert_eq!(xy(&curve.handles(R, Side::Pos)), [(10.0, 5.0), (30.0, 120.0)]);
    assert_eq!(curve.handle(R, Side::Pos), p(30.0, 120.0));
}

#[test]
fn while_linked_either_side_is_pos_and_neg_is_left_alone() {
    let curve = Curve { linked: true, pos: side(&[(20.0, 40.0)]), neg: side(&[(25.0, 75.0)]) };
    assert_eq!(curve.handle(R, Side::Neg), p(20.0, 40.0));
    let moved = curve.set_reach(R, Side::Neg, 25.0);
    assert_eq!((xy(&moved.pos), xy(&moved.neg)), (vec![(25.0, 40.0)], vec![(25.0, 75.0)]));
    let apart = curve.set_linked(false);
    assert_eq!(apart.handle(R, Side::Neg), p(25.0, 75.0));
    let moved = apart.set_reach(R, Side::Neg, 30.0);
    assert_eq!((xy(&moved.pos), xy(&moved.neg)), (vec![(20.0, 40.0)], vec![(30.0, 75.0)]));
}

#[test]
fn the_first_move_on_an_even_side_stores_its_handle() {
    let even = Curve::default();
    assert_eq!(xy(&even.move_point(R, Side::Pos, 0, None, None, 1.0).pos), [(30.0, 30.0)]);
    assert_eq!(xy(&even.move_point(R, Side::Pos, 0, Some(25.0), None, 1.0).pos), [(25.0, 30.0)]);
    assert_eq!(xy(&even.move_point(R, Side::Pos, 0, None, Some(90.0), 1.0).pos), [(30.0, 90.0)]);
    assert_eq!(xy(&even.move_point(P, Side::Pos, 0, Some(12.0), Some(30.0), 1.0).pos), [(12.0, 30.0)]);
    assert_eq!(xy(&even.set_reach(R, Side::Pos, 40.0).pos), [(40.0, 30.0)]);
    assert_eq!(xy(&even.set_look(R, Side::Pos, 90.0, 1.0).pos), [(30.0, 90.0)]);
}

#[test]
fn a_moved_point_keeps_its_spacing_from_its_neighbours_in_x() {
    let curve = linked(&[(10.0, 10.0), (20.0, 20.0), (30.0, 30.0)]);
    let x = |index: usize, to: f64| valid(curve.move_point(R, Side::Pos, index, Some(to), None, 1.0)).pos[index].x;
    assert_eq!(x(1, 15.0), 15.0);
    assert_eq!(x(1, 5.0), 13.0);
    assert_eq!(x(1, 40.0), 27.0);
    assert_eq!(x(0, 0.0), 3.0);
    assert_eq!(x(0, 19.0), 17.0);
    assert_eq!(x(2, 21.0), 23.0);
    let cm = linked(&[(4.0, 4.0), (8.0, 8.0)]);
    assert_eq!(cm.move_point(P, Side::Pos, 0, Some(7.9), None, 1.0).pos[0].x, 7.0);
    assert_eq!(cm.move_point(P, Side::Pos, 0, Some(0.2), None, 1.0).pos[0].x, 1.0);
}

#[test]
fn the_outermost_point_stops_at_the_edge_of_the_graph() {
    let curve = linked(&[(10.0, 10.0), (30.0, 60.0)]);
    assert_eq!(curve.move_point(R, Side::Pos, 1, Some(80.0), None, 1.0).pos[1].x, 45.0);
    assert_eq!(curve.set_reach(R, Side::Pos, 80.0).pos[1].x, 45.0);
    assert_eq!(curve.move_point(R, Side::Pos, 1, None, Some(400.0), 1.0).pos[1].y, 180.0);
    assert_eq!(linked(&[(10.0, 10.0)]).move_point(P, Side::Pos, 0, Some(99.0), Some(99.0), 1.0).pos[0], p(20.0, 60.0));
}

#[test]
fn a_side_s_only_point_stays_out_from_the_centre() {
    let one = linked(&[(30.0, 60.0)]);
    assert_eq!(one.move_point(R, Side::Pos, 0, Some(4.0), None, 1.0).pos[0].x, 10.0);
    assert_eq!(one.set_reach(R, Side::Pos, 0.0).pos[0].x, 10.0);
    assert_eq!(linked(&[(10.0, 10.0)]).set_reach(P, Side::Pos, 1.0).pos[0].x, 5.0);
    let two = linked(&[(20.0, 20.0), (30.0, 60.0)]);
    assert_eq!(two.move_point(R, Side::Pos, 0, Some(4.0), None, 1.0).pos[0].x, 4.0);
}

#[test]
fn a_moved_point_stays_between_its_neighbours_in_y() {
    let curve = linked(&[(10.0, 10.0), (20.0, 20.0), (30.0, 30.0)]);
    let y = |index: usize, to: f64| valid(curve.move_point(R, Side::Pos, index, None, Some(to), 1.0)).pos[index].y;
    assert_eq!(y(1, 15.0), 15.0);
    assert_eq!(y(1, 5.0), 10.0);
    assert_eq!(y(1, 50.0), 30.0);
    assert_eq!(y(0, 0.0), R.limits().min_output);
    assert_eq!(y(0, -20.0), R.limits().min_output);
    assert_eq!(y(0, 25.0), 20.0);
    assert_eq!(y(2, 5.0), 20.0);
}

#[test]
fn a_move_is_given_in_what_is_shown_and_stored_at_a_gain_of_1() {
    let curve = linked(&[(10.0, 10.0), (30.0, 60.0)]);
    assert_eq!(curve.move_point(R, Side::Pos, 1, None, Some(150.0), 2.0).pos[1].y, 75.0);
    assert_eq!(curve.move_point(R, Side::Pos, 1, None, Some(400.0), 2.0).pos[1].y, 90.0);
    assert_eq!(curve.move_point(R, Side::Pos, 1, None, Some(4.0), 2.0).pos[1].y, 10.0);
    assert_eq!(curve.move_point(R, Side::Pos, 1, None, Some(400.0), 0.5).pos[1].y, 360.0);
    assert_eq!(curve.set_look(R, Side::Pos, 150.0, 2.0).pos[1].y, 75.0);
    assert_eq!(curve.set_look(R, Side::Pos, 4.0, 2.0).pos[1].y, 10.0);
    assert_eq!(curve.set_look(R, Side::Pos, 500.0, 2.0).pos[1].y, 250.0);
    assert_eq!(linked(&[(30.0, 60.0)]).set_look(R, Side::Pos, 0.0, 2.0).pos[0].y, R.limits().min_output);
}

#[test]
fn points_with_no_room_between_them_stay_where_they_are() {
    let tight = linked(&[(2.0, 2.0), (4.0, 4.0), (6.0, 6.0)]);
    assert_eq!(tight.move_point(R, Side::Pos, 1, Some(5.0), None, 1.0), tight);
    let above = linked(&[(10.0, 200.0), (30.0, 300.0)]);
    assert_eq!(above.move_point(R, Side::Pos, 1, None, Some(100.0), 1.0), above);
}

#[test]
#[should_panic(expected = "a gain of 0")]
fn a_shown_value_at_a_gain_of_0_is_refused() {
    Curve::default().set_look(R, Side::Pos, 90.0, 0.0);
}

#[test]
#[should_panic(expected = "point 1 of a side with 1")]
fn a_move_of_a_point_that_is_not_there_is_refused() {
    Curve::default().move_point(R, Side::Pos, 1, Some(20.0), None, 1.0);
}

#[test]
fn turning_linked_off_copies_pos_into_an_even_neg_and_never_over_one_with_points() {
    let curve = linked(&[(20.0, 40.0)]);
    let apart = curve.set_linked(false);
    assert_eq!(apart, each(&[(20.0, 40.0)], &[(20.0, 40.0)]));
    let edited = apart.set_reach(R, Side::Neg, 25.0);
    let again = edited.set_linked(true).set_linked(false);
    assert_eq!(again, each(&[(25.0, 40.0)], &[(20.0, 40.0)]));
    assert_eq!(edited.set_linked(true), Curve { linked: true, ..edited });
    assert_eq!(Curve::default().set_linked(false), each(&[], &[]));
}

#[test]
fn even_clears_the_side_or_the_whole_axis_while_linked() {
    let curve = each(&[(25.0, 75.0)], &[(20.0, 40.0)]);
    assert_eq!(curve.make_even(Side::Neg), each(&[], &[(20.0, 40.0)]));
    assert_eq!(curve.make_even(Side::Pos), each(&[(25.0, 75.0)], &[]));
    let together = curve.set_linked(true).make_even(Side::Neg);
    assert!(together.pos.is_empty());
    assert_eq!(together.respond(-17.0), -17.0);
    assert_eq!(xy(&together.neg), [(25.0, 75.0)]);
}

#[test]
fn look_puts_one_point_at_the_side_s_reach() {
    assert_eq!(xy(&Curve::default().look_preset(R, Side::Pos, 90.0, 1.0).pos), [(30.0, 90.0)]);
    assert_eq!(xy(&Curve::default().look_preset(R, Side::Pos, 150.0, 2.5).pos), [(30.0, 60.0)]);
    let curve = each(&[(25.0, 75.0)], &[(10.0, 5.0), (40.0, 120.0)]);
    let looked = valid(curve.look_preset(R, Side::Pos, 90.0, 1.5));
    assert_eq!((xy(&looked.pos), xy(&looked.neg)), (vec![(40.0, 60.0)], vec![(25.0, 75.0)]));
    assert_eq!(looked.respond(40.0) * 1.5, 90.0);
}

#[test]
fn a_point_is_added_on_the_curve_in_the_middle_of_the_widest_gap() {
    let curve = linked(&[(10.0, 5.0), (30.0, 120.0)]);
    let (added, index) = curve.add_point(R, Side::Pos).unwrap();
    assert_eq!(index, 1);
    assert_eq!(added.pos.len(), 3);
    assert_eq!(added.pos[1], p(20.0, shape(&curve.pos, 20.0)));
    valid(added);

    let (first, index) = linked(&[(30.0, 120.0), (40.0, 130.0)]).add_point(R, Side::Pos).unwrap();
    assert_eq!(index, 0);
    assert_eq!(first.pos[0].x, 15.0);
    valid(first);

    let (stored, index) = Curve::default().add_point(R, Side::Pos).unwrap();
    assert_eq!((xy(&stored.pos), index), (vec![(15.0, 15.0), (30.0, 30.0)], 0));
}

#[test]
fn a_point_added_on_a_flat_stretch_keeps_the_side_valid() {
    let (added, index) = linked(&[(10.0, 20.0), (40.0, 20.0)]).add_point(R, Side::Pos).unwrap();
    assert_eq!((index, added.pos[1]), (1, p(25.0, 20.0)));
    valid(added);
}

#[test]
fn a_sixth_point_is_refused_and_so_is_one_with_no_room() {
    let mut curve = linked(&[(45.0, 180.0)]);
    for count in 2..=MAX_POINTS {
        assert!(curve.can_add_point(R, Side::Pos));
        curve = valid(curve.add_point(R, Side::Pos).unwrap().0);
        assert_eq!(curve.pos.len(), count);
    }
    assert!(!curve.can_add_point(R, Side::Pos));
    assert_eq!(curve.add_point(R, Side::Pos), None);

    let tight = linked(&[(5.0, 5.0)]);
    assert!(!tight.can_add_point(R, Side::Pos));
    assert_eq!(tight.add_point(R, Side::Pos), None);
    assert!(tight.can_add_point(P, Side::Pos));
}

#[test]
fn a_removed_point_leaves_the_outermost_selected() {
    let curve = each(&[(25.0, 75.0)], &[(10.0, 5.0), (20.0, 40.0), (30.0, 120.0)]);
    let (removed, selected) = curve.remove_point(Side::Pos, 0).unwrap();
    assert_eq!((xy(&removed.pos), selected), (vec![(20.0, 40.0), (30.0, 120.0)], 1));
    let (removed, selected) = removed.remove_point(Side::Pos, 1).unwrap();
    assert_eq!((xy(&removed.pos), selected), (vec![(20.0, 40.0)], 0));
    assert_eq!(xy(&removed.neg), [(25.0, 75.0)]);
    valid(removed);
}

#[test]
fn a_side_s_last_point_is_not_removed() {
    let curve = each(&[(25.0, 75.0)], &[]);
    assert!(!curve.can_remove_point(Side::Neg));
    assert_eq!(curve.remove_point(Side::Neg, 0), None);
    assert!(!curve.can_remove_point(Side::Pos));
    assert_eq!(curve.remove_point(Side::Pos, 0), None);
    assert!(linked(&[(10.0, 5.0), (20.0, 40.0)]).can_remove_point(Side::Neg));
}

#[test]
fn a_measurement_is_used_once_each_side_has_reached_far_enough() {
    assert!(measured_enough(R, 5.0, 5.0));
    assert!(!measured_enough(R, 4.9, 30.0));
    assert!(!measured_enough(R, 30.0, 4.9));
    assert!(measured_enough(P, 2.0, 2.0));
    assert!(!measured_enough(P, 1.9, 2.0));
    assert!(!measured_enough(R, f64::NAN, 30.0));
    assert!(!measured_enough(R, 30.0, f64::INFINITY));
}

#[test]
fn a_measurement_both_ways_takes_the_smaller_and_keeps_the_feel() {
    let curve = each(&[(25.0, 75.0)], &[(10.0, 5.0), (20.0, 20.0), (30.0, 120.0)]);
    let measured = valid(curve.measure_both(R, 36.0, 40.0));
    assert!(measured.linked);
    assert_eq!(xy(&measured.pos), [(12.0, 6.0), (24.0, 24.0), (36.0, 144.0)]);
    assert_eq!(xy(&measured.neg), [(25.0, 75.0)]);
    assert_eq!(xy(&curve.measure_both(R, 40.0, 36.0).pos), xy(&measured.pos));
}

#[test]
fn a_shorter_measurement_scales_the_whole_side() {
    let measured = valid(linked(&[(10.0, 5.0), (20.0, 100.0), (30.0, 120.0)]).measure_both(R, 15.0, 15.0));
    assert_eq!(xy(&measured.pos), [(5.0, 2.5), (10.0, 50.0), (15.0, 60.0)]);
}

#[test]
fn a_measured_side_keeps_every_point_s_ratio_and_so_its_shape() {
    let curve = each(&[(8.0, 4.0), (25.0, 75.0)], &[(5.0, 2.0), (12.0, 10.0), (20.0, 30.0), (30.0, 70.0), (41.0, 163.0)]);
    for (neg, pos) in [(5.0, 5.0), (7.3, 19.1), (33.0, 44.9), (45.0, 45.0), (80.0, 60.0)] {
        for measured in [valid(curve.measure_each(R, neg, pos)), valid(curve.measure_both(R, neg, pos))] {
            let sides = if measured.linked { vec![(&curve.pos, &measured.pos, neg.min(pos))] } else { vec![(&curve.pos, &measured.pos, pos), (&curve.neg, &measured.neg, neg)] };
            for (before, after, reach) in sides {
                assert_eq!(after.len(), before.len());
                assert_eq!(after[after.len() - 1].x, reach.min(45.0));
                for (was, now) in before.iter().zip(after.iter()) {
                    assert!((now.y / now.x - was.y / was.x).abs() < 1e-12, "{was:?} became {now:?}");
                }
                let factor = reach.min(45.0) / before[before.len() - 1].x;
                for v in [1.0, 7.5, 20.0, 44.0, 90.0] {
                    let (was, now) = (shape(before, v) * factor, shape(after, v * factor));
                    assert!((was - now).abs() < 1e-9, "{v}: {was} became {now}");
                }
            }
        }
    }
}

#[test]
fn a_measurement_each_way_gives_each_side_its_own() {
    let measured = valid(linked(&[(30.0, 120.0)]).measure_each(R, 20.0, 40.0));
    assert_eq!(measured, each(&[(20.0, 80.0)], &[(40.0, 160.0)]));
    let kept = valid(each(&[(25.0, 75.0)], &[(30.0, 120.0)]).measure_each(R, 20.0, 40.0));
    assert_eq!(kept, each(&[(20.0, 60.0)], &[(40.0, 160.0)]));
}

#[test]
fn a_measured_even_side_becomes_one_point_on_the_line() {
    let both = Curve::default().measure_both(R, 28.0, 33.0);
    assert_eq!(both, linked(&[(28.0, 28.0)]));
    let each_way = Curve::default().measure_each(P, 6.0, 9.0);
    assert_eq!(each_way, each(&[(6.0, 6.0)], &[(9.0, 9.0)]));
    for v in [-25.0, -6.0, -1.0, 0.0, 3.0, 9.0, 40.0] {
        assert!((each_way.respond(v) - v).abs() < 1e-12, "{v} gives {}", each_way.respond(v));
    }
}

#[test]
fn a_measurement_is_held_to_the_graph_s_input() {
    assert_eq!(xy(&linked(&[(30.0, 120.0)]).measure_both(R, 70.0, 60.0).pos), [(45.0, 180.0)]);
    assert_eq!(Curve::default().measure_each(P, 25.0, 30.0), each(&[(20.0, 20.0)], &[(20.0, 20.0)]));
}

#[test]
#[should_panic(expected = "a measured reach of 4.9")]
fn a_measurement_that_did_not_reach_far_enough_is_refused() {
    Curve::default().measure_both(R, 4.9, 30.0);
}

#[test]
#[should_panic(expected = "a measured reach of inf")]
fn a_measurement_that_is_not_finite_is_refused() {
    Curve::default().measure_each(R, 30.0, f64::INFINITY);
}

#[test]
fn the_smallest_measurement_used_keeps_every_side_valid() {
    let full = linked(&[(5.0, 2.0), (12.0, 10.0), (20.0, 30.0), (30.0, 70.0), (45.0, 180.0)]);
    assert_eq!(valid(full.measure_both(R, 5.0, 5.0)).pos[4], p(5.0, 20.0));
    assert_eq!(valid(full.measure_each(P, 2.0, 2.0)).neg[4].x, 2.0);
}

#[test]
fn a_shown_value_is_stored_finite_and_above_0_whatever_the_gain() {
    let curve = linked(&[(10.0, 5.0), (30.0, 60.0)]);
    for (shown, gain) in [(f64::INFINITY, 1.0), (150.0, 1e-320), (150.0, 1e300), (f64::NEG_INFINITY, 1.0), (1e-300, 1e300)] {
        valid(curve.set_look(R, Side::Pos, shown, gain));
        valid(curve.move_point(R, Side::Pos, 1, Some(40.0), Some(shown), gain));
        valid(curve.move_point(R, Side::Pos, 0, None, Some(shown), gain));
        valid(Curve::default().set_look(R, Side::Pos, shown, gain));
    }
    for (look, gain) in [(150.0, 1e-320), (1e-300, 1e300), (1e300, 1e-300), (90.0, 1000.0)] {
        let looked = valid(curve.look_preset(R, Side::Pos, look, gain));
        assert!(looked.pos[0].y >= R.limits().min_output, "{look} at {gain} is stored as {}", looked.pos[0].y);
    }
}

#[test]
#[should_panic(expected = "a gain of NaN")]
fn a_graph_at_a_gain_that_is_not_a_number_is_refused() {
    Curve::default().sample(R, f64::NAN, &mut [Point::default(); 3]);
}

#[test]
fn of_gaps_as_wide_as_each_other_the_one_nearest_the_centre_takes_the_point() {
    let (added, index) = linked(&[(10.0, 10.0), (20.0, 20.0), (30.0, 30.0)]).add_point(R, Side::Pos).unwrap();
    assert_eq!((index, added.pos[0].x), (0, 5.0));
}

#[test]
fn a_curve_is_sampled_across_both_directions_as_the_graph_shows_it() {
    let curve = each(&[(25.0, 75.0)], &[(20.0, 40.0)]);
    let mut out = [Point::default(); 91];
    curve.sample(R, 1.5, &mut out);
    assert_eq!((out[0].x, out[45].x, out[90].x), (-45.0, 0.0, 45.0));
    assert_eq!(out[45].y, 0.0);
    for (i, point) in out.iter().enumerate() {
        assert_eq!(point.x, i as f64 - 45.0);
        assert_eq!(point.y, (curve.respond(point.x) * 1.5).abs().min(180.0), "{}", point.x);
    }
    assert_eq!(out[0].y, 180.0);
    assert!(out[80].y < 180.0 && out[80].y > 0.0);

    let mut ends = [Point::default(); 2];
    Curve::default().sample(P, 1.0, &mut ends);
    assert_eq!(ends, [p(-20.0, 20.0), p(20.0, 20.0)]);
}

#[test]
fn the_axes_are_in_their_order_with_their_kinds() {
    assert_eq!(Axis::ALL, [Axis::Yaw, Axis::Pitch, Axis::Roll, Axis::X, Axis::Y, Axis::Z]);
    for (place, axis) in Axis::ALL.into_iter().enumerate() {
        assert_eq!(axis.index(), place);
        assert_eq!(axis.kind(), if place < 3 { R } else { P }, "{axis:?}");
    }
}

#[test]
fn the_presets_ids_are_pinned_and_each_is_found_by_its_own() {
    assert_eq!(Preset::ALL, [Preset::Even, Preset::Cockpit, Preset::LookBehind]);
    assert_eq!(Preset::ALL.map(Preset::id), ["even", "cockpit", "look-behind"]);
    for preset in Preset::ALL {
        assert_eq!(Preset::from_id(preset.id()), Some(preset));
    }
    assert_eq!(Preset::from_id("Even"), None);
    assert_eq!(Preset::from_id(""), None);
}

#[test]
fn every_preset_curve_is_valid_and_inside_its_kind_s_graph() {
    for preset in Preset::ALL {
        for axis in Axis::ALL {
            let curve = valid(preset.curve(axis));
            let limits = axis.kind().limits();
            assert!(curve.linked && curve.neg.is_empty(), "{preset:?} {axis:?}");
            for point in curve.pos.iter() {
                assert!(point.x >= limits.single_point_min && point.x <= limits.input, "{preset:?} {axis:?} {point:?}");
                assert!(point.y >= limits.min_output && point.y <= limits.output, "{preset:?} {axis:?} {point:?}");
            }
            assert_eq!(preset.curves()[axis.index()], curve);
        }
    }
}

#[test]
fn even_is_the_identity_on_every_axis() {
    assert_eq!(Preset::Even.curves(), [Curve::default(); 6]);
}

#[test]
fn the_presets_numbers_are_their_sources() {
    let points = |preset: Preset| Axis::ALL.map(|axis| xy(&preset.curve(axis).pos));
    assert_eq!(points(Preset::Cockpit), [vec![(28.0, 100.0)], vec![(22.0, 60.0)], vec![], vec![], vec![], vec![]]);
    assert_eq!(points(Preset::LookBehind), [vec![(30.0, 180.0)], vec![(22.0, 60.0)], vec![], vec![], vec![], vec![]]);
    assert_eq!(Preset::LookBehind.curve(Axis::Yaw).respond(-30.0), -180.0);
}

#[test]
fn a_set_of_curves_is_matched_to_its_preset_and_an_edited_one_to_none() {
    for preset in Preset::ALL {
        assert_eq!(Preset::matching(&preset.curves()), Some(preset));
        for axis in Axis::ALL {
            let mut edited = preset.curves();
            edited[axis.index()] = edited[axis.index()].set_reach(axis.kind(), Side::Pos, 17.0);
            assert_eq!(Preset::matching(&edited), None, "{preset:?} with {axis:?} moved");
            let mut apart = preset.curves();
            apart[axis.index()] = apart[axis.index()].set_linked(false).set_reach(axis.kind(), Side::Neg, 17.0);
            assert_eq!(Preset::matching(&apart), None, "{preset:?} with {axis:?}'s negative side moved");
        }
    }
    let mut swapped = Preset::Cockpit.curves();
    swapped.swap(0, 1);
    assert_eq!(Preset::matching(&swapped), None);
}

#[test]
fn a_side_kept_while_linked_does_not_count_when_a_preset_is_matched() {
    let yaw = Axis::Yaw.index();
    let mut curves = Preset::Cockpit.curves();
    curves[yaw] = curves[yaw].set_linked(false).set_reach(R, Side::Neg, 40.0).set_linked(true);
    assert_eq!(xy(&curves[yaw].neg), [(40.0, 100.0)]);
    assert_eq!(Preset::matching(&curves), Some(Preset::Cockpit));

    let mut even = Preset::Even.curves();
    even[yaw] = Curve { neg: side(&[(25.0, 75.0)]), ..even[yaw] };
    assert_eq!(Preset::matching(&even), Some(Preset::Even));
}

#[test]
fn a_curve_that_is_not_linked_with_both_sides_the_same_is_matched_as_the_linked_one() {
    for preset in Preset::ALL {
        for axis in Axis::ALL {
            let mut curves = preset.curves();
            curves[axis.index()] = curves[axis.index()].set_linked(false);
            assert!(!curves[axis.index()].linked);
            assert_eq!(Preset::matching(&curves), Some(preset), "{preset:?} with {axis:?} not linked");
        }
        let all_apart = preset.curves().map(|curve| curve.set_linked(false));
        assert_eq!(Preset::matching(&all_apart), Some(preset));
    }
    let pitch = Axis::Pitch.index();
    let mut one_side = Preset::Cockpit.curves();
    one_side[pitch] = one_side[pitch].set_linked(false).make_even(Side::Neg);
    assert_eq!(Preset::matching(&one_side), None);
    let mut other_side = Preset::Cockpit.curves();
    other_side[pitch] = other_side[pitch].set_linked(false).make_even(Side::Pos);
    assert_eq!(Preset::matching(&other_side), None);
}

fn one_point(x: f64, y: f64) -> Curve {
    Curve::from_stored(true, &[p(x, y)], &[]).unwrap()
}

#[test]
fn a_response_with_nothing_set_leaves_a_pose_and_a_packet_as_they_are_to_the_bit() {
    let packet = [-1.25, 0.1 + 0.2, -0.0, 200.5, -359.999, 1e-300];
    assert_eq!(Response::default().apply_packet(packet).map(f64::to_bits), packet.map(f64::to_bits));
    // (A quaternion that is not its angles': it is not made again.)
    let pose = Pose { x: 1.0, y: 2.0, z: 3.0, yaw: 33.3, pitch: -12.000001, roll: 1e-9, quat: Quat::new(0.5, 0.5, 0.5, 0.5), capture_ns: 7 };
    assert_eq!(Response::default().apply(&pose), pose);
}

#[test]
fn a_kept_side_that_is_not_used_leaves_an_axis_even() {
    let kept = AxisResponse { sensitivity: 1.0, curve: Curve { neg: side(&[(30.0, 90.0)]), ..Curve::default() } };
    assert!(kept.is_even());
    assert!(!AxisResponse { curve: Curve { linked: false, ..kept.curve }, ..kept }.is_even());
}

#[test]
fn the_sensitivity_scales_what_the_curve_gives_on_its_own_axis_alone() {
    let mut response = Response::default();
    *response.axis_mut(Axis::Yaw) = AxisResponse { sensitivity: 0.5, curve: one_point(30.0, 120.0) };
    *response.axis_mut(Axis::X) = AxisResponse { sensitivity: 2.0, curve: Curve::default() };
    assert_eq!(response.apply_packet([4.0, 5.0, 6.0, -30.0, 7.0, 8.0]), [8.0, 5.0, 6.0, -60.0, 7.0, 8.0]);
}

#[test]
fn a_shaped_axis_is_held_to_straight_behind_to_straight_up_and_to_what_a_receiver_takes() {
    let quick = AxisResponse { sensitivity: 5.0, curve: Curve::default() };
    assert_eq!(quick.apply(Axis::Yaw, 100.0), 180.0);
    assert_eq!(quick.apply(Axis::Roll, -100.0), -180.0);
    assert_eq!(quick.apply(Axis::Pitch, -100.0), -90.0);
    assert_eq!(quick.apply(Axis::Z, 100.0), 500.0);
    assert_eq!(quick.apply(Axis::Z, -9_000.0), -10_000.0);
}

#[test]
fn no_preset_tips_the_view_past_straight_up_or_down() {
    for preset in Preset::ALL {
        let response = Response::from_fn(|axis| AxisResponse { sensitivity: 1.0, curve: preset.curve(axis) });
        for pitch in [-60.0, -35.0, 35.0, 60.0] {
            let shaped = response.apply(&Pose { pitch, quat: from_euler_yxz(0.0, pitch, 0.0), ..Pose::ZERO });
            assert!(shaped.pitch.abs() <= 90.0, "{preset:?} made {} of a pitch of {pitch}", shaped.pitch);
        }
    }
}

#[test]
fn points_as_far_apart_as_they_can_be_stored_never_give_a_pose_that_is_no_number() {
    for points in [&[(1e-300, 1e300)][..], &[(1e-300, 1e300), (2e-300, f64::MAX)], &[(1e-300, 1e-300), (1e300, f64::MAX)]] {
        let axis = AxisResponse { sensitivity: 5.0, curve: linked(points) };
        for v in [0.0, -0.0, 1e-300, 1.5e-300, 20.0, -90.0] {
            assert!(axis.apply(Axis::Yaw, v).is_finite(), "{points:?} at {v}");
        }
    }
}

#[test]
fn a_turn_counted_the_long_way_round_is_shaped_the_short_way() {
    let yaw = AxisResponse { sensitivity: 2.0, curve: Curve::default() };
    assert_eq!(yaw.apply(Axis::Yaw, 350.0), -20.0);
    assert_eq!(yaw.apply(Axis::Yaw, -350.0), 20.0);
    assert_eq!(yaw.apply(Axis::Yaw, 180.0), 180.0);
    assert_eq!(yaw.apply(Axis::X, 350.0), 700.0, "a move is not a turn");
}

#[test]
fn a_shaped_poses_quaternion_is_that_of_its_shaped_angles() {
    let mut response = Response::default();
    *response.axis_mut(Axis::Yaw) = AxisResponse { sensitivity: 2.0, curve: Curve::default() };
    let pose = Pose { x: 1.0, yaw: 20.0, pitch: 10.0, roll: 5.0, quat: from_euler_yxz(20.0, 10.0, 5.0), capture_ns: 9, ..Pose::ZERO };
    let shaped = response.apply(&pose);
    assert_eq!((shaped.x, shaped.yaw, shaped.pitch, shaped.roll, shaped.capture_ns), (1.0, 40.0, 10.0, 5.0, 9));
    assert_eq!(shaped.quat, from_euler_yxz(40.0, 10.0, 5.0));
}
