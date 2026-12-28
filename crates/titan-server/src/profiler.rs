//! The game's profilers: `/debug start` and `stop`, which time each part of the ticks, and
//! `/perf`, which for ten seconds measures the server and leaves a report as the game does (a
//! zip in `debug/profiling` with the times of every tick, memory, processors and slow ticks).

use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// How long `/perf start` measures for.
pub const RUN: Duration = Duration::from_secs(10);
/// How often the processors are looked at.
const LOOK: Duration = Duration::from_millis(501);
/// Slow ticks written out at most, each a small file.
const MOST_DEVIATIONS: usize = 100;

/// For each part of the tick: its time in all, and how often it ran.
type Parts = Vec<(&'static str, Duration, u64)>;

struct Run {
    began: Instant,
    ticks: u64,
    total: Duration,
    parts: Parts,
}

impl Run {
    fn new() -> Self {
        Self { began: Instant::now(), ticks: 0, total: Duration::ZERO, parts: Vec::new() }
    }

    fn part(&mut self, part: &'static str, took: Duration, times: u64) {
        match self.parts.iter_mut().find(|p| p.0 == part) {
            Some(p) => (p.1, p.2) = (p.1 + took, p.2 + times),
            None => self.parts.push((part, took, times)),
        }
    }
}

/// What one tick was like (`/perf`).
struct Sample {
    took: Duration,
    memory: f64,
    /// Each processor's load, in hundredths of what it can do.
    load: std::sync::Arc<[f64]>,
}

/// What `/perf start` keeps.
struct Perf {
    run: Run,
    /// The parts of the tick going on.
    now: Parts,
    samples: Vec<Sample>,
    /// Ticks at least three times as long as the one before: when, which, and what was in them.
    slow: Vec<(SystemTime, usize, String)>,
    looked: Option<Instant>,
    spent: Vec<(u64, u64)>,
    /// Who asked for it, and is to be told.
    by: String,
}

#[derive(Default)]
struct Kept {
    ticks: Option<Run>,
    perf: Option<Perf>,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept { ticks: None, perf: None });
/// Whether a profile is being kept (so a tick need not take the lock to find there is none).
static KEEPING: AtomicBool = AtomicBool::new(false);

fn kept() -> std::sync::MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts the tick profiler. False if it runs already.
pub fn start_ticks() -> bool {
    let mut kept = kept();
    if kept.ticks.is_some() {
        return false;
    }
    kept.ticks = Some(Run::new());
    KEEPING.store(true, Ordering::Relaxed);
    true
}

/// Starts the ten seconds of `/perf`. False if they run already.
pub fn start_perf(by: &str) -> bool {
    let mut kept = kept();
    if kept.perf.is_some() {
        return false;
    }
    kept.perf = Some(Perf { run: Run::new(), now: Vec::new(), samples: Vec::new(), slow: Vec::new(), looked: None, spent: processors(), by: by.to_owned() });
    KEEPING.store(true, Ordering::Relaxed);
    true
}

/// A part of a tick took this long.
pub fn part(part: &'static str, took: Duration) {
    if !KEEPING.load(Ordering::Relaxed) {
        return;
    }
    let mut kept = kept();
    if let Some(run) = &mut kept.ticks {
        run.part(part, took, 1);
    }
    if let Some(perf) = &mut kept.perf {
        perf.run.part(part, took, 1);
        perf.now.push((part, took, 1));
    }
}

/// A whole tick took this long. True if the ten seconds of `/perf` are over with it.
pub fn tick(took: Duration) -> bool {
    if !KEEPING.load(Ordering::Relaxed) {
        return false;
    }
    let mut kept = kept();
    if let Some(run) = &mut kept.ticks {
        (run.ticks, run.total) = (run.ticks + 1, run.total + took);
    }
    let Some(perf) = &mut kept.perf else { return false };
    (perf.run.ticks, perf.run.total) = (perf.run.ticks + 1, perf.run.total + took);
    let parts = std::mem::take(&mut perf.now);
    let before = perf.samples.last();
    if before.is_some_and(|b| took.as_secs_f64() >= b.took.as_secs_f64() * 3.0) && perf.slow.len() < MOST_DEVIATIONS {
        perf.slow.push((SystemTime::now(), perf.samples.len(), report(took, 1, took, &parts)));
    }
    let mut load = before.map(|b| b.load.clone()).unwrap_or_default();
    if perf.looked.is_none_or(|at| at.elapsed() > LOOK) {
        perf.looked = Some(Instant::now());
        let now = processors();
        load = now.iter().zip(&perf.spent).map(|(a, b)| 100.0 * a.0.saturating_sub(b.0) as f64 / a.1.saturating_sub(b.1).max(1) as f64).collect();
        perf.spent = now;
    }
    let memory = crate::stats::process_memory().map_or(0.0, |m| m.0 as f64 / 1_048_576.0);
    perf.samples.push(Sample { took, memory, load });
    perf.run.began.elapsed() >= RUN
}

/// Whether the ten seconds of `/perf` are over (with nobody on the server no tick ends them).
pub fn overdue() -> bool {
    kept().perf.as_ref().is_some_and(|p| p.run.began.elapsed() >= RUN)
}

/// What the game says of a profile that has ended.
fn ended(kind: &str, ran: Duration, ticks: u64) -> String {
    let seconds = ran.as_secs_f64();
    format!("Stopped {kind} profiling after {seconds:.2} second(s) and {ticks} tick(s) ({:.2} tick(s) per second)", ticks as f64 / seconds.max(1.0e-9))
}

/// Stops the tick profiler and writes what it found to a file in `debug/`. What to say of it.
pub fn stop_ticks() -> Vec<String> {
    let run = {
        let mut kept = kept();
        let run = kept.ticks.take();
        KEEPING.store(kept.perf.is_some(), Ordering::Relaxed);
        run
    };
    let Some(run) = run else { return vec!["! The tick profiler hasn't started".to_owned()] };
    let ran = run.began.elapsed();
    let file = std::path::Path::new("debug").join(format!("profile-results-{}.txt", crate::logging::stamp(SystemTime::now())));
    let written = std::fs::create_dir_all("debug").and_then(|()| std::fs::write(&file, report(ran, run.ticks, run.total, &run.parts)));
    let said = if written.is_ok() { format!("Created debug report in {}", file.display()) } else { "! Failed to create debug report".to_owned() };
    vec![ended("tick", ran, run.ticks), said]
}

/// Ends `/perf` and writes its report. Who asked for it, and what to tell them; nothing if
/// it was not running. `system` is what `system.txt` says of the server.
pub fn stop_perf(world: &str, system: &str) -> Option<(String, Vec<String>)> {
    let perf = {
        let mut kept = kept();
        let perf = kept.perf.take();
        KEEPING.store(kept.ticks.is_some(), Ordering::Relaxed);
        perf?
    };
    let ran = perf.run.began.elapsed();
    let mut said = vec![ended("performance", ran, perf.run.ticks)];
    said.push(match save(&perf, ran, world, system) {
        Ok(name) => format!("Created debug report in {name}"),
        Err(err) => {
            tracing::error!(%err, "the performance report could not be written");
            "! Failed to create debug report".to_owned()
        }
    });
    Some((perf.by, said))
}

/// Writes the zip. Its name.
fn save(perf: &Perf, ran: Duration, world: &str, system: &str) -> std::io::Result<String> {
    let mut files = vec![("system.txt".to_owned(), system.to_owned())];
    let table = |head: &[String], row: &dyn Fn(&Sample) -> Vec<f64>| {
        let mut out = format!("@tick,{}\r\n", head.join(","));
        for (i, s) in perf.samples.iter().enumerate() {
            let values: Vec<String> = row(s).iter().map(|v| format!("{v:?}")).collect();
            out.push_str(&format!("{i},{}\r\n", values.join(",")));
        }
        out
    };
    files.push(("server/metrics/ticking.csv".to_owned(), table(&["ticktime".to_owned()], &|s| vec![s.took.as_nanos() as f64])));
    files.push(("server/metrics/jvm.csv".to_owned(), table(&["heap MiB".to_owned()], &|s| vec![s.memory])));
    let cores = perf.samples.first().map_or(0, |s| s.load.len());
    if cores > 0 {
        let names: Vec<String> = (0..cores).map(|i| format!("cpu#{i}")).collect();
        files.push(("server/metrics/cpu.csv".to_owned(), table(&names, &|s| s.load.to_vec())));
    }
    for (when, tick, text) in &perf.slow {
        files.push((format!("server/deviations/ticktime/{tick}@{}.txt", crate::logging::stamp_with_millis(*when)), text.clone()));
    }
    files.push(("server/profiling.txt".to_owned(), report(ran, perf.run.ticks, perf.run.total, &perf.run.parts)));
    let folder = std::path::Path::new("debug").join("profiling");
    std::fs::create_dir_all(&folder)?;
    // (As the game names it: nothing in it a file's name may not have.)
    let base = format!("{}-{world}-{}", crate::logging::stamp(SystemTime::now()), titan_protocol::GAME_VERSION);
    let base: String = base.chars().map(|c| if c.is_control() || "/`?*\\<>|\":.".contains(c) { '_' } else { c }).collect();
    let name = (0..).map(|n| if n == 0 { format!("{base}.zip") } else { format!("{base} ({n}).zip") }).find(|name| !folder.join(name).exists()).unwrap_or_default();
    std::fs::write(folder.join(&name), zip(&files)?)?;
    Ok(name)
}

/// A profile as the game writes one: what each part took, of what is round it and of all.
fn report(ran: Duration, ticks: u64, total: Duration, parts: &Parts) -> String {
    const SAID: [&str; 15] = [
        "I'd Rather Be Surfing", "Shiny numbers!", "Am I not running fast enough? :(", "I'm working as hard as I can!", "Will I ever be good enough for you? :(", "Speedy. Zoooooom!", "Hello world", "40% better than a crash report.", "Now with extra numbers", "Now with less numbers",
        "Now with the same numbers", "You should add flames to things, it makes them go faster!", "Do you feel the need for... optimization?", "*cracks redstone whip*", "Maybe if you treated it better then it'll have more motivation to work faster! Poor server.",
    ];
    let share = |d: Duration, of: Duration| if of.is_zero() { 0.0 } else { 100.0 * d.as_secs_f64() / of.as_secs_f64() };
    let mut out = format!("---- Minecraft Profiler Results ----\n// {}\n\n", SAID[ran.as_nanos() as usize % SAID.len()]);
    out.push_str(&format!("Version: {}\nTime span: {} ms\nTick span: {ticks} ticks\n", titan_protocol::GAME_VERSION, ran.as_millis()));
    out.push_str(&format!("// This is approximately {:.2} ticks per second. It should be 20 ticks per second\n\n", ticks as f64 / ran.as_secs_f64().max(1.0e-9)));
    out.push_str("--- BEGIN PROFILE DUMP ---\n\n");
    let each = |n: u64| n as f64 / ticks.max(1) as f64;
    let mut within: Vec<(&str, Duration, u64)> = parts.clone();
    within.push(("unspecified", total.saturating_sub(parts.iter().map(|p| p.1).sum()), ticks));
    within.sort_by_key(|p| std::cmp::Reverse(p.1));
    let mut outer = [("tick", total, ticks), ("nextTickWait", ran.saturating_sub(total), ticks)];
    outer.sort_by_key(|p| std::cmp::Reverse(p.1));
    for (name, took, times) in outer {
        out.push_str(&format!("[00] {name}({times}/{:.0}) - {:.2}%/{:.2}%\n", each(times), share(took, ran), share(took, ran)));
        if name == "tick" {
            for (name, took, times) in &within {
                out.push_str(&format!("[01] |   {name}({times}/{:.0}) - {:.2}%/{:.2}%\n", each(*times), share(*took, total), share(*took, ran)));
            }
        }
    }
    out.push_str("--- END PROFILE DUMP ---\n\n");
    out
}

/// What each processor has done since the computer started: its busy time and all its time.
/// Nothing where that cannot be asked.
fn processors() -> Vec<(u64, u64)> {
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/stat").unwrap_or_default();
        let one = |line: &str| {
            let mut words = line.split_whitespace();
            words.next().filter(|w| w.len() > 3 && w.starts_with("cpu"))?;
            // (User, nice, system, idle, waiting and so on; what is given to guests is in the first two.)
            let spent: Vec<u64> = words.take(8).filter_map(|w| w.parse().ok()).collect();
            let all = spent.iter().sum::<u64>();
            Some((all - spent.get(3)? - spent.get(4)?, all))
        };
        text.lines().filter_map(one).collect()
    }
    #[cfg(windows)]
    {
        /// `SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION`.
        #[repr(C)]
        #[derive(Clone, Copy, Default)]
        struct Times {
            idle: i64,
            /// (With the idle time in it.)
            kernel: i64,
            user: i64,
            other: [i64; 2],
            interrupts: u32,
        }
        #[link(name = "ntdll")]
        unsafe extern "system" {
            fn NtQuerySystemInformation(what: i32, out: *mut Times, size: u32, wrote: *mut u32) -> i32;
        }
        let mut times = vec![Times::default(); std::thread::available_parallelism().map_or(1, usize::from).max(64)];
        let mut wrote = 0;
        // SAFETY: `times` has room for the size told, and class 8 fills it with these.
        let done = unsafe { NtQuerySystemInformation(8, times.as_mut_ptr(), std::mem::size_of_val(&times[..]) as u32, &mut wrote) };
        if done < 0 {
            return Vec::new();
        }
        times.truncate(wrote as usize / std::mem::size_of::<Times>());
        times.iter().map(|t| ((t.kernel + t.user - t.idle).max(0) as u64, (t.kernel + t.user).max(0) as u64)).collect()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Vec::new()
    }
}

/// Files as a zip.
pub fn zip(files: &[(String, String)]) -> std::io::Result<Vec<u8>> {
    let (mut out, mut index) = (Vec::new(), Vec::new());
    for (name, text) in files {
        let at = out.len() as u32;
        let mut check = flate2::Crc::new();
        check.update(text.as_bytes());
        let mut packer = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        packer.write_all(text.as_bytes())?;
        let packed = packer.finish()?;
        // What both the file's own header and its line in the index say. (Names are UTF-8, and
        // the date is the oldest a zip can tell.)
        let mut said = Vec::new();
        for n in [20u16, 0x800, 8, 0, 0x21] {
            said.extend(n.to_le_bytes());
        }
        for n in [check.sum(), packed.len() as u32, text.len() as u32] {
            said.extend(n.to_le_bytes());
        }
        said.extend((name.len() as u16).to_le_bytes());
        said.extend([0; 2]);
        out.extend(b"PK\x03\x04");
        out.extend(&said);
        out.extend(name.as_bytes());
        out.extend(packed);
        index.extend(b"PK\x01\x02\x14\x00");
        index.extend(said);
        index.extend([0; 10]);
        index.extend(at.to_le_bytes());
        index.extend(name.as_bytes());
    }
    let at = out.len() as u32;
    let size = index.len() as u32;
    out.extend(index);
    out.extend(b"PK\x05\x06\0\0\0\0");
    for _ in 0..2 {
        out.extend((files.len() as u16).to_le_bytes());
    }
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0; 2]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (One test: the profilers are the server's one.)
    #[test]
    fn the_profilers_write_what_the_game_writes() {
        assert!(start_ticks());
        assert!(!start_ticks(), "already running");
        assert!(start_perf("Amy"));
        assert!(!start_perf("Ben"));
        for n in 0..5 {
            part("creatures", Duration::from_millis(3));
            if n < 4 {
                part("redstone", Duration::from_millis(1));
            }
            assert!(!tick(Duration::from_millis(if n == 3 { 40 } else { 5 })));
        }
        let said = stop_ticks();
        assert!(said[0].starts_with("Stopped tick profiling after 0.") && said[0].contains("and 5 tick(s) ("), "{said:?}");
        let file = said[1].strip_prefix("Created debug report in ").unwrap();
        let text = std::fs::read_to_string(file).unwrap();
        let _ = std::fs::remove_file(file);
        assert!(text.starts_with("---- Minecraft Profiler Results ----\n// ") && text.contains("Tick span: 5 ticks"), "{text}");
        let (creatures, redstone) = (text.find("[01] |   creatures(5/1) - 25.00%/").unwrap(), text.find("[01] |   redstone(4/1) - 6.67%/").unwrap());
        assert!(text.contains("[00] tick(5/1)") && text.find("[01] |   unspecified(5/1) - 68.33%/").unwrap() < creatures && creatures < redstone, "{text}");
        assert_eq!(stop_ticks(), ["! The tick profiler hasn't started"]);

        let (by, said) = stop_perf("my world: 2", "Minecraft Version: test\n").unwrap();
        assert_eq!(by, "Amy");
        let name = said[1].strip_prefix("Created debug report in ").unwrap();
        assert!(name.contains("-my world_ 2-") && !name.trim_end_matches(".zip").contains('.'), "{name}");
        let file = std::path::Path::new("debug/profiling").join(name);
        let files = crate::script::packs::unzip(&std::fs::read(&file).unwrap(), &|_| true).unwrap();
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir("debug/profiling");
        let _ = std::fs::remove_dir("debug");
        let text = |name: &str| files.iter().find(|f| f.0.starts_with(name)).map(|f| String::from_utf8_lossy(&f.1).into_owned()).unwrap_or_else(|| panic!("no {name}"));
        assert_eq!(text("system.txt"), "Minecraft Version: test\n");
        assert!(text("server/metrics/ticking.csv").starts_with("@tick,ticktime\r\n0,5000000.0\r\n1,"));
        assert!(text("server/metrics/jvm.csv").starts_with("@tick,heap MiB\r\n0,"));
        assert!(text("server/deviations/ticktime/3@").contains("Tick span: 1 ticks"));
        assert!(text("server/profiling.txt").contains("[00] tick(5/1)"));
        #[cfg(target_os = "linux")]
        assert!(text("server/metrics/cpu.csv").starts_with("@tick,cpu#0"));
        assert!(stop_perf("", "").is_none());
    }
}
