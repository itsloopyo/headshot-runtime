// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The phone's centre ([`headshot::phone::Phone`]) behind the native methods of
//! `com.itsloopyo.headshot.HeadshotCentreNative`, which `HeadshotCentre` wraps. It needs no nets.

use std::sync::Mutex;

use headshot::guided::{Reason, Taken};
use headshot::phone::Phone;
use headshot::quat::Quat;
use jni::objects::{JClass, JDoubleArray};
use jni::sys::{jboolean, jdouble, jint, jlong};
use jni::JNIEnv;

use crate::{guarded, pose_array, pose_from, pose_to, ARGUMENT, POSE_VALUES, STATE};

/// Guided's reasons by the numbers Kotlin's `HeadshotCentre.Reason` gives them. Never renumber.
const REASONS: [Reason; 7] = [
    Reason::Manual,
    Reason::TrackingStart,
    Reason::AppForeground,
    Reason::Rotation,
    Reason::DeviceMoved,
    Reason::FaceReacquired,
    Reason::HeadphonesChanged,
];

/// What `centreStep` returns for no centre taken and one taken without a word; one taken for a
/// reason is [`TAKEN_FOR`] plus the reason's number.
pub const TAKEN_NO: jint = 0;
pub const TAKEN_SILENTLY: jint = 1;
pub const TAKEN_FOR: jint = 2;
/// What `centrePending` returns with no recenter pending.
pub const PENDING_NONE: jint = -1;

pub fn reason_number(reason: Reason) -> jint {
    REASONS.iter().position(|r| *r == reason).expect("every reason is numbered") as jint
}

pub fn reason_of(number: jint) -> Result<Reason, String> {
    usize::try_from(number).ok().and_then(|i| REASONS.get(i).copied()).ok_or_else(|| format!("no recenter reason numbered {number}"))
}

pub fn taken_number(taken: Taken) -> jint {
    match taken {
        Taken::No => TAKEN_NO,
        Taken::Silently => TAKEN_SILENTLY,
        Taken::For(reason) => TAKEN_FOR + reason_number(reason),
    }
}

/// The phone's centre, and whether a session asks for its own recenter, which a cleared centre
/// keeps.
pub struct Centre {
    phone: Phone,
    session_start_recenter: bool,
}

impl Default for Centre {
    fn default() -> Centre {
        Centre::new()
    }
}

impl Centre {
    pub fn new() -> Centre {
        Centre { phone: Phone::new(), session_start_recenter: true }
    }

    pub fn phone(&mut self) -> &mut Phone {
        &mut self.phone
    }

    pub fn set_session_start_recenter(&mut self, on: bool) {
        self.session_start_recenter = on;
        self.phone.set_session_start_recenter(on);
    }

    /// Tracking stopped: no centre, nothing pending, the sensor forgotten.
    pub fn clear(&mut self) {
        self.phone = Phone::new();
        self.phone.set_session_start_recenter(self.session_start_recenter);
    }
}

/// # Safety
/// `handle` is one `centreOpen` gave that `centreClose` has not had back.
unsafe fn centre<'a>(handle: jlong) -> std::sync::MutexGuard<'a, Centre> {
    (*(handle as *const Mutex<Centre>)).lock().expect("the centre")
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotCentreNative_open(mut env: JNIEnv, _: JClass) -> jlong {
    guarded(&mut env, STATE, 0, |_| Ok(Box::into_raw(Box::new(Mutex::new(Centre::new()))) as jlong))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotCentreNative_close(mut env: JNIEnv, _: JClass, handle: jlong) {
    guarded(&mut env, STATE, (), |_| {
        // SAFETY: Kotlin hands back each handle once, and uses it no more.
        drop(unsafe { Box::from_raw(handle as *mut Mutex<Centre>) });
        Ok(())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotCentreNative_setSensor(mut env: JNIEnv, _: JClass, handle: jlong, w: jdouble, x: jdouble, y: jdouble, z: jdouble, display_rotation_deg: jint, heading: jboolean) {
    guarded(&mut env, ARGUMENT, (), |_| {
        if ![w, x, y, z].iter().all(|v| v.is_finite()) || (w * w + x * x + y * y + z * z - 1.0).abs() > 0.1 {
            return Err(format!("the rotation vector ({w}, {x}, {y}, {z}) is not a unit quaternion"));
        }
        display_rotation(display_rotation_deg)?;
        // SAFETY: a live handle.
        unsafe { centre(handle) }.phone().set_sensor(Quat::new(w as f32, x as f32, y as f32, z as f32), display_rotation_deg, heading != 0);
        Ok(())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotCentreNative_step(mut env: JNIEnv, _: JClass, handle: jlong, pose: JDoubleArray, capture_ns: jlong) -> jint {
    guarded(&mut env, STATE, TAKEN_NO, |env| {
        let raw = pose_from(&pose_array(env, &pose)?, capture_ns);
        // SAFETY: a live handle.
        let (taken, out) = unsafe { centre(handle) }.phone().step(&raw);
        let mut values = [0.0; POSE_VALUES];
        pose_to(&mut values, &out);
        env.set_double_array_region(&pose, 0, &values).map_err(|e| e.to_string())?;
        Ok(taken_number(taken))
    })
}

fn display_rotation(deg: jint) -> Result<i32, String> {
    if [0, 90, 180, 270].contains(&deg) {
        Ok(deg)
    } else {
        Err(format!("a display rotation of {deg} degrees: 0, 90, 180 or 270"))
    }
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotCentreNative_stepAt(mut env: JNIEnv, _: JClass, handle: jlong, pose: JDoubleArray, capture_ns: jlong, display_rotation_deg: jint) -> jint {
    if !guarded(&mut env, ARGUMENT, false, |_| display_rotation(display_rotation_deg).map(|_| true)) {
        return TAKEN_NO;
    }
    guarded(&mut env, STATE, TAKEN_NO, |env| {
        let rotation = display_rotation_deg;
        let raw = pose_from(&pose_array(env, &pose)?, capture_ns);
        // SAFETY: a live handle.
        let (taken, out) = unsafe { centre(handle) }.phone().step_at(&raw, rotation);
        let mut values = [0.0; POSE_VALUES];
        pose_to(&mut values, &out);
        env.set_double_array_region(&pose, 0, &values).map_err(|e| e.to_string())?;
        Ok(taken_number(taken))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotCentreNative_request(mut env: JNIEnv, _: JClass, handle: jlong, reason: jint) {
    guarded(&mut env, ARGUMENT, (), |_| {
        let reason = reason_of(reason)?;
        // SAFETY: a live handle.
        unsafe { centre(handle) }.phone().request(reason);
        Ok(())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotCentreNative_pending(mut env: JNIEnv, _: JClass, handle: jlong) -> jint {
    // SAFETY: a live handle.
    guarded(&mut env, STATE, PENDING_NONE, |_| Ok(unsafe { centre(handle) }.phone().pending().map_or(PENDING_NONE, reason_number)))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotCentreNative_lockOn(mut env: JNIEnv, _: JClass, handle: jlong) -> jdouble {
    // SAFETY: a live handle.
    guarded(&mut env, STATE, 0.0, |_| Ok(unsafe { centre(handle) }.phone().lock_on()))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotCentreNative_sessionReset(mut env: JNIEnv, _: JClass, handle: jlong) {
    guarded(&mut env, STATE, (), |_| {
        // SAFETY: a live handle.
        unsafe { centre(handle) }.phone().session_reset();
        Ok(())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotCentreNative_clear(mut env: JNIEnv, _: JClass, handle: jlong) {
    guarded(&mut env, STATE, (), |_| {
        // SAFETY: a live handle.
        unsafe { centre(handle) }.clear();
        Ok(())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotCentreNative_setSessionStartRecenter(mut env: JNIEnv, _: JClass, handle: jlong, on: jboolean) {
    guarded(&mut env, STATE, (), |_| {
        // SAFETY: a live handle.
        unsafe { centre(handle) }.set_session_start_recenter(on != 0);
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_has_its_own_number_and_comes_back_from_it() {
        for (i, reason) in REASONS.iter().enumerate() {
            assert_eq!(reason_number(*reason), i as jint);
            assert_eq!(reason_of(i as jint), Ok(*reason));
        }
        assert!(reason_of(7).is_err());
        assert!(reason_of(-1).is_err());
        assert_eq!(taken_number(Taken::For(Reason::DeviceMoved)), TAKEN_FOR + 4);
    }

    #[test]
    fn a_cleared_centre_keeps_whether_sessions_ask_for_their_recenter() {
        let mut c = Centre::new();
        c.set_session_start_recenter(false);
        c.phone().request(Reason::Manual);
        c.clear();
        assert_eq!(c.phone().pending(), None);
        c.phone().session_reset();
        let raw = headshot::pose::Pose { z: 60.0, ..headshot::pose::Pose::ZERO };
        assert_eq!(c.phone().step(&raw).0, Taken::Silently);
        let later = headshot::pose::Pose { capture_ns: 3_000_000_000, ..raw };
        assert_eq!(c.phone().step(&later).0, Taken::No, "no recenter of the session's own");
        assert_eq!(c.phone().pending(), None);
    }
}
