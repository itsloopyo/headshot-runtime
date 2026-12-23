// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Response curves ([`headshot::response`]) behind the C ABI: `headshot_response_*`, declared in
//! include/headshot.h, which says what each function takes. A curve is a plain struct the app
//! owns, and each rule that changes one writes it in place.

use std::ffi::c_char;

use headshot::response::{measured_enough, Axis, Curve, Fault, Kind, Points, Preset, Side, MAX_POINTS};

/// One point of a curve: two doubles, `x` then `y`.
pub use headshot::response::Point as HeadshotResponsePoint;

pub const HEADSHOT_RESPONSE_MAX_POINTS: usize = MAX_POINTS;

pub const HEADSHOT_RESPONSE_ROTATION: i32 = 0;
pub const HEADSHOT_RESPONSE_POSITION: i32 = 1;

pub const HEADSHOT_RESPONSE_NEG: i32 = 0;
pub const HEADSHOT_RESPONSE_POS: i32 = 1;

pub const HEADSHOT_RESPONSE_AXIS_YAW: i32 = 0;
pub const HEADSHOT_RESPONSE_AXIS_PITCH: i32 = 1;
pub const HEADSHOT_RESPONSE_AXIS_ROLL: i32 = 2;
pub const HEADSHOT_RESPONSE_AXIS_X: i32 = 3;
pub const HEADSHOT_RESPONSE_AXIS_Y: i32 = 4;
pub const HEADSHOT_RESPONSE_AXIS_Z: i32 = 5;
pub const HEADSHOT_RESPONSE_AXES: usize = 6;

pub const HEADSHOT_RESPONSE_VALID: i32 = 0;
pub const HEADSHOT_RESPONSE_TOO_MANY_POINTS: i32 = 1;
pub const HEADSHOT_RESPONSE_NOT_FINITE: i32 = 2;
pub const HEADSHOT_RESPONSE_X_NOT_INCREASING: i32 = 3;
pub const HEADSHOT_RESPONSE_Y_NOT_POSITIVE: i32 = 4;
pub const HEADSHOT_RESPONSE_Y_DECREASING: i32 = 5;

/// A curve: `pos_count` of `pos` and `neg_count` of `neg` are its points, each count 0 to
/// HEADSHOT_RESPONSE_MAX_POINTS. All zeros is not the default, which is linked:
/// headshot_response_identity gives that.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadshotResponseCurve {
    pub linked: bool,
    pub pos_count: i32,
    pub neg_count: i32,
    pub pos: [HeadshotResponsePoint; HEADSHOT_RESPONSE_MAX_POINTS],
    pub neg: [HeadshotResponsePoint; HEADSHOT_RESPONSE_MAX_POINTS],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadshotResponseLimits {
    pub input: f64,
    pub output: f64,
    pub spacing: f64,
    pub single_point_min: f64,
    pub default_handle: f64,
    pub measure_min: f64,
    pub min_output: f64,
}

fn kind(code: i32) -> Option<Kind> {
    match code {
        HEADSHOT_RESPONSE_ROTATION => Some(Kind::Rotation),
        HEADSHOT_RESPONSE_POSITION => Some(Kind::Position),
        _ => None,
    }
}

fn side(code: i32) -> Option<Side> {
    match code {
        HEADSHOT_RESPONSE_NEG => Some(Side::Neg),
        HEADSHOT_RESPONSE_POS => Some(Side::Pos),
        _ => None,
    }
}

/// A gain, or a look to store.
fn above_zero(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

fn points_in(points: &[HeadshotResponsePoint; HEADSHOT_RESPONSE_MAX_POINTS], count: i32) -> Option<Points> {
    let count = usize::try_from(count).ok().filter(|&count| count <= MAX_POINTS)?;
    Some(Points::trusted(&points[..count]))
}

/// The curve a caller gave, or None for a count that is not 0 to HEADSHOT_RESPONSE_MAX_POINTS.
/// Its points are taken as they are: only headshot_response_side_fault checks them.
fn curve_in(curve: &HeadshotResponseCurve) -> Option<Curve> {
    Some(Curve { linked: curve.linked, pos: points_in(&curve.pos, curve.pos_count)?, neg: points_in(&curve.neg, curve.neg_count)? })
}

fn points_out(points: &Points) -> [HeadshotResponsePoint; HEADSHOT_RESPONSE_MAX_POINTS] {
    let mut out = [HeadshotResponsePoint::default(); HEADSHOT_RESPONSE_MAX_POINTS];
    out[..points.len()].copy_from_slice(points);
    out
}

fn curve_out(curve: &Curve) -> HeadshotResponseCurve {
    HeadshotResponseCurve { linked: curve.linked, pos_count: curve.pos.len() as i32, neg_count: curve.neg.len() as i32, pos: points_out(&curve.pos), neg: points_out(&curve.neg) }
}

/// Writes what `rule` gives over `curve`, and says whether it gave one.
unsafe fn edit(curve: *mut HeadshotResponseCurve, rule: impl FnOnce(Curve) -> Option<Curve>) -> bool {
    let Some(edited) = curve_in(&*curve).and_then(rule) else { return false };
    *curve = curve_out(&edited);
    true
}

/// The default curve: linked, with no points.
#[no_mangle]
pub extern "C" fn headshot_response_identity() -> HeadshotResponseCurve {
    curve_out(&Curve::default())
}

/// # Safety
/// `pos` and `neg` each point at as many points as their count says, or are null with a count
/// of 0, and `out` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_make(linked: bool, pos: *const HeadshotResponsePoint, pos_count: usize, neg: *const HeadshotResponsePoint, neg_count: usize, out: *mut HeadshotResponseCurve) -> bool {
    if pos_count > MAX_POINTS || neg_count > MAX_POINTS {
        return false;
    }
    let mut made = HeadshotResponseCurve { linked, pos_count: pos_count as i32, neg_count: neg_count as i32, pos: Default::default(), neg: Default::default() };
    if pos_count > 0 {
        made.pos[..pos_count].copy_from_slice(std::slice::from_raw_parts(pos, pos_count));
    }
    if neg_count > 0 {
        made.neg[..neg_count].copy_from_slice(std::slice::from_raw_parts(neg, neg_count));
    }
    *out = made;
    true
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve and `out` at HEADSHOT_RESPONSE_MAX_POINTS points.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_stored(curve: *const HeadshotResponseCurve, side_code: i32, out: *mut HeadshotResponsePoint) -> i32 {
    let (Some(taken), Some(side)) = (curve_in(&*curve), side(side_code)) else { return -1 };
    let points = if side == Side::Pos { taken.pos } else { taken.neg };
    std::slice::from_raw_parts_mut(out, points.len()).copy_from_slice(&points);
    points.len() as i32
}

/// # Safety
/// `points` points at `count` points, or is null with a count of 0.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_side_fault(points: *const HeadshotResponsePoint, count: usize) -> i32 {
    let stored: &[HeadshotResponsePoint] = if count > 0 { std::slice::from_raw_parts(points, count) } else { &[] };
    match Points::from_stored(stored) {
        Ok(_) => HEADSHOT_RESPONSE_VALID,
        Err(Fault::TooManyPoints(_)) => HEADSHOT_RESPONSE_TOO_MANY_POINTS,
        Err(Fault::NotFinite(_)) => HEADSHOT_RESPONSE_NOT_FINITE,
        Err(Fault::XNotIncreasing(_)) => HEADSHOT_RESPONSE_X_NOT_INCREASING,
        Err(Fault::YNotPositive(_)) => HEADSHOT_RESPONSE_Y_NOT_POSITIVE,
        Err(Fault::YDecreasing(_)) => HEADSHOT_RESPONSE_Y_DECREASING,
    }
}

/// # Safety
/// `out` points at a HeadshotResponseLimits.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_limits(kind_code: i32, out: *mut HeadshotResponseLimits) -> bool {
    let Some(kind) = kind(kind_code) else { return false };
    let l = kind.limits();
    *out = HeadshotResponseLimits { input: l.input, output: l.output, spacing: l.spacing, single_point_min: l.single_point_min, default_handle: l.default_handle, measure_min: l.measure_min, min_output: l.min_output };
    true
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_respond(curve: *const HeadshotResponseCurve, value: f64) -> f64 {
    match curve_in(&*curve) {
        Some(curve) => curve.respond(value),
        None => f64::NAN,
    }
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve and `out` at HEADSHOT_RESPONSE_MAX_POINTS points.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_handles(curve: *const HeadshotResponseCurve, kind_code: i32, side_code: i32, out: *mut HeadshotResponsePoint) -> i32 {
    let (Some(taken), Some(kind), Some(side)) = (curve_in(&*curve), kind(kind_code), side(side_code)) else { return -1 };
    let handles = taken.handles(kind, side);
    std::slice::from_raw_parts_mut(out, handles.len()).copy_from_slice(&handles);
    handles.len() as i32
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_move_point(curve: *mut HeadshotResponseCurve, kind_code: i32, side_code: i32, index: i32, x: f64, shown_y: f64, gain: f64) -> bool {
    let (Some(kind), Some(side), Ok(index)) = (kind(kind_code), side(side_code), usize::try_from(index)) else { return false };
    let (x, shown_y) = ((!x.is_nan()).then_some(x), (!shown_y.is_nan()).then_some(shown_y));
    if shown_y.is_some() && !above_zero(gain) {
        return false;
    }
    edit(curve, |c| (index < c.handles(kind, side).len()).then(|| c.move_point(kind, side, index, x, shown_y, gain)))
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_set_reach(curve: *mut HeadshotResponseCurve, kind_code: i32, side_code: i32, x: f64) -> bool {
    let (Some(kind), Some(side)) = (kind(kind_code), side(side_code)) else { return false };
    !x.is_nan() && edit(curve, |c| Some(c.set_reach(kind, side, x)))
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_set_look(curve: *mut HeadshotResponseCurve, kind_code: i32, side_code: i32, shown: f64, gain: f64) -> bool {
    let (Some(kind), Some(side)) = (kind(kind_code), side(side_code)) else { return false };
    !shown.is_nan() && above_zero(gain) && edit(curve, |c| Some(c.set_look(kind, side, shown, gain)))
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_set_linked(curve: *mut HeadshotResponseCurve, linked: bool) -> bool {
    edit(curve, |c| Some(c.set_linked(linked)))
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_make_even(curve: *mut HeadshotResponseCurve, side_code: i32) -> bool {
    let Some(side) = side(side_code) else { return false };
    edit(curve, |c| Some(c.make_even(side)))
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_look_preset(curve: *mut HeadshotResponseCurve, kind_code: i32, side_code: i32, look: f64, gain: f64) -> bool {
    let (Some(kind), Some(side)) = (kind(kind_code), side(side_code)) else { return false };
    above_zero(look) && above_zero(gain) && edit(curve, |c| Some(c.look_preset(kind, side, look, gain)))
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_can_add_point(curve: *const HeadshotResponseCurve, kind_code: i32, side_code: i32) -> bool {
    let (Some(taken), Some(kind), Some(side)) = (curve_in(&*curve), kind(kind_code), side(side_code)) else { return false };
    taken.can_add_point(kind, side)
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_add_point(curve: *mut HeadshotResponseCurve, kind_code: i32, side_code: i32) -> i32 {
    let (Some(kind), Some(side)) = (kind(kind_code), side(side_code)) else { return -1 };
    let mut selected = -1;
    edit(curve, |c| {
        let (added, index) = c.add_point(kind, side)?;
        selected = index as i32;
        Some(added)
    });
    selected
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_can_remove_point(curve: *const HeadshotResponseCurve, side_code: i32) -> bool {
    let (Some(taken), Some(side)) = (curve_in(&*curve), side(side_code)) else { return false };
    taken.can_remove_point(side)
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_remove_point(curve: *mut HeadshotResponseCurve, side_code: i32, index: i32) -> i32 {
    let (Some(side), Ok(index)) = (side(side_code), usize::try_from(index)) else { return -1 };
    let mut selected = -1;
    edit(curve, |c| {
        let (left, outermost) = (index < c.side(side).len()).then(|| c.remove_point(side, index)).flatten()?;
        selected = outermost as i32;
        Some(left)
    });
    selected
}

#[no_mangle]
pub extern "C" fn headshot_response_measured_enough(kind_code: i32, neg: f64, pos: f64) -> bool {
    kind(kind_code).is_some_and(|kind| measured_enough(kind, neg, pos))
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_measure_both(curve: *mut HeadshotResponseCurve, kind_code: i32, neg: f64, pos: f64) -> bool {
    let Some(kind) = kind(kind_code) else { return false };
    measured_enough(kind, neg, pos) && edit(curve, |c| Some(c.measure_both(kind, neg, pos)))
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_measure_each(curve: *mut HeadshotResponseCurve, kind_code: i32, neg: f64, pos: f64) -> bool {
    let Some(kind) = kind(kind_code) else { return false };
    measured_enough(kind, neg, pos) && edit(curve, |c| Some(c.measure_each(kind, neg, pos)))
}

/// # Safety
/// `curve` points at a HeadshotResponseCurve and `out` at `count` points.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_sample(curve: *const HeadshotResponseCurve, kind_code: i32, gain: f64, out: *mut HeadshotResponsePoint, count: usize) -> bool {
    let (Some(taken), Some(kind)) = (curve_in(&*curve), kind(kind_code)) else { return false };
    if count < 2 || !above_zero(gain) {
        return false;
    }
    taken.sample(kind, gain, std::slice::from_raw_parts_mut(out, count));
    true
}

fn axis(code: i32) -> Option<Axis> {
    Axis::ALL.get(usize::try_from(code).ok()?).copied()
}

fn preset(index: i32) -> Option<Preset> {
    Preset::ALL.get(usize::try_from(index).ok()?).copied()
}

/// The HEADSHOT_RESPONSE kind of a HEADSHOT_RESPONSE_AXIS, or -1 for an axis that is not one.
#[no_mangle]
pub extern "C" fn headshot_response_axis_kind(axis_code: i32) -> i32 {
    match axis(axis_code).map(Axis::kind) {
        Some(Kind::Rotation) => HEADSHOT_RESPONSE_ROTATION,
        Some(Kind::Position) => HEADSHOT_RESPONSE_POSITION,
        None => -1,
    }
}

#[no_mangle]
pub extern "C" fn headshot_response_preset_count() -> i32 {
    Preset::ALL.len() as i32
}

/// The string is the library's own, and lasts as long as it does.
#[no_mangle]
pub extern "C" fn headshot_response_preset_id(index: i32) -> *const c_char {
    match preset(index) {
        Some(Preset::Even) => c"even".as_ptr(),
        Some(Preset::Cockpit) => c"cockpit".as_ptr(),
        Some(Preset::LookBehind) => c"look-behind".as_ptr(),
        None => std::ptr::null(),
    }
}

/// # Safety
/// `out` points at a HeadshotResponseCurve.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_preset_curve(index: i32, axis_code: i32, out: *mut HeadshotResponseCurve) -> bool {
    let (Some(preset), Some(axis)) = (preset(index), axis(axis_code)) else { return false };
    *out = curve_out(&preset.curve(axis));
    true
}

/// # Safety
/// `curves` points at HEADSHOT_RESPONSE_AXES curves.
#[no_mangle]
pub unsafe extern "C" fn headshot_response_preset_matching(curves: *const HeadshotResponseCurve) -> i32 {
    let given = &*curves.cast::<[HeadshotResponseCurve; HEADSHOT_RESPONSE_AXES]>();
    let mut taken = [Curve::default(); HEADSHOT_RESPONSE_AXES];
    for (to, from) in taken.iter_mut().zip(given) {
        let Some(curve) = curve_in(from) else { return -1 };
        *to = curve;
    }
    match Preset::matching(&taken) {
        Some(found) => Preset::ALL.iter().position(|&preset| preset == found).expect("a preset is one of them all") as i32,
        None => -1,
    }
}
