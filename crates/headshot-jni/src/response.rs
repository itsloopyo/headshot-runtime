// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Response curves ([`headshot::response`]) behind the native methods of
//! `com.itsloopyo.headshot.HeadshotResponseNative`, which `HeadshotResponse` wraps. There is no
//! handle: a curve crosses as [`CURVE_VALUES`] doubles, and a rule that changes one writes the
//! array it was given.

use headshot::response::{measured_enough, Axis, Curve, Fault, Kind, Point, Points, Preset, Side, MAX_POINTS};
use jni::objects::{JClass, JDoubleArray};
use jni::sys::{jboolean, jdouble, jint, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;

use crate::{guarded, ARGUMENT};

/// A curve in a Kotlin DoubleArray: linked (1 or 0), how many points `pos` has, how many `neg`
/// has, then `pos` as [`MAX_POINTS`] pairs of x and y, then `neg` the same.
pub const CURVE_VALUES: usize = 3 + 4 * MAX_POINTS;
/// A kind's limits in a Kotlin DoubleArray: input, output, spacing, single_point_min,
/// default_handle, measure_min, min_output.
pub const LIMITS_VALUES: usize = 7;

/// The six axes' curves in a Kotlin DoubleArray, one after another in [`Axis::ALL`]'s order.
pub const CURVES_VALUES: usize = 6 * CURVE_VALUES;

pub const KIND_ROTATION: jint = 0;
pub const KIND_POSITION: jint = 1;
pub const SIDE_NEG: jint = 0;
pub const SIDE_POS: jint = 1;

fn kind(code: jint) -> Result<Kind, String> {
    match code {
        KIND_ROTATION => Ok(Kind::Rotation),
        KIND_POSITION => Ok(Kind::Position),
        other => Err(format!("a kind of {other}: it is {KIND_ROTATION} for rotation or {KIND_POSITION} for position")),
    }
}

fn side(code: jint) -> Result<Side, String> {
    match code {
        SIDE_NEG => Ok(Side::Neg),
        SIDE_POS => Ok(Side::Pos),
        other => Err(format!("a side of {other}: it is {SIDE_NEG} for neg or {SIDE_POS} for pos")),
    }
}

fn above_zero(what: &str, value: f64) -> Result<f64, String> {
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err(format!("a {what} of {value}: it is finite and above 0"))
    }
}

fn a_number(what: &str, value: f64) -> Result<f64, String> {
    if value.is_nan() {
        Err(format!("a {what} that is not a number"))
    } else {
        Ok(value)
    }
}

fn points_in(count: f64, pairs: &[f64]) -> Result<Points, String> {
    if !(count >= 0.0 && count <= MAX_POINTS as f64 && count.fract() == 0.0) {
        return Err(format!("a side of {count} points: it holds 0 to {MAX_POINTS}"));
    }
    let mut points = [Point::default(); MAX_POINTS];
    for (point, pair) in points.iter_mut().zip(pairs.chunks_exact(2)) {
        *point = Point { x: pair[0], y: pair[1] };
    }
    Ok(Points::trusted(&points[..count as usize]))
}

/// The curve Kotlin gave. Only its counts are checked: [`side_fault`] checks points.
pub fn curve_in(values: &[f64; CURVE_VALUES]) -> Result<Curve, String> {
    let (pos, neg) = values[3..].split_at(2 * MAX_POINTS);
    Ok(Curve { linked: values[0] != 0.0, pos: points_in(values[1], pos)?, neg: points_in(values[2], neg)? })
}

pub fn curve_out(curve: &Curve) -> [f64; CURVE_VALUES] {
    let mut values = [0.0; CURVE_VALUES];
    values[0] = if curve.linked { 1.0 } else { 0.0 };
    values[1] = curve.pos.len() as f64;
    values[2] = curve.neg.len() as f64;
    let (pos, neg) = values[3..].split_at_mut(2 * MAX_POINTS);
    for (pairs, points) in [(pos, &curve.pos), (neg, &curve.neg)] {
        for (pair, point) in pairs.chunks_exact_mut(2).zip(points.iter()) {
            pair.copy_from_slice(&[point.x, point.y]);
        }
    }
    values
}

/// 0 for a side storage may hold, given as pairs of x and y, or its first fault: 1 too many
/// points, 2 a number that is not finite, 3 an x not above the one before it, 4 a y not above
/// 0, 5 a y below the one before it. An odd count of doubles is refused.
pub fn side_fault(pairs: &[f64]) -> Result<jint, String> {
    if pairs.len() % 2 != 0 {
        return Err(format!("points are pairs of x and y, and {} doubles is not a whole number of them", pairs.len()));
    }
    if pairs.len() / 2 > MAX_POINTS {
        return Ok(1);
    }
    let mut points = [Point::default(); MAX_POINTS];
    for (point, pair) in points.iter_mut().zip(pairs.chunks_exact(2)) {
        *point = Point { x: pair[0], y: pair[1] };
    }
    Ok(match Points::from_stored(&points[..pairs.len() / 2]) {
        Ok(_) => 0,
        Err(Fault::TooManyPoints(_)) => 1,
        Err(Fault::NotFinite(_)) => 2,
        Err(Fault::XNotIncreasing(_)) => 3,
        Err(Fault::YNotPositive(_)) => 4,
        Err(Fault::YDecreasing(_)) => 5,
    })
}

fn axis(code: jint) -> Result<Axis, String> {
    usize::try_from(code).ok().and_then(|index| Axis::ALL.get(index).copied()).ok_or_else(|| format!("an axis of {code}: it is 0 to 5, for yaw, pitch, roll, x, y and z"))
}

fn preset(index: jint) -> Result<Preset, String> {
    usize::try_from(index).ok().and_then(|index| Preset::ALL.get(index).copied()).ok_or_else(|| format!("a preset of {index}: there are {}, counted from 0", Preset::ALL.len()))
}

/// A preset's curve for one axis, the preset by its place in [`Preset::ALL`] and the axis by
/// its place in [`Axis::ALL`].
pub fn preset_curve(preset_index: jint, axis_code: jint) -> Result<[f64; CURVE_VALUES], String> {
    Ok(curve_out(&preset(preset_index)?.curve(axis(axis_code)?)))
}

/// The place in [`Preset::ALL`] of the preset six curves are, or -1 for any other set.
pub fn preset_matching(values: &[f64; CURVES_VALUES]) -> Result<jint, String> {
    let mut curves = [Curve::default(); 6];
    for (curve, values) in curves.iter_mut().zip(values.chunks_exact(CURVE_VALUES)) {
        *curve = curve_in(values.try_into().expect("a chunk is one curve"))?;
    }
    Ok(match Preset::matching(&curves) {
        Some(found) => Preset::ALL.iter().position(|&preset| preset == found).expect("a preset is one of them all") as jint,
        None => -1,
    })
}

pub fn limits(kind_code: jint) -> Result<[f64; LIMITS_VALUES], String> {
    let l = kind(kind_code)?.limits();
    Ok([l.input, l.output, l.spacing, l.single_point_min, l.default_handle, l.measure_min, l.min_output])
}

/// NaN for `x` or `shown_y` leaves that one as it is.
pub fn move_point(curve: &Curve, kind_code: jint, side_code: jint, index: jint, x: f64, shown_y: f64, gain: f64) -> Result<Curve, String> {
    let (kind, side) = (kind(kind_code)?, side(side_code)?);
    let handles = curve.handles(kind, side).len();
    let index = usize::try_from(index).ok().filter(|&index| index < handles).ok_or_else(|| format!("handle {index} of a side that shows {handles}"))?;
    let shown_y = if shown_y.is_nan() { None } else { Some(shown_y) };
    if shown_y.is_some() {
        above_zero("gain", gain)?;
    }
    Ok(curve.move_point(kind, side, index, (!x.is_nan()).then_some(x), shown_y, gain))
}

pub fn set_reach(curve: &Curve, kind_code: jint, side_code: jint, x: f64) -> Result<Curve, String> {
    Ok(curve.set_reach(kind(kind_code)?, side(side_code)?, a_number("reach", x)?))
}

pub fn set_look(curve: &Curve, kind_code: jint, side_code: jint, shown: f64, gain: f64) -> Result<Curve, String> {
    Ok(curve.set_look(kind(kind_code)?, side(side_code)?, a_number("look", shown)?, above_zero("gain", gain)?))
}

pub fn look_preset(curve: &Curve, kind_code: jint, side_code: jint, look: f64, gain: f64) -> Result<Curve, String> {
    Ok(curve.look_preset(kind(kind_code)?, side(side_code)?, above_zero("look", look)?, above_zero("gain", gain)?))
}

/// The curve with a point added and that point's index, or None where none is added.
pub fn add_point(curve: &Curve, kind_code: jint, side_code: jint) -> Result<Option<(Curve, usize)>, String> {
    Ok(curve.add_point(kind(kind_code)?, side(side_code)?))
}

/// The curve with a point removed and the outermost's index, or None for a side with one
/// point or none.
pub fn remove_point(curve: &Curve, side_code: jint, index: jint) -> Result<Option<(Curve, usize)>, String> {
    let side = side(side_code)?;
    let points = curve.side(side).len();
    if points <= 1 {
        return Ok(None);
    }
    let index = usize::try_from(index).ok().filter(|&index| index < points).ok_or_else(|| format!("point {index} of a side with {points}"))?;
    Ok(curve.remove_point(side, index))
}

pub fn measure(curve: &Curve, kind_code: jint, neg: f64, pos: f64, each_way: bool) -> Result<Curve, String> {
    let kind = kind(kind_code)?;
    if !measured_enough(kind, neg, pos) {
        return Err(format!("measured reaches of {neg} and {pos}: each is finite and at least {}", kind.limits().measure_min));
    }
    Ok(if each_way { curve.measure_each(kind, neg, pos) } else { curve.measure_both(kind, neg, pos) })
}

fn read<const N: usize>(env: &mut JNIEnv, array: &JDoubleArray, what: &str) -> Result<[f64; N], String> {
    let length = env.get_array_length(array).map_err(|e| e.to_string())?;
    if length as usize != N {
        return Err(format!("{what} is {N} doubles, not {length}"));
    }
    let mut values = [0.0; N];
    env.get_double_array_region(array, 0, &mut values).map_err(|e| e.to_string())?;
    Ok(values)
}

fn read_curve(env: &mut JNIEnv, array: &JDoubleArray) -> Result<Curve, String> {
    curve_in(&read::<CURVE_VALUES>(env, array, "a curve")?)
}

fn write_curve(env: &mut JNIEnv, array: &JDoubleArray, curve: &Curve) -> Result<(), String> {
    env.set_double_array_region(array, 0, &curve_out(curve)).map_err(|e| e.to_string())
}

/// Reads the curve in `array`, and writes what `rule` gives of it back.
fn edit(env: &mut JNIEnv, array: &JDoubleArray, rule: impl FnOnce(&Curve) -> Result<Curve, String>) {
    guarded(env, ARGUMENT, (), |env| {
        let edited = rule(&read_curve(env, array)?)?;
        write_curve(env, array, &edited)
    })
}

/// As [`edit`], for a rule that may refuse: the index the rule gives, or -1 with the array
/// untouched.
fn edit_selecting(env: &mut JNIEnv, array: &JDoubleArray, rule: impl FnOnce(&Curve) -> Result<Option<(Curve, usize)>, String>) -> jint {
    guarded(env, ARGUMENT, -1, |env| {
        let Some((edited, selected)) = rule(&read_curve(env, array)?)? else { return Ok(-1) };
        write_curve(env, array, &edited)?;
        Ok(selected as jint)
    })
}

fn boolean(value: bool) -> jboolean {
    if value {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_respond(mut env: JNIEnv, _: JClass, curve: JDoubleArray, value: jdouble) -> jdouble {
    guarded(&mut env, ARGUMENT, f64::NAN, |env| Ok(read_curve(env, &curve)?.respond(value)))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_sideFault(mut env: JNIEnv, _: JClass, points: JDoubleArray) -> jint {
    guarded(&mut env, ARGUMENT, -1, |env| {
        let length = env.get_array_length(&points).map_err(|e| e.to_string())? as usize;
        let mut pairs = vec![0.0; length];
        env.get_double_array_region(&points, 0, &mut pairs).map_err(|e| e.to_string())?;
        side_fault(&pairs)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_limits(mut env: JNIEnv, _: JClass, kind: jint, out: JDoubleArray) {
    guarded(&mut env, ARGUMENT, (), |env| env.set_double_array_region(&out, 0, &limits(kind)?).map_err(|e| e.to_string()))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_handles(mut env: JNIEnv, _: JClass, curve: JDoubleArray, kind_code: jint, side_code: jint, out: JDoubleArray) -> jint {
    guarded(&mut env, ARGUMENT, -1, |env| {
        let handles = read_curve(env, &curve)?.handles(kind(kind_code)?, side(side_code)?);
        let mut pairs = [0.0; 2 * MAX_POINTS];
        for (pair, point) in pairs.chunks_exact_mut(2).zip(handles.iter()) {
            pair.copy_from_slice(&[point.x, point.y]);
        }
        env.set_double_array_region(&out, 0, &pairs[..2 * handles.len()]).map_err(|e| e.to_string())?;
        Ok(handles.len() as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_movePoint(mut env: JNIEnv, _: JClass, curve: JDoubleArray, kind: jint, side: jint, index: jint, x: jdouble, shown_y: jdouble, gain: jdouble) {
    edit(&mut env, &curve, |c| move_point(c, kind, side, index, x, shown_y, gain))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_setReach(mut env: JNIEnv, _: JClass, curve: JDoubleArray, kind: jint, side: jint, x: jdouble) {
    edit(&mut env, &curve, |c| set_reach(c, kind, side, x))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_setLook(mut env: JNIEnv, _: JClass, curve: JDoubleArray, kind: jint, side: jint, shown: jdouble, gain: jdouble) {
    edit(&mut env, &curve, |c| set_look(c, kind, side, shown, gain))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_setLinked(mut env: JNIEnv, _: JClass, curve: JDoubleArray, linked: jboolean) {
    edit(&mut env, &curve, |c| Ok(c.set_linked(linked != JNI_FALSE)))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_makeEven(mut env: JNIEnv, _: JClass, curve: JDoubleArray, side_code: jint) {
    edit(&mut env, &curve, |c| Ok(c.make_even(side(side_code)?)))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_lookPreset(mut env: JNIEnv, _: JClass, curve: JDoubleArray, kind: jint, side: jint, look: jdouble, gain: jdouble) {
    edit(&mut env, &curve, |c| look_preset(c, kind, side, look, gain))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_canAddPoint(mut env: JNIEnv, _: JClass, curve: JDoubleArray, kind_code: jint, side_code: jint) -> jboolean {
    guarded(&mut env, ARGUMENT, JNI_FALSE, |env| Ok(boolean(read_curve(env, &curve)?.can_add_point(kind(kind_code)?, side(side_code)?))))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_addPoint(mut env: JNIEnv, _: JClass, curve: JDoubleArray, kind: jint, side: jint) -> jint {
    edit_selecting(&mut env, &curve, |c| add_point(c, kind, side))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_canRemovePoint(mut env: JNIEnv, _: JClass, curve: JDoubleArray, side_code: jint) -> jboolean {
    guarded(&mut env, ARGUMENT, JNI_FALSE, |env| Ok(boolean(read_curve(env, &curve)?.can_remove_point(side(side_code)?))))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_removePoint(mut env: JNIEnv, _: JClass, curve: JDoubleArray, side: jint, index: jint) -> jint {
    edit_selecting(&mut env, &curve, |c| remove_point(c, side, index))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_measuredEnough(mut env: JNIEnv, _: JClass, kind_code: jint, neg: jdouble, pos: jdouble) -> jboolean {
    guarded(&mut env, ARGUMENT, JNI_FALSE, |_| Ok(boolean(measured_enough(kind(kind_code)?, neg, pos))))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_measureBoth(mut env: JNIEnv, _: JClass, curve: JDoubleArray, kind: jint, neg: jdouble, pos: jdouble) {
    edit(&mut env, &curve, |c| measure(c, kind, neg, pos, false))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_measureEach(mut env: JNIEnv, _: JClass, curve: JDoubleArray, kind: jint, neg: jdouble, pos: jdouble) {
    edit(&mut env, &curve, |c| measure(c, kind, neg, pos, true))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_sample(mut env: JNIEnv, _: JClass, curve: JDoubleArray, kind_code: jint, gain: jdouble, out: JDoubleArray) {
    guarded(&mut env, ARGUMENT, (), |env| {
        let (curve, kind) = (read_curve(env, &curve)?, kind(kind_code)?);
        let length = env.get_array_length(&out).map_err(|e| e.to_string())? as usize;
        if length < 4 || length % 2 != 0 {
            return Err(format!("the samples are two or more pairs of x and y, and {length} doubles is not"));
        }
        let mut samples = vec![Point::default(); length / 2];
        curve.sample(kind, above_zero("gain", gain)?, &mut samples);
        let pairs: Vec<f64> = samples.iter().flat_map(|p| [p.x, p.y]).collect();
        env.set_double_array_region(&out, 0, &pairs).map_err(|e| e.to_string())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_presetCurve(mut env: JNIEnv, _: JClass, preset: jint, axis: jint, out: JDoubleArray) {
    guarded(&mut env, ARGUMENT, (), |env| env.set_double_array_region(&out, 0, &preset_curve(preset, axis)?).map_err(|e| e.to_string()))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotResponseNative_presetMatching(mut env: JNIEnv, _: JClass, curves: JDoubleArray) -> jint {
    guarded(&mut env, ARGUMENT, -1, |env| preset_matching(&read::<CURVES_VALUES>(env, &curves, "six curves")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    fn curve(linked: bool, pos: &[Point], neg: &[Point]) -> Curve {
        Curve::from_stored(linked, pos, neg).unwrap()
    }

    #[test]
    fn a_curve_crosses_as_doubles_and_comes_back_the_same() {
        let c = curve(false, &[p(10.0, 5.0), p(30.0, 120.0)], &[p(25.0, 75.0)]);
        let values = curve_out(&c);
        assert_eq!(values[..7], [0.0, 2.0, 1.0, 10.0, 5.0, 30.0, 120.0]);
        assert_eq!(values[13..15], [25.0, 75.0]);
        assert_eq!(curve_in(&values).unwrap(), c);
        let identity = curve_out(&Curve::default());
        assert_eq!(identity[0], 1.0);
        assert!(identity[1..].iter().all(|&v| v == 0.0));
        assert_eq!(curve_in(&identity).unwrap(), Curve::default());
    }

    #[test]
    fn a_count_that_is_not_0_to_5_is_refused() {
        for count in [-1.0, 6.0, 1.5, f64::NAN, f64::INFINITY] {
            let mut values = curve_out(&Curve::default());
            values[1] = count;
            assert!(curve_in(&values).is_err(), "{count}");
            values[1] = 0.0;
            values[2] = count;
            assert!(curve_in(&values).is_err(), "{count}");
        }
    }

    #[test]
    fn a_stored_side_s_fault_has_its_number() {
        assert_eq!(side_fault(&[]), Ok(0));
        assert_eq!(side_fault(&[10.0, 5.0, 30.0, 120.0]), Ok(0));
        assert_eq!(side_fault(&[1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 5.0, 5.0, 6.0, 6.0]), Ok(1));
        assert_eq!(side_fault(&[f64::NAN, 5.0]), Ok(2));
        assert_eq!(side_fault(&[10.0, 5.0, 10.0, 6.0]), Ok(3));
        assert_eq!(side_fault(&[10.0, 0.0]), Ok(4));
        assert_eq!(side_fault(&[10.0, 5.0, 20.0, 4.0]), Ok(5));
        assert!(side_fault(&[10.0, 5.0, 20.0]).is_err());
    }

    fn six(preset: Preset) -> [f64; CURVES_VALUES] {
        let mut values = [0.0; CURVES_VALUES];
        for (chunk, curve) in values.chunks_exact_mut(CURVE_VALUES).zip(preset.curves()) {
            chunk.copy_from_slice(&curve_out(&curve));
        }
        values
    }

    #[test]
    fn a_preset_s_curves_cross_and_are_matched_back_to_it() {
        for (index, preset) in Preset::ALL.into_iter().enumerate() {
            for axis in Axis::ALL {
                assert_eq!(preset_curve(index as jint, axis.index() as jint).unwrap(), curve_out(&preset.curve(axis)));
            }
            assert_eq!(preset_matching(&six(preset)), Ok(index as jint));
            let mut edited = six(preset);
            edited[4 * CURVE_VALUES..5 * CURVE_VALUES].copy_from_slice(&curve_out(&curve(true, &[p(8.0, 12.0)], &[])));
            assert_eq!(preset_matching(&edited), Ok(-1));
        }
        assert!(preset_curve(3, 0).is_err());
        assert!(preset_curve(-1, 0).is_err());
        assert!(preset_curve(0, 6).is_err());
        assert!(preset_curve(0, -1).is_err());
        let mut bad = six(Preset::Even);
        bad[CURVE_VALUES + 1] = 6.0;
        assert!(preset_matching(&bad).is_err());
    }

    #[test]
    fn the_limits_cross_in_their_order() {
        assert_eq!(limits(KIND_ROTATION).unwrap(), [45.0, 180.0, 3.0, 10.0, 30.0, 5.0, 0.1]);
        assert_eq!(limits(KIND_POSITION).unwrap(), [20.0, 60.0, 1.0, 5.0, 10.0, 2.0, 0.1]);
        assert!(limits(2).is_err());
    }

    #[test]
    fn a_move_leaves_what_is_not_a_number_as_it_is() {
        let c = curve(true, &[p(10.0, 5.0), p(30.0, 60.0)], &[]);
        let moved = |x: f64, y: f64, gain: f64| move_point(&c, KIND_ROTATION, SIDE_POS, 1, x, y, gain).unwrap();
        assert_eq!(moved(40.0, f64::NAN, f64::NAN), c.move_point(Kind::Rotation, Side::Pos, 1, Some(40.0), None, 1.0));
        assert_eq!(moved(f64::NAN, 150.0, 2.0), c.move_point(Kind::Rotation, Side::Pos, 1, None, Some(150.0), 2.0));
        assert_eq!(moved(40.0, 150.0, 2.0), c.move_point(Kind::Rotation, Side::Pos, 1, Some(40.0), Some(150.0), 2.0));
    }

    #[test]
    fn what_the_crate_would_panic_on_is_refused_first() {
        let c = curve(true, &[p(10.0, 5.0), p(30.0, 60.0)], &[]);
        assert!(move_point(&c, KIND_ROTATION, SIDE_POS, 2, 40.0, f64::NAN, 1.0).is_err());
        assert!(move_point(&c, KIND_ROTATION, SIDE_POS, -1, 40.0, f64::NAN, 1.0).is_err());
        assert!(move_point(&c, KIND_ROTATION, SIDE_POS, 1, 40.0, 90.0, 0.0).is_err());
        assert!(move_point(&c, 2, SIDE_POS, 1, 40.0, 90.0, 1.0).is_err());
        assert!(move_point(&c, KIND_ROTATION, 2, 1, 40.0, 90.0, 1.0).is_err());
        assert!(set_reach(&c, KIND_ROTATION, SIDE_POS, f64::NAN).is_err());
        assert!(set_look(&c, KIND_ROTATION, SIDE_POS, 90.0, f64::NAN).is_err());
        assert!(set_look(&c, KIND_ROTATION, SIDE_POS, f64::NAN, 1.0).is_err());
        assert!(look_preset(&c, KIND_ROTATION, SIDE_POS, 0.0, 1.0).is_err());
        assert!(look_preset(&c, KIND_ROTATION, SIDE_POS, 90.0, -2.0).is_err());
        assert!(remove_point(&c, SIDE_POS, 2).is_err());
        assert!(measure(&c, KIND_ROTATION, 0.0, 30.0, false).is_err());
        assert!(measure(&c, KIND_ROTATION, 4.9, 30.0, false).is_err());
        assert!(measure(&c, KIND_ROTATION, 30.0, f64::INFINITY, true).is_err());
    }

    #[test]
    fn the_edits_are_the_crate_s() {
        let c = curve(false, &[p(10.0, 5.0), p(30.0, 60.0)], &[p(25.0, 75.0)]);
        assert_eq!(set_reach(&c, KIND_ROTATION, SIDE_NEG, 40.0).unwrap(), c.set_reach(Kind::Rotation, Side::Neg, 40.0));
        assert_eq!(set_look(&c, KIND_ROTATION, SIDE_NEG, 150.0, 1.5).unwrap(), c.set_look(Kind::Rotation, Side::Neg, 150.0, 1.5));
        assert_eq!(look_preset(&c, KIND_POSITION, SIDE_POS, 40.0, 2.0).unwrap(), c.look_preset(Kind::Position, Side::Pos, 40.0, 2.0));
        assert_eq!(add_point(&c, KIND_ROTATION, SIDE_POS).unwrap(), c.add_point(Kind::Rotation, Side::Pos));
        assert_eq!(remove_point(&c, SIDE_POS, 0).unwrap(), c.remove_point(Side::Pos, 0));
        assert_eq!(remove_point(&c, SIDE_NEG, 0).unwrap(), None);
        assert_eq!(remove_point(&c, SIDE_NEG, 9).unwrap(), None);
        assert_eq!(measure(&c, KIND_ROTATION, 20.0, 40.0, false).unwrap(), c.measure_both(Kind::Rotation, 20.0, 40.0));
        assert_eq!(measure(&c, KIND_ROTATION, 20.0, 40.0, true).unwrap(), c.measure_each(Kind::Rotation, 20.0, 40.0));
    }
}
