//! The console's look: one short line per event.
//!
//! ```text
//!  00:04:12  INFO  + Zed joined the game
//! ```
//!
//! The clock counts up from when the server started. Levels are coloured when
//! the console supports it; extra details follow the message in grey.
//!
//! Everything is also written to `logs/latest.log`, in more detail: the date
//! and time of day, where in the server it came from, and the debug lines the
//! console leaves out. When the server starts, the last run's log is packed
//! into `logs/<date>-<n>.log.gz` and only the newest of those are kept.

use std::fmt;
use std::io::IsTerminal;
use std::time::Instant;

use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::registry::LookupSpan;

/// When the server process started, for the "Done" line.
pub static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

pub struct Console {
    started: Instant,
    colour: bool,
}

impl Console {
    pub fn new() -> Self {
        let colour = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
        Self { started: Instant::now(), colour }
    }

    pub fn colour(&self) -> bool {
        self.colour
    }
}

#[derive(Default)]
struct Collect {
    message: String,
    details: String,
}

impl Visit for Collect {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        use fmt::Write;
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            let _ = write!(self.details, " {}={value:?}", field.name());
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        use fmt::Write;
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            let _ = write!(self.details, " {}={value}", field.name());
        }
    }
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

fn clock(seconds: u64) -> String {
    format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

impl<S, N> FormatEvent<S, N> for Console
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(&self, _ctx: &FmtContext<'_, S, N>, mut out: Writer<'_>, event: &Event<'_>) -> fmt::Result {
        let mut found = Collect::default();
        event.record(&mut found);
        let level = *event.metadata().level();
        let (label, colour) = match level {
            Level::ERROR => ("ERROR", "31;1"),
            Level::WARN => (" WARN", "33;1"),
            Level::INFO => (" INFO", "32"),
            Level::DEBUG => ("DEBUG", "36"),
            Level::TRACE => ("TRACE", "35"),
        };
        let time = clock(self.started.elapsed().as_secs());
        let message = paint(&found.message, self.colour);
        let details = found.details.clone();
        if self.colour {
            writeln!(out, "\x1b[90m{time}\x1b[0m \x1b[{colour}m{label}\x1b[0m {message}\x1b[90m{details}\x1b[0m")
        } else {
            writeln!(out, "{time} {label} {message}{details}")
        }
    }
}

/// How many packed old logs are kept.
const KEEP_LOGS: usize = 30;

/// Opens `latest.log` in `dir`, packing the last run's away first. `None`
/// (and a note on the console) if the folder cannot be written.
pub fn open_log_file(dir: &std::path::Path) -> Option<std::fs::File> {
    let made = std::fs::create_dir_all(dir).and_then(|()| {
        let latest = dir.join("latest.log");
        if let Ok(meta) = std::fs::metadata(&latest) {
            let when = meta.modified().unwrap_or_else(|_| std::time::SystemTime::now());
            let (date, _) = local_date_time(when);
            let packed = (1..).map(|n| dir.join(format!("{date}-{n}.log.gz"))).find(|p| !p.exists()).unwrap_or_default();
            pack(&latest, &packed)?;
            std::fs::remove_file(&latest)?;
        }
        prune(dir);
        std::fs::OpenOptions::new().create(true).append(true).open(latest)
    });
    match made {
        Ok(file) => Some(file),
        Err(err) => {
            eprintln!("could not write logs to {}: {err}", dir.display());
            None
        }
    }
}

fn pack(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    let mut input = std::fs::File::open(from)?;
    let mut gz = flate2::write::GzEncoder::new(std::fs::File::create(to)?, flate2::Compression::default());
    std::io::copy(&mut input, &mut gz)?;
    gz.finish()?;
    Ok(())
}

/// Only the newest packed logs are kept.
fn prune(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut packed: Vec<_> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".log.gz"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    packed.sort();
    let extra = packed.len().saturating_sub(KEEP_LOGS);
    for (_, path) in packed.into_iter().take(extra) {
        let _ = std::fs::remove_file(path);
    }
}

/// The format of the log file: date and time, level, where from, message.
///
/// ```text
/// 2026-12-17 19:24:05.123  INFO titan::play: + Zed joined the game from 1.2.3.4 (1/20 online)
/// ```
pub struct FileFormat;

impl<S, N> FormatEvent<S, N> for FileFormat
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(&self, _ctx: &FmtContext<'_, S, N>, mut out: Writer<'_>, event: &Event<'_>) -> fmt::Result {
        let mut found = Collect::default();
        event.record(&mut found);
        let meta = event.metadata();
        let (date, time) = local_date_time(std::time::SystemTime::now());
        let thread = std::thread::current();
        let thread = thread.name().unwrap_or("worker");
        writeln!(out, "{date} {time} {:>5} [{thread}] {}: {}{}", meta.level(), meta.target(), paint(&found.message, false), found.details)
    }
}

/// Writes panics into the log (with where they happened and the stack), not
/// only onto the console, so a crash can be looked into afterwards.
pub fn log_panics() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let place = info.location().map_or_else(String::new, |l| format!(" at {}:{}", l.file(), l.line()));
        let what = info.payload().downcast_ref::<&str>().map(|s| (*s).to_owned()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        let stack = std::backtrace::Backtrace::force_capture();
        tracing::error!("thread '{}' panicked{place}: {what}\n{stack}", thread.name().unwrap_or("worker"));
        tracing::error!("This is a bug in Titan. Please report it at {}/new with logs/latest.log attached.", crate::config::ISSUES);
        previous(info);
        // (A build that ends at a panic: one that goes on needs no saving.)
        if cfg!(panic = "abort") {
            crate::server::save_after_panic();
        }
    }));
}

/// The local date (`2026-12-17`) and time of day (`19:24:05.123`) of `when`.
fn local_date_time(when: std::time::SystemTime) -> (String, String) {
    let since = when.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs() as i64;
    let local = secs + utc_offset(secs);
    let (days, rest) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    (format!("{y:04}-{m:02}-{d:02}"), format!("{:02}:{:02}:{:02}.{:03}", rest / 3600, rest / 60 % 60, rest % 60, since.subsec_millis()))
}

/// `when` in the names of files, as the game writes it (`2026-12-17_19.24.05`).
pub fn stamp(when: std::time::SystemTime) -> String {
    stamp_with_millis(when).chars().take(19).collect()
}

/// The same to the thousandth of a second.
pub fn stamp_with_millis(when: std::time::SystemTime) -> String {
    let (date, time) = local_date_time(when);
    format!("{date}_{}", time.replace(':', "."))
}

/// The calendar date `days` after 1970-01-01 (Howard Hinnant's method).
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_counts_hours_minutes_seconds() {
        assert_eq!(clock(0), "00:00:00");
        assert_eq!(clock(3725), "01:02:05");
    }

    #[test]
    fn dates_from_days() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_804), (2026, 12, 17));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }

    #[test]
    fn old_logs_are_packed_and_only_the_newest_kept() {
        let dir = std::env::temp_dir().join(format!("titan-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for run in 0..KEEP_LOGS + 3 {
            use std::io::Write;
            let mut file = open_log_file(&dir).unwrap();
            writeln!(file, "run {run}").unwrap();
        }
        let names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(names.contains(&"latest.log".to_owned()));
        assert_eq!(names.iter().filter(|n| n.ends_with(".log.gz")).count(), KEEP_LOGS);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
