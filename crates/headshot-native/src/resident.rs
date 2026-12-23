// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Keeps the tracker in memory: once its nets are loaded, and again once it is tracking, the memory it has of its own
//! (its nets' weights and buffers, its heap, its stacks, its own code and ONNX Runtime's) is locked into RAM, so that a
//! machine short of memory, swapping what it can, does not swap the tracker out and make every read wait on the disk.
//! (Measured 2026-11-18 in a game on a MacBook Air with its swap nearly full: reads that took 8 ms took 100 to 220,
//! and finding the face 50 to 500 ms instead of 2, while the game beside it kept its frame rate.)
//!
//! The system's own libraries, shared by every program (the dyld shared cache), are not locked: they are the system's
//! to keep, and run to gigabytes. Nor is what Core ML runs on the Neural Engine, which is the system's service's.

/// Locks into RAM the pages the program has of its own that are in RAM now (what it has used: pages it has only
/// reserved are not, so as not to make them real memory), on a thread of its own so that nothing waits on it. Says
/// on standard error how much was locked. Called again, it locks what has come into use since (locked twice is no
/// harm).
#[cfg(target_os = "macos")]
pub fn keep(when: &'static str) {
    if let Err(e) = std::thread::Builder::new().name("headshot-resident".into()).spawn(move || lock_resident(when)) {
        eprintln!("headshot-tracker: nothing kept in memory {when}: its thread did not start ({e})");
    }
}

#[cfg(target_os = "macos")]
fn lock_resident(when: &str) {
    use std::ffi::c_void;
    // vm_region_basic_info_data_64_t, which the system's headers pack to 4 bytes: 36 bytes, 9 words.
    #[repr(C, packed(4))]
    #[derive(Default)]
    struct BasicInfo64 {
        protection: i32,
        max_protection: i32,
        inheritance: u32,
        shared: u32,
        reserved: u32,
        offset: u64,
        behavior: i32,
        user_wired_count: u16,
    }
    const _: () = assert!(std::mem::size_of::<BasicInfo64>() == 36);
    const VM_REGION_BASIC_INFO_64: i32 = 9;
    const VM_PROT_READ: i32 = 1;
    const MINCORE_INCORE: u8 = 1;
    extern "C" {
        fn mach_task_self() -> u32;
        fn mach_vm_region(task: u32, address: *mut u64, size: *mut u64, flavor: i32, info: *mut BasicInfo64, count: *mut u32, object: *mut u32) -> i32;
        fn mincore(addr: *const c_void, len: usize, vec: *mut u8) -> i32;
        fn mlock(addr: *const c_void, len: usize) -> i32;
        fn getpagesize() -> i32;
        fn _dyld_get_shared_cache_range(length: *mut usize) -> *const c_void;
    }
    // A single region bigger than this is not the tracker's (a reservation, not memory it uses), and is left.
    const MOST_REGION: u64 = 1 << 30;
    let (mut kept, mut refused) = (0u64, 0u64);
    // SAFETY: mach_vm_region only describes this task's own memory; mincore only reports which of its pages are in
    // RAM, into a buffer of a byte a page; mlock only pins pages already mapped and in RAM (a refusal leaves them as
    // they were); _dyld_get_shared_cache_range only reads where the cache is mapped.
    unsafe {
        let page = getpagesize() as u64;
        let mut cache_len = 0usize;
        let cache = _dyld_get_shared_cache_range(&mut cache_len) as u64;
        let cache_end = cache + cache_len as u64;
        let task = mach_task_self();
        let mut address = 0u64;
        let mut pages = Vec::new();
        loop {
            let mut size = 0u64;
            let mut info = BasicInfo64::default();
            let mut count = (std::mem::size_of::<BasicInfo64>() / 4) as u32;
            let mut object = 0u32;
            if mach_vm_region(task, &mut address, &mut size, VM_REGION_BASIC_INFO_64, &mut info, &mut count, &mut object) != 0 {
                break;
            }
            let (protection, shared) = (info.protection, info.shared);
            let in_cache = cache_len > 0 && address < cache_end && address + size > cache;
            // (Not memory shared with other programs, such as the camera's and Core ML's buffers: theirs to keep.)
            if protection & VM_PROT_READ != 0 && shared == 0 && !in_cache && size <= MOST_REGION {
                pages.clear();
                pages.resize((size / page) as usize, 0);
                if mincore(address as *const c_void, size as usize, pages.as_mut_ptr()) == 0 {
                    // Each run of pages in RAM, locked as one.
                    let mut i = 0;
                    while i < pages.len() {
                        if pages[i] & MINCORE_INCORE == 0 {
                            i += 1;
                            continue;
                        }
                        let from = i;
                        while i < pages.len() && pages[i] & MINCORE_INCORE != 0 {
                            i += 1;
                        }
                        let (at, len) = (address + from as u64 * page, (i - from) as u64 * page);
                        if mlock(at as *const c_void, len as usize) == 0 {
                            kept += len;
                        } else {
                            refused += len;
                        }
                    }
                }
            }
            address += size;
        }
    }
    let mb = |b: u64| b as f64 / 1048576.0;
    eprintln!("headshot-tracker: {:.0} MB kept in memory {when}{}", mb(kept), if refused > 0 { format!(" ({:.0} MB the system would not keep)", mb(refused)) } else { String::new() });
}

#[cfg(not(target_os = "macos"))]
pub fn keep(_when: &'static str) {}
