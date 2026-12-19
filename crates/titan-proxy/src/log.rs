//! The console: the logo at start-up, and lines laid out as Titan's are, with
//! how long the proxy has been up, a level, and the message. `§` colour codes
//! in a message become terminal colours.

use std::io::IsTerminal;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

static DEBUG: AtomicBool = AtomicBool::new(false);
/// `logs/latest.log`, once it has been opened.
static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
/// How many packed old logs are kept.
const KEEP_LOGS: usize = 30;
static STARTED: OnceLock<(Instant, bool)> = OnceLock::new();

/// When the proxy started, and whether the console shows colours.
fn console() -> (Instant, bool) {
    *STARTED.get_or_init(|| (Instant::now(), std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()))
}

pub fn set_debug(on: bool) {
    DEBUG.store(on, Ordering::Relaxed);
}

pub fn debug_on() -> bool {
    DEBUG.load(Ordering::Relaxed)
}

/// Seconds since the proxy started.
pub fn uptime() -> f64 {
    console().0.elapsed().as_secs_f64()
}

#[derive(Clone, Copy)]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

/// The logo printed once at start-up.
pub fn banner() {
    let (on, off) = if console().1 { ("\x1b[36;1m", "\x1b[0m") } else { ("", "") };
    println!("{on}  _____ _ _              {off}");
    println!("{on} |_   _(_) |_ __ _ _ _    {off}  Minecraft {} to {} proxy", crate::ids::version_name(crate::ids::OLDEST), crate::ids::version_name(crate::ids::NEWEST));
    println!("{on}   | | | |  _/ _` | ' \\   {off}  version {}", crate::updates::RELEASE.unwrap_or(env!("CARGO_PKG_VERSION")));
    println!("{on}   |_| |_|\\__\\__,_|_||_|  {off}");
    println!();
}

/// Turns the `§` colour codes in a message into terminal colours, or drops
/// them when the terminal has none.
fn paint(text: &str, colour: bool) -> String {
    use titan_protocol::text::{strip_codes, styled_runs};
    if !colour {
        return strip_codes(text);
    }
    let mut out = String::with_capacity(text.len() + 16);
    for run in styled_runs(text) {
        let piece = &run.text;
        // A hex colour is given to the terminal as it is.
        if let Some(hex) = run.colour.as_deref().and_then(|c| c.strip_prefix('#')).and_then(|h| u32::from_str_radix(h, 16).ok()) {
            out.push_str(&format!("\x1b[0;38;2;{};{};{}m{piece}", hex >> 16 & 255, hex >> 8 & 255, hex & 255));
            continue;
        }
        let code = match run.colour.as_deref() {
            Some("black") => "30",
            Some("dark_blue") => "34",
            Some("dark_green") => "32",
            Some("dark_aqua") => "36",
            Some("dark_red") => "31",
            Some("dark_purple") => "35",
            Some("gold") => "33",
            Some("gray") => "37",
            Some("dark_gray") => "90",
            Some("blue") => "94",
            Some("green") => "92",
            Some("aqua") => "96",
            Some("red") => "91",
            Some("light_purple") => "95",
            Some("yellow") => "93",
            Some("white") => "97",
            _ => "0",
        };
        out.push_str(&format!("\x1b[{code}m{piece}"));
    }
    out.push_str("\x1b[0m");
    out
}

/// Prints a line: `00:01:05  INFO text`.
pub fn line(level: Level, text: &str) {
    use std::io::Write;
    let (started, colour) = console();
    let seconds = started.elapsed().as_secs();
    let time = format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
    let (label, shade) = match level {
        Level::Error => ("ERROR", "31;1"),
        Level::Warn => (" WARN", "33;1"),
        Level::Info => (" INFO", "32"),
        Level::Debug => ("DEBUG", "36"),
    };
    let message = paint(text, colour);
    {
        let mut out = std::io::stdout().lock();
        let _ = if colour { writeln!(out, "\x1b[90m{time}\x1b[0m \x1b[{shade}m{label}\x1b[0m {message}") } else { writeln!(out, "{time} {label} {message}") };
    }
    // The file gets the same, plain, with the date and the time of day.
    if let Some(file) = FILE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let (date, clock) = local_date_time(std::time::SystemTime::now());
        let _ = writeln!(file, "{date} {clock} {label} {}", paint(text, false));
    }
}

/// Starts keeping the console's lines in `latest.log` in `dir`. The last
/// run's log is packed away first, and only the newest packed logs are kept.
pub fn open_file(dir: &std::path::Path) {
    let opened = std::fs::create_dir_all(dir).and_then(|()| {
        let latest = dir.join("latest.log");
        if let Ok(meta) = std::fs::metadata(&latest) {
            let (date, _) = local_date_time(meta.modified().unwrap_or_else(|_| std::time::SystemTime::now()));
            let packed = (1..).map(|n| dir.join(format!("{date}-{n}.log.gz"))).find(|p| !p.exists()).unwrap_or_default();
            let mut gz = flate2::write::GzEncoder::new(std::fs::File::create(packed)?, flate2::Compression::default());
            std::io::copy(&mut std::fs::File::open(&latest)?, &mut gz)?;
            gz.finish()?;
            std::fs::remove_file(&latest)?;
        }
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut packed: Vec<_> = entries.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".log.gz")).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
            packed.sort();
            let extra = packed.len().saturating_sub(KEEP_LOGS);
            for (_, path) in packed.into_iter().take(extra) {
                let _ = std::fs::remove_file(path);
            }
        }
        std::fs::OpenOptions::new().create(true).append(true).open(latest)
    });
    match opened {
        Ok(file) => *FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(file),
        Err(e) => line(Level::Warn, &format!("Could not write logs to {}: {e}", dir.display())),
    }
}

/// The local date (`2026-12-17`) and time of day (`19:24:05`) of `when`.
fn local_date_time(when: std::time::SystemTime) -> (String, String) {
    let secs = when.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    static OFFSET: OnceLock<i64> = OnceLock::new();
    let local = secs + *OFFSET.get_or_init(|| utc_offset(secs));
    let (days, rest) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    // The calendar date `days` after 1970-01-01 (Howard Hinnant's method).
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    (format!("{y:04}-{m:02}-{d:02}"), format!("{:02}:{:02}:{:02}", rest / 3600, rest / 60 % 60, rest % 60))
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

#[macro_export]
macro_rules! info {
    ($($arg:tt)*) => { $crate::log::line($crate::log::Level::Info, &format!($($arg)*)) };
}

#[macro_export]
macro_rules! warn {
    ($($arg:tt)*) => { $crate::log::line($crate::log::Level::Warn, &format!($($arg)*)) };
}

#[macro_export]
macro_rules! error {
    ($($arg:tt)*) => { $crate::log::line($crate::log::Level::Error, &format!($($arg)*)) };
}

#[macro_export]
macro_rules! debug {
    ($($arg:tt)*) => { if $crate::log::debug_on() { $crate::log::line($crate::log::Level::Debug, &format!($($arg)*)) } };
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates_come_out_of_seconds() {
        // Whatever the time zone here, these are more than a day from midnight's edge cases.
        let at = |secs: u64| super::local_date_time(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs)).0;
        assert!(["1970-01-01", "1970-01-02"].contains(&at(43_200).as_str()));
        assert!(["2000-02-29", "2000-03-01", "2000-02-28"].contains(&at(951_825_600).as_str()));
    }
}
