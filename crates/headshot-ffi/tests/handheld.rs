// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The hand-held C ABI as the Capacitor plugin calls it.

use std::ffi::{c_char, CStr, CString};

use headshot_ffi::*;

const FRAME_NS: i64 = 16_666_667;
const START_NS: i64 = 5_000_000_000;

fn head_at([x, y, z]: [f32; 3]) -> [f32; 16] {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0]
}

unsafe fn frame(handle: *mut HeadshotHandheld, head: Option<[f32; 3]>, n: i64, fresh: bool) -> HeadshotHandheldStep {
    let at = START_NS + n * FRAME_NS;
    let head = head.map(head_at);
    headshot_handheld_step(handle, head.as_ref().map_or(std::ptr::null(), |h| h.as_ptr()), at, at, fresh)
}

unsafe fn kept(handle: *const HeadshotHandheld) -> Option<String> {
    let mut buffer = [0 as c_char; 1024];
    let length = headshot_handheld_kept(handle, buffer.as_mut_ptr(), buffer.len());
    (length > 0).then(|| {
        let s = CStr::from_ptr(buffer.as_ptr()).to_str().unwrap().to_owned();
        assert_eq!(s.len(), length);
        s
    })
}

#[test]
fn a_still_head_is_centred_and_the_centre_can_be_kept_and_restored() {
    unsafe {
        let handle = headshot_handheld_new();
        assert_eq!(kept(handle), None);
        let mut taken_at = None;
        for n in 0..200 {
            let step = frame(handle, Some([0.02, 0.0, -0.4]), n, false);
            if step.centre == HEADSHOT_CENTRE_TAKEN {
                assert!(step.has_pose && step.recentered && !step.from_headphones);
                taken_at = Some(n);
                break;
            }
            assert!(!step.has_pose);
        }
        assert!(taken_at.is_some());
        let step = frame(handle, Some([0.05, 0.0, -0.4]), 200, false);
        assert!(step.has_pose && !step.recentered && step.centre == HEADSHOT_CENTRE_KEPT);
        assert!((step.pose.x + 3.0).abs() < 1e-4, "{:?}", step.pose);

        let centre = kept(handle).unwrap();
        // A buffer too short is left alone, and the length still says what is needed.
        let mut short = [7 as c_char; 4];
        assert_eq!(headshot_handheld_kept(handle, short.as_mut_ptr(), short.len()), centre.len());
        assert_eq!(short, [7; 4]);
        headshot_handheld_free(handle);

        let again = headshot_handheld_new();
        assert!(headshot_handheld_restore(again, CString::new(centre).unwrap().as_ptr()));
        let step = frame(again, Some([0.05, 0.0, -0.4]), 0, false);
        assert!(step.has_pose && step.recentered);
        assert!((step.pose.x + 3.0).abs() < 1e-4, "{:?}", step.pose);
        assert!(!headshot_handheld_restore(again, c"arkit:1,2,3".as_ptr()));
        assert!(!headshot_handheld_restore(again, [0xffu8 as c_char, 0].as_ptr()));
        headshot_handheld_free(again);
    }
}

#[test]
fn a_recenter_and_a_turned_window_take_the_next_face() {
    unsafe {
        let handle = headshot_handheld_new();
        headshot_handheld_recenter(handle, START_NS);
        assert_eq!(frame(handle, Some([0.0, 0.0, -0.4]), 0, false).centre, HEADSHOT_CENTRE_TAKEN);

        headshot_handheld_turned(handle, START_NS + FRAME_NS);
        let step = frame(handle, Some([0.1, 0.0, -0.4]), 1, false);
        assert_eq!(step.centre, HEADSHOT_CENTRE_TAKEN);
        assert!(step.pose.x.abs() < 1e-6, "{:?}", step.pose);

        headshot_handheld_recenter(handle, START_NS + 2 * FRAME_NS);
        let mut missed = false;
        for n in 2..40 {
            let step = frame(handle, None, n, false);
            assert!(!step.has_pose);
            missed |= step.centre == HEADSHOT_CENTRE_MISSED;
        }
        assert!(missed);
        headshot_handheld_free(handle);
    }
}

#[test]
fn fresh_headphones_give_the_turn() {
    unsafe {
        let handle = headshot_handheld_new();
        // Core Motion's attitude for a head turned about the vertical, its z: (x, y, z, w).
        let turned = |deg: f64| [0.0, 0.0, (deg.to_radians() / 2.0).sin(), (deg.to_radians() / 2.0).cos()];
        headshot_handheld_set_headphones(handle, turned(10.0).as_ptr());
        headshot_handheld_recenter(handle, START_NS);
        frame(handle, Some([0.0, 0.0, -0.4]), 0, true);

        headshot_handheld_set_headphones(handle, turned(35.0).as_ptr());
        let step = frame(handle, Some([0.0, 0.0, -0.4]), 1, true);
        assert!(step.from_headphones);
        assert!((step.pose.yaw - 25.0).abs() < 1e-3, "{:?}", step.pose);
        let step = frame(handle, Some([0.0, 0.0, -0.4]), 2, false);
        assert!(!step.from_headphones && step.pose.yaw.abs() < 1e-3, "{:?}", step.pose);

        // (An attitude that is not finite is not taken: the last one stands.)
        headshot_handheld_set_headphones(handle, [f64::NAN, 0.0, 0.0, 1.0].as_ptr());
        let step = frame(handle, Some([0.0, 0.0, -0.4]), 3, true);
        assert!(step.from_headphones && (step.pose.yaw - 25.0).abs() < 1e-3, "{:?}", step.pose);

        headshot_handheld_set_headphones(handle, std::ptr::null());
        assert!(!frame(handle, Some([0.0, 0.0, -0.4]), 4, true).from_headphones);
        headshot_handheld_free(handle);
    }
}

#[test]
fn a_head_that_is_not_finite_is_a_frame_with_no_face() {
    unsafe {
        let handle = headshot_handheld_new();
        headshot_handheld_recenter(handle, START_NS);
        let mut bad = head_at([0.0, 0.0, -0.4]);
        bad[12] = f32::NAN;
        let at = START_NS;
        let step = headshot_handheld_step(handle, bad.as_ptr(), at, at, false);
        assert!(!step.has_pose && step.centre == HEADSHOT_CENTRE_KEPT, "{:?}", step.pose);
        assert_eq!(kept(handle), None, "nothing was taken for the centre");
        let step = frame(handle, Some([0.0, 0.0, -0.4]), 1, false);
        assert_eq!(step.centre, HEADSHOT_CENTRE_TAKEN);
        assert!(step.has_pose && step.pose.x.abs() < 1e-6, "{:?}", step.pose);
        headshot_handheld_free(handle);
    }
}
