// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The camera format rule ([`headshot::camera::choose_format`]) behind
//! `com.itsloopyo.headshot.HeadshotCameraNative`, which `HeadshotCamera` wraps.

use headshot::camera::{choose_format, Camera, Format};
use jni::objects::{JClass, JDoubleArray, JIntArray};
use jni::sys::{jboolean, jint};
use jni::JNIEnv;

use crate::{guarded, ARGUMENT};

/// The index of the format to open among `formats`, or -1 for none.
pub fn chosen(formats: &[Format], phone: bool) -> jint {
    choose_format(formats, if phone { Camera::Phone } else { Camera::Webcam }).map_or(-1, |i| i as jint)
}

#[no_mangle]
pub extern "system" fn Java_com_itsloopyo_headshot_HeadshotCameraNative_chooseFormat(mut env: JNIEnv, _: JClass, widths: JIntArray, heights: JIntArray, fps: JDoubleArray, phone: jboolean) -> jint {
    guarded(&mut env, ARGUMENT, -1, |env| {
        let n = env.get_array_length(&widths).map_err(|e| e.to_string())?;
        let (nh, nf) = (env.get_array_length(&heights).map_err(|e| e.to_string())?, env.get_array_length(&fps).map_err(|e| e.to_string())?);
        if nh != n || nf != n {
            return Err(format!("{n} widths, {nh} heights and {nf} rates: one of each a format"));
        }
        let n = n as usize;
        let (mut w, mut h, mut r) = (vec![0; n], vec![0; n], vec![0.0; n]);
        env.get_int_array_region(&widths, 0, &mut w).map_err(|e| e.to_string())?;
        env.get_int_array_region(&heights, 0, &mut h).map_err(|e| e.to_string())?;
        env.get_double_array_region(&fps, 0, &mut r).map_err(|e| e.to_string())?;
        let formats = (0..n)
            .map(|i| match (u32::try_from(w[i]), u32::try_from(h[i])) {
                (Ok(width), Ok(height)) if r[i].is_finite() => Ok(Format { width, height, fps: r[i] }),
                _ => Err(format!("a {}x{} format at {} frames a second", w[i], h[i], r[i])),
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(chosen(&formats, phone != 0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_formats_is_minus_one_and_a_phone_takes_the_rules_choice() {
        assert_eq!(chosen(&[], true), -1);
        let formats = [Format { width: 640, height: 480, fps: 30.0 }, Format { width: 1280, height: 720, fps: 30.0 }];
        assert_eq!(chosen(&formats, true), choose_format(&formats, Camera::Phone).map(|i| i as jint).unwrap());
    }
}
