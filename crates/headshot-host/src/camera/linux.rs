// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The camera on Linux, through crates/headshot-v4l2, read on a thread of its own.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use headshot_v4l2::{Camera as Device, Info, Read};

use super::{CameraInfo, Opened, Sink};

impl From<Info> for CameraInfo {
    fn from(info: Info) -> CameraInfo {
        CameraInfo { id: info.id, label: info.name }
    }
}

/// Linux asks no one: a camera this program may open, it may use.
pub fn authorize() -> Result<(), String> {
    Ok(())
}

/// The cameras there are, devices ahead of virtual cameras (super::real_first).
pub fn list() -> Result<Vec<CameraInfo>, String> {
    let listed = headshot_v4l2::list().map_err(|e| e.to_string())?;
    Ok(super::real_first(listed.into_iter().map(CameraInfo::from).collect()))
}

/// An open camera. Dropped, it stops, and its sink is called no more.
pub struct Camera {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// How long a read waits, and so how soon a stop is seen.
const WAIT: Duration = Duration::from_millis(100);
/// So many frames in a row that cannot be read end the camera: one now and then is let go.
const MOST_DAMAGED: u32 = 30;

/// Opens the camera with this id, or the first there is, in the format the tracker's rule
/// chooses among its own, and starts its frames going to `sink`.
pub fn open(id: Option<&str>, sink: Box<dyn Sink>) -> Result<(Camera, Opened), String> {
    let device = Device::open(id).map_err(|e| e.to_string())?;
    let opened = Opened { info: device.info.clone().into(), format: device.format };
    let stop = Arc::new(AtomicBool::new(false));
    let thread = std::thread::Builder::new()
        .name("headshot-camera".into())
        .spawn({
            let stop = stop.clone();
            move || capture(device, sink, &stop)
        })
        .map_err(|e| format!("starting the camera's thread: {e}"))?;
    Ok((Camera { stop, thread: Some(thread) }, opened))
}

fn capture(mut device: Device, mut sink: Box<dyn Sink>, stop: &AtomicBool) {
    crate::priority::first();
    // (A panic, the JPEG decoder's on a damaged frame say, would end this thread with nobody told.)
    let why = catch_unwind(AssertUnwindSafe(|| frames(&mut device, &mut *sink, stop))).unwrap_or_else(|panic| Some(format!("reading the camera panicked: {}", crate::said(&*panic))));
    drop(device);
    if let Some(why) = why {
        // (Nothing is left to tell: the panic is on standard error.)
        let _ = catch_unwind(AssertUnwindSafe(|| sink.ended(why)));
    }
}

/// Hands the camera's frames on until a stop is asked (None), or the camera ends, and why.
fn frames(device: &mut Device, sink: &mut dyn Sink, stop: &AtomicBool) -> Option<String> {
    let (width, height) = (device.format.width as usize, device.format.height as usize);
    let mut luma = Vec::new();
    let mut damaged = 0;
    while !stop.load(Ordering::SeqCst) {
        match device.read(&mut luma, WAIT) {
            Ok(Read::Frame(stamp)) => {
                damaged = 0;
                // (Aged after its decoding: the sink counts back from when it is called.)
                sink.frame(&luma, width, width, height, stamp.age_ns());
            }
            Ok(Read::Nothing) => {}
            Ok(Read::Damaged(why)) => {
                damaged += 1;
                if damaged == MOST_DAMAGED {
                    return Some(format!("the camera's last {MOST_DAMAGED} frames could not be read: {why}"));
                }
            }
            Err(e) => return Some(e.to_string()),
        }
    }
    None
}
