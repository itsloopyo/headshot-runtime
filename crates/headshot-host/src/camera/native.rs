// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The camera through the C functions each system's file implements: camera/macos.m on macOS and iOS,
//! camera/windows.c on Windows.

use std::ffi::{c_char, c_void, CStr, CString};

use headshot::camera::{choose_format, Camera as Kind, Format};

use super::{CameraInfo, Opened, Sink};

#[repr(C)]
struct HsFormat {
    width: u32,
    height: u32,
    fps: f64,
}

type FrameFn = extern "C" fn(ctx: *mut c_void, luma: *const u8, stride: usize, width: u32, height: u32, age_ns: i64);
type EndedFn = extern "C" fn(ctx: *mut c_void, message: *const c_char);

extern "C" {
    fn hs_free(s: *mut c_char);
    fn hs_authorize() -> *mut c_char;
    fn hs_cameras() -> *mut c_char;
    fn hs_open(id: *const c_char, error: *mut *mut c_char) -> *mut c_void;
    fn hs_label(camera: *mut c_void) -> *mut c_char;
    fn hs_id(camera: *mut c_void) -> *mut c_char;
    fn hs_format_count(camera: *mut c_void) -> usize;
    fn hs_format_at(camera: *mut c_void, i: usize, out: *mut HsFormat);
    fn hs_start(camera: *mut c_void, i: usize, on_frame: FrameFn, on_ended: EndedFn, ctx: *mut c_void) -> *mut c_char;
    fn hs_close(camera: *mut c_void);
    #[cfg(target_os = "ios")]
    fn hs_turn(camera: *mut c_void) -> f64;
    #[cfg(target_os = "ios")]
    fn hs_front(camera: *mut c_void) -> i32;
}

/// A string the C side made, taken and freed; None for NULL.
fn take(s: *mut c_char) -> Option<String> {
    if s.is_null() {
        return None;
    }
    // SAFETY: the C side hands out NUL-terminated strings from strdup, for hs_free to free.
    unsafe {
        let text = CStr::from_ptr(s).to_string_lossy().into_owned();
        hs_free(s);
        Some(text)
    }
}

/// Whether this program may use the camera, asking the player if they have not been asked.
pub fn authorize() -> Result<(), String> {
    // SAFETY: takes nothing, and gives a string to free or NULL.
    match take(unsafe { hs_authorize() }) {
        None => Ok(()),
        Some(why) => Err(why),
    }
}

/// The cameras there are, devices ahead of virtual cameras (super::real_first).
pub fn list() -> Result<Vec<CameraInfo>, String> {
    #[derive(serde::Deserialize)]
    struct Listed {
        id: String,
        label: String,
    }
    #[derive(serde::Deserialize)]
    struct Failed {
        error: String,
    }
    // SAFETY: as hs_authorize.
    let json = take(unsafe { hs_cameras() }).unwrap_or_default();
    match serde_json::from_str::<Vec<Listed>>(&json) {
        Ok(listed) => Ok(super::real_first(listed.into_iter().map(|c| CameraInfo { id: c.id, label: c.label }).collect())),
        Err(e) => Err(serde_json::from_str::<Failed>(&json).map_or_else(|_| format!("the list of cameras could not be read: {e}"), |f| f.error)),
    }
}

/// An open camera. Dropped, it stops, and its sink is called no more.
pub struct Camera {
    handle: *mut c_void,
    sink: *mut Box<dyn Sink>,
}

// SAFETY: the handle is an object the C side guards with its own queue or lock, and the sink is Send.
unsafe impl Send for Camera {}

impl Camera {
    /// How far clockwise the camera's frames are turned upright, in degrees (iOS turns them as the device is turned).
    #[cfg(target_os = "ios")]
    pub fn turn_deg(&self) -> f64 {
        // SAFETY: the handle is open until the camera is dropped.
        unsafe { hs_turn(self.handle) }
    }

    /// Whether the camera is on the screen's side of the device.
    #[cfg(target_os = "ios")]
    pub fn is_front(&self) -> bool {
        // SAFETY: the handle is open until the camera is dropped.
        unsafe { hs_front(self.handle) != 0 }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: the handle is from hs_open and closed once; hs_close returns only when no
        // callback is running or will run, after which the sink is this side's alone.
        unsafe {
            hs_close(self.handle);
            drop(Box::from_raw(self.sink));
        }
    }
}

extern "C" fn on_frame(ctx: *mut c_void, luma: *const u8, stride: usize, width: u32, height: u32, age_ns: i64) {
    let (width, height) = (width as usize, height as usize);
    if luma.is_null() || width == 0 || height == 0 || stride < width {
        return;
    }
    // SAFETY: ctx is the sink given to hs_start, called by the camera one call at a time,
    // and the plane holds `height` rows `stride` apart, the last at least `width` long.
    let sink = unsafe { &mut *(ctx as *mut Box<dyn Sink>) };
    let luma = unsafe { std::slice::from_raw_parts(luma, stride * (height - 1) + width) };
    // (A panic may not unwind into the camera's C: it would end the process, the game's with it. The camera is told
    // it ended instead, which closes it.)
    if let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sink.frame(luma, stride, width, height, age_ns))) {
        sink.ended(format!("taking a camera frame panicked: {}", crate::said(&*panic)));
    }
}

extern "C" fn on_ended(ctx: *mut c_void, message: *const c_char) {
    // SAFETY: as on_frame; the message is a NUL-terminated string good for the call.
    let (sink, message) = unsafe { (&mut *(ctx as *mut Box<dyn Sink>), CStr::from_ptr(message).to_string_lossy().into_owned()) };
    // (As on_frame. Nothing is left to tell: the panic is on standard error.)
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sink.ended(message)));
}

/// Opens the camera with this id, or the system's default, in the format the tracker's rule
/// chooses among its own, and starts its frames going to `sink`.
pub fn open(id: Option<&str>, sink: Box<dyn Sink>) -> Result<(Camera, Opened), String> {
    let id = id.map(|id| CString::new(id).map_err(|_| String::from("a camera id with a NUL in it"))).transpose()?;
    let mut error = std::ptr::null_mut();
    // SAFETY: the id is a NUL-terminated string or NULL, and the error a place for a string.
    let handle = unsafe { hs_open(id.as_ref().map_or(std::ptr::null(), |id| id.as_ptr()), &mut error) };
    if handle.is_null() {
        return Err(take(error).unwrap_or_else(|| String::from("the camera did not open")));
    }
    // (From here the camera is closed, and the sink freed, on any way out.)
    let camera = Camera { handle, sink: Box::into_raw(Box::new(sink)) };
    // SAFETY: the handle is open, and each index is under the count.
    let formats: Vec<Format> = unsafe {
        (0..hs_format_count(handle))
            .map(|i| {
                let mut f = HsFormat { width: 0, height: 0, fps: 0.0 };
                hs_format_at(handle, i, &mut f);
                Format { width: f.width, height: f.height, fps: f.fps }
            })
            .collect()
    };
    // SAFETY: the handle is open.
    let info = unsafe { CameraInfo { id: take(hs_id(handle)).unwrap_or_default(), label: take(hs_label(handle)).unwrap_or_default() } };
    let chosen = choose_format(&formats, Kind::Webcam).ok_or_else(|| format!("the camera {} offers no picture formats", info.label))?;
    // SAFETY: the index is one of the camera's, and the sink lives until the camera is closed.
    if let Some(why) = take(unsafe { hs_start(handle, chosen, on_frame, on_ended, camera.sink as *mut c_void) }) {
        return Err(why);
    }
    Ok((camera, Opened { info, format: formats[chosen] }))
}
