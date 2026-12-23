// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The camera: which there are, and one's frames as grey pictures. Each system has its own way
//! in: macOS and iOS AVFoundation, in camera/macos.m, and Windows Media Foundation, in camera/windows.c,
//! both behind camera/native.rs; Linux Video4Linux2, in crates/headshot-v4l2, behind camera/linux.rs.
//! Without the `camera` feature none of it is built, and camera/none.rs turns every start down.

use headshot::camera::Format;
use serde::Serialize;

#[cfg(all(feature = "camera", not(feature = "replay"), any(target_os = "macos", target_os = "ios", target_os = "windows")))]
mod native;
#[cfg(all(feature = "camera", not(feature = "replay"), any(target_os = "macos", target_os = "ios", target_os = "windows")))]
pub use native::{authorize, list, open, Camera};

#[cfg(all(feature = "camera", not(feature = "replay"), all(target_os = "linux", target_pointer_width = "64", target_endian = "little")))]
mod linux;
#[cfg(all(feature = "camera", not(feature = "replay"), all(target_os = "linux", target_pointer_width = "64", target_endian = "little")))]
pub use linux::{authorize, list, open, Camera};

#[cfg(all(not(feature = "replay"), not(all(feature = "camera", any(target_os = "macos", target_os = "ios", target_os = "windows", all(target_os = "linux", target_pointer_width = "64", target_endian = "little"))))))]
mod none;
#[cfg(all(not(feature = "replay"), not(all(feature = "camera", any(target_os = "macos", target_os = "ios", target_os = "windows", all(target_os = "linux", target_pointer_width = "64", target_endian = "little"))))))]
pub use none::{authorize, list, open, Camera};

#[cfg(feature = "replay")]
mod replay;
#[cfg(feature = "replay")]
pub use replay::{authorize, list, open, Camera};

/// Whether this build opens the camera on the system it is for (never without the `camera` feature). One that does not says so
/// rather than say it is ready, so that an app falls back to tracking another way.
pub const SUPPORTED: bool = cfg!(any(feature = "replay", all(feature = "camera", any(target_os = "macos", target_os = "ios", target_os = "windows", all(target_os = "linux", target_pointer_width = "64", target_endian = "little")))));

/// Puts the system's camera work for the whole process among what runs first, where the system
/// has that (Windows: Media Foundation's work queues in the multimedia class scheduler's capture
/// class). For a program that is the tracker alone: a host inside a game's process leaves it, as
/// it would move the game's own media work too.
pub fn raise_capture_queues() {
    #[cfg(all(feature = "camera", target_os = "windows"))]
    {
        extern "C" {
            fn hs_capture_queues() -> i32;
        }
        // SAFETY: takes nothing; starts Media Foundation if it is not yet, as opening a camera does.
        let hr = unsafe { hs_capture_queues() };
        if hr < 0 {
            eprintln!("headshot-tracker: Media Foundation's work queues were not put first ({hr:#010x}): the camera's work runs at normal priority");
        }
    }
}

/// Whether the app's bundle says why it uses the camera (NSCameraUsageDescription in its
/// Info.plist), which macOS and iOS ask of any process that opens the camera: without it, they end
/// the process the moment it asks. A program that is not in an app bundle (run from a terminal, or
/// started by an app) is not checked: the app that started it is asked in its place. True elsewhere, and without the `camera` feature, when nothing here asks for the camera.
pub fn usage_described() -> bool {
    #[cfg(all(feature = "camera", any(target_os = "macos", target_os = "ios")))]
    {
        extern "C" {
            fn hs_usage_described() -> i32;
        }
        // SAFETY: takes nothing and reads the main bundle's Info.plist.
        unsafe { hs_usage_described() != 0 }
    }
    #[cfg(not(all(feature = "camera", any(target_os = "macos", target_os = "ios"))))]
    true
}

/// Whether the screen is locked, when a Mac gives every app black frames. False elsewhere, and for a replayed clip.
pub fn screen_locked() -> bool {
    #[cfg(all(feature = "camera", not(feature = "replay"), target_os = "macos"))]
    {
        extern "C" {
            fn hs_screen_locked() -> i32;
        }
        // SAFETY: takes nothing and reads the login session's dictionary, which it releases.
        unsafe { hs_screen_locked() != 0 }
    }
    #[cfg(not(all(feature = "camera", not(feature = "replay"), target_os = "macos")))]
    false
}

/// Whether a camera is one software made (NDI's, a virtual camera's), not a device: Windows lists
/// those under its root and software device enumerators, and on Linux they are v4l2loopback's
/// (OBS's is). Nothing may be feeding one, and then it opens and gives no picture.
pub fn is_virtual(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    id.starts_with(r"\\?\root#") || id.starts_with(r"\\?\swd#") || id.starts_with("v4l2#platform:v4l2loopback")
}

/// The cameras with the devices ahead of the virtual ones, each kind in the system's order.
pub fn real_first(mut cameras: Vec<CameraInfo>) -> Vec<CameraInfo> {
    cameras.sort_by_key(|c| is_virtual(&c.id));
    cameras
}

/// The cameras to try for a start, in turn: the one named, or else (on Windows and Linux) the devices there
/// are, or the virtual cameras when there is no device. Elsewhere, or when the list cannot be had,
/// the system's default by no id, whose opening says what is wrong.
pub fn candidates(named: Option<&str>) -> Vec<Option<String>> {
    if let Some(id) = named {
        return vec![Some(id.to_owned())];
    }
    if cfg!(all(not(feature = "replay"), any(target_os = "windows", target_os = "linux"))) {
        if let Ok(listed) = list() {
            return tried(listed);
        }
    }
    vec![None]
}

/// Of the cameras listed, the ones a start with none named tries: the devices, or with none the
/// virtual cameras; with no camera at all, the default by no id.
fn tried(listed: Vec<CameraInfo>) -> Vec<Option<String>> {
    let (devices, virtual_cameras): (Vec<_>, Vec<_>) = listed.into_iter().partition(|c| !is_virtual(&c.id));
    let tried = if devices.is_empty() { virtual_cameras } else { devices };
    if tried.is_empty() {
        return vec![None];
    }
    tried.into_iter().map(|c| Some(c.id)).collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct CameraInfo {
    pub id: String,
    /// The camera's name, as the system gives it.
    pub label: String,
}

/// A camera opened and giving frames: which it is, and the format it was put in.
#[derive(Debug, Clone)]
pub struct Opened {
    pub info: CameraInfo,
    pub format: Format,
}

/// Where a camera's frames go. Its methods are called on a thread of the camera's.
pub trait Sink: Send + 'static {
    /// A frame's luma plane: `height` rows of `width` bytes, each `stride` bytes after the
    /// last, captured `age_ns` ago.
    fn frame(&mut self, luma: &[u8], stride: usize, width: usize, height: usize, age_ns: i64);
    /// The camera stopped giving frames, and why. Nothing follows it.
    fn ended(&mut self, why: String);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam(id: &str) -> CameraInfo {
        CameraInfo { id: id.to_owned(), label: id.to_owned() }
    }

    #[test]
    fn devices_come_before_virtual_cameras() {
        let ndi = r"\\?\root#media#0003#{e5323777-f976-4f5b-9b55-b94699c46e44}\vidsource0";
        let vcam = r"\\?\SWD#VCAMDEVAPI#x";
        let usb = r"\\?\usb#vid_045e&pid_0772&mi_00#b&35047469&0&0000#{e5323777-f976-4f5b-9b55-b94699c46e44}\global";
        let pci = r"\\?\pci#ven_1#x";
        assert!(is_virtual("v4l2#platform:v4l2loopback-000#0") && !is_virtual("v4l2#vid_045e&pid_0772#usb-0000:02:00.0-11#0"));
        assert!(is_virtual(ndi) && is_virtual(vcam) && !is_virtual(usb) && !is_virtual(pci));
        let ids: Vec<String> = real_first(vec![cam(ndi), cam(usb), cam(vcam), cam(pci)]).into_iter().map(|c| c.id).collect();
        assert_eq!(ids, [usb, pci, ndi, vcam]);
    }

    #[test]
    fn the_devices_are_tried_and_virtual_cameras_only_without_one() {
        let (ndi, usb, pci) = (r"\\?\root#media#0#{x}\vidsource0", r"\\?\usb#vid_1#x", r"\\?\pci#ven_1#x");
        assert_eq!(tried(vec![cam(ndi), cam(usb), cam(pci)]), [Some(usb.to_owned()), Some(pci.to_owned())]);
        assert_eq!(tried(vec![cam(ndi)]), [Some(ndi.to_owned())]);
        assert_eq!(tried(vec![]), [None]);
    }

    #[test]
    #[cfg(not(any(feature = "camera", feature = "replay")))]
    fn without_the_camera_feature_every_way_to_one_says_so() {
        const { assert!(!SUPPORTED) };
        assert!(usage_described() && !screen_locked());
        assert!(authorize().unwrap_err().contains("no camera of its own"));
        assert!(list().unwrap_err().contains("no camera of its own"));
    }

    #[test]
    fn a_named_camera_is_the_only_one_tried() {
        assert_eq!(candidates(Some("x")), [Some(String::from("x"))]);
    }
}
