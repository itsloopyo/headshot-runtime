// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The part of Video4Linux2 (linux/videodev2.h) this crate and the apps that set a camera's controls use, for 64-bit little-endian Linux.

use std::io;
use std::os::fd::{AsRawFd, OwnedFd};

pub const CAPTURE: u32 = 1;
pub const MMAP: u32 = 1;
pub const FIELD_ANY: u32 = 0;
pub const CAP_VIDEO_CAPTURE: u32 = 0x1;
pub const CAP_STREAMING: u32 = 0x0400_0000;
pub const BUF_FLAG_ERROR: u32 = 0x40;
pub const BUF_FLAG_TIMESTAMP_MASK: u32 = 0xe000;
pub const BUF_FLAG_TIMESTAMP_MONOTONIC: u32 = 0x2000;
pub const CTRL_FLAG_DISABLED: u32 = 0x1;
pub const CTRL_FLAG_READ_ONLY: u32 = 0x4;
pub const DISCRETE: u32 = 1;

pub const CID_GAIN: u32 = 0x0098_0913;
pub const CID_EXPOSURE_AUTO: u32 = 0x009a_0901;
pub const CID_EXPOSURE_ABSOLUTE: u32 = 0x009a_0902;
pub const CID_EXPOSURE_AUTO_PRIORITY: u32 = 0x009a_0903;
pub const CID_FOCUS_ABSOLUTE: u32 = 0x009a_090a;
pub const CID_FOCUS_AUTO: u32 = 0x009a_090c;
/// CID_EXPOSURE_AUTO's menu entry for a manual exposure time.
pub const EXPOSURE_MANUAL: i32 = 1;

/// Every field of these is a plain number, so all zeroes is a value of each.
///
/// # Safety
/// All zeroes is a value of the type, and it is laid out as the kernel has it.
pub unsafe trait Plain: Sized {
    fn zeroed() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

macro_rules! plain {
    ($($(#[$m:meta])* struct $name:ident, $size:literal { $($field:ident: $t:ty),* $(,)? })*) => {$(
        $(#[$m])*
        #[repr(C)]
        #[derive(Clone, Copy)]
        #[allow(dead_code)]
        pub struct $name { $(pub $field: $t),* }
        unsafe impl Plain for $name {}
        const _: () = assert!(std::mem::size_of::<$name>() == $size);
    )*};
}

plain! {
    struct Capability, 104 { driver: [u8; 16], card: [u8; 32], bus_info: [u8; 32], version: u32, capabilities: u32, device_caps: u32, reserved: [u32; 3] }
    struct FmtDesc, 64 { index: u32, kind: u32, flags: u32, description: [u8; 32], pixelformat: u32, mbus_code: u32, reserved: [u32; 3] }
    struct FrameSize, 44 { index: u32, pixelformat: u32, kind: u32, width: u32, height: u32, rest: [u32; 4], reserved: [u32; 2] }
    /// `numerator` and `denominator` are the interval, or the shortest of a range.
    struct FrameInterval, 52 { index: u32, pixelformat: u32, width: u32, height: u32, kind: u32, numerator: u32, denominator: u32, rest: [u32; 4], reserved: [u32; 2] }
    struct PixFormat, 208 { kind: u64, width: u32, height: u32, pixelformat: u32, field: u32, bytesperline: u32, sizeimage: u32, rest: [u32; 44] }
    struct StreamParm, 204 { kind: u32, capability: u32, mode: u32, numerator: u32, denominator: u32, rest: [u32; 46] }
    struct RequestBuffers, 20 { count: u32, kind: u32, memory: u32, rest: [u32; 2] }
    struct Buffer, 88 {
        index: u32, kind: u32, bytesused: u32, flags: u32, field: u32, pad: u32, sec: i64, usec: i64, timecode: [u32; 4],
        sequence: u32, memory: u32, offset: u64, length: u32, rest: [u32; 3],
    }
    struct Control, 8 { id: u32, value: i32 }
    struct QueryCtrl, 68 { id: u32, kind: u32, name: [u8; 32], minimum: i32, maximum: i32, step: i32, default: i32, flags: u32, reserved: [u32; 2] }
    struct QueryMenu, 44 { id: u32, index: u32, name: [u8; 32], reserved: u32 }
}

/// An ioctl that takes a `T`, so a number is only ever passed its own struct.
pub struct Request<T>(u64, std::marker::PhantomData<T>);

const fn request<T>(dir: u64, nr: u64) -> Request<T> {
    Request((dir << 30) | ((std::mem::size_of::<T>() as u64) << 16) | ((b'V' as u64) << 8) | nr, std::marker::PhantomData)
}

const READ: u64 = 2;
const WRITE: u64 = 1;
const BOTH: u64 = 3;
unsafe impl Plain for i32 {}

pub const QUERYCAP: Request<Capability> = request(READ, 0);
pub const ENUM_FMT: Request<FmtDesc> = request(BOTH, 2);
pub const S_FMT: Request<PixFormat> = request(BOTH, 5);
pub const REQBUFS: Request<RequestBuffers> = request(BOTH, 8);
pub const QUERYBUF: Request<Buffer> = request(BOTH, 9);
pub const QBUF: Request<Buffer> = request(BOTH, 15);
pub const DQBUF: Request<Buffer> = request(BOTH, 17);
pub const STREAMON: Request<i32> = request(WRITE, 18);
pub const STREAMOFF: Request<i32> = request(WRITE, 19);
pub const S_PARM: Request<StreamParm> = request(BOTH, 22);
pub const G_CTRL: Request<Control> = request(BOTH, 27);
pub const S_CTRL: Request<Control> = request(BOTH, 28);
pub const QUERYCTRL: Request<QueryCtrl> = request(BOTH, 36);
pub const QUERYMENU: Request<QueryMenu> = request(BOTH, 37);
pub const ENUM_FRAMESIZES: Request<FrameSize> = request(BOTH, 74);
pub const ENUM_FRAMEINTERVALS: Request<FrameInterval> = request(BOTH, 75);

pub fn ioctl<T: Plain>(fd: &OwnedFd, request: Request<T>, value: &mut T) -> io::Result<()> {
    loop {
        // SAFETY: the request's number carries T's size, so the kernel reads and writes a T.
        if unsafe { libc::ioctl(fd.as_raw_fd(), request.0 as _, value as *mut T) } >= 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

/// One of the driver's frame buffers, mapped to read.
pub struct Mapped {
    at: *mut libc::c_void,
    len: usize,
}

// SAFETY: the mapping belongs to the process, not to the thread that made it.
unsafe impl Send for Mapped {}

impl Mapped {
    pub fn new(fd: &OwnedFd, offset: u64, len: usize) -> io::Result<Mapped> {
        // SAFETY: a new mapping of the device's own buffer.
        let at = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, fd.as_raw_fd(), (offset as u32).into()) };
        if at == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Mapped { at, len })
    }

    /// The first `len` bytes. The driver writes a buffer only while it is queued, so the
    /// caller reads between taking it off the queue and putting it back.
    pub fn bytes(&self, len: usize) -> &[u8] {
        // SAFETY: mapped for self.len bytes until the drop.
        unsafe { std::slice::from_raw_parts(self.at as *const u8, len.min(self.len)) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: mapped in new, and nothing borrows it past the drop.
        unsafe { libc::munmap(self.at, self.len) };
    }
}
