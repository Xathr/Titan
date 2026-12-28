//! How the server is doing: tick rate, how long ticks take, memory.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Fifteen minutes of ticks at 20 per second.
const KEPT: usize = 20 * 60 * 15;
/// A pause this long between ticks means the server was idle, not slow.
const IDLE_GAP: Duration = Duration::from_secs(2);

pub struct Stats {
    started: Instant,
    ticks: Mutex<VecDeque<(Instant, Duration)>>,
    /// The slowest part of the last tick that ran over budget, as the tick
    /// named it ("" if no tick has run over budget yet).
    slowest: std::sync::Mutex<(&'static str, std::time::Duration)>,
}

/// Average, shortest and longest tick, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TickTimes {
    pub average: f64,
    pub min: f64,
    pub max: f64,
}

impl Stats {
    pub fn new() -> Self {
        Self { started: Instant::now(), ticks: Mutex::new(VecDeque::new()), slowest: std::sync::Mutex::new(("", std::time::Duration::ZERO)) }
    }

    /// A tick that ran over budget: remember which part held it up.
    pub fn over_budget(&self, part: &'static str, took: std::time::Duration) {
        *self.slowest.lock().unwrap_or_else(|e| e.into_inner()) = (part, took);
    }

    /// Which part held up the last over-budget tick, and by how much.
    pub fn slowest_phase(&self) -> (&'static str, std::time::Duration) {
        *self.slowest.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Notes a finished tick that began at `start` and took `took`.
    pub fn record(&self, start: Instant, took: Duration) {
        let mut ticks = self.ticks.lock().unwrap_or_else(|e| e.into_inner());
        if ticks.len() == KEPT {
            ticks.pop_front();
        }
        ticks.push_back((start, took));
    }

    pub fn uptime(&self) -> Duration {
        self.started.elapsed()
    }

    /// Ticks per second over the last `window` of the time the world was
    /// running (stretches with nobody online do not count), at most 20.
    pub fn tps(&self, window: Duration) -> f64 {
        let ticks = self.ticks.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let mut run: Vec<Instant> = Vec::new();
        for (start, _) in ticks.iter().filter(|(s, _)| now.duration_since(*s) <= window) {
            if run.last().is_some_and(|last| start.duration_since(*last) > IDLE_GAP) {
                run.clear();
            }
            run.push(*start);
        }
        match (run.first(), run.last()) {
            (Some(first), Some(last)) if run.len() > 1 && last > first => {
                ((run.len() - 1) as f64 / last.duration_since(*first).as_secs_f64()).min(20.0)
            }
            _ => 20.0,
        }
    }

    /// How long each of the last so many ticks took, in nanoseconds, the oldest first.
    pub fn last_ticks(&self, most: usize) -> Vec<u64> {
        let ticks = self.ticks.lock().unwrap_or_else(|e| e.into_inner());
        ticks.iter().skip(ticks.len().saturating_sub(most)).map(|(_, took)| took.as_nanos() as u64).collect()
    }

    /// How long ticks took over the last `window`, if there were any.
    pub fn tick_times(&self, window: Duration) -> Option<TickTimes> {
        let ticks = self.ticks.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let millis: Vec<f64> = ticks.iter().filter(|(s, _)| now.duration_since(*s) <= window).map(|(_, d)| d.as_secs_f64() * 1000.0).collect();
        if millis.is_empty() {
            return None;
        }
        Some(TickTimes {
            average: millis.iter().sum::<f64>() / millis.len() as f64,
            min: millis.iter().copied().fold(f64::INFINITY, f64::min),
            max: millis.iter().copied().fold(0.0, f64::max),
        })
    }
}

/// Memory the server process is using right now and at most, in bytes, if the
/// system says.
pub fn process_memory() -> Option<(u64, u64)> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let kilobytes = |key: &str| -> Option<u64> {
            status.lines().find(|l| l.starts_with(key))?.split_whitespace().nth(1)?.parse::<u64>().ok().map(|kb| kb * 1024)
        };
        Some((kilobytes("VmRSS:")?, kilobytes("VmHWM:")?))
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
        (ok != 0).then_some((counters.working_set as u64, counters.peak_working_set as u64))
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

/// Sets up the memory allocator for a server (on Linux with glibc): at most
/// two arenas, so the world generator's threads do not each keep their own
/// pool of freed memory, and large buffers kept in the heap rather than
/// handed back to the system after every chunk (which made each chunk fault
/// its pages in afresh). Freed memory is still given back when the server
/// goes quiet ([`give_back_memory`]).
pub fn tune_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn mallopt(param: i32, value: i32) -> i32;
        }
        const M_MMAP_THRESHOLD: i32 = -3;
        const M_ARENA_MAX: i32 = -8;
        // SAFETY: `mallopt` is glibc's documented call; it takes plain numbers.
        unsafe {
            mallopt(M_ARENA_MAX, 2);
            mallopt(M_MMAP_THRESHOLD, 32 << 20);
        }
    }
}

thread_local! {
    /// How long this thread has waited for locks another held (nanoseconds), and the longest
    /// such wait with what it was for; and how long it has spent searching out paths.
    static WAITED: std::cell::Cell<(u64, u64, &'static str)> = const { std::cell::Cell::new((0, 0, "")) };
    static SEARCHED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn waited(what: &'static str, since: Instant) {
    let took = since.elapsed().as_nanos() as u64;
    WAITED.with(|w| {
        let (all, worst, which) = w.get();
        w.set(if took > worst { (all + took, took, what) } else { (all + took, worst, which) });
    });
}

/// Takes a lock, keeping count of the time spent waiting when another thread holds it (a
/// lock that is free costs nothing more). The tick says so when it runs late.
pub fn locked<'a, T>(what: &'static str, lock: &'a Mutex<T>) -> std::sync::MutexGuard<'a, T> {
    match lock.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            let since = Instant::now();
            let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            waited(what, since);
            guard
        }
    }
}

/// [`locked`] for reading what many may read at once.
pub fn read_locked<'a, T>(what: &'static str, lock: &'a std::sync::RwLock<T>) -> std::sync::RwLockReadGuard<'a, T> {
    match lock.try_read() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            let since = Instant::now();
            let guard = lock.read().unwrap_or_else(|e| e.into_inner());
            waited(what, since);
            guard
        }
    }
}

/// [`locked`] for changing what many may read.
pub fn write_locked<'a, T>(what: &'static str, lock: &'a std::sync::RwLock<T>) -> std::sync::RwLockWriteGuard<'a, T> {
    match lock.try_write() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            let since = Instant::now();
            let guard = lock.write().unwrap_or_else(|e| e.into_inner());
            waited(what, since);
            guard
        }
    }
}

/// What this thread has waited for locks since it was last asked: in all, and the longest
/// wait with what it was for.
pub fn take_waits() -> (Duration, Duration, &'static str) {
    let (all, worst, which) = WAITED.with(|w| w.replace((0, 0, "")));
    (Duration::from_nanos(all), Duration::from_nanos(worst), which)
}

/// Counts time this thread spent searching out a path.
pub fn searched(since: Instant) {
    SEARCHED.with(|s| s.set(s.get() + since.elapsed().as_nanos() as u64));
}

/// How long this thread has searched out paths since it was last asked.
pub fn take_searched() -> Duration {
    Duration::from_nanos(SEARCHED.with(|s| s.replace(0)))
}

/// A run of the tick profiler (`/debug start`, `/perf start`): each tick's length and what
/// each part of it took, from when it was started.
struct Profile {
    began: Instant,
    ticks: u64,
    total: Duration,
    longest: Duration,
    over: u64,
    /// For each part of the tick: its time in all, its longest, and how often it ran.
    parts: Vec<(&'static str, Duration, Duration, u64)>,
    /// Stopped by itself after this long, if it was asked to (`/perf` runs ten seconds).
    limit: Option<Duration>,
}

static PROFILE: std::sync::Mutex<Option<Profile>> = std::sync::Mutex::new(None);
/// Whether a profile is being kept (so a tick need not take the lock to find there is none).
static PROFILING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Starts the tick profiler. False if it runs already.
pub fn profile_start(limit: Option<Duration>) -> bool {
    let mut profile = PROFILE.lock().unwrap_or_else(|e| e.into_inner());
    if profile.is_some() {
        return false;
    }
    *profile = Some(Profile { began: Instant::now(), ticks: 0, total: Duration::ZERO, longest: Duration::ZERO, over: 0, parts: Vec::new(), limit });
    PROFILING.store(true, std::sync::atomic::Ordering::Relaxed);
    true
}

/// A part of a tick took this long (told by the tick as it goes, while a profile is kept).
pub fn profile_part(part: &'static str, took: Duration) {
    if !PROFILING.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if let Some(profile) = PROFILE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        match profile.parts.iter_mut().find(|p| p.0 == part) {
            Some(p) => (p.1, p.2, p.3) = (p.1 + took, p.2.max(took), p.3 + 1),
            None => profile.parts.push((part, took, took, 1)),
        }
    }
}

/// A whole tick took this long. Gives the report if that was the profile's last tick (one
/// started for a set time).
pub fn profile_tick(took: Duration, budget: Duration) -> Option<String> {
    if !PROFILING.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let done = {
        let mut profile = PROFILE.lock().unwrap_or_else(|e| e.into_inner());
        let p = profile.as_mut()?;
        (p.ticks, p.total, p.longest, p.over) = (p.ticks + 1, p.total + took, p.longest.max(took), p.over + u64::from(took > budget));
        p.limit.is_some_and(|limit| p.began.elapsed() >= limit)
    };
    if done { profile_stop().map(|(_, _, file)| file) } else { None }
}

/// Stops the profiler and writes what it found to a file in `debug/`, as the game writes
/// its own. Gives how long it ran, how many ticks, and the file; `None` if none was running.
pub fn profile_stop() -> Option<(Duration, u64, String)> {
    let p = PROFILE.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    PROFILING.store(false, std::sync::atomic::Ordering::Relaxed);
    let ran = p.began.elapsed();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let each = |d: Duration, n: u64| if n == 0 { 0.0 } else { ms(d) / n as f64 };
    let mut text = String::from("---- Titan tick profile ----\n\n");
    text.push_str(&format!("Time span: {:.0} ms\nTick span: {} ticks\n", ms(ran), p.ticks));
    text.push_str(&format!("// This is approximately {:.2} ticks per second. It should be 20 ticks per second\n\n", p.ticks as f64 / ran.as_secs_f64().max(0.001)));
    text.push_str(&format!("Tick: {:.3} ms on average, {:.3} ms longest, {} over the 50 ms it has\n\n", each(p.total, p.ticks), ms(p.longest), p.over));
    text.push_str("--- BEGIN PROFILE DUMP ---\n\n");
    let mut parts = p.parts.clone();
    parts.sort_by_key(|part| std::cmp::Reverse(part.1));
    for (name, total, longest, runs) in &parts {
        let share = if p.total.is_zero() { 0.0 } else { 100.0 * total.as_secs_f64() / p.total.as_secs_f64() };
        text.push_str(&format!("[00] {name}({runs}/{}) - {share:.2}% - {:.3} ms a tick, {:.3} ms longest\n", p.ticks, each(*total, p.ticks), ms(*longest)));
    }
    text.push_str("\n--- END PROFILE DUMP ---\n");
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let file = std::path::Path::new("debug").join(format!("profile-results-{stamp}.txt"));
    let written = std::fs::create_dir_all("debug").and_then(|()| std::fs::write(&file, text));
    Some((ran, p.ticks, if written.is_ok() { file.display().to_string() } else { String::new() }))
}

/// The players whose debug screens graph the server's ticks, by entity id.
static TICK_WATCHERS: std::sync::Mutex<Vec<i32>> = std::sync::Mutex::new(Vec::new());

/// A player's debug screen asks to be told how long each tick takes, or no longer.
pub fn watch_ticks(entity: i32, wanted: bool) {
    let mut watchers = TICK_WATCHERS.lock().unwrap_or_else(|e| e.into_inner());
    watchers.retain(|id| *id != entity);
    if wanted {
        watchers.push(entity);
    }
}

/// Tells those watching how long a tick took (`ClientboundDebugSamplePacket`): all of it, the
/// tick itself, nothing for tasks between ticks, and what was left of its time. Those who
/// have left are forgotten.
pub fn tell_tick(players: &crate::players::Players, took: Duration, budget: Duration) {
    let mut watchers = TICK_WATCHERS.lock().unwrap_or_else(|e| e.into_inner());
    if watchers.is_empty() {
        return;
    }
    watchers.retain(|id| players.name_of(*id).is_some());
    let nanos = |d: Duration| d.as_nanos().min(i64::MAX as u128) as i64;
    let sample = titan_protocol::packets::play::DebugSample { sample: [nanos(took), nanos(took), 0, nanos(budget.saturating_sub(took))] };
    for id in watchers.iter() {
        players.send_to(*id, crate::players::frame(&sample));
    }
}

/// How many bytes are left for this server on the disk a folder is on, where that can be asked.
pub fn disk_free(folder: &std::path::Path) -> Option<u64> {
    #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
    {
        use std::os::unix::ffi::OsStrExt;
        unsafe extern "C" {
            fn statvfs(path: *const std::ffi::c_char, out: *mut u64) -> i32;
        }
        let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
        // Five of its first numbers are wanted: the block's size, the unit the counts are in,
        // and the blocks there are, free, and free for us. The whole is 112 bytes.
        let mut out = [0u64; 32];
        // SAFETY: the path ends in a zero, and `out` is larger than what is written to it.
        (unsafe { statvfs(path.as_ptr(), out.as_mut_ptr()) } == 0).then(|| out[1].saturating_mul(out[4]))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(folder: *const u16, ours: *mut u64, all: *mut u64, free: *mut u64) -> i32;
        }
        let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let mut ours = 0;
        // SAFETY: the path ends in a zero, and those not asked for may be null.
        (unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut ours, std::ptr::null_mut(), std::ptr::null_mut()) } != 0).then_some(ours)
    }
    #[cfg(not(any(windows, all(target_os = "linux", target_pointer_width = "64"))))]
    {
        let _ = folder;
        None
    }
}

/// Lowers the priority of the calling thread, for background work (making
/// chunks, saving, working out light): on a machine with few cores it then
/// gives way to the tick, which would otherwise wait its turn and run late.
///
/// Not on Windows. There a thread set low gets no time at all while other programs keep
/// every core busy (the game itself, on the same computer), and one that stops like that
/// while it holds something the tick needs holds the tick up with it, three clock ticks at
/// a time, however far ahead the tick itself is put (see [`tick_thread`]).
pub fn background_thread() {
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        // SAFETY: on Linux a process id of 0 with PRIO_PROCESS (0) means the calling
        // thread alone; the call takes no pointers.
        unsafe {
            setpriority(0, 0, 10);
        }
    }
}

/// How long the calling thread has had a processor in all. Against the time that passed, it
/// tells work from waiting: a tick that took 50 ms with 3 ms of this was held up, not busy.
pub fn thread_cpu() -> Duration {
    #[cfg(target_os = "linux")]
    {
        #[repr(C)]
        struct Timespec {
            seconds: i64,
            nanos: i64,
        }
        unsafe extern "C" {
            fn clock_gettime(clock: i32, time: *mut Timespec) -> i32;
        }
        let mut time = Timespec { seconds: 0, nanos: 0 };
        // SAFETY: the call writes one `timespec` to the place given; 3 is CLOCK_THREAD_CPUTIME_ID.
        if unsafe { clock_gettime(3, &mut time) } == 0 {
            return Duration::new(time.seconds.max(0) as u64, time.nanos.clamp(0, 999_999_999) as u32);
        }
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn GetThreadTimes(thread: isize, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
        }
        let (mut created, mut exited, mut kernel, mut user) = (0u64, 0u64, 0u64, 0u64);
        // SAFETY: each place given takes one FILETIME, which is 64 bits; the times are counted in
        // steps of a hundred nanoseconds.
        if unsafe { GetThreadTimes(GetCurrentThread(), &mut created, &mut exited, &mut kernel, &mut user) } != 0 {
            return Duration::from_nanos((kernel + user) * 100);
        }
    }
    Duration::ZERO
}

/// Raises the priority of the calling thread: for the tick, which needs a few milliseconds
/// in every fifty and must not wait its turn for them. On a computer that also runs the game
/// (which uses every core, and as the window in front is given longer turns), a tick thread
/// of ordinary priority is kept waiting a whole turn now and then: a tick fifty milliseconds
/// late with nothing in it slow. Only Windows is asked; elsewhere it takes rights a server
/// is not run with.
pub fn tick_thread() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(thread: isize, priority: i32) -> i32;
        }
        // SAFETY: `GetCurrentThread` returns a pseudo-handle for the calling thread
        // that needs no closing; 2 is THREAD_PRIORITY_HIGHEST.
        unsafe {
            SetThreadPriority(GetCurrentThread(), 2);
        }
    }
}

/// What the allocator has given out and what it holds freed but has not handed back to the
/// system, in bytes (Linux with glibc only).
pub fn heap() -> Option<(u64, u64)> {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        #[repr(C)]
        #[derive(Default)]
        struct Info {
            arena: usize,
            ordblks: usize,
            smblks: usize,
            hblks: usize,
            hblkhd: usize,
            usmblks: usize,
            fsmblks: usize,
            uordblks: usize,
            fordblks: usize,
            keepcost: usize,
        }
        unsafe extern "C" {
            fn mallinfo2() -> Info;
        }
        // SAFETY: `mallinfo2` takes nothing and returns its counts by value.
        let info = unsafe { mallinfo2() };
        Some(((info.uordblks + info.hblkhd) as u64, info.fordblks as u64))
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    {
        None
    }
}

/// [`give_back_memory`] for while players are in the world. On Windows it does nothing:
/// compacting the heap there keeps every other thread waiting for memory until it is
/// done, and emptying the working set has the next tick fault all its memory back in,
/// either of which is a tick run late. There the memory goes back once nobody is online.
pub fn give_back_memory_while_playing() {
    #[cfg(not(windows))]
    give_back_memory();
}

/// Hands memory the server has freed back to the operating system: on Linux with glibc and
/// on Windows, which both keep freed memory otherwise. For when nobody is in the world
/// (see [`give_back_memory_while_playing`]).
pub fn give_back_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: `malloc_trim` is glibc's documented, thread-safe call and takes no pointers.
        unsafe {
            malloc_trim(0);
        }
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetProcessHeap() -> isize;
            fn HeapCompact(heap: isize, flags: u32) -> usize;
            fn GetCurrentProcess() -> isize;
            fn SetProcessWorkingSetSize(process: isize, least: usize, most: usize) -> i32;
        }
        // SAFETY: both handles are pseudo-handles that are always valid and need no closing.
        // `HeapCompact` joins the heap's free blocks and gives back the large ones; the two
        // sizes of -1 have Windows take out of the working set every page not in use, which
        // is what Task Manager shows. Pages still needed come back by themselves.
        unsafe {
            HeapCompact(GetProcessHeap(), 0);
            SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tick_profiler_writes_what_each_part_took() {
        // (One at a time: the profiler is the server's one.)
        let _ = profile_stop();
        assert!(profile_start(None));
        assert!(!profile_start(None), "already running");
        for _ in 0..4 {
            profile_part("creatures", Duration::from_millis(3));
            profile_part("redstone", Duration::from_millis(1));
            assert!(profile_tick(Duration::from_millis(5), Duration::from_millis(50)).is_none());
        }
        profile_part("creatures", Duration::from_millis(60));
        profile_tick(Duration::from_millis(61), Duration::from_millis(50));
        let (_, ticks, file) = profile_stop().expect("it was running");
        assert_eq!(ticks, 5);
        let report = std::fs::read_to_string(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir("debug");
        assert!(report.contains("Tick span: 5 ticks") && report.contains("1 over the 50 ms"), "{report}");
        // The parts by what they cost, the dearest first.
        let (creatures, redstone) = (report.find("creatures(5/5)").unwrap(), report.find("redstone(4/5)").unwrap());
        assert!(creatures < redstone && report.contains("60.000 ms longest"), "{report}");
        assert!(profile_stop().is_none());
        assert!(!PROFILING.load(std::sync::atomic::Ordering::Relaxed));
    }

    #[test]
    fn a_steady_twenty_ticks_a_second_is_twenty() {
        let stats = Stats::new();
        let now = Instant::now();
        for i in 0..100u32 {
            stats.record(now - Duration::from_millis(50) * (100 - i), Duration::from_millis(3));
        }
        let tps = stats.tps(Duration::from_secs(60));
        assert!((tps - 20.0).abs() < 0.5, "{tps}");
        let times = stats.tick_times(Duration::from_secs(60)).unwrap();
        assert_eq!((times.average, times.min, times.max), (3.0, 3.0, 3.0));
    }

    #[test]
    fn a_slow_server_shows_a_lower_rate_and_idle_time_does_not_count() {
        let stats = Stats::new();
        let now = Instant::now();
        // An old busy stretch, a long idle gap, then ten ticks a second.
        for i in 0..40u32 {
            stats.record(now - Duration::from_secs(100) + Duration::from_millis(50) * i, Duration::from_millis(1));
        }
        for i in 0..50u32 {
            stats.record(now - Duration::from_millis(100) * (50 - i), Duration::from_millis(80));
        }
        let tps = stats.tps(Duration::from_secs(300));
        assert!((tps - 10.0).abs() < 0.5, "{tps}");
        assert_eq!(Stats::new().tps(Duration::from_secs(60)), 20.0, "no ticks yet");
        assert!(Stats::new().tick_times(Duration::from_secs(60)).is_none());
    }

    #[test]
    fn memory_use_is_reported_here() {
        if cfg!(any(target_os = "linux", windows)) {
            let (now, peak) = process_memory().expect("the system reports memory");
            assert!(now > 100_000 && peak >= now / 2);
        }
    }
}
