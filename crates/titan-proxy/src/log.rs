//! Console lines with the time in front.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static DEBUG: AtomicBool = AtomicBool::new(false);

pub fn set_debug(on: bool) {
    DEBUG.store(on, Ordering::Relaxed);
}

pub fn debug_on() -> bool {
    DEBUG.load(Ordering::Relaxed)
}

/// Prints a line: `[19:24:05] text`.
pub fn line(text: &str) {
    use std::io::Write;
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    static OFFSET: OnceLock<i64> = OnceLock::new();
    let rest = (secs + *OFFSET.get_or_init(|| utc_offset(secs))).rem_euclid(86_400);
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "[{:02}:{:02}:{:02}] {text}", rest / 3600, rest / 60 % 60, rest % 60);
}

#[macro_export]
macro_rules! info {
    ($($arg:tt)*) => { $crate::log::line(&format!($($arg)*)) };
}

#[macro_export]
macro_rules! debug {
    ($($arg:tt)*) => { if $crate::log::debug_on() { $crate::log::line(&format!($($arg)*)) } };
}

/// How far local time is ahead of UTC at `secs` past 1970, in seconds.
fn utc_offset(secs: i64) -> i64 {
    #[cfg(windows)]
    {
        let _ = secs;
        #[repr(C)]
        struct Info {
            bias: i32,
            standard_name: [u16; 32],
            standard_date: [u16; 8],
            standard_bias: i32,
            daylight_name: [u16; 32],
            daylight_date: [u16; 8],
            daylight_bias: i32,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetTimeZoneInformation(info: *mut Info) -> u32;
        }
        let mut info = Info { bias: 0, standard_name: [0; 32], standard_date: [0; 8], standard_bias: 0, daylight_name: [0; 32], daylight_date: [0; 8], daylight_bias: 0 };
        // SAFETY: `info` is a correctly laid out TIME_ZONE_INFORMATION that lives through the call.
        let kind = unsafe { GetTimeZoneInformation(&mut info) };
        let bias = match kind {
            1 => info.bias + info.standard_bias,
            2 => info.bias + info.daylight_bias,
            _ => info.bias,
        };
        -i64::from(bias) * 60
    }
    #[cfg(unix)]
    {
        #[repr(C)]
        struct Tm {
            fields: [i32; 9],
            gmtoff: std::ffi::c_long,
            zone: *const std::ffi::c_char,
        }
        unsafe extern "C" {
            fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
        }
        let mut tm = Tm { fields: [0; 9], gmtoff: 0, zone: std::ptr::null() };
        // SAFETY: both pointers are to live values of the right layout; localtime_r is thread-safe.
        let done = unsafe { localtime_r(&secs, &mut tm) };
        if done.is_null() { 0 } else { tm.gmtoff as i64 }
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = secs;
        0
    }
}
