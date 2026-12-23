// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Where this library was loaded from, so that ONNX Runtime's can be found beside it in whatever
//! folder an engine's build puts its plugins.

use std::path::PathBuf;

/// ONNX Runtime's library as Microsoft's package names it on this system.
pub const ONNX_RUNTIME: &str = if cfg!(target_os = "windows") {
    "onnxruntime.dll"
} else if cfg!(target_os = "macos") {
    "libonnxruntime.dylib"
} else {
    "libonnxruntime.so"
};

/// The file this code was loaded from: the shared library, or the program it is linked into.
#[cfg(windows)]
pub fn this_library() -> Result<PathBuf, String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut *mut c_void) -> i32;
        fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, size: u32) -> u32;
        fn GetLastError() -> u32;
    }
    const FROM_ADDRESS: u32 = 0x4;
    const UNCHANGED_REFCOUNT: u32 = 0x2;
    let mut module = std::ptr::null_mut();
    // SAFETY: the address is a function of this module's; the handle is only read, its count unchanged.
    if unsafe { GetModuleHandleExW(FROM_ADDRESS | UNCHANGED_REFCOUNT, this_library as *const u16, &mut module) } == 0 {
        return Err(format!("Windows did not say which file this library is (error {})", unsafe { GetLastError() }));
    }
    let mut name = vec![0u16; 32 * 1024];
    // SAFETY: the buffer holds as many UTF-16 units as it says.
    let n = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) } as usize;
    if n == 0 || n == name.len() {
        return Err(format!("Windows did not give this library's file name (error {})", unsafe { GetLastError() }));
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&name[..n])))
}

/// The file this code was loaded from: the shared library, or the program it is linked into.
#[cfg(unix)]
pub fn this_library() -> Result<PathBuf, String> {
    use std::ffi::{c_char, c_void, CStr};
    use std::os::unix::ffi::OsStrExt;
    #[repr(C)]
    struct DlInfo {
        fname: *const c_char,
        fbase: *mut c_void,
        sname: *const c_char,
        saddr: *mut c_void,
    }
    extern "C" {
        fn dladdr(addr: *const c_void, info: *mut DlInfo) -> i32;
    }
    let mut info = DlInfo { fname: std::ptr::null(), fbase: std::ptr::null_mut(), sname: std::ptr::null(), saddr: std::ptr::null_mut() };
    // SAFETY: the address is a function of this library's; dladdr fills the struct it is given.
    if unsafe { dladdr(this_library as *const c_void, &mut info) } == 0 || info.fname.is_null() {
        return Err(String::from("the system did not say which file this library is (dladdr)"));
    }
    // SAFETY: dladdr gave a NUL-terminated name.
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(unsafe { CStr::from_ptr(info.fname) }.to_bytes())))
}

/// ONNX Runtime's library beside this one.
pub fn onnx_runtime() -> Result<PathBuf, String> {
    let library = this_library()?;
    // (Linked into a program, glibc's dladdr names the program as it was started, which may be a bare name.)
    if !library.is_absolute() {
        return Err(format!("the system gave this library's path as {}, which is not a full path, so ONNX Runtime can't be looked for beside it: set onnxruntime_path", library.display()));
    }
    let folder = library.parent().ok_or_else(|| format!("{} has no parent folder", library.display()))?;
    Ok(folder.join(ONNX_RUNTIME))
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_code_is_found_in_the_file_it_runs_from() {
        let found = super::this_library().unwrap();
        assert_eq!(found.canonicalize().unwrap(), std::env::current_exe().unwrap().canonicalize().unwrap());
    }
}
