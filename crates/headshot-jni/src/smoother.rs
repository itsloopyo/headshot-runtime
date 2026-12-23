// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Accela and One Euro ([`headshot::smoothing::Smoother`]) on poses from another tracker,
//! behind the native methods of `com.itsloopyo.headshot.HeadshotSmootherNative`, which
//! `HeadshotSmoother` wraps. It needs no nets.

use std::sync::Mutex;

use headshot::smoothing::{Engine, Smoother, SmoothingParams};
use jni::objects::{JClass, JDoubleArray, JString};
use jni::sys::{jdouble, jlong};
use jni::JNIEnv;

use crate::session::check_filter_params;
use crate::{guarded, pose_array, pose_from, pose_to, string, ARGUMENT, FILTER_PARAMS, POSE_VALUES, STATE};

/// The smoother, the engine it runs and the parameters it starts again with.
pub struct Smoothing {
    smoother: Smoother,
    engine: Engine,
    params: SmoothingParams,
}

impl Default for Smoothing {
    fn default() -> Smoothing {
        Smoothing::new()
    }
}

impl Smoothing {
    /// One Euro at the Headshot models' default knob, until set otherwise.
    pub fn new() -> Smoothing {
        let params = SmoothingParams::from_knob(headshot::smoothing::DEFAULT_KNOB);
        Smoothing { smoother: Smoother::new(&params), engine: Engine::OneEuro, params }
    }

    /// The engine by the names "off", "accela" and "one-euro". Another engine starts from the
    /// next pose: its own state is from before it was put aside.
    pub fn set_engine(&mut self, name: &str) -> Result<(), String> {
        let engine = match Engine::from_name(name)? {
            e @ (Engine::Off | Engine::Accela | Engine::OneEuro) => e,
            other => return Err(format!("{other:?} reads the Headshot tracker's view of the face: off, accela or one-euro here")),
        };
        if engine != self.engine {
            self.engine = engine;
            self.smoother.reset(&self.params);
        }
        Ok(())
    }

    /// Each filter's parameters and One Euro's lead in seconds. The filters keep their state, so
    /// a slider dragged does not make the pose jump.
    pub fn set_params(&mut self, params: SmoothingParams, lead_s: f64) -> Result<(), String> {
        check_filter_params(&params, lead_s)?;
        self.params = params;
        self.smoother.set(&params);
        self.smoother.set_lead(lead_s);
        Ok(())
    }

    pub fn reset(&mut self) {
        self.smoother.reset(&self.params);
    }

    pub fn filter(&mut self, pose: &headshot::pose::Pose) -> headshot::pose::Pose {
        self.smoother.filter(pose, pose.capture_ns as f64 / 1e9, self.engine)
    }
}

/// Each filter's parameters as `knob` sets them ([`SmoothingParams::from_knob`]), in
/// FILTER_PARAMS order, then One Euro's lead in milliseconds, which [`Smoothing::new`] does not
/// lead by. Refuses a knob that is not finite.
pub fn knob_params(knob: f64) -> Result<[f64; FILTER_PARAMS + 1], String> {
    if !knob.is_finite() {
        return Err(format!("a knob of {knob}: it is a finite number, 0 to 1"));
    }
    let mut out = [0.0; FILTER_PARAMS + 1];
    out[..FILTER_PARAMS].copy_from_slice(&crate::params_array(&SmoothingParams::from_knob(knob)));
    Ok(out)
}

/// # Safety
/// `handle` is one `open` gave that `close` has not had back.
unsafe fn smoothing<'a>(handle: jlong) -> std::sync::MutexGuard<'a, Smoothing> {
    (*(handle as *const Mutex<Smoothing>)).lock().expect("the smoothing")
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotSmootherNative_open(mut env: JNIEnv, _: JClass) -> jlong {
    guarded(&mut env, STATE, 0, |_| Ok(Box::into_raw(Box::new(Mutex::new(Smoothing::new()))) as jlong))
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotSmootherNative_close(mut env: JNIEnv, _: JClass, handle: jlong) {
    guarded(&mut env, STATE, (), |_| {
        // SAFETY: Kotlin hands back each handle once, and uses it no more.
        drop(unsafe { Box::from_raw(handle as *mut Mutex<Smoothing>) });
        Ok(())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotSmootherNative_setEngine(mut env: JNIEnv, _: JClass, handle: jlong, engine: JString) {
    guarded(&mut env, ARGUMENT, (), |env| {
        let engine = string(env, &engine)?;
        // SAFETY: a live handle.
        unsafe { smoothing(handle) }.set_engine(&engine)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotSmootherNative_setParams(mut env: JNIEnv, _: JClass, handle: jlong, params: JDoubleArray, lead_ms: jdouble) {
    guarded(&mut env, ARGUMENT, (), |env| {
        let params = crate::filter_params(env, &params)?;
        // SAFETY: a live handle.
        unsafe { smoothing(handle) }.set_params(params, lead_ms / 1000.0)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotSmootherNative_paramsFor(mut env: JNIEnv, _: JClass, knob: jdouble, out: JDoubleArray) {
    guarded(&mut env, ARGUMENT, (), |env| {
        let values = knob_params(knob)?;
        env.set_double_array_region(&out, 0, &values).map_err(|e| e.to_string())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotSmootherNative_reset(mut env: JNIEnv, _: JClass, handle: jlong) {
    guarded(&mut env, STATE, (), |_| {
        // SAFETY: a live handle.
        unsafe { smoothing(handle) }.reset();
        Ok(())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotSmootherNative_filter(mut env: JNIEnv, _: JClass, handle: jlong, pose: JDoubleArray, capture_ns: jlong) {
    guarded(&mut env, STATE, (), |env| {
        let pose_in = pose_from(&pose_array(env, &pose)?, capture_ns);
        // SAFETY: a live handle.
        let out = unsafe { smoothing(handle) }.filter(&pose_in);
        let mut values = [0.0; POSE_VALUES];
        pose_to(&mut values, &out);
        env.set_double_array_region(&pose, 0, &values).map_err(|e| e.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use headshot::pose::Pose;

    #[test]
    fn a_new_smoother_runs_the_params_its_default_knob_gives() {
        let s = Smoothing::new();
        let p = knob_params(headshot::smoothing::DEFAULT_KNOB).unwrap();
        assert_eq!(s.params, crate::params_of(p[..FILTER_PARAMS].try_into().unwrap()));
        assert_eq!(s.engine, Engine::OneEuro);
        assert_eq!(p[FILTER_PARAMS], 0.0);
        assert!(knob_params(f64::NAN).is_err());
    }

    #[test]
    fn only_the_engines_that_need_no_tracker_are_taken() {
        let mut s = Smoothing::new();
        for name in ["off", "accela", "one-euro"] {
            assert!(s.set_engine(name).is_ok(), "{name}");
        }
        assert!(s.set_engine("headlock").is_err());
        assert!(s.set_engine("steady").is_err());
        assert!(s.set_engine("kalman").is_err());
    }

    #[test]
    fn off_passes_the_pose_and_accela_holds_a_small_step_back() {
        let mut s = Smoothing::new();
        let at = |x: f64, ms: i64| Pose { x, z: 60.0, capture_ns: ms * 1_000_000, ..Pose::ZERO }.with_euler_from_quat();
        s.set_engine("off").unwrap();
        assert_eq!(s.filter(&at(1.0, 33)).x, 1.0);
        s.set_engine("accela").unwrap();
        s.filter(&at(0.0, 66));
        let moved = s.filter(&at(1.0, 99));
        assert!(moved.x > 0.0 && moved.x < 1.0, "Accela eased a 1 cm step to {}", moved.x);
    }
}
