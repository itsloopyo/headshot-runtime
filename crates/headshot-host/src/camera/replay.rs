// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! A recording played as the camera, for tests (the `replay` feature, never in a release): the
//! .hcr file HEADSHOT_REPLAY_HCR names (its first HEADSHOT_REPLAY_FRAMES, unset all), one frame
//! every HEADSHOT_REPLAY_MS (default 66), under whatever id it is asked for by, opened HEADSHOT_REPLAY_OPEN_MS after it is asked (as a
//! camera the player is asked about; default 0), each
//! stamped on a grid that far apart from the first, so a run's poses do not depend on when its
//! frames happened to come.

use std::fs::File;
use std::io::{BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use headshot::camera::Format;

use super::{CameraInfo, Opened, Sink};

const MAGIC: i32 = 0x4843_5231;

fn clip() -> Result<String, String> {
    std::env::var("HEADSHOT_REPLAY_HCR").map_err(|_| String::from("this build plays a recording as its camera, and HEADSHOT_REPLAY_HCR names none"))
}

pub struct Camera {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().expect("the replay thread");
        }
    }
}

pub fn authorize() -> Result<(), String> {
    Ok(())
}

pub fn list() -> Result<Vec<CameraInfo>, String> {
    Ok(vec![CameraInfo { id: String::from("replay"), label: clip()? }])
}

fn int(r: &mut impl Read) -> Result<i32, String> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(i32::from_be_bytes(b))
}

pub fn open(id: Option<&str>, mut sink: Box<dyn Sink>) -> Result<(Camera, Opened), String> {
    let path = clip()?;
    let open_ms: u64 = std::env::var("HEADSHOT_REPLAY_OPEN_MS").ok().map_or(Ok(0), |v| v.parse().map_err(|e| format!("HEADSHOT_REPLAY_OPEN_MS={v}: {e}")))?;
    std::thread::sleep(Duration::from_millis(open_ms));
    let gap_ms: u64 = std::env::var("HEADSHOT_REPLAY_MS").ok().map_or(Ok(66), |v| v.parse().map_err(|e| format!("HEADSHOT_REPLAY_MS={v}: {e}")))?;
    let mut input = BufReader::with_capacity(1 << 20, File::open(&path).map_err(|e| format!("{path}: {e}"))?);
    if int(&mut input)? != MAGIC {
        return Err(format!("{path} is not an .hcr recording"));
    }
    let count = int(&mut input)? as usize;
    let count = std::env::var("HEADSHOT_REPLAY_FRAMES").ok().map_or(Ok(count), |v| v.parse::<usize>().map(|n| n.min(count)).map_err(|e| format!("HEADSHOT_REPLAY_FRAMES={v}: {e}")))?;
    let (width, height) = (int(&mut input)? as usize, int(&mut input)? as usize);
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let gap = Duration::from_millis(gap_ms);
    let info = CameraInfo { id: id.unwrap_or("replay").to_owned(), label: path.clone() };
    let thread = std::thread::Builder::new()
        .name("headshot-replay".into())
        .spawn(move || {
            let mut luma = vec![0u8; width * height];
            let began = Instant::now();
            for i in 0..count {
                let mut stamp = [0u8; 16];
                if let Err(e) = input.read_exact(&mut stamp).and_then(|()| input.read_exact(&mut luma)) {
                    return sink.ended(format!("{path}: {e}"));
                }
                let due = began + gap * i as u32;
                if let Some(wait) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(wait);
                }
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                sink.frame(&luma, width, width, height, began.elapsed().saturating_sub(gap * i as u32).as_nanos() as i64);
            }
            sink.ended(String::from("the recording ended"));
        })
        .map_err(|e| format!("starting the replay thread: {e}"))?;
    Ok((Camera { stop, thread: Some(thread) }, Opened { info, format: Format { width: width as u32, height: height as u32, fps: 1000.0 / gap_ms as f64 } }))
}
