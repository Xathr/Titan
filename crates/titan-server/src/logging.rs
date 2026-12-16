//! The console's look: one short line per event.
//!
//! ```text
//!  00:04:12  INFO  + Zed joined the game
//! ```
//!
//! The clock counts up from when the server started. Levels are coloured when
//! the console supports it; extra details follow the message in grey.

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_counts_hours_minutes_seconds() {
        assert_eq!(clock(0), "00:00:00");
        assert_eq!(clock(3725), "01:02:05");
    }
}
