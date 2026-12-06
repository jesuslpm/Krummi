//! The CPU time of the calling thread (PE11 of the plans and explain PRD): what an explained execution spent, measured
//! around it on the thread that reads it.

use std::time::Duration;

/// The CPU time the calling thread has used, in user and kernel mode: `clock_gettime(CLOCK_THREAD_CPUTIME_ID)` on Linux,
/// `GetThreadTimes` on Windows, whose clock advances in steps of the scheduler's tick (about 15.6 ms); `None` where the
/// system does not give it.
pub fn thread_cpu_time() -> Option<Duration> {
    os_thread_cpu_time()
}

#[cfg(target_os = "linux")]
fn os_thread_cpu_time() -> Option<Duration> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid, writable `timespec` for the duration of the call, and the clock id is a constant the
    // system defines.
    let done = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
    if done != 0 {
        return None;
    }
    let secs = u64::try_from(time.tv_sec).ok()?;
    let nanos = u32::try_from(time.tv_nsec).ok()?;
    Some(Duration::new(secs, nanos))
}

#[cfg(windows)]
fn os_thread_cpu_time() -> Option<Duration> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let zero = || FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero(), zero(), zero(), zero());
    // SAFETY: the pseudo handle of the current thread is always valid, and the four pointers are to valid, writable
    // `FILETIME`s for the duration of the call.
    let done = unsafe {
        GetThreadTimes(
            GetCurrentThread(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    if done == 0 {
        return None;
    }
    // Both in units of 100 ns.
    let ticks = |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    let total = ticks(&kernel).saturating_add(ticks(&user));
    Some(Duration::from_nanos(total.saturating_mul(100)))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn os_thread_cpu_time() -> Option<Duration> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The thread's CPU time grows with the work it does, and never goes back.
    #[test]
    fn the_thread_cpu_time_grows_with_work() {
        let Some(before) = thread_cpu_time() else {
            return;
        };
        let mut x = 1u64;
        let start = std::time::Instant::now();
        // Enough work to pass Windows' clock tick.
        while start.elapsed() < Duration::from_millis(100) {
            for i in 0..10_000u64 {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(i);
            }
        }
        std::hint::black_box(x);
        let after = thread_cpu_time().unwrap();
        assert!(after > before, "{before:?} {after:?}");
    }
}
