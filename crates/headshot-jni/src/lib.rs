// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The Headshot tracker for an Android app: [`session::Session`] behind the native methods of
//! `com.itsloopyo.headshot.HeadshotNative` (android/kotlin in this repository), which
//! `HeadshotTracker` there wraps. The nets run on ONNX Runtime's own `libonnxruntime.so`, the
//! one the app ships with the onnxruntime-android package.
//!
//! An error comes back to Kotlin as an exception with the tracker's message: an
//! IllegalArgumentException for a setting the tracker refuses, an IllegalStateException for any
//! other, a frame it refuses among them. A panic is caught and thrown as an IllegalStateException with its message, as a panic
//! cannot unwind into the JVM.

pub mod camera;
pub mod centre;
pub mod fill;
pub mod response;
pub mod session;
pub mod smoother;

use std::panic::{catch_unwind, AssertUnwindSafe};

use headshot::pose::Pose;
use headshot::quat::Quat;
use headshot::smoothing::SmoothingParams;
use jni::objects::{JByteBuffer, JClass, JDoubleArray, JString};
use jni::sys::{jboolean, jdouble, jint, jlong, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;

use session::{Files, Read, Session};

/// The values of a pose in a Kotlin DoubleArray, in order: x, y, z (cm), yaw, pitch, roll
/// (degrees), qw, qx, qy, qz.
pub const POSE_VALUES: usize = 10;

/// What `frame` returns: the frame was not read, read with no head, or read with a pose.
pub const FRAME_SHED: jint = 0;
pub const FRAME_NO_POSE: jint = 1;
pub const FRAME_POSE: jint = 2;

/// Nanoseconds on CLOCK_BOOTTIME, the clock Android's camera stamps its frames with
/// (SENSOR_INFO_TIMESTAMP_SOURCE_REALTIME, SystemClock.elapsedRealtimeNanos).
pub fn boottime_ns() -> i64 {
    #[repr(C)]
    struct Timespec {
        tv_sec: std::ffi::c_long,
        tv_nsec: std::ffi::c_long,
    }
    extern "C" {
        fn clock_gettime(clock: i32, out: *mut Timespec) -> i32;
    }
    const CLOCK_BOOTTIME: i32 = 7;
    let mut t = Timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes the one Timespec it is given.
    let failed = unsafe { clock_gettime(CLOCK_BOOTTIME, &mut t) } != 0;
    assert!(!failed, "clock_gettime(CLOCK_BOOTTIME) failed");
    // (c_long is 32 bits on armv7, where these widen.)
    #[allow(clippy::useless_conversion)]
    let ns = i64::from(t.tv_sec) * 1_000_000_000 + i64::from(t.tv_nsec);
    ns
}

fn pose_to(values: &mut [f64; POSE_VALUES], p: &Pose) {
    *values = [p.x, p.y, p.z, p.yaw, p.pitch, p.roll, f64::from(p.quat.w), f64::from(p.quat.x), f64::from(p.quat.y), f64::from(p.quat.z)];
}

fn pose_from(v: &[f64; POSE_VALUES], capture_ns: i64) -> Pose {
    Pose { x: v[0], y: v[1], z: v[2], yaw: v[3], pitch: v[4], roll: v[5], quat: Quat::new(v[6] as f32, v[7] as f32, v[8] as f32, v[9] as f32), capture_ns }
}

/// A panic's message, as `panic!` and `expect` leave it.
pub(crate) fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_else(|| String::from("a panic with no message"))
}

/// Runs `f`, and throws what it fails with as `class`, or the panic it raises as an
/// IllegalStateException, returning `thrown`.
fn guarded<T>(env: &mut JNIEnv, class: &str, thrown: T, f: impl FnOnce(&mut JNIEnv) -> Result<T, String>) -> T {
    let (class, why) = match catch_unwind(AssertUnwindSafe(|| f(env))) {
        Ok(Ok(value)) => return value,
        Ok(Err(why)) => (class, why),
        Err(panic) => (STATE, format!("headshot: the tracker panicked: {}", panic_message(panic.as_ref()))),
    };
    // (With an exception already pending, a second cannot be thrown; the first stands.)
    if !env.exception_check().expect("JNI's exception check") {
        env.throw_new(class, why).expect("throwing a Java exception");
    }
    thrown
}

const STATE: &str = "java/lang/IllegalStateException";
const ARGUMENT: &str = "java/lang/IllegalArgumentException";

/// # Safety
/// `handle` is one `open` gave that `close` has not had back.
unsafe fn session<'a>(handle: jlong) -> &'a Session {
    &*(handle as *const Session)
}

fn string(env: &mut JNIEnv, s: &JString) -> Result<String, String> {
    env.get_string(s).map(String::from).map_err(|e| format!("reading a string from Kotlin: {e}"))
}

fn pose_array(env: &mut JNIEnv, array: &JDoubleArray) -> Result<[f64; POSE_VALUES], String> {
    let mut values = [0.0; POSE_VALUES];
    let length = env.get_array_length(array).map_err(|e| e.to_string())?;
    if length as usize != POSE_VALUES {
        return Err(format!("a pose is {POSE_VALUES} doubles, not {length}"));
    }
    env.get_double_array_region(array, 0, &mut values).map_err(|e| e.to_string())?;
    finite_pose(values)
}

/// A pose given from Kotlin, refused with a number that is not finite: one NaN taken by a filter or a centre would
/// make every pose after it NaN.
fn finite_pose(values: [f64; POSE_VALUES]) -> Result<[f64; POSE_VALUES], String> {
    // (The quaternion is read as f32s: a double past f32's range would be infinite there.)
    if values.iter().all(|v| v.is_finite()) && values[6..].iter().all(|v| v.abs() <= f64::from(f32::MAX)) {
        Ok(values)
    } else {
        Err(format!("a pose's numbers are finite, and these are {values:?}"))
    }
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotNative_open(mut env: JNIEnv, _: JClass, onnxruntime: JString, models: JString, fov_deg: jdouble) -> jlong {
    guarded(&mut env, ARGUMENT, 0, |env| {
        let files = Files { onnxruntime: string(env, &onnxruntime)?.into(), models: string(env, &models)?.into() };
        let session = Session::open(&files, boottime_ns, fov_deg)?;
        Ok(Box::into_raw(Box::new(session)) as jlong)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotNative_close(mut env: JNIEnv, _: JClass, handle: jlong) {
    guarded(&mut env, STATE, (), |_| {
        // SAFETY: Kotlin hands back each handle once, and uses it no more.
        unsafe { Box::from_raw(handle as *mut Session) }.close()
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotNative_setFov(mut env: JNIEnv, _: JClass, handle: jlong, fov_deg: jdouble) {
    // SAFETY: a live handle.
    guarded(&mut env, ARGUMENT, (), |_| unsafe { session(handle) }.set_fov(fov_deg))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotNative_setPoseReads(mut env: JNIEnv, _: JClass, handle: jlong, reads: JString) {
    guarded(&mut env, ARGUMENT, (), |env| {
        let reads = string(env, &reads)?;
        // SAFETY: a live handle.
        unsafe { session(handle) }.set_pose_reads(&reads)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotNative_restart(mut env: JNIEnv, _: JClass, handle: jlong) {
    // SAFETY: a live handle.
    guarded(&mut env, STATE, (), |_| {
        unsafe { session(handle) }.restart();
        Ok(())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotNative_restartSmoothing(mut env: JNIEnv, _: JClass, handle: jlong) {
    // SAFETY: a live handle.
    guarded(&mut env, STATE, (), |_| {
        unsafe { session(handle) }.restart_smoothing();
        Ok(())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotNative_setSmoothing(mut env: JNIEnv, _: JClass, handle: jlong, engine: JString, after_headlock_engine: JString, knob: jdouble, moves: jdouble, after_headlock: jdouble) {
    guarded(&mut env, ARGUMENT, (), |env| {
        let (engine, after) = (string(env, &engine)?, string(env, &after_headlock_engine)?);
        // SAFETY: a live handle.
        unsafe { session(handle) }.set_smoothing(&engine, &after, knob, moves, after_headlock)
    })
}

/// The parameters in `params`, in order: Accela's rotation and position deadzones, its rotation
/// and position smoothing, One Euro's position min cutoff and beta, its rotation min cutoff and beta.
pub const FILTER_PARAMS: usize = 8;

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotNative_setFilterParams(mut env: JNIEnv, _: JClass, handle: jlong, params: JDoubleArray, lead_ms: jdouble) {
    guarded(&mut env, ARGUMENT, (), |env| {
        let params = filter_params(env, &params)?;
        // SAFETY: a live handle.
        unsafe { session(handle) }.set_filter_params(params, lead_ms / 1000.0)
    })
}

fn filter_params(env: &mut JNIEnv, params: &JDoubleArray) -> Result<SmoothingParams, String> {
    let length = env.get_array_length(params).map_err(|e| e.to_string())?;
    if length as usize != FILTER_PARAMS {
        return Err(format!("the filter parameters are {FILTER_PARAMS} doubles, not {length}"));
    }
    let mut p = [0.0; FILTER_PARAMS];
    env.get_double_array_region(params, 0, &mut p).map_err(|e| e.to_string())?;
    Ok(params_of(&p))
}

/// The parameters in FILTER_PARAMS order.
fn params_of(p: &[f64; FILTER_PARAMS]) -> SmoothingParams {
    SmoothingParams {
        accela_rotation_deadzone: p[0],
        accela_position_deadzone: p[1],
        accela_rotation_smoothing: p[2],
        accela_position_smoothing: p[3],
        one_euro_pos_min_cutoff: p[4],
        one_euro_pos_beta: p[5],
        one_euro_rot_min_cutoff: p[6],
        one_euro_rot_beta: p[7],
    }
}

/// The parameters in FILTER_PARAMS order: [`params_of`]'s inverse.
fn params_array(p: &SmoothingParams) -> [f64; FILTER_PARAMS] {
    [
        p.accela_rotation_deadzone,
        p.accela_position_deadzone,
        p.accela_rotation_smoothing,
        p.accela_position_smoothing,
        p.one_euro_pos_min_cutoff,
        p.one_euro_pos_beta,
        p.one_euro_rot_min_cutoff,
        p.one_euro_rot_beta,
    ]
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotNative_frame(mut env: JNIEnv, _: JClass, handle: jlong, luma: JByteBuffer, width: jint, height: jint, capture_ns: jlong, out: JDoubleArray) -> jint {
    guarded(&mut env, STATE, FRAME_SHED, |env| {
        let (w, h) = (usize::try_from(width).map_err(|_| "a negative width")?, usize::try_from(height).map_err(|_| "a negative height")?);
        if w == 0 || h == 0 {
            return Err(format!("a {w}x{h} frame"));
        }
        let address = env.get_direct_buffer_address(&luma).map_err(|e| format!("the luma is to be a direct ByteBuffer: {e}"))?;
        let capacity = env.get_direct_buffer_capacity(&luma).map_err(|e| e.to_string())?;
        let bytes = w.checked_mul(h).ok_or_else(|| format!("a {w}x{h} frame is more bytes than an address holds"))?;
        if capacity < bytes {
            return Err(format!("a {w}x{h} frame in a buffer of {capacity} bytes"));
        }
        // SAFETY: the buffer is direct and holds at least w*h bytes, and Kotlin does not write
        // it until this returns.
        let luma = unsafe { std::slice::from_raw_parts(address, bytes) };
        // SAFETY: a live handle.
        Ok(match unsafe { session(handle) }.frame(luma, w, h, capture_ns)? {
            Read::Shed => FRAME_SHED,
            Read::NoPose => FRAME_NO_POSE,
            Read::Pose(pose) => {
                let mut values = [0.0; POSE_VALUES];
                pose_to(&mut values, &pose);
                env.set_double_array_region(&out, 0, &values).map_err(|e| e.to_string())?;
                FRAME_POSE
            }
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotNative_smooth(mut env: JNIEnv, _: JClass, handle: jlong, pose: JDoubleArray, capture_ns: jlong) -> jboolean {
    guarded(&mut env, STATE, JNI_FALSE, |env| {
        let centred = pose_from(&pose_array(env, &pose)?, capture_ns);
        // SAFETY: a live handle.
        let Some(smoothed) = unsafe { session(handle) }.smooth(&centred) else {
            return Ok(JNI_FALSE);
        };
        let mut values = [0.0; POSE_VALUES];
        pose_to(&mut values, &smoothed);
        env.set_double_array_region(&pose, 0, &values).map_err(|e| e.to_string())?;
        Ok(JNI_TRUE)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotNative_status<'a>(mut env: JNIEnv<'a>, _: JClass<'a>, handle: jlong) -> jni::sys::jstring {
    guarded(&mut env, STATE, std::ptr::null_mut(), |env| {
        // SAFETY: a live handle.
        let status = unsafe { session(handle) }.status();
        env.new_string(status).map(|s| s.into_raw()).map_err(|e| e.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pose_with_a_number_that_is_not_finite_is_refused() {
        let pose = [1.0, 2.0, 60.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
        assert_eq!(finite_pose(pose), Ok(pose));
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut p = pose;
            p[4] = bad;
            assert!(finite_pose(p).unwrap_err().contains("finite"));
        }
        let mut p = pose;
        p[7] = 1e300;
        assert!(finite_pose(p).is_err(), "a quaternion that is infinite as f32s");
    }
}
