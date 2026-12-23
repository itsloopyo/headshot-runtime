// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The tracker's output for ARKit's poses behind a C ABI, for a Swift app to link as a static
//! library: [`headshot::arkit`] for a device on a stand (`headshot_arkit_*`) and
//! [`headshot::handheld`] for one held in the hands (`headshot_handheld_*`). include/headshot.h
//! declares it, and says what each function takes.
//!
//! A handle is used from one thread at a time, and is one its `_new` gave that its `_free`
//! has not yet taken back.
//!
//! [`response`] is the response curves (`headshot_response_*`), which have no handle.
//!
//! It also holds the tracker's pipeline after the pose for the macOS Vision tracker
//! ([`vision`], `hs_*`, declared in include/headshot_ffi.h).

pub mod pnp;
pub mod response;
pub mod vision;

pub use response::*;

use std::ffi::{c_char, CStr};

use headshot::arkit::{face_pose, ArkitOutput};
use headshot::guided::{Device, Reason, Taken};
use headshot::handheld::{Centred, Handheld};
use headshot::headphones::Alignment;
use headshot::pose::Pose;
use headshot::quat::Quat;
use headshot::output::{Smoothing, WEBCAM_SMOOTHING};
use headshot::publisher::check_smoothing;
use headshot::smoothing::{Engine, SmoothingParams, ARKIT_ONE_EURO_LEAD_S};

pub const HEADSHOT_ENGINE_ACCELA: i32 = 1;
pub const HEADSHOT_ENGINE_ONE_EURO: i32 = 2;
pub const HEADSHOT_ENGINE_HEADLOCK: i32 = 3;

/// The old name of [`HEADSHOT_ENGINE_HEADLOCK`].
#[deprecated(note = "use HEADSHOT_ENGINE_HEADLOCK")]
pub const HEADSHOT_ENGINE_HOLD: i32 = HEADSHOT_ENGINE_HEADLOCK;

pub const HEADSHOT_REASON_NONE: i32 = 0;
pub const HEADSHOT_REASON_MANUAL: i32 = 1;
pub const HEADSHOT_REASON_TRACKING_START: i32 = 2;
pub const HEADSHOT_REASON_APP_FOREGROUND: i32 = 3;
pub const HEADSHOT_REASON_ROTATION: i32 = 4;
pub const HEADSHOT_REASON_DEVICE_MOVED: i32 = 5;
pub const HEADSHOT_REASON_FACE_REACQUIRED: i32 = 6;
pub const HEADSHOT_REASON_HEADPHONES_CHANGED: i32 = 7;

pub const HEADSHOT_TAKEN_NO: i32 = 0;
pub const HEADSHOT_TAKEN_SILENTLY: i32 = 1;
pub const HEADSHOT_TAKEN_FOR_REASON: i32 = 2;

pub const HEADSHOT_CENTRE_KEPT: i32 = 0;
pub const HEADSHOT_CENTRE_TAKEN: i32 = 1;
pub const HEADSHOT_CENTRE_MISSED: i32 = 2;

/// A head on OpenTrack's axes: centimetres, degrees, and the rotation as a quaternion.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadshotPose {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub qw: f32,
    pub qx: f32,
    pub qy: f32,
    pub qz: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadshotArkitStep {
    pub pose: HeadshotPose,
    /// Whether a centre was taken on this frame: a HEADSHOT_TAKEN value.
    pub taken: i32,
    /// With HEADSHOT_TAKEN_FOR_REASON, the reason; else HEADSHOT_REASON_NONE.
    pub taken_reason: i32,
    /// The recenter now waiting on a still head, or HEADSHOT_REASON_NONE.
    pub pending: i32,
}

/// Each filter's numbers, where an app sets them by hand and not by the knob.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadshotArkitFilters {
    pub accela_rotation_deadzone: f64,
    pub accela_position_deadzone: f64,
    pub accela_rotation_smoothing: f64,
    pub accela_position_smoothing: f64,
    pub one_euro_rot_min_cutoff: f64,
    pub one_euro_rot_beta: f64,
    pub one_euro_pos_min_cutoff: f64,
    pub one_euro_pos_beta: f64,
    pub one_euro_lead_ms: f64,
}

/// Every smoothing setting at once: the filter (a HEADSHOT_ENGINE value) and its knob, and for
/// Headlock how firmly it holds an axis the head is not moving while it moves another, the filter
/// run after it (HEADSHOT_ENGINE_ONE_EURO or HEADSHOT_ENGINE_ACCELA) and that filter's knob, 0
/// for none. Knobs run from 0 to 1.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadshotSmoothing {
    pub engine: i32,
    pub knob: f64,
    pub moves: f64,
    pub after_engine: i32,
    pub after_headlock: f64,
}

pub struct HeadshotArkit(ArkitOutput);

/// What `engine` gives is all an [`ArkitOutput`] takes.
const ARKIT_ENGINES: &str = "headlock, accela and one-euro are the engines ARKit's poses take, and the knob was checked";

fn engine(code: i32) -> Option<Engine> {
    match code {
        HEADSHOT_ENGINE_ACCELA => Some(Engine::Accela),
        HEADSHOT_ENGINE_ONE_EURO => Some(Engine::OneEuro),
        HEADSHOT_ENGINE_HEADLOCK => Some(Engine::Headlock),
        _ => None,
    }
}

/// The name an app shows for a HEADSHOT_ENGINE value ([`Engine::label`]), or null for any other
/// number. The string is the library's own, and lasts as long as it does.
#[no_mangle]
pub extern "C" fn headshot_engine_label(engine_code: i32) -> *const std::ffi::c_char {
    match engine(engine_code) {
        Some(Engine::Accela) => c"Accela".as_ptr(),
        Some(Engine::OneEuro) => c"One Euro".as_ptr(),
        Some(Engine::Headlock) => c"Headlock".as_ptr(),
        _ => std::ptr::null(),
    }
}

fn engine_code(engine: Engine) -> i32 {
    match engine {
        Engine::Accela => HEADSHOT_ENGINE_ACCELA,
        Engine::OneEuro => HEADSHOT_ENGINE_ONE_EURO,
        Engine::Headlock => HEADSHOT_ENGINE_HEADLOCK,
        other => unreachable!("the runtime's default smoothing is headlock, accela or one-euro, not {other:?}"),
    }
}

/// The runtime's smoothing ([`WEBCAM_SMOOTHING`]), written to `out`: what a handle runs until
/// told otherwise, for an app that has set none.
///
/// # Safety
/// `out` points at a HeadshotSmoothing.
#[no_mangle]
pub unsafe extern "C" fn headshot_default_smoothing(out: *mut HeadshotSmoothing) {
    let s = WEBCAM_SMOOTHING;
    *out = HeadshotSmoothing { engine: engine_code(s.engine), knob: s.knob, moves: s.moves, after_engine: engine_code(s.after_engine), after_headlock: s.after_headlock };
}

/// Each filter's numbers as `knob` sets them, written to `out`, with the runtime's lead for One
/// Euro: for an app that shows them to be set by hand. `vision` for Apple Vision's poses on a
/// device with no TrueDepth camera, which are smoothed more. False, with `out` untouched, for a
/// knob that is not finite.
///
/// # Safety
/// `out` points at a HeadshotArkitFilters.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_filters_for(knob: f64, vision: bool, out: *mut HeadshotArkitFilters) -> bool {
    if !knob.is_finite() {
        return false;
    }
    let p = if vision { SmoothingParams::vision(knob) } else { SmoothingParams::arkit(knob) };
    *out = HeadshotArkitFilters {
        accela_rotation_deadzone: p.accela_rotation_deadzone,
        accela_position_deadzone: p.accela_position_deadzone,
        accela_rotation_smoothing: p.accela_rotation_smoothing,
        accela_position_smoothing: p.accela_position_smoothing,
        one_euro_rot_min_cutoff: p.one_euro_rot_min_cutoff,
        one_euro_rot_beta: p.one_euro_rot_beta,
        one_euro_pos_min_cutoff: p.one_euro_pos_min_cutoff,
        one_euro_pos_beta: p.one_euro_pos_beta,
        one_euro_lead_ms: ARKIT_ONE_EURO_LEAD_S * 1000.0,
    };
    true
}

fn reason(code: i32) -> Option<Reason> {
    Some(match code {
        HEADSHOT_REASON_MANUAL => Reason::Manual,
        HEADSHOT_REASON_TRACKING_START => Reason::TrackingStart,
        HEADSHOT_REASON_APP_FOREGROUND => Reason::AppForeground,
        HEADSHOT_REASON_ROTATION => Reason::Rotation,
        HEADSHOT_REASON_DEVICE_MOVED => Reason::DeviceMoved,
        HEADSHOT_REASON_FACE_REACQUIRED => Reason::FaceReacquired,
        HEADSHOT_REASON_HEADPHONES_CHANGED => Reason::HeadphonesChanged,
        _ => return None,
    })
}

fn reason_code(reason: Option<Reason>) -> i32 {
    match reason {
        None => HEADSHOT_REASON_NONE,
        Some(Reason::Manual) => HEADSHOT_REASON_MANUAL,
        Some(Reason::TrackingStart) => HEADSHOT_REASON_TRACKING_START,
        Some(Reason::AppForeground) => HEADSHOT_REASON_APP_FOREGROUND,
        Some(Reason::Rotation) => HEADSHOT_REASON_ROTATION,
        Some(Reason::DeviceMoved) => HEADSHOT_REASON_DEVICE_MOVED,
        Some(Reason::FaceReacquired) => HEADSHOT_REASON_FACE_REACQUIRED,
        Some(Reason::HeadphonesChanged) => HEADSHOT_REASON_HEADPHONES_CHANGED,
    }
}

/// An up as a C caller gives it: null for none, else three numbers, made unit. Err for numbers
/// that are not finite or are all 0, which give no direction.
unsafe fn camera_up(up: *const f64) -> Result<Option<[f64; 3]>, ()> {
    let Some(&v) = up.cast::<[f64; 3]>().as_ref() else { return Ok(None) };
    // Scaled by its largest number first, so that no finite up overflows or underflows.
    let largest = v.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    if !v.iter().all(|x| x.is_finite()) || largest == 0.0 {
        return Err(());
    }
    let v = v.map(|x| x / largest);
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    Ok(Some(v.map(|x| x / length)))
}

fn out(p: &Pose) -> HeadshotPose {
    HeadshotPose { x: p.x, y: p.y, z: p.z, yaw: p.yaw, pitch: p.pitch, roll: p.roll, qw: p.quat.w, qx: p.quat.x, qy: p.quat.y, qz: p.quat.z }
}

/// A tracker's output for a session about to start, or null for an engine that is not a
/// HEADSHOT_ENGINE value or a knob that is not finite. `knob` is the smoothing, 0 for none to 1
/// heaviest.
#[no_mangle]
pub extern "C" fn headshot_arkit_new(engine_code: i32, knob: f64) -> *mut HeadshotArkit {
    let Some(engine) = engine(engine_code).filter(|_| knob.is_finite()) else { return std::ptr::null_mut() };
    let output = ArkitOutput::new(engine, knob).expect(ARKIT_ENGINES);
    Box::into_raw(Box::new(HeadshotArkit(output)))
}

/// # Safety
/// `handle` is NULL, or one `headshot_arkit_new` gave, not yet freed, and is not used again.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_free(handle: *mut HeadshotArkit) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}

const NULL_HANDLE: &str = "the tracker's handle is NULL";

/// Stops the program with a message on NULL, which `headshot_arkit_new` gives for settings it refuses.
///
/// # Safety
/// `handle` is NULL or live, and nothing else uses it for as long as the reference is kept.
unsafe fn live<'a, T>(handle: *mut T) -> &'a mut T {
    handle.as_mut().expect(NULL_HANDLE)
}

/// False, with nothing changed, for an engine that is not a HEADSHOT_ENGINE value or a knob
/// that is not finite. Headlock's other settings go back to the runtime's.
///
/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_set_smoothing(handle: *mut HeadshotArkit, engine_code: i32, knob: f64) -> bool {
    let Some(engine) = engine(engine_code).filter(|_| knob.is_finite()) else { return false };
    live(handle).0.set_smoothing(engine, knob).expect(ARKIT_ENGINES);
    true
}

/// Every smoothing setting at once. False, with nothing changed, for an engine that is not a
/// HEADSHOT_ENGINE value, a filter after Headlock that is not One Euro or Accela, or a knob, moves or
/// after_headlock that is not from 0 to 1.
///
/// # Safety
/// `handle` is live, and `smoothing` points at a HeadshotSmoothing.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_set_all_smoothing(handle: *mut HeadshotArkit, smoothing: *const HeadshotSmoothing) -> bool {
    let s = &*smoothing;
    let (Some(engine), Some(after_engine)) = (engine(s.engine), engine(s.after_engine)) else { return false };
    if check_smoothing(s.knob, s.moves, s.after_headlock).is_err() {
        return false;
    }
    live(handle).0.set_all_smoothing(&Smoothing { engine, knob: s.knob, moves: s.moves, after_engine, after_headlock: s.after_headlock }).is_ok()
}

/// False, with nothing changed, for an engine that is not HEADSHOT_ENGINE_ACCELA or
/// HEADSHOT_ENGINE_ONE_EURO, a knob that is not finite, a filter number or lead that is not finite and 0 or more (a NaN would be carried in
/// the filters on every pose after), or a One Euro min cutoff and beta both 0 (a filter that never
/// moves).
///
/// # Safety
/// `handle` is live, and `filters` points at a HeadshotArkitFilters.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_set_filters(handle: *mut HeadshotArkit, engine_code: i32, knob: f64, filters: *const HeadshotArkitFilters) -> bool {
    let Some(engine) = engine(engine_code) else { return false };
    let f = &*filters;
    let numbers = [
        f.accela_rotation_deadzone,
        f.accela_position_deadzone,
        f.accela_rotation_smoothing,
        f.accela_position_smoothing,
        f.one_euro_rot_min_cutoff,
        f.one_euro_rot_beta,
        f.one_euro_pos_min_cutoff,
        f.one_euro_pos_beta,
        f.one_euro_lead_ms,
    ];
    if !knob.is_finite() || !numbers.iter().all(|v| v.is_finite() && *v >= 0.0) {
        return false;
    }
    if (f.one_euro_rot_min_cutoff == 0.0 && f.one_euro_rot_beta == 0.0) || (f.one_euro_pos_min_cutoff == 0.0 && f.one_euro_pos_beta == 0.0) {
        return false;
    }
    let params = SmoothingParams {
        accela_rotation_deadzone: f.accela_rotation_deadzone,
        accela_position_deadzone: f.accela_position_deadzone,
        accela_rotation_smoothing: f.accela_rotation_smoothing,
        accela_position_smoothing: f.accela_position_smoothing,
        one_euro_rot_min_cutoff: f.one_euro_rot_min_cutoff,
        one_euro_rot_beta: f.one_euro_rot_beta,
        one_euro_pos_min_cutoff: f.one_euro_pos_min_cutoff,
        one_euro_pos_beta: f.one_euro_pos_beta,
    };
    // (Headlock is refused: these are Accela's and One Euro's numbers.)
    live(handle).0.set_filters(engine, knob, params, f.one_euro_lead_ms / 1000.0).is_ok()
}

/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_take_next_frame(handle: *mut HeadshotArkit) {
    live(handle).0.centre.take_next_frame();
}

/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_set_session_start_recenter(handle: *mut HeadshotArkit, on: bool) {
    live(handle).0.centre.set_session_start_recenter(on);
}

/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_session_reset(handle: *mut HeadshotArkit) {
    live(handle).0.session_reset();
}

/// False, with nothing asked, for a reason that is not a HEADSHOT_REASON value other than
/// HEADSHOT_REASON_NONE.
///
/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_recenter(handle: *mut HeadshotArkit, reason_code: i32, now_ns: i64) -> bool {
    let Some(reason) = reason(reason_code) else { return false };
    live(handle).0.recenter(reason, now_ns);
    true
}

/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_turned(handle: *mut HeadshotArkit, now_ns: i64) {
    live(handle).0.turned(now_ns);
}

/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_pending(handle: *const HeadshotArkit) -> i32 {
    reason_code(handle.as_ref().expect(NULL_HANDLE).0.centre.pending())
}

/// # Safety
/// `handle` is live, and `camera_transform` points at 16 floats. A transform that is not finite
/// changes nothing.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_set_device(handle: *mut HeadshotArkit, camera_transform: *const f32) {
    let t = &*camera_transform.cast::<[f32; 16]>();
    if !t.iter().all(|v| v.is_finite()) {
        return;
    }
    let quat = Quat::from_rotation_matrix([t[0], t[1], t[2], t[4], t[5], t[6], t[8], t[9], t[10]]);
    live(handle).0.centre.set_device(Device { quat, position_m: [t[12], t[13], t[14]] });
}

/// False, with nothing changed, for numbers that are not finite or are all 0.
///
/// # Safety
/// `handle` is live, and `up` is null or points at 3 doubles.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_set_camera_up(handle: *mut HeadshotArkit, up: *const f64) -> bool {
    let Ok(up) = camera_up(up) else { return false };
    live(handle).0.centre.set_camera_up(up);
    true
}

/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_set_vision_average(handle: *mut HeadshotArkit, on: bool) {
    live(handle).0.set_vision_average(on);
}

/// # Safety
/// `face_transform` points at 16 floats.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_face_pose(face_transform: *const f32) -> HeadshotPose {
    out(&face_pose(&*face_transform.cast::<[f32; 16]>(), 0))
}

/// # Safety
/// `handle` is live, and `raw` points at a pose.
#[no_mangle]
pub unsafe extern "C" fn headshot_arkit_step(handle: *mut HeadshotArkit, raw: *const HeadshotPose, capture_ns: i64, now_ns: i64) -> HeadshotArkitStep {
    let raw = &*raw;
    let head = Pose { x: raw.x, y: raw.y, z: raw.z, quat: Quat::new(raw.qw, raw.qx, raw.qy, raw.qz), capture_ns, ..Pose::ZERO };
    let output = &mut live(handle).0;
    // (A NaN taken by the centre or the filters would make every pose after it NaN: this frame alone carries it.)
    if !head.is_finite() {
        return HeadshotArkitStep { pose: out(&head), taken: HEADSHOT_TAKEN_NO, taken_reason: HEADSHOT_REASON_NONE, pending: reason_code(output.centre.pending()) };
    }
    let (taken, pose) = output.step(&head, now_ns);
    let (taken, taken_reason) = match taken {
        Taken::No => (HEADSHOT_TAKEN_NO, None),
        Taken::Silently => (HEADSHOT_TAKEN_SILENTLY, None),
        Taken::For(reason) => (HEADSHOT_TAKEN_FOR_REASON, Some(reason)),
    };
    HeadshotArkitStep { pose: out(&pose), taken, taken_reason: reason_code(taken_reason), pending: reason_code(output.centre.pending()) }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadshotHandheldStep {
    /// The head relative to the centre, where `has_pose`: there is none without a face, or
    /// before the first centre.
    pub pose: HeadshotPose,
    pub has_pose: bool,
    /// The first pose since a centre was taken or restored: the smoothing starts again.
    pub recentered: bool,
    /// The pose's turn is the headphones'.
    pub from_headphones: bool,
    /// What became of the centre on this frame: a HEADSHOT_CENTRE value.
    pub centre: i32,
}

pub struct HeadshotHandheld(Handheld);

#[no_mangle]
pub extern "C" fn headshot_handheld_new() -> *mut HeadshotHandheld {
    Box::into_raw(Box::new(HeadshotHandheld(Handheld::new())))
}

/// # Safety
/// `handle` is NULL, or one `headshot_handheld_new` gave, not yet freed, and is not used again.
#[no_mangle]
pub unsafe extern "C" fn headshot_handheld_free(handle: *mut HeadshotHandheld) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}

/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_handheld_recenter(handle: *mut HeadshotHandheld, now_ns: i64) {
    live(handle).0.recenter(now_ns);
}

/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_handheld_turned(handle: *mut HeadshotHandheld, now_ns: i64) {
    live(handle).0.turned(now_ns);
}

/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_handheld_lock_on(handle: *const HeadshotHandheld) -> f64 {
    handle.as_ref().expect(NULL_HANDLE).0.lock_on()
}

/// False, with nothing changed, for a string that is not `arkit:` and 16 finite numbers, or
/// whose rotation part is not a rotation.
///
/// # Safety
/// `handle` is live, and `kept` is a string ending in a zero byte.
#[no_mangle]
pub unsafe extern "C" fn headshot_handheld_restore(handle: *mut HeadshotHandheld, kept: *const c_char) -> bool {
    CStr::from_ptr(kept).to_str().is_ok_and(|kept| live(handle).0.restore(kept))
}

/// The length of the centre as a string, which is written to `out` with a zero byte after it
/// if `capacity` holds both. Zero with no centre.
///
/// # Safety
/// `handle` is live, and `out` points at `capacity` bytes.
#[no_mangle]
pub unsafe extern "C" fn headshot_handheld_kept(handle: *const HeadshotHandheld, out: *mut c_char, capacity: usize) -> usize {
    let Some(kept) = handle.as_ref().expect(NULL_HANDLE).0.kept() else { return 0 };
    if kept.len() < capacity {
        std::ptr::copy_nonoverlapping(kept.as_ptr(), out.cast::<u8>(), kept.len());
        *out.add(kept.len()) = 0;
    }
    kept.len()
}

/// False, with nothing changed, for numbers that are not finite or are all 0.
///
/// # Safety
/// `handle` is live, and `up` is null or points at 3 doubles.
#[no_mangle]
pub unsafe extern "C" fn headshot_handheld_set_camera_up(handle: *mut HeadshotHandheld, up: *const f64) -> bool {
    let Ok(up) = camera_up(up) else { return false };
    live(handle).0.set_camera_up(up);
    true
}

/// # Safety
/// `handle` is live, and `attitude_xyzw` is null or points at 4 doubles.
#[no_mangle]
pub unsafe extern "C" fn headshot_handheld_set_headphones(handle: *mut HeadshotHandheld, attitude_xyzw: *const f64) {
    let attitude = attitude_xyzw.cast::<[f64; 4]>().as_ref().map(|&[x, y, z, w]| Quat::new(w as f32, x as f32, y as f32, z as f32));
    // (One seeded as the centre's would make every turn from the headphones NaN until the next centre.)
    if attitude.is_some_and(|q| !q.is_finite()) {
        return;
    }
    live(handle).0.set_headphones(attitude);
}

/// # Safety
/// `handle` is live, and `head` is null or points at 16 floats.
#[no_mangle]
pub unsafe extern "C" fn headshot_handheld_step(handle: *mut HeadshotHandheld, head: *const f32, capture_ns: i64, now_ns: i64, headphones_fresh: bool) -> HeadshotHandheldStep {
    // (A NaN taken for the centre would make every pose after it NaN: a head that is not finite is no face.)
    let head = head.cast::<[f32; 16]>().as_ref().filter(|h| h.iter().all(|v| v.is_finite()));
    let (centred, reading) = live(handle).0.tick(head, capture_ns, now_ns, headphones_fresh);
    let centre = match centred {
        Centred::Kept => HEADSHOT_CENTRE_KEPT,
        Centred::Taken => HEADSHOT_CENTRE_TAKEN,
        Centred::Missed => HEADSHOT_CENTRE_MISSED,
    };
    match reading {
        Some(r) => HeadshotHandheldStep { pose: out(&r.pose), has_pose: true, recentered: r.recentered, from_headphones: r.from_headphones, centre },
        None => HeadshotHandheldStep { pose: out(&Pose::ZERO), has_pose: false, recentered: false, from_headphones: false, centre },
    }
}

pub struct HeadshotHeadphones(Alignment);

unsafe fn attitude(xyzw: *const f64) -> Quat {
    let [x, y, z, w] = *xyzw.cast::<[f64; 4]>();
    Quat::new(w as f32, x as f32, y as f32, z as f32)
}

#[no_mangle]
pub extern "C" fn headshot_headphones_new() -> *mut HeadshotHeadphones {
    Box::into_raw(Box::new(HeadshotHeadphones(Alignment::opentrack())))
}

/// # Safety
/// `handle` is NULL, or one `headshot_headphones_new` gave, not yet freed, and is not used again.
#[no_mangle]
pub unsafe extern "C" fn headshot_headphones_free(handle: *mut HeadshotHeadphones) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}

/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_headphones_reset(handle: *mut HeadshotHeadphones) {
    live(handle).0.reset();
}

/// # Safety
/// `handle` is live.
#[no_mangle]
pub unsafe extern "C" fn headshot_headphones_camera_restarted(handle: *mut HeadshotHeadphones) {
    live(handle).0.camera_restarted();
}

/// # Safety
/// `handle` is live, `camera_xyzw` points at 4 floats and `attitude_xyzw` at 4 doubles.
#[no_mangle]
pub unsafe extern "C" fn headshot_headphones_add(handle: *mut HeadshotHeadphones, camera_xyzw: *const f32, attitude_xyzw: *const f64) {
    let [x, y, z, w] = *camera_xyzw.cast::<[f32; 4]>();
    live(handle).0.add(Quat::new(w, x, y, z), attitude(attitude_xyzw));
}

/// # Safety
/// `handle` is live, `attitude_xyzw` points at 4 doubles and `out_xyzw` at room for 4 floats.
#[no_mangle]
pub unsafe extern "C" fn headshot_headphones_correct(handle: *const HeadshotHeadphones, attitude_xyzw: *const f64, out_xyzw: *mut f32) {
    let q = handle.as_ref().expect(NULL_HANDLE).0.correct(attitude(attitude_xyzw));
    *out_xyzw.cast::<[f32; 4]>() = [q.x, q.y, q.z, q.w];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "the tracker's handle is NULL")]
    fn a_null_handle_is_refused_by_name() {
        let refused = headshot_arkit_new(-1, 0.5);
        unsafe { live(refused) };
    }
}
