//! The console: the logo at start-up, and lines laid out as Titan's are, with
//! how long the proxy has been up, a level, and the message. `§` colour codes
//! in a message become terminal colours.

use std::io::IsTerminal;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

static DEBUG: AtomicBool = AtomicBool::new(false);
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
    println!("{on}   | | | |  _/ _` | ' \\   {off}  version {}", env!("CARGO_PKG_VERSION"));
    println!("{on}   |_| |_|\\__\\__,_|_||_|  {off}");
    println!();
}

/// Turns the `§` colour codes in a message into terminal colours, or drops
/// them when the terminal has none.
fn paint(text: &str, colour: bool) -> String {
    use titan_protocol::text::colour_runs;
    if !colour {
        return colour_runs(text).into_iter().map(|(t, _)| t).collect();
    }
    let mut out = String::with_capacity(text.len() + 16);
    for (piece, name) in colour_runs(text) {
        let code = match name {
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
    let mut out = std::io::stdout().lock();
    let _ = if colour { writeln!(out, "\x1b[90m{time}\x1b[0m \x1b[{shade}m{label}\x1b[0m {message}") } else { writeln!(out, "{time} {label} {message}") };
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
