// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! A webcam on Linux, through Video4Linux2: the cameras there are, one opened in the format the
//! tracker's rule chooses ([`headshot::camera::choose_format`]), its frames' brightness, and its
//! controls (exposure, gain, focus), which an app may set and this crate leaves alone.
//!
//! The tracker reads only brightness, so nothing is converted to colour: a raw frame's is copied
//! out, and a Motion JPEG one's alone is decoded. An app that shows the picture too takes each
//! frame as the camera sent it ([`Camera::read_with`]) and decodes its colour in its own time
//! ([`Picture::nv12`]).
//!
//! For 64-bit little-endian Linux, whose kernel structures v4l2.rs writes out; empty elsewhere.
//! A camera that Linux gives only through libcamera or PipeWire (some newer laptops') is not seen.

#![cfg(all(target_os = "linux", target_pointer_width = "64", target_endian = "little"))]

mod colour;
mod picture;
pub mod v4l2;

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use colour::{Picture, Raw};
use headshot::camera::{choose_format, Camera as Kind, Format};
use picture::Encoding;
use v4l2::{ioctl, Plain};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{what}: {source}")]
    Device { what: &'static str, source: io::Error },
    #[error("there is no camera")]
    NoCamera,
    #[error("no camera with the id {0}")]
    NotFound(String),
    #[error("{0} offers no video format this program reads")]
    NoFormat(String),
    #[error("the camera was unplugged")]
    Unplugged,
    #[error("another app is using the camera")]
    Busy,
    #[error("this program may not open the cameras in /dev: your user may need to be in the video group")]
    Denied,
    #[error("the USB bus has no room for the camera's pictures: unplug other devices from its hub or port")]
    NoRoom,
}

/// An operation's failure as an [`Error`], with what was being done.
pub trait Context<T> {
    fn context(self, what: &'static str) -> Result<T, Error>;
}

impl<T> Context<T> for io::Result<T> {
    fn context(self, what: &'static str) -> Result<T, Error> {
        self.map_err(|source| match source.raw_os_error() {
            Some(libc::EBUSY) => Error::Busy,
            Some(libc::ENODEV | libc::ENXIO) => Error::Unplugged,
            Some(libc::ENOSPC) => Error::NoRoom,
            _ => Error::Device { what, source },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// Where the camera is plugged in and its USB ids, the same across runs.
    pub id: String,
    pub name: String,
}

fn open_node(path: &Path) -> io::Result<OwnedFd> {
    let path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())?;
    // SAFETY: a C string, and a descriptor nothing else owns.
    unsafe {
        let fd = libc::open(path.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedFd::from_raw_fd(fd))
    }
}

/// The device node of a camera to be used. (A control can be refused with the same EACCES, which says nothing of /dev.)
fn open_camera(path: &Path) -> Result<OwnedFd, Error> {
    match open_node(path) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Err(Error::Denied),
        opened => opened.context("opening the camera"),
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes.split(|b| *b == 0).next().unwrap_or_default()).into_owned()
}

/// A driver's name for a camera as people know it: UVC names end in a colon, or say the name
/// twice about one.
fn tidy_name(name: &str) -> String {
    let name = name.trim().trim_end_matches(':').trim_end();
    match name.split_once(": ") {
        Some((a, b)) if a.starts_with(b) || b.starts_with(a) => a.to_string(),
        _ => name.to_string(),
    }
}

/// `vid_` and `pid_` as a Windows symbolic link has them, so that a table of cameras reads both, and the USB interface as
/// its `mi_`: a laptop's colour and infrared cameras can be two interfaces of one device, alike in all the rest.
fn camera_id(usb: Option<(&str, &str, &str)>, bus_info: &str, index: &str) -> String {
    match usb {
        Some((vid, pid, interface)) => format!("v4l2#vid_{vid}&pid_{pid}&mi_{interface}#{bus_info}#{index}"),
        None => format!("v4l2#{bus_info}#{index}"),
    }
}

/// The cameras, with the device node of each, in the order of their nodes, those that give only grey pictures (an infrared
/// camera, for signing in by face) after the rest.
fn devices() -> Result<Vec<(Info, PathBuf)>, Error> {
    let class = Path::new("/sys/class/video4linux");
    let entries = match std::fs::read_dir(class) {
        Ok(e) => e,
        // No video driver has loaded: no camera was ever plugged in.
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(Error::Device { what: "listing cameras", source }),
    };
    let mut nodes: Vec<(u32, String)> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|n| Some((n.strip_prefix("video")?.parse().ok()?, n)))
        .collect();
    nodes.sort();
    let mut out = Vec::new();
    let mut refused = false;
    for (_, node) in nodes {
        let path = Path::new("/dev").join(&node);
        let fd = match open_node(&path) {
            Ok(fd) => fd,
            Err(e) => {
                refused |= e.kind() == io::ErrorKind::PermissionDenied;
                continue;
            }
        };
        let mut cap = v4l2::Capability::zeroed();
        if ioctl(&fd, v4l2::QUERYCAP, &mut cap).is_err() {
            continue;
        }
        let needed = v4l2::CAP_VIDEO_CAPTURE | v4l2::CAP_STREAMING;
        // A webcam's second node carries metadata, and offers no pictures.
        if cap.device_caps & needed != needed {
            continue;
        }
        let offered = modes(&fd);
        if offered.is_empty() {
            continue;
        }
        let grey = offered.iter().all(|m| m.pixelformat == u32::from_le_bytes(*b"GREY"));
        let sys = class.join(&node);
        let read = |p: &str| std::fs::read_to_string(sys.join(p)).ok().map(|s| s.trim().to_string());
        let (vid, pid) = (read("device/../idVendor"), read("device/../idProduct"));
        let interface = read("device/bInterfaceNumber").unwrap_or_default();
        let usb = vid.as_deref().zip(pid.as_deref()).map(|(vid, pid)| (vid, pid, interface.as_str()));
        let id = camera_id(usb, &text(&cap.bus_info), &read("index").unwrap_or_default());
        out.push((grey, Info { id, name: tidy_name(&read("name").unwrap_or_else(|| text(&cap.card))) }, path));
    }
    if out.is_empty() && refused {
        return Err(Error::Denied);
    }
    // (A stable sort: the nodes' order is kept within each.)
    out.sort_by_key(|(grey, ..)| *grey);
    Ok(out.into_iter().map(|(_, info, path)| (info, path)).collect())
}

/// The video capture devices, in the order Linux numbers them.
pub fn list() -> Result<Vec<Info>, Error> {
    Ok(devices()?.into_iter().map(|(info, _)| info).collect())
}

#[derive(Debug, Clone, Copy)]
struct Mode {
    format: Format,
    pixelformat: u32,
    encoding: Encoding,
    /// The frame interval, as the driver spells it.
    interval: (u32, u32),
}

/// What the driver answers for indexes 0, 1, 2 until it refuses one.
fn enumerate<T: Plain>(mut ask: impl FnMut(u32) -> io::Result<T>) -> Vec<T> {
    (0..256).map_while(|i| ask(i).ok()).collect()
}

/// The modes the camera offers in an encoding this crate reads, those cheapest to read first:
/// where two are otherwise alike, the earlier is chosen.
fn modes(fd: &OwnedFd) -> Vec<Mode> {
    let mut out = Vec::new();
    let descs = enumerate(|index| {
        let mut d = v4l2::FmtDesc { index, kind: v4l2::CAPTURE, ..Plain::zeroed() };
        ioctl(fd, v4l2::ENUM_FMT, &mut d).map(|()| d)
    });
    for pixelformat in descs.iter().map(|d| d.pixelformat) {
        let Some(encoding) = Encoding::of(pixelformat) else { continue };
        let sizes = enumerate(|index| {
            let mut s = v4l2::FrameSize { index, pixelformat, ..Plain::zeroed() };
            ioctl(fd, v4l2::ENUM_FRAMESIZES, &mut s).map(|()| s)
        });
        // A range of sizes is a virtual camera's, which takes a common one.
        let sizes: Vec<(u32, u32)> = match sizes.first() {
            Some(s) if s.kind != v4l2::DISCRETE => vec![(1280, 720), (640, 480)],
            _ => sizes.iter().map(|s| (s.width, s.height)).collect(),
        };
        for (width, height) in sizes {
            let intervals = enumerate(|index| {
                let mut i = v4l2::FrameInterval { index, pixelformat, width, height, ..Plain::zeroed() };
                // A range has the one answer, whose shortest interval comes first.
                ioctl(fd, v4l2::ENUM_FRAMEINTERVALS, &mut i).and_then(|()| if index > 0 && i.kind != v4l2::DISCRETE { Err(io::ErrorKind::InvalidInput.into()) } else { Ok(i) })
            });
            let mut rates: Vec<(u32, u32)> = intervals.iter().map(|i| (i.numerator, i.denominator)).filter(|(n, d)| *n > 0 && *d > 0).collect();
            if rates.is_empty() {
                rates.push((1, 30));
            }
            out.extend(rates.into_iter().map(|interval| Mode {
                format: Format { width, height, fps: f64::from(interval.1) / f64::from(interval.0) },
                pixelformat,
                encoding,
                interval,
            }));
        }
    }
    out.sort_by_key(|m| m.encoding);
    out
}

/// The modes to try in turn: the one the tracker's rule chooses, and where that is raw, the one it
/// chooses among the JPEG ones, which take a fraction of the USB bus.
fn tries(offered: &[Mode]) -> Vec<Mode> {
    let choose = |among: &[Mode]| {
        let formats: Vec<Format> = among.iter().map(|m| m.format).collect();
        choose_format(&formats, Kind::Webcam).map(|i| among[i])
    };
    let mut out: Vec<Mode> = choose(offered).into_iter().collect();
    if out.iter().any(|m| m.encoding != Encoding::Jpeg) {
        let jpeg: Vec<Mode> = offered.iter().copied().filter(|m| m.encoding == Encoding::Jpeg).collect();
        out.extend(choose(&jpeg));
    }
    out
}

/// Frames the driver holds for a read that is late. It drops what comes after they fill.
const BUFFERS: u32 = 4;

/// What a [`Camera::read`] found.
#[derive(Debug, Clone, PartialEq)]
pub enum Read {
    /// A picture, now in the caller's buffer.
    Frame(Stamp),
    /// No picture came in the time given.
    Nothing,
    /// One came that was not whole, and why.
    Damaged(String),
}

/// When the driver says a frame was captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    /// On the driver's clock.
    pub device_ns: i64,
    /// Whether that clock is CLOCK_MONOTONIC.
    pub monotonic: bool,
    /// When the read found it, on CLOCK_MONOTONIC: before its decoding.
    pub arrived_ns: i64,
}

impl Stamp {
    /// How long ago that was, by CLOCK_MONOTONIC; 0 where the stamp is on another clock, or
    /// not within the last second.
    pub fn age_ns(&self) -> i64 {
        self.age_at(monotonic_ns())
    }

    /// How long ago the read found it.
    pub fn since_arrival_ns(&self) -> i64 {
        monotonic_ns() - self.arrived_ns
    }

    fn age_at(&self, now_ns: i64) -> i64 {
        let age = now_ns.saturating_sub(self.device_ns);
        if self.monotonic && (0..1_000_000_000).contains(&age) {
            age
        } else {
            0
        }
    }
}

fn monotonic_ns() -> i64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: writes the clock's time into t.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec * 1_000_000_000 + t.tv_nsec
}

/// An open camera, giving frames. Dropped, it stops. Its controls are as whoever used it last left
/// them: a camera keeps its settings for every app, so one that sets any puts them back.
pub struct Camera {
    // (Unmapped before the device closes: fields drop in this order.)
    buffers: Vec<v4l2::Mapped>,
    fd: OwnedFd,
    encoding: Encoding,
    pixelformat: u32,
    stride: usize,
    pub info: Info,
    pub format: Format,
    /// What the camera offers and what it was set to, in words, for a log.
    pub about: String,
}

impl Camera {
    /// Opens the camera with the id [`list`] gives it, or the first there is, and starts its frames.
    pub fn open(id: Option<&str>) -> Result<Camera, Error> {
        let mut found = devices()?.into_iter();
        let (info, path) = match id {
            Some(id) => found.find(|(c, _)| c.id == id).ok_or_else(|| Error::NotFound(id.to_string()))?,
            None => found.next().ok_or(Error::NoCamera)?,
        };
        let offered = modes(&open_camera(&path)?);
        let listed: Vec<String> =
            offered.iter().map(|m| format!("{}x{} {} at {:.1}", m.format.width, m.format.height, picture::name(m.pixelformat), m.format.fps)).collect();
        let about = format!("{} ({}) offers {}", info.name, path.display(), listed.join(", "));
        let mut result = Err(Error::NoFormat(info.name.clone()));
        for mode in tries(&offered) {
            result = open_camera(&path).and_then(|fd| Camera::start(fd, mode, &info, &about));
            if !matches!(result, Err(Error::NoRoom)) {
                break;
            }
        }
        result
    }

    fn start(fd: OwnedFd, mode: Mode, info: &Info, about: &str) -> Result<Camera, Error> {
        let mut pix = v4l2::PixFormat {
            kind: v4l2::CAPTURE.into(),
            width: mode.format.width,
            height: mode.format.height,
            pixelformat: mode.pixelformat,
            field: v4l2::FIELD_ANY,
            ..Plain::zeroed()
        };
        ioctl(&fd, v4l2::S_FMT, &mut pix).context("choosing the camera format")?;
        // The driver answers with the nearest it has.
        let encoding = Encoding::of(pix.pixelformat).filter(|_| pix.width > 0 && pix.height > 0).ok_or_else(|| Error::NoFormat(info.name.clone()))?;
        let mut parm = v4l2::StreamParm { kind: v4l2::CAPTURE, numerator: mode.interval.0, denominator: mode.interval.1, ..Plain::zeroed() };
        // A virtual camera may have no rate to set; its pictures come as they come.
        let fps = match ioctl(&fd, v4l2::S_PARM, &mut parm) {
            Ok(()) if parm.numerator > 0 && parm.denominator > 0 => f64::from(parm.denominator) / f64::from(parm.numerator),
            _ => mode.format.fps,
        };
        let mut request = v4l2::RequestBuffers { count: BUFFERS, kind: v4l2::CAPTURE, memory: v4l2::MMAP, ..Plain::zeroed() };
        ioctl(&fd, v4l2::REQBUFS, &mut request).context("asking for frame buffers")?;
        let mut buffers = Vec::new();
        for index in 0..request.count {
            let mut b = buffer(index);
            ioctl(&fd, v4l2::QUERYBUF, &mut b).context("asking for a frame buffer")?;
            buffers.push(v4l2::Mapped::new(&fd, b.offset, b.length as usize).context("mapping a frame buffer")?);
        }
        let camera = Camera {
            buffers,
            fd,
            encoding,
            pixelformat: pix.pixelformat,
            stride: pix.bytesperline as usize,
            info: info.clone(),
            format: Format { width: pix.width, height: pix.height, fps },
            about: format!("{about}; it runs at {}x{} {} at {fps:.1}", pix.width, pix.height, picture::name(pix.pixelformat)),
        };
        for index in 0..camera.buffers.len() as u32 {
            camera.queue(index)?;
        }
        ioctl(&camera.fd, v4l2::STREAMON, &mut (v4l2::CAPTURE as i32)).context("starting the camera")?;
        Ok(camera)
    }

    fn queue(&self, index: u32) -> Result<(), Error> {
        ioctl(&self.fd, v4l2::QBUF, &mut buffer(index)).context("handing a frame buffer back")
    }

    /// The next frame the driver has, or None when it has none yet.
    fn dequeue(&self) -> Result<Option<v4l2::Buffer>, Error> {
        let mut b = buffer(0);
        match ioctl(&self.fd, v4l2::DQBUF, &mut b) {
            Ok(()) => Ok(Some(b)),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e).context("reading a frame"),
        }
    }

    /// Lets go the frames waiting. The driver holds the first few that came since the last read and drops the
    /// rest, so after a pause longer than those (the tracker loading, say) the newest of them is old.
    pub fn discard(&mut self) -> Result<(), Error> {
        while let Some(b) = self.dequeue()? {
            self.queue(b.index)?;
        }
        Ok(())
    }

    /// Waits up to `timeout` for a frame and puts the newest one waiting in `luma`, `format`'s width x
    /// height, tightly packed.
    pub fn read(&mut self, luma: &mut Vec<u8>, timeout: Duration) -> Result<Read, Error> {
        self.read_with(luma, timeout, |_| {})
    }

    /// As [`read`](Camera::read), and shows `raw` the frame as the camera sent it, where there is a
    /// [`Read::Frame`]. Its brightness is in `luma` by then, which the caller gets once `raw` returns:
    /// copy the frame ([`Raw::copy_to`]) and decode it elsewhere.
    pub fn read_with(&mut self, luma: &mut Vec<u8>, timeout: Duration, raw: impl FnOnce(Raw<'_>)) -> Result<Read, Error> {
        let mut poll = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one pollfd, on a descriptor this holds open.
        match unsafe { libc::poll(&mut poll, 1, timeout.as_millis() as i32) } {
            0 => return Ok(Read::Nothing),
            n if n < 0 => {
                let e = io::Error::last_os_error();
                return if e.kind() == io::ErrorKind::Interrupted { Ok(Read::Nothing) } else { Err(e).context("waiting for a frame") };
            }
            _ => {}
        }
        let arrived_ns = monotonic_ns();
        let Some(mut newest) = self.dequeue()? else {
            return if poll.revents & (libc::POLLHUP | libc::POLLERR) != 0 { Err(Error::Unplugged) } else { Ok(Read::Nothing) };
        };
        while let Some(newer) = self.dequeue()? {
            self.queue(newest.index)?;
            newest = newer;
        }
        let size = (self.format.width as usize, self.format.height as usize);
        let data = self.buffers[newest.index as usize].bytes(newest.bytesused as usize);
        let got = match newest.flags & v4l2::BUF_FLAG_ERROR {
            0 => picture::luma_of(self.encoding, data, size, self.stride, luma),
            _ => Err("the driver says it arrived damaged".into()),
        };
        if got.is_ok() {
            raw(Raw { data, pixelformat: self.pixelformat, size, stride: self.stride });
        }
        self.queue(newest.index)?;
        Ok(match got {
            Ok(()) => Read::Frame(Stamp {
                device_ns: newest.sec * 1_000_000_000 + newest.usec * 1000,
                monotonic: newest.flags & v4l2::BUF_FLAG_TIMESTAMP_MASK == v4l2::BUF_FLAG_TIMESTAMP_MONOTONIC,
                arrived_ns,
            }),
            Err(why) => Read::Damaged(why),
        })
    }

    /// The range of a control (v4l2's CID_ numbers) that can be set, or None when the camera has no such one.
    pub fn control(&self, id: u32) -> Option<v4l2::QueryCtrl> {
        let mut q = v4l2::QueryCtrl { id, ..Plain::zeroed() };
        ioctl(&self.fd, v4l2::QUERYCTRL, &mut q).ok()?;
        (q.flags & (v4l2::CTRL_FLAG_DISABLED | v4l2::CTRL_FLAG_READ_ONLY) == 0).then_some(q)
    }

    /// Whether a control that is a menu has the entry `index`.
    pub fn offers(&self, id: u32, index: u32) -> bool {
        ioctl(&self.fd, v4l2::QUERYMENU, &mut v4l2::QueryMenu { id, index, ..Plain::zeroed() }).is_ok()
    }

    pub fn get(&self, id: u32, what: &'static str) -> Result<i32, Error> {
        let mut c = v4l2::Control { id, value: 0 };
        ioctl(&self.fd, v4l2::G_CTRL, &mut c).context(what)?;
        Ok(c.value)
    }

    pub fn set(&self, id: u32, value: i32, what: &'static str) -> Result<(), Error> {
        ioctl(&self.fd, v4l2::S_CTRL, &mut v4l2::Control { id, value }).context(what)
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // (Closing the device stops it too: there is nothing to do about a refusal.)
        let _ = ioctl(&self.fd, v4l2::STREAMOFF, &mut (v4l2::CAPTURE as i32));
    }
}

fn buffer(index: u32) -> v4l2::Buffer {
    v4l2::Buffer { index, kind: v4l2::CAPTURE, memory: v4l2::MMAP, ..Plain::zeroed() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_s_id_has_its_usb_ids_and_its_place() {
        assert_eq!(camera_id(Some(("045e", "0772", "00")), "usb-0000:02:00.0-11", "0"), "v4l2#vid_045e&pid_0772&mi_00#usb-0000:02:00.0-11#0");
        assert_eq!(camera_id(None, "platform:v4l2loopback-000", "0"), "v4l2#platform:v4l2loopback-000#0");
    }

    #[test]
    fn a_driver_s_name_is_tidied() {
        assert_eq!(tidy_name("Microsoft® LifeCam Studio(TM):"), "Microsoft® LifeCam Studio(TM)");
        assert_eq!(tidy_name("HD Webcam: HD Webcam"), "HD Webcam");
        assert_eq!(tidy_name("Cam Link 4K: Cam Link 4K"), "Cam Link 4K");
        assert_eq!(tidy_name("OBS: Virtual"), "OBS: Virtual");
    }

    fn mode(encoding: Encoding, width: u32, height: u32, fps: u32) -> Mode {
        Mode { format: Format { width, height, fps: fps.into() }, pixelformat: 0, encoding, interval: (1, fps) }
    }

    #[test]
    fn a_raw_mode_has_a_jpeg_one_behind_it() {
        let raw = mode(Encoding::Yuyv, 1280, 720, 30);
        let jpeg = mode(Encoding::Jpeg, 1280, 720, 30);
        let encodings = |offered: &[Mode]| tries(offered).iter().map(|m| m.encoding).collect::<Vec<_>>();
        assert_eq!(encodings(&[raw, jpeg]), [Encoding::Yuyv, Encoding::Jpeg]);
        assert_eq!(encodings(&[raw]), [Encoding::Yuyv]);
        assert_eq!(encodings(&[raw, mode(Encoding::Jpeg, 1280, 720, 60)]), [Encoding::Jpeg]);
        assert!(tries(&[]).is_empty());
    }

    #[test]
    fn a_frame_s_age_is_believed_only_on_the_monotonic_clock_and_within_a_second() {
        let stamp = |device_ns, monotonic| Stamp { device_ns, monotonic, arrived_ns: 0 };
        assert_eq!(stamp(5_000_000_000, true).age_at(5_020_000_000), 20_000_000);
        assert_eq!(stamp(5_000_000_000, false).age_at(5_020_000_000), 0);
        assert_eq!(stamp(5_000_000_000, true).age_at(4_000_000_000), 0);
        assert_eq!(stamp(5_000_000_000, true).age_at(6_000_000_000), 0);
    }
}
