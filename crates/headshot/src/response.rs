// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Response curves: how far one axis of the pose goes for how far the head went, and the rules
//! an app's editor changes a curve by.
//!
//! A [`Curve`] is a monotone cubic through (0, 0) and up to [`MAX_POINTS`] points each way, with
//! slope 1 at the centre, so small moves are as they were with no curve. The default is the
//! identity. [`Curve::respond`] applies no gain: the app multiplies what it gives by its own
//! (`respond(v) * gain`). A point's `y` is stored at a gain of 1, and what the user sees and the
//! graph's top are in output units, so each rule that takes a shown value or stops at the
//! graph's top takes the gain too (`shown = gain * y`), and refuses one that is not finite and
//! above 0.
//!
//! A [`Preset`] is the curves of all six axes at once ([`Axis`]), the same in every app. It
//! sets no gain.
//!
//! A [`Response`] is what an app does to a whole pose: a curve and a sensitivity (the gain) for
//! each axis, held to values every receiver of OpenTrack's packets takes. It is for a pose from
//! any tracker, the runtime's own or one that came over the network.
//!
//! [`Points::from_stored`] and [`Curve::from_stored`] check a curve read from storage and say
//! what is wrong with it. Nothing else here checks: the rules take a valid curve and give one.

use serde::{Deserialize, Serialize};

use crate::pose::Pose;
use crate::quat::from_euler_yxz;

/// The most points a side holds.
pub const MAX_POINTS: usize = 5;

/// `x` is how far the head is from the centre and `y` what that becomes at a gain of 1: degrees
/// on a rotation axis, centimetres on a position axis. (In C's layout, as headshot-ffi hands
/// it out as it is.)
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// What is wrong with a stored side, and at which point (counted from 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Fault {
    #[error("{0} points, and a side holds at most 5")]
    TooManyPoints(usize),
    #[error("point {0} has a number that is not finite")]
    NotFinite(usize),
    #[error("point {0}'s x is not above the x before it (0 before the first)")]
    XNotIncreasing(usize),
    #[error("point {0}'s y is not above 0")]
    YNotPositive(usize),
    #[error("point {0}'s y is below the y before it")]
    YDecreasing(usize),
}

/// A stored curve's first fault, and the side it is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a response curve's {side} side: {fault}")]
pub struct Invalid {
    pub side: Side,
    pub fault: Fault,
}

/// One direction of an axis: `Neg` is the side of its negative values as the app sends them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Neg,
    Pos,
}

impl std::fmt::Display for Side {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Side::Neg => "negative",
            Side::Pos => "positive",
        })
    }
}

/// One side's points, in order of `x`. None is the even side: output = input.
#[derive(Debug, Clone, Copy, Default)]
pub struct Points {
    len: usize,
    points: [Point; MAX_POINTS],
}

impl std::ops::Deref for Points {
    type Target = [Point];

    fn deref(&self) -> &[Point] {
        &self.points[..self.len]
    }
}

impl PartialEq for Points {
    fn eq(&self, other: &Points) -> bool {
        **self == **other
    }
}

impl Points {
    /// A side read from storage, or its first fault: more than [`MAX_POINTS`] points, a number
    /// that is not finite, an `x` not above the one before it (0 before the first), a `y` not
    /// above 0, or a `y` below the one before it.
    pub fn from_stored(points: &[Point]) -> Result<Points, Fault> {
        if points.len() > MAX_POINTS {
            return Err(Fault::TooManyPoints(points.len()));
        }
        let mut before = Point { x: 0.0, y: 0.0 };
        for (i, p) in points.iter().enumerate() {
            if !p.x.is_finite() || !p.y.is_finite() {
                return Err(Fault::NotFinite(i));
            }
            if p.x <= before.x {
                return Err(Fault::XNotIncreasing(i));
            }
            if p.y <= 0.0 {
                return Err(Fault::YNotPositive(i));
            }
            if p.y < before.y {
                return Err(Fault::YDecreasing(i));
            }
            before = *p;
        }
        Ok(Points::trusted(points))
    }

    /// Points that were checked before, or that a rule here gave, taken as they are. Panics
    /// for more than [`MAX_POINTS`].
    pub fn trusted(points: &[Point]) -> Points {
        assert!(points.len() <= MAX_POINTS, "a side holds at most {MAX_POINTS} points, not {}", points.len());
        let mut out = Points::default();
        out.points[..points.len()].copy_from_slice(points);
        out.len = points.len();
        out
    }

    fn inserted(&self, index: usize, point: Point) -> Points {
        let mut out = Points { len: self.len + 1, ..*self };
        out.points.copy_within(index..self.len, index + 1);
        out.points[index] = point;
        out
    }

    fn removed(&self, index: usize) -> Points {
        assert!(index < self.len, "point {index} of a side with {}", self.len);
        let mut out = Points { len: self.len - 1, ..*self };
        out.points.copy_within(index + 1..self.len, index);
        out.points[self.len - 1] = Point::default();
        out
    }

    fn with(&self, index: usize, point: Point) -> Points {
        assert!(index < self.len, "point {index} of a side with {}", self.len);
        let mut out = *self;
        out.points[index] = point;
        out
    }
}

/// Whether an axis turns (yaw, pitch, roll, in degrees) or moves (x, y, z, in centimetres).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Rotation,
    Position,
}

/// What an editor holds a kind of axis to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// The graph shows this much input each way, and no point's `x` is moved past it.
    pub input: f64,
    /// The graph's top, in output units: the outermost point is not dragged above it.
    pub output: f64,
    /// A moved point stays this far from its neighbours in `x`.
    pub spacing: f64,
    /// A side's only point is not moved closer to the centre than this.
    pub single_point_min: f64,
    /// Where an even side's handle is shown, on the straight line.
    pub default_handle: f64,
    /// Each side reaches this before a measurement is used.
    pub measure_min: f64,
    /// The lowest `y` a side's first point is moved to, as a point's `y` is above 0.
    pub min_output: f64,
}

impl Kind {
    pub const fn limits(self) -> Limits {
        match self {
            Kind::Rotation => Limits { input: 45.0, output: 180.0, spacing: 3.0, single_point_min: 10.0, default_handle: 30.0, measure_min: 5.0, min_output: 0.1 },
            Kind::Position => Limits { input: 20.0, output: 60.0, spacing: 1.0, single_point_min: 5.0, default_handle: 10.0, measure_min: 2.0, min_output: 0.1 },
        }
    }
}

/// How one axis responds. While `linked`, both directions use `pos`, and `neg` is kept as it
/// is. The default is the identity: linked, with no points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Stored", into = "Stored")]
pub struct Curve {
    pub linked: bool,
    pub pos: Points,
    pub neg: Points,
}

impl Default for Curve {
    fn default() -> Curve {
        Curve { linked: true, pos: Points::default(), neg: Points::default() }
    }
}

/// A curve as it is kept: `{"linked": true, "pos": [{"x": 30, "y": 90}], "neg": []}`. A key
/// left out reads as the default's.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    linked: bool,
    pos: Vec<Point>,
    neg: Vec<Point>,
}

impl Default for Stored {
    fn default() -> Stored {
        Stored { linked: true, pos: Vec::new(), neg: Vec::new() }
    }
}

impl TryFrom<Stored> for Curve {
    type Error = Invalid;

    fn try_from(stored: Stored) -> Result<Curve, Invalid> {
        Curve::from_stored(stored.linked, &stored.pos, &stored.neg)
    }
}

impl From<Curve> for Stored {
    fn from(curve: Curve) -> Stored {
        Stored { linked: curve.linked, pos: curve.pos.to_vec(), neg: curve.neg.to_vec() }
    }
}

/// The curve through (0, 0) and `points` at `a`, which is 0 or more. Fritsch-Carlson slopes
/// keep it from turning back, and past the last point it carries on in a straight line.
pub fn shape(points: &Points, a: f64) -> f64 {
    let n = points.len();
    if n == 0 {
        return a;
    }
    let mut xs = [0.0; MAX_POINTS + 1];
    let mut ys = [0.0; MAX_POINTS + 1];
    for (i, p) in points.iter().enumerate() {
        xs[i + 1] = p.x;
        ys[i + 1] = p.y;
    }
    let mut s = [0.0; MAX_POINTS];
    for i in 0..n {
        // Held to where two multiplied stay finite: an infinite slope times 0 is NaN.
        s[i] = ((ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i])).min(1e150);
    }
    let mut d = [0.0; MAX_POINTS + 1];
    d[0] = (3.0 * s[0]).min(1.0);
    for i in 1..n {
        d[i] = if s[i - 1] > 0.0 && s[i] > 0.0 { 2.0 * s[i - 1] * s[i] / (s[i - 1] + s[i]) } else { 0.0 };
    }
    d[n] = (2.0 * s[n - 1] - d[n - 1]).max(0.0).min(3.0 * s[n - 1]);
    if a >= xs[n] {
        return ys[n] + d[n] * (a - xs[n]);
    }
    let mut i = 0;
    while a >= xs[i + 1] {
        i += 1;
    }
    let h = xs[i + 1] - xs[i];
    let t = (a - xs[i]) / h;
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * ys[i] + (t3 - 2.0 * t2 + t) * h * d[i] + (-2.0 * t3 + 3.0 * t2) * ys[i + 1] + (t3 - t2) * h * d[i + 1]
}

fn checked_gain(gain: f64) -> f64 {
    assert!(gain.is_finite() && gain > 0.0, "a gain of {gain}: it is finite and above 0");
    gain
}

/// A `y` as stored, for a value shown at `gain`: finite, however small the gain.
fn stored_y(shown: f64, gain: f64) -> f64 {
    (shown / checked_gain(gain)).min(f64::MAX)
}

/// `value` held from `low` to `high`. Points already closer than the limits allow (a
/// measurement can leave them so) have no room, and then `current` stays.
fn held(value: f64, low: f64, high: f64, current: f64) -> f64 {
    if low <= high {
        value.max(low).min(high)
    } else {
        current
    }
}

fn allowed_x(points: &Points, limits: &Limits, index: usize, x: f64) -> f64 {
    let before = if index > 0 { points[index - 1].x } else { 0.0 };
    let low = if points.len() == 1 { limits.single_point_min.max(before + limits.spacing) } else { before + limits.spacing };
    let high = if index + 1 == points.len() { limits.input } else { points[index + 1].x - limits.spacing };
    held(x, low, high, points[index].x)
}

/// `top` is the highest `y` the outermost point takes.
fn allowed_y(points: &Points, limits: &Limits, index: usize, y: f64, top: f64) -> f64 {
    let low = if index > 0 { points[index - 1].y } else { limits.min_output };
    let high = if index + 1 == points.len() { top } else { points[index + 1].y };
    held(y, low, high, points[index].y)
}

/// Where a new point goes: the index of the point that ends the widest gap in `x`, counting
/// from 0. None for a full side, or when the widest gap has no room for a point `spacing` from
/// both its ends.
fn widest_gap(points: &Points, limits: &Limits) -> Option<usize> {
    if points.len() == MAX_POINTS {
        return None;
    }
    let (mut widest, mut at, mut before) = (0.0, 0, 0.0);
    for (i, p) in points.iter().enumerate() {
        if p.x - before > widest {
            (widest, at) = (p.x - before, i);
        }
        before = p.x;
    }
    (widest >= 2.0 * limits.spacing).then_some(at)
}

fn measured(points: &Points, limits: &Limits, reach: f64) -> Points {
    assert!(reach.is_finite() && reach >= limits.measure_min, "a measured reach of {reach}: it is finite and at least {}", limits.measure_min);
    let reach = reach.min(limits.input);
    let Some(outer) = points.last() else { return Points::trusted(&[Point { x: reach, y: reach }]) };
    let mut out = *points;
    for p in &mut out.points[..points.len()] {
        *p = Point { x: p.x * reach / outer.x, y: p.y * reach / outer.x };
    }
    out.points[points.len() - 1].x = reach;
    out
}

/// Whether a measurement can be used: each side's reach is finite and at least the kind's
/// `measure_min`.
pub fn measured_enough(kind: Kind, neg: f64, pos: f64) -> bool {
    let least = kind.limits().measure_min;
    neg.is_finite() && pos.is_finite() && neg >= least && pos >= least
}

impl Curve {
    /// A curve read from storage, or its first fault, `pos` looked at first.
    pub fn from_stored(linked: bool, pos: &[Point], neg: &[Point]) -> Result<Curve, Invalid> {
        let pos = Points::from_stored(pos).map_err(|fault| Invalid { side: Side::Pos, fault })?;
        let neg = Points::from_stored(neg).map_err(|fault| Invalid { side: Side::Neg, fault })?;
        Ok(Curve { linked, pos, neg })
    }

    /// What `v` becomes, before the app's gain. A value on an even side comes back as it is,
    /// bit for bit.
    pub fn respond(&self, v: f64) -> f64 {
        let side = if v < 0.0 && !self.linked { &self.neg } else { &self.pos };
        if side.is_empty() {
            return v;
        }
        let out = shape(side, v.abs());
        if v < 0.0 {
            -out
        } else {
            out
        }
    }

    /// The points an edit to `side` changes: `pos` for either side while linked.
    pub fn side(&self, side: Side) -> &Points {
        if self.linked || side == Side::Pos {
            &self.pos
        } else {
            &self.neg
        }
    }

    fn with_side(&self, side: Side, points: Points) -> Curve {
        if self.linked || side == Side::Pos {
            Curve { pos: points, ..*self }
        } else {
            Curve { neg: points, ..*self }
        }
    }

    /// The handles an editor shows for a side: its points, or for an even side one on the
    /// straight line at the kind's `default_handle`, which the first edit stores.
    pub fn handles(&self, kind: Kind, side: Side) -> Points {
        let points = *self.side(side);
        if points.is_empty() {
            let at = kind.limits().default_handle;
            Points::trusted(&[Point { x: at, y: at }])
        } else {
            points
        }
    }

    /// The outermost handle of a side, which the two sliders read: `x` is how far the head
    /// goes, and `gain * y` how far the game does.
    pub fn handle(&self, kind: Kind, side: Side) -> Point {
        let handles = self.handles(kind, side);
        handles[handles.len() - 1]
    }

    /// Moves handle `index` of a side toward `x` and toward `shown_y` (in output units), each
    /// as far as it may go; None leaves that one as it is. `x` stays the kind's `spacing` from
    /// its neighbours and from 0, a side's only point stays at or past `single_point_min`, and
    /// the outermost stops at `input`. `y` stays from the point before's (`min_output` for the
    /// first) to the point after's, and the outermost stops at the graph's top (`output`, so
    /// `output / gain` as stored). On an even side this stores the handle. Panics for an
    /// `index` that is not one of [`Curve::handles`].
    pub fn move_point(&self, kind: Kind, side: Side, index: usize, x: Option<f64>, shown_y: Option<f64>, gain: f64) -> Curve {
        let limits = kind.limits();
        let mut points = self.handles(kind, side);
        assert!(index < points.len(), "point {index} of a side with {}", points.len());
        if let Some(x) = x {
            points = points.with(index, Point { x: allowed_x(&points, &limits, index, x), ..points[index] });
        }
        if let Some(shown_y) = shown_y {
            let y = allowed_y(&points, &limits, index, stored_y(shown_y, gain), stored_y(limits.output, gain));
            points = points.with(index, Point { y, ..points[index] });
        }
        self.with_side(side, points)
    }

    /// "How far you turn your head": the `x` of a side's outermost handle, held as
    /// [`Curve::move_point`] holds it.
    pub fn set_reach(&self, kind: Kind, side: Side, x: f64) -> Curve {
        let last = self.handles(kind, side).len() - 1;
        self.move_point(kind, side, last, Some(x), None, 1.0)
    }

    /// "How far you look in game": the outermost handle's `y` becomes `shown / gain`, and no
    /// lower than the point before's (`min_output` for a side's only point). The graph's top
    /// does not stop it.
    pub fn set_look(&self, kind: Kind, side: Side, shown: f64, gain: f64) -> Curve {
        let limits = kind.limits();
        let points = self.handles(kind, side);
        let last = points.len() - 1;
        let y = allowed_y(&points, &limits, last, stored_y(shown, gain), f64::INFINITY);
        self.with_side(side, points.with(last, Point { y, ..points[last] }))
    }

    /// "Same both ways". Turning it off gives `neg` a copy of `pos` when `neg` is even, so the
    /// curve does not change as the switch is thrown.
    pub fn set_linked(&self, linked: bool) -> Curve {
        let neg = if !linked && self.neg.is_empty() { self.pos } else { self.neg };
        Curve { linked, neg, ..*self }
    }

    /// The "Even" preset: a side with no points, which is the whole axis while linked.
    pub fn make_even(&self, side: Side) -> Curve {
        self.with_side(side, Points::default())
    }

    /// The "Look N" preset: one point at the side's outermost `x` (the kind's `default_handle`
    /// for an even side) with `y = look / gain`, and no lower than `min_output`. Panics for a
    /// `look` that is not finite and above 0.
    pub fn look_preset(&self, kind: Kind, side: Side, look: f64, gain: f64) -> Curve {
        assert!(look.is_finite() && look > 0.0, "a look of {look}: it is finite and above 0");
        let x = self.handle(kind, side).x;
        self.with_side(side, Points::trusted(&[Point { x, y: stored_y(look, gain).max(kind.limits().min_output) }]))
    }

    /// Whether [`Curve::add_point`] would add one.
    pub fn can_add_point(&self, kind: Kind, side: Side) -> bool {
        widest_gap(&self.handles(kind, side), &kind.limits()).is_some()
    }

    /// Adds a point on the curve in the middle of the widest gap in `x`, counting 0 as the
    /// first `x`, and gives the curve with the new point's index, which the editor selects. An
    /// even side gets its handle stored first. None for a side with [`MAX_POINTS`], or whose
    /// widest gap is under twice the kind's `spacing`.
    pub fn add_point(&self, kind: Kind, side: Side) -> Option<(Curve, usize)> {
        let points = self.handles(kind, side);
        let index = widest_gap(&points, &kind.limits())?;
        let before = if index > 0 { points[index - 1] } else { Point { x: 0.0, y: 0.0 } };
        let x = (before.x + points[index].x) / 2.0;
        // (The curve never turns back; this is for rounding on a flat stretch.)
        let y = shape(&points, x).max(before.y).min(points[index].y);
        Some((self.with_side(side, points.inserted(index, Point { x, y })), index))
    }

    /// Whether [`Curve::remove_point`] would remove one.
    pub fn can_remove_point(&self, side: Side) -> bool {
        self.side(side).len() > 1
    }

    /// Removes point `index` of a side and gives the curve with the index of the outermost
    /// point left, which the editor selects. None for a side with one point or none. Panics
    /// for an `index` that is not one of the side's points.
    pub fn remove_point(&self, side: Side, index: usize) -> Option<(Curve, usize)> {
        let points = self.side(side);
        if points.len() <= 1 {
            return None;
        }
        let left = points.removed(index);
        Some((self.with_side(side, left), left.len() - 1))
    }

    /// A measurement used both ways: linked, with `pos` reaching the smaller of the two. The
    /// reach is held to the kind's `input`, and every point's `x` and `y` are scaled by the
    /// same factor, the new reach over the outermost `x`, so the side keeps its shape. An even
    /// side becomes one point on the straight line. Panics for a reach that is not finite or is under the kind's
    /// `measure_min` ([`measured_enough`]).
    pub fn measure_both(&self, kind: Kind, neg: f64, pos: f64) -> Curve {
        Curve { linked: true, pos: measured(&self.pos, &kind.limits(), neg.min(pos)), ..*self }
    }

    /// A measurement used each way: not linked ([`Curve::set_linked`]), each side reaching its
    /// own, as [`Curve::measure_both`] moves one.
    pub fn measure_each(&self, kind: Kind, neg: f64, pos: f64) -> Curve {
        let limits = kind.limits();
        let unlinked = self.set_linked(false);
        Curve { linked: false, pos: measured(&unlinked.pos, &limits, pos), neg: measured(&unlinked.neg, &limits, neg) }
    }

    /// The curve as a graph draws it: `out.len()` inputs evenly spaced from the kind's
    /// `-input` to `input`, each with its output's size at `gain`, held to the graph's top.
    /// Panics for fewer than two, or a gain that is not finite and above 0.
    pub fn sample(&self, kind: Kind, gain: f64, out: &mut [Point]) {
        assert!(out.len() >= 2, "a curve is sampled at two inputs or more, not {}", out.len());
        let gain = checked_gain(gain);
        let limits = kind.limits();
        let last = (out.len() - 1) as f64;
        for (i, point) in out.iter_mut().enumerate() {
            let x = limits.input * (2.0 * i as f64 - last) / last;
            *point = Point { x, y: (self.respond(x) * gain).abs().min(limits.output) };
        }
    }
}

/// The six axes of a pose, in the order a set of six curves is given in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Yaw,
    Pitch,
    Roll,
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Axis; 6] = [Axis::Yaw, Axis::Pitch, Axis::Roll, Axis::X, Axis::Y, Axis::Z];

    pub const fn kind(self) -> Kind {
        match self {
            Axis::Yaw | Axis::Pitch | Axis::Roll => Kind::Rotation,
            Axis::X | Axis::Y | Axis::Z => Kind::Position,
        }
    }

    /// Its place in [`Axis::ALL`], and in a set of six curves.
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// The curves of all six axes at once. A preset sets no gain. The numbers are what people
/// report using, and each variant names where its own come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    /// Every axis the identity: the default, and what a reset gives.
    Even,
    /// Yaw one point (28, 100) and pitch one point (22, 60), both linked; roll, x, y and z
    /// even.
    ///
    /// From Fly Away Simulation's head-tracking guide for MSFS 2024: "Aim for about 90-110
    /// degrees of virtual yaw from 25-30 degrees of real movement", pitch "20-25 degrees real
    /// gives roughly 55-70 degrees virtual", and translation close to 1:1.
    /// <https://flyawaysimulation.com/ask/answers/best-head-tracking-settings-msfs-2024/>
    Cockpit,
    /// Yaw one point (30, 180), linked; pitch [`Preset::Cockpit`]'s; roll, x, y and z even.
    ///
    /// 180 degrees in game from a modest turn of the head is the common setup for combat
    /// flight sims. opentrack's Quick Start wiki: "at 15 degrees movement in game will be 180
    /// deg for the yaw setting". An IL-2 forum profile has yaw 24 at 180
    /// (<https://forum.il2sturmovik.com/topic/31162-mapping-in-trackhat/>). 30 is on the
    /// gentle side of those.
    LookBehind,
}

impl Preset {
    /// Every preset, in the order an app lists them.
    pub const ALL: [Preset; 3] = [Preset::Even, Preset::Cockpit, Preset::LookBehind];

    /// A name that never changes, for an app's storage and its localisation keys.
    pub const fn id(self) -> &'static str {
        match self {
            Preset::Even => "even",
            Preset::Cockpit => "cockpit",
            Preset::LookBehind => "look-behind",
        }
    }

    pub fn from_id(id: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|preset| preset.id() == id)
    }

    /// The preset's curve for one axis.
    pub fn curve(self, axis: Axis) -> Curve {
        let one = |x: f64, y: f64| Curve { pos: Points::trusted(&[Point { x, y }]), ..Curve::default() };
        match (self, axis) {
            (Preset::Cockpit, Axis::Yaw) => one(28.0, 100.0),
            (Preset::LookBehind, Axis::Yaw) => one(30.0, 180.0),
            (Preset::Cockpit | Preset::LookBehind, Axis::Pitch) => one(22.0, 60.0),
            _ => Curve::default(),
        }
    }

    /// The preset's six curves, in [`Axis::ALL`]'s order.
    pub fn curves(self) -> [Curve; 6] {
        Axis::ALL.map(|axis| self.curve(axis))
    }

    /// The preset these six curves are, in [`Axis::ALL`]'s order, or None for any other set.
    /// Curves are compared by the points each direction uses, exactly: a side kept while
    /// linked does not count, and a curve that is not linked with both sides the same is the
    /// linked curve with those points.
    pub fn matching(curves: &[Curve; 6]) -> Option<Preset> {
        let used = |curve: &Curve| (curve.pos, if curve.linked { curve.pos } else { curve.neg });
        Preset::ALL.into_iter().find(|preset| preset.curves().iter().map(used).eq(curves.iter().map(used)))
    }
}

/// What a sensitivity may be.
pub const SENSITIVITY_RANGE: std::ops::RangeInclusive<f64> = 0.1..=5.0;

/// The most a shaped axis comes to either way. Yaw and roll reach straight behind. Pitch stops at
/// straight up and down, as past it the view is upside down, and the presets' pitch gets there
/// from a head pitched 29 degrees. A move stops at the 100 m a receiver takes.
const fn most(axis: Axis) -> f64 {
    match axis {
        Axis::Yaw | Axis::Roll => 180.0,
        Axis::Pitch => 90.0,
        Axis::X | Axis::Y | Axis::Z => 10_000.0,
    }
}

/// One axis of a [`Response`]: its curve, and the sensitivity that scales what the curve gives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisResponse {
    pub sensitivity: f64,
    pub curve: Curve,
}

impl Default for AxisResponse {
    fn default() -> AxisResponse {
        AxisResponse { sensitivity: 1.0, curve: Curve::default() }
    }
}

impl AxisResponse {
    /// Whether every value comes back as it is.
    pub fn is_even(&self) -> bool {
        self.sensitivity == 1.0 && self.curve.pos.is_empty() && (self.curve.linked || self.curve.neg.is_empty())
    }

    /// What `v` becomes on `axis`. An even response gives it back bit for bit. With any other a
    /// turn past straight behind is first read the short way round (350 is -10), as a tracker may
    /// count either way, and what comes out is held to 180 degrees of yaw or roll, 90 of pitch or
    /// 100 m.
    pub fn apply(&self, axis: Axis, v: f64) -> f64 {
        if self.is_even() {
            return v;
        }
        let turned_round = axis.kind() == Kind::Rotation && v.abs() > 180.0;
        let v = if turned_round { v - 360.0 * (v / 360.0).round() } else { v };
        (self.curve.respond(v) * self.sensitivity).clamp(-most(axis), most(axis))
    }
}

/// What is done to each axis of a pose, in [`Axis::ALL`]'s order. The default leaves a pose as it
/// is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Response(pub [AxisResponse; 6]);

impl Response {
    pub fn from_fn(of: impl FnMut(Axis) -> AxisResponse) -> Response {
        Response(Axis::ALL.map(of))
    }

    pub fn axis(&self, axis: Axis) -> &AxisResponse {
        &self.0[axis.index()]
    }

    pub fn axis_mut(&mut self, axis: Axis) -> &mut AxisResponse {
        &mut self.0[axis.index()]
    }

    pub fn is_even(&self) -> bool {
        self.0.iter().all(AxisResponse::is_even)
    }

    /// Six values in the order an OpenTrack packet has them: x, y, z, yaw, pitch, roll.
    pub fn apply_packet(&self, v: [f64; 6]) -> [f64; 6] {
        const ORDER: [Axis; 6] = [Axis::X, Axis::Y, Axis::Z, Axis::Yaw, Axis::Pitch, Axis::Roll];
        std::array::from_fn(|i| self.axis(ORDER[i]).apply(ORDER[i], v[i]))
    }

    /// The pose with its six values shaped, and its quaternion that of the shaped angles. With no
    /// turn shaped the quaternion is left as it is.
    pub fn apply(&self, pose: &Pose) -> Pose {
        let [x, y, z, yaw, pitch, roll] = self.apply_packet([pose.x, pose.y, pose.z, pose.yaw, pose.pitch, pose.roll]);
        let turns_even = [Axis::Yaw, Axis::Pitch, Axis::Roll].iter().all(|axis| self.axis(*axis).is_even());
        let quat = if turns_even { pose.quat } else { from_euler_yxz(yaw, pitch, roll) };
        Pose { x, y, z, yaw, pitch, roll, quat, ..*pose }
    }
}
