// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The tracker's threads go before a game's: a pose late by a frame is seen, a frame of the
//! game drawn a millisecond later is not. Each function here changes only the calling thread,
//! and the host calls them only on threads of its own.

/// Puts the calling thread among those the system runs first.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub fn first() {
    extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
    }
    /// The class of work a person is waiting on as they watch (sys/qos.h).
    const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
    // SAFETY: it changes only the calling thread's scheduling class. A refusal leaves the
    // thread as it was, which is how it would run without this.
    let refused = unsafe { pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0) };
    if refused != 0 {
        said_not_first(refused);
    }
}

/// Says on standard error, once, that the system kept a thread at its priority, so a slow tracker can be traced to it.
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
fn said_not_first(code: i32) {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| eprintln!("headshot: the system would not put the tracker's threads first ({code}): they run at normal priority"));
}

/// Puts the calling thread above the normal priority every thread starts at.
#[cfg(target_os = "windows")]
pub fn first() {
    /// winbase.h.
    const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 1;
    if let Err(refused) = set_priority(THREAD_PRIORITY_ABOVE_NORMAL) {
        said_not_first(refused.raw_os_error().unwrap_or(0));
    }
}

/// Changes the calling thread's priority. A refusal leaves it as it was.
#[cfg(target_os = "windows")]
fn set_priority(priority: i32) -> std::io::Result<()> {
    use std::ffi::c_void;
    extern "system" {
        fn GetCurrentThread() -> *mut c_void;
        fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32;
    }
    // SAFETY: GetCurrentThread's handle needs no closing, and the call changes only the calling thread's priority.
    if unsafe { SetThreadPriority(GetCurrentThread(), priority) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Gives the calling thread a nice value of -5, where the system lets it. It refuses a program with neither
/// CAP_SYS_NICE nor an RLIMIT_NICE that allows it, which is most of them, so a refusal is not told of: the thread
/// keeps its own value.
#[cfg(target_os = "linux")]
pub fn first() {
    set_nice(-5);
}

/// Sets the calling thread's own nice value (Linux keeps one for each thread, named by its thread id), and returns
/// whether the system let it.
#[cfg(target_os = "linux")]
fn set_nice(nice: i32) -> bool {
    // SAFETY: gettid takes nothing, and setpriority changes only the thread it names.
    unsafe {
        let thread = libc::syscall(libc::SYS_gettid) as libc::id_t;
        libc::setpriority(libc::PRIO_PROCESS, thread, nice) == 0
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
pub fn first() {}

/// Puts the calling thread among work nobody watches happen (macOS's and iOS's utility class): a thread
/// started from one that goes first inherits its class there.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub fn later() {
    extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
    }
    /// sys/qos.h.
    const QOS_CLASS_UTILITY: u32 = 0x11;
    // SAFETY: as first's.
    unsafe {
        pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0);
    }
}

/// Puts the calling thread below the normal priority, behind the tracker's other threads. (Not in background mode,
/// which would put it behind a game's too: starved there while it held a lock the other threads take, the heap's say, it
/// would hold them up until Windows raised it.)
#[cfg(target_os = "windows")]
pub fn later() {
    /// winbase.h.
    const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
    static SAID: std::sync::Once = std::sync::Once::new();
    if let Err(refused) = set_priority(THREAD_PRIORITY_BELOW_NORMAL) {
        SAID.call_once(|| eprintln!("headshot: the system would not put the thread that measures the camera's tilt after the others ({refused}): it keeps the priority it had"));
    }
}

/// Gives the calling thread a nice value of 5: a thread started from one that goes first inherits its value. (The
/// system refuses no thread a higher value than it has.)
#[cfg(target_os = "linux")]
pub fn later() {
    set_nice(5);
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
pub fn later() {}

/// Puts the calling thread above every thread of ordinary priority, as an audio thread is: the
/// system's real-time scheduling, for a thread that waits on the Neural Engine and does little
/// itself (each wake-up up to `COMPUTATION_MS` of the CPU, done within `CONSTRAINT_MS`). Says on
/// standard error, once, if the system refused it, which leaves the thread as `first` left it.
///
/// Why: a thread's QoS class, `first`'s, is capped by how its program was started (a tracker
/// started from an app in the background ran at priority 31 however it asked), and a game's busy
/// threads at 35 to 37 then kept it off every core for 40 to 50 ms at a time while the Neural
/// Engine's read was long done: reads of 5 ms took 50 to 100. Measured 2026-11-19 on a MacBook Air
/// beside the game in a browser painting with eight workers: the pose net's frame of reads 47 ms at
/// the median and up to 100 at its QoS, 9.5 to 11 ms throughout in real time. Real-time scheduling
/// is not capped so, and nothing of ordinary priority takes the core from it.
///
/// Only for a thread that does little itself: one whose nets are on the Neural Engine (see
/// `on_neural_engine`; a read there takes some 1 ms of the CPU, a frame's work 2 to 5 ms). The
/// system does not see to it: a thread past its computation only loses the core for that wake-up,
/// and keeps real time. So a thread whose nets go over to the CPU is put back with `ordinary` first
/// (nets.rs). A thread it starts is not in real time (that is not inherited). HEADSHOT_REALTIME=0
/// leaves the threads at their QoS, to compare.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub fn realtime() {
    if std::env::var("HEADSHOT_REALTIME").as_deref() == Ok("0") {
        return;
    }
    #[repr(C)]
    struct TimeConstraint {
        period: u32,
        computation: u32,
        constraint: u32,
        preemptible: i32,
    }
    #[repr(C)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }
    extern "C" {
        fn mach_timebase_info(info: *mut Timebase) -> i32;
        fn pthread_self() -> usize;
        fn pthread_mach_thread_np(thread: usize) -> u32;
        fn thread_policy_set(thread: u32, flavor: u32, policy: *mut i32, count: u32) -> i32;
    }
    const THREAD_TIME_CONSTRAINT_POLICY: u32 = 2;
    // (The system takes no less than half the constraint: 15 ms is what it keeps of anything less.)
    const COMPUTATION_MS: f64 = 15.0;
    const CONSTRAINT_MS: f64 = 30.0;
    static SAID: std::sync::Once = std::sync::Once::new();
    // SAFETY: mach_timebase_info only fills the struct given; thread_policy_set only changes the
    // calling thread's own scheduling, and is given a policy of the size it is told of.
    unsafe {
        let mut tb = Timebase { numer: 0, denom: 0 };
        mach_timebase_info(&mut tb);
        let ticks = |ms: f64| (ms * 1e6 * f64::from(tb.denom) / f64::from(tb.numer.max(1))) as u32;
        // (No period: a frame comes when the camera gives one.)
        let mut policy = TimeConstraint { period: 0, computation: ticks(COMPUTATION_MS), constraint: ticks(CONSTRAINT_MS), preemptible: 1 };
        let count = (std::mem::size_of::<TimeConstraint>() / 4) as u32;
        let refused = thread_policy_set(pthread_mach_thread_np(pthread_self()), THREAD_TIME_CONSTRAINT_POLICY, (&mut policy as *mut TimeConstraint).cast(), count);
        if refused != 0 {
            SAID.call_once(|| eprintln!("headshot-tracker: the system would not run the tracker's threads in real time ({refused}): they run at their QoS"));
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub fn realtime() {}

/// Whether nets named so (by nets.rs: `core-ml-neuralengine`, `core-ml-cpu`, `cpu` and so on) are
/// all on the Neural Engine, and a thread reading them may be in real time.
pub fn on_neural_engine(nets: &[&str]) -> bool {
    nets.iter().all(|n| *n == "core-ml-neuralengine")
}

/// Takes the calling thread out of real time, back among those of ordinary priority: before it
/// reads on the CPU. (Then `first` again, where the host's threads go first.)
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub fn ordinary() {
    extern "C" {
        fn pthread_self() -> usize;
        fn pthread_mach_thread_np(thread: usize) -> u32;
        fn thread_policy_set(thread: u32, flavor: u32, policy: *mut i32, count: u32) -> i32;
    }
    const THREAD_STANDARD_POLICY: u32 = 1;
    // SAFETY: the standard policy takes no data (count 0); it changes only the calling thread.
    unsafe {
        let mut none = 0i32;
        thread_policy_set(pthread_mach_thread_np(pthread_self()), THREAD_STANDARD_POLICY, &mut none, 0);
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub fn ordinary() {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::{first, later, set_nice};

    fn nice() -> i32 {
        // SAFETY: gettid takes nothing, and getpriority only reads the thread it names.
        unsafe { libc::getpriority(libc::PRIO_PROCESS, libc::syscall(libc::SYS_gettid) as libc::id_t) }
    }

    /// `f` on a thread of its own, and the nice value it left that thread with.
    fn on_a_thread(f: fn()) -> i32 {
        std::thread::spawn(move || {
            f();
            nice()
        })
        .join()
        .unwrap()
    }

    #[test]
    fn a_thread_goes_first_where_the_system_allows_it_and_later_anywhere_and_no_other_moves() {
        let own = nice();
        let allowed = std::thread::spawn(|| set_nice(-5)).join().unwrap();
        assert_eq!(on_a_thread(first), if allowed { -5 } else { own });
        assert_eq!(on_a_thread(later), 5);
        assert_eq!(nice(), own, "only the thread that asked is moved");
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::{first, later};

    #[test]
    fn a_thread_goes_above_or_below_normal_and_no_other_moves() {
        use std::ffi::c_void;
        extern "system" {
            fn GetCurrentThread() -> *mut c_void;
            fn GetThreadPriority(thread: *mut c_void) -> i32;
        }
        // SAFETY: reads the calling thread's priority.
        let priority = || unsafe { GetThreadPriority(GetCurrentThread()) };
        let on_a_thread = |f: fn()| {
            std::thread::spawn(move || {
                f();
                priority()
            })
            .join()
            .unwrap()
        };
        let own = priority();
        assert_eq!((on_a_thread(first), on_a_thread(later)), (1, -1));
        assert_eq!(priority(), own, "only the thread that asked is moved");
    }
}
