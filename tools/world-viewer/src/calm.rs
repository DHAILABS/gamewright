//! Work beside the drawing gives way to it.
//!
//! A thread that prepares something for later is one of many. When there are more of them than
//! the machine has room for, the picture must not be the one that waits.

/// This thread goes on when the drawing leaves room for it, from now to its end. On a machine
/// with room it is no slower. Where the system refuses, all stays as it was.
#[allow(unsafe_code)]
pub fn thread() {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(class: u32, priority: i32) -> i32;
        }
        const UTILITY: u32 = 0x11;
        // SAFETY: it changes the calling thread alone and takes plain numbers.
        unsafe { pthread_set_qos_class_self_np(UTILITY, 0); }
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        const BELOW_NORMAL: i32 = -1;
        // SAFETY: the handle stands for the calling thread and needs no closing.
        unsafe { SetThreadPriority(GetCurrentThread(), BELOW_NORMAL); }
    }
    #[cfg(target_os = "linux")]
    {
        // SAFETY: 0 is the calling thread. A thread may always make itself nicer.
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 5); }
    }
}
