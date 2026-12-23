// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The poses drawn between camera frames ([`headshot::fill::FrameFill`]) behind the native
//! methods of `com.itsloopyo.headshot.HeadshotFillNative`, which `HeadshotFill` wraps. It needs
//! no nets.

use std::sync::Mutex;

use headshot::fill::FrameFill;
use jni::objects::{JClass, JDoubleArray};
use jni::sys::{jboolean, jlong, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;

use crate::{guarded, pose_array, pose_from, pose_to, POSE_VALUES, STATE};

/// # Safety
/// `handle` is one `open` gave that `close` has not had back.
unsafe fn fill<'a>(handle: jlong) -> std::sync::MutexGuard<'a, FrameFill> {
    (*(handle as *const Mutex<FrameFill>)).lock().expect("the fill")
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotFillNative_open(mut env: JNIEnv, _: JClass) -> jlong {
    guarded(&mut env, STATE, 0, |_| Ok(Box::into_raw(Box::new(Mutex::new(FrameFill::new()))) as jlong))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotFillNative_close(mut env: JNIEnv, _: JClass, handle: jlong) {
    guarded(&mut env, STATE, (), |_| {
        // SAFETY: Kotlin hands back each handle once, and uses it no more.
        drop(unsafe { Box::from_raw(handle as *mut Mutex<FrameFill>) });
        Ok(())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotFillNative_take(mut env: JNIEnv, _: JClass, handle: jlong, pose: JDoubleArray, capture_ns: jlong, recentered: jboolean) {
    guarded(&mut env, STATE, (), |env| {
        let pose = pose_from(&pose_array(env, &pose)?, capture_ns);
        // SAFETY: a live handle.
        unsafe { fill(handle) }.take(Some(&pose), recentered != JNI_FALSE);
        Ok(())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotFillNative_lost(mut env: JNIEnv, _: JClass, handle: jlong) {
    guarded(&mut env, STATE, (), |_| {
        // SAFETY: a live handle.
        unsafe { fill(handle) }.take(None, false);
        Ok(())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotFillNative_at(mut env: JNIEnv, _: JClass, handle: jlong, now_ns: jlong, out: JDoubleArray) -> jboolean {
    guarded(&mut env, STATE, JNI_FALSE, |env| {
        // SAFETY: a live handle.
        let drawn = unsafe { fill(handle) }.at(now_ns);
        let Some(drawn) = drawn else { return Ok(JNI_FALSE) };
        let mut values = [0.0; POSE_VALUES];
        pose_to(&mut values, &drawn.pose);
        env.set_double_array_region(&out, 0, &values).map_err(|e| e.to_string())?;
        Ok(JNI_TRUE)
    })
}
