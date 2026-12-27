//! How much of the machine the proxy is using: memory now, and processor
//! time so far. Asked of the system directly, on each kind of system.

/// Memory the proxy holds right now, in bytes, if the system says.
pub fn memory() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        status.lines().find(|l| l.starts_with("VmRSS:"))?.split_whitespace().nth(1)?.parse::<u64>().ok().map(|kb| kb * 1024)
    }
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct Counters {
            size: u32,
            page_faults: u32,
            peak_working_set: usize,
            working_set: usize,
            quota_peak_paged: usize,
            quota_paged: usize,
            quota_peak_non_paged: usize,
            quota_non_paged: usize,
            pagefile: usize,
            peak_pagefile: usize,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, size: u32) -> i32;
        }
        let mut counters = Counters { size: std::mem::size_of::<Counters>() as u32, ..Counters::default() };
        // SAFETY: `counters` is a valid, correctly sized structure, and the
        // pseudo-handle from GetCurrentProcess is always valid.
        let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.size) };
        (ok != 0).then_some(counters.working_set as u64)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

/// Processor time the proxy has used since it started, over all its
/// threads, in seconds, if the system says.
pub fn cpu_seconds() -> Option<f64> {
    #[cfg(unix)]
    {
        #[repr(C)]
        struct Timespec {
            seconds: i64,
            nanoseconds: std::ffi::c_long,
        }
        unsafe extern "C" {
            fn clock_gettime(clock: i32, time: *mut Timespec) -> i32;
        }
        // The clock that counts this process's processor time.
        #[cfg(target_os = "linux")]
        const PROCESS_CPU: i32 = 2;
        #[cfg(not(target_os = "linux"))]
        const PROCESS_CPU: i32 = 12;
        let mut time = Timespec { seconds: 0, nanoseconds: 0 };
        // SAFETY: `time` is a valid timespec for the call to fill in.
        let ok = unsafe { clock_gettime(PROCESS_CPU, &mut time) };
        (ok == 0).then_some(time.seconds as f64 + time.nanoseconds as f64 / 1e9)
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn GetProcessTimes(process: isize, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
        }
        let (mut created, mut exited, mut kernel, mut user) = (0u64, 0u64, 0u64, 0u64);
        // SAFETY: each pointer is to a live 64-bit value, which is how a FILETIME is laid out.
        let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) };
        // Both are counted in tenths of a microsecond.
        (ok != 0).then_some((kernel + user) as f64 / 1e7)
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

/// "6.2 MB", or "1.3 GB" once it is that much.
pub fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.1} MB") }
}

/// The share of one processor core used between two readings, as a percentage.
pub fn percent(before: f64, after: f64, seconds: f64) -> f64 {
    if seconds <= 0.0 { 0.0 } else { ((after - before) / seconds * 100.0).max(0.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_is_read_and_put_in_words() {
        assert_eq!(megabytes(6_500_000), "6.2 MB");
        assert_eq!(megabytes(3 * 1024 * 1024 * 1024), "3.0 GB");
        assert!((percent(1.0, 1.6, 60.0) - 1.0).abs() < 1e-9);
        assert_eq!(percent(1.0, 1.0, 0.0), 0.0);
        // Working out some sums takes processor time, and the count goes up by about that much.
        let before = cpu_seconds().expect("this system tells how much processor time was used");
        let started = std::time::Instant::now();
        let mut n = 0u64;
        while started.elapsed().as_millis() < 60 {
            n = std::hint::black_box(n.wrapping_mul(31).wrapping_add(7));
        }
        let used = cpu_seconds().unwrap() - before;
        // (A busy machine may give the test well under the whole of that time.)
        assert!((0.005..2.0).contains(&used), "{used}");
        #[cfg(any(target_os = "linux", windows))]
        assert!(memory().is_some_and(|bytes| bytes > 1_000_000));
    }
}
