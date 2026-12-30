//! Databases for plugins: SQLite, MySQL (and MariaDB) and PostgreSQL.
//!
//! Nothing here runs on the game's tick. A database a plugin opened has a few
//! threads of its own, each with one connection, started when there is work and
//! gone a minute after the last of it. What a plugin asks is queued for them,
//! and what comes of it waits to be handed to the plugin (`on_sql`).
//!
//! A query is never run twice: a connection that breaks in the middle of one
//! fails that query, since nobody can say whether it took effect, and the next
//! query has a new connection.

mod mysql;
mod postgres;
mod sqlite;
pub mod wire;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub use wire::{Rows, Statement, Value};

/// The most databases one plugin may have open.
const MOST_OPEN: usize = 8;
/// The most queries of one database that may be waiting or answered and not yet handed over.
const MOST_WAITING: usize = 4096;
/// The most connections to one database (an SQLite file has one).
const MOST_CONNECTIONS: usize = 4;
/// How long a connection may take to be made.
const CONNECT_TIME: Duration = Duration::from_secs(10);
/// How long a query (or a batch) may take, and how long it may wait for its turn.
const QUERY_TIME: Duration = Duration::from_secs(30);
/// How long a connection with nothing to do is kept.
const IDLE_TIME: Duration = Duration::from_secs(60);
/// How long a connection may take to say goodbye.
const GOODBYE: Duration = Duration::from_millis(250);
/// After a connection could not be made, how long others are told so at once.
const REST_TIME: Duration = Duration::from_secs(2);
/// The most one answer may hold.
const MOST_ANSWER: usize = 4 * 1024 * 1024;

/// What came of a query, for the plugin that asked, as [`wire::write_answer`] lays it out.
#[derive(Debug, PartialEq)]
pub struct Answer {
    pub plugin: String,
    pub id: i32,
    pub bytes: Vec<u8>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Which database, as read from its address.
#[derive(Clone)]
enum Target {
    /// A file, or `None` for one kept in memory only.
    Sqlite(Option<PathBuf>),
    Mysql(Box<mysql::Settings>),
    Postgres(Box<postgres::Settings>),
}

/// Whether the connection to a database is encrypted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tls {
    Off,
    /// If the database can, without checking who it is.
    Prefer,
    /// Always, without checking who it is.
    Require,
    /// Always, and its certificate must be good for its name.
    Verify,
}

/// Takes `sslmode` (or `ssl-mode`) out of an address, whichever way a database spells it.
fn take_tls(url: &str) -> Result<(String, Tls), String> {
    let Some((base, query)) = url.split_once('?') else { return Ok((url.to_owned(), Tls::Prefer)) };
    let mut tls = Tls::Prefer;
    let mut kept = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        if matches!(name.to_ascii_lowercase().as_str(), "sslmode" | "ssl-mode") {
            tls = match value.to_ascii_lowercase().replace('_', "-").as_str() {
                "disable" | "disabled" => Tls::Off,
                "prefer" | "preferred" | "allow" => Tls::Prefer,
                "require" | "required" => Tls::Require,
                "verify-full" | "verify-ca" | "verify-identity" => Tls::Verify,
                _ => return Err("sslmode is disable, prefer, require or verify-full".to_owned()),
            };
        } else {
            kept.push(pair);
        }
    }
    Ok((if kept.is_empty() { base.to_owned() } else { format!("{base}?{}", kept.join("&")) }, tls))
}

impl Target {
    fn read(url: &str, folder: &Path) -> Result<Self, String> {
        let url = url.trim();
        let (kind, rest) = url.split_once(':').ok_or("a database's address starts with sqlite:, mysql:// or postgres://")?;
        match kind.to_ascii_lowercase().as_str() {
            "sqlite" => sqlite::file(rest.trim_start_matches("//"), folder).map(Self::Sqlite),
            "mysql" | "mariadb" => {
                let (url, tls) = take_tls(&format!("mysql:{rest}"))?;
                mysql::Settings::read(&url, tls).map(|s| Self::Mysql(Box::new(s)))
            }
            "postgres" | "postgresql" => {
                let (url, tls) = take_tls(&format!("postgresql:{rest}"))?;
                postgres::Settings::read(&url, tls).map(|s| Self::Postgres(Box::new(s)))
            }
            _ => Err("a database's address starts with sqlite:, mysql:// or postgres://".to_owned()),
        }
    }

    fn most_connections(&self) -> usize {
        if matches!(self, Self::Sqlite(_)) { 1 } else { MOST_CONNECTIONS }
    }

    /// Whether a connection with nothing to do is let go of (one in memory would lose all it holds).
    fn lets_go(&self) -> bool {
        !matches!(self, Self::Sqlite(None))
    }

    fn connect(&self) -> Result<Connection, String> {
        Ok(match self {
            Self::Sqlite(file) => Connection::Sqlite(sqlite::Connection::open(file.as_deref())?),
            Self::Mysql(settings) => Connection::Mysql(mysql::Connection::open(settings)?),
            Self::Postgres(settings) => Connection::Postgres(postgres::Connection::open(settings)?),
        })
    }
}

enum Connection {
    Sqlite(sqlite::Connection),
    Mysql(mysql::Connection),
    Postgres(postgres::Connection),
}

/// Why a query failed, and whether the connection it was on is still good.
struct Failed {
    why: String,
    broken: bool,
}

impl Failed {
    fn only(why: impl std::fmt::Display) -> Self {
        Self { why: why.to_string(), broken: false }
    }

    fn broken(why: impl std::fmt::Display) -> Self {
        Self { why: why.to_string(), broken: true }
    }

    fn too_slow() -> Self {
        Self::broken(format!("the database took more than {} seconds", QUERY_TIME.as_secs()))
    }

    fn too_much() -> Self {
        // (What is left of the answer would have to be read before the connection is of use again.)
        Self::broken(format!("the answer is more than {} MB: ask for less at a time (LIMIT)", MOST_ANSWER / 1024 / 1024))
    }
}

impl Connection {
    /// Whether the other end is still there: asked after a while without a word.
    fn alive(&mut self) -> bool {
        match self {
            Self::Sqlite(_) => true,
            Self::Mysql(c) => c.alive(),
            Self::Postgres(c) => c.alive(),
        }
    }

    fn run(&mut self, work: &Work) -> Result<Rows, Failed> {
        let (statements, together) = match work {
            Work::One(one) => (std::slice::from_ref(one), false),
            Work::Together(all) => (all.as_slice(), true),
        };
        match self {
            Self::Sqlite(c) => c.run(statements, together),
            Self::Mysql(c) => c.run(statements, together),
            Self::Postgres(c) => c.run(statements, together),
        }
    }
}

/// Gathers an answer, minding how large it grows.
#[derive(Default)]
struct Gathered {
    rows: Rows,
    size: usize,
}

impl Gathered {
    /// Another statement's answer begins: the rows are the last one's, the changes all of them.
    fn begin(&mut self, columns: Vec<String>) {
        self.rows.columns = columns;
        self.rows.values.clear();
        self.size = 0;
    }

    fn add(&mut self, value: Value) -> Result<(), Failed> {
        self.size += 9 + match &value {
            Value::Text(t) => t.len(),
            Value::Bytes(b) => b.len(),
            _ => 0,
        };
        if self.size > MOST_ANSWER {
            return Err(Failed::too_much());
        }
        self.rows.values.push(value);
        Ok(())
    }
}

/// Whether a statement that gives rows gives those it changed (`INSERT ... RETURNING id`).
fn gives_what_it_changed(sql: &str) -> bool {
    sql.to_ascii_uppercase().contains("RETURNING")
}

enum Work {
    One(Statement),
    Together(Vec<Statement>),
}

struct Job {
    id: i32,
    asked: Instant,
    work: Work,
}

#[derive(Default)]
struct Line {
    jobs: VecDeque<Job>,
    threads: usize,
    idle: usize,
    closed: bool,
    /// Asked and not yet handed over.
    owed: usize,
    /// When a connection last failed to be made, and why.
    down: Option<(Instant, String)>,
}

/// One database a plugin has open.
struct Pool {
    plugin: String,
    /// Which loading of the plugins it belongs to: answers for an earlier one are dropped.
    round: u64,
    target: Target,
    line: Mutex<Line>,
    wake: Condvar,
}

#[derive(Default)]
struct Common {
    round: AtomicU64,
    answers: Mutex<VecDeque<(Arc<Pool>, Answer)>>,
    /// Queries asked and not yet done, for [`Hub::finish`].
    busy: Mutex<usize>,
    done: Condvar,
}

/// Every database the plugins have open.
#[derive(Default)]
pub struct Hub {
    next: AtomicI32,
    open: Mutex<HashMap<i32, Arc<Pool>>>,
    common: Arc<Common>,
}

impl Hub {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    /// Opens a database for a plugin: its handle. No connection is made until there is a query.
    /// SQLite files are kept in `folder`.
    pub fn open(&self, plugin: &str, url: &str, folder: &Path) -> Result<i32, String> {
        let target = Target::read(url, folder)?;
        let mut open = lock(&self.open);
        if open.values().filter(|p| p.plugin == plugin).count() >= MOST_OPEN {
            return Err(format!("it has {MOST_OPEN} databases open already"));
        }
        let handle = self.id();
        let round = self.common.round.load(Ordering::Relaxed);
        open.insert(handle, Arc::new(Pool { plugin: plugin.to_owned(), round, target, line: Mutex::default(), wake: Condvar::new() }));
        Ok(handle)
    }

    fn id(&self) -> i32 {
        // (Never 0 or below, which say something else to a plugin.)
        (self.next.fetch_add(1, Ordering::Relaxed) & i32::MAX).max(1)
    }

    /// Asks one thing of a database; the query's number, or `None` if the handle is not the
    /// plugin's or too much is waiting.
    pub fn query(&self, plugin: &str, handle: i32, statement: Statement) -> Option<i32> {
        self.ask(plugin, handle, Work::One(statement))
    }

    /// Runs statements in one transaction: all of them, or none if one fails.
    pub fn batch(&self, plugin: &str, handle: i32, statements: Vec<Statement>) -> Option<i32> {
        (!statements.is_empty()).then(|| self.ask(plugin, handle, Work::Together(statements))).flatten()
    }

    fn ask(&self, plugin: &str, handle: i32, work: Work) -> Option<i32> {
        let pool = lock(&self.open).get(&handle).filter(|p| p.plugin == plugin).cloned()?;
        let id = self.id();
        let mut line = lock(&pool.line);
        if line.owed >= MOST_WAITING {
            return None;
        }
        // Enough threads for what waits, one at least. (Those idle have not all woken yet, maybe.)
        if line.idle <= line.jobs.len() && line.threads < pool.target.most_connections() {
            let (pool, common) = (pool.clone(), self.common.clone());
            let begun = std::thread::Builder::new().name("plugin sql".to_owned()).stack_size(512 * 1024).spawn(move || serve(&pool, &common));
            if begun.is_ok() {
                line.threads += 1;
            } else if line.threads == 0 {
                return None;
            }
        }
        line.owed += 1;
        *lock(&self.common.busy) += 1;
        line.jobs.push_back(Job { id, asked: Instant::now(), work });
        drop(line);
        pool.wake.notify_one();
        Some(id)
    }

    /// Closes one of a plugin's databases. What was asked before is still done and answered.
    pub fn close(&self, plugin: &str, handle: i32) {
        let mut open = lock(&self.open);
        if open.get(&handle).is_some_and(|p| p.plugin == plugin) {
            if let Some(pool) = open.remove(&handle) {
                shut(&pool);
            }
        }
    }

    /// Closes everything: the plugins are being loaded again. What was asked is still done, but
    /// nobody is told of it.
    pub fn close_all(&self) {
        self.common.round.fetch_add(1, Ordering::Relaxed);
        lock(&self.open).drain().for_each(|(_, pool)| shut(&pool));
        lock(&self.common.answers).clear();
    }

    /// Waits for what was asked to be done, so that nothing is lost when the server stops.
    /// False if that took longer than `within`.
    pub fn finish(&self, within: Duration) -> bool {
        let busy = lock(&self.common.busy);
        let (busy, _) = self.common.done.wait_timeout_while(busy, within, |busy| *busy > 0).unwrap_or_else(|e| e.into_inner());
        *busy == 0
    }

    /// Up to `most` answers, oldest first.
    pub fn take(&self, most: usize) -> Vec<Answer> {
        let taken: Vec<(Arc<Pool>, Answer)> = {
            let mut answers = lock(&self.common.answers);
            let n = most.min(answers.len());
            answers.drain(..n).collect()
        };
        taken
            .into_iter()
            .map(|(pool, answer)| {
                lock(&pool.line).owed -= 1;
                answer
            })
            .collect()
    }
}

fn shut(pool: &Pool) {
    lock(&pool.line).closed = true;
    pool.wake.notify_all();
}

/// One thread of a database: takes queries as they come, on a connection of its own.
fn serve(pool: &Arc<Pool>, common: &Common) {
    let mut connection: Option<Connection> = None;
    let mut last_used = Instant::now();
    loop {
        let job = {
            let mut line = lock(&pool.line);
            loop {
                if let Some(job) = line.jobs.pop_front() {
                    break job;
                }
                if line.closed {
                    line.threads -= 1;
                    return;
                }
                line.idle += 1;
                let (woken, waited) = pool.wake.wait_timeout(line, IDLE_TIME).unwrap_or_else(|e| e.into_inner());
                line = woken;
                line.idle -= 1;
                if waited.timed_out() && line.jobs.is_empty() && pool.target.lets_go() {
                    line.threads -= 1;
                    return;
                }
            }
        };
        let answer = answer(pool, &mut connection, &mut last_used, &job);
        if pool.round == common.round.load(Ordering::Relaxed) {
            let answer = Answer { plugin: pool.plugin.clone(), id: job.id, bytes: wire::write_answer(&answer) };
            lock(&common.answers).push_back((pool.clone(), answer));
        }
        *lock(&common.busy) -= 1;
        common.done.notify_all();
    }
}

fn answer(pool: &Pool, connection: &mut Option<Connection>, last_used: &mut Instant, job: &Job) -> Result<Rows, String> {
    if job.asked.elapsed() > QUERY_TIME {
        return Err("the database is too busy: this waited too long for its turn".to_owned());
    }
    // One long unused may have been closed by the other end or by something between.
    if last_used.elapsed() > Duration::from_secs(5) && connection.as_mut().is_some_and(|c| !c.alive()) {
        *connection = None;
    }
    if connection.is_none() {
        if let Some((_, why)) = lock(&pool.line).down.as_ref().filter(|(when, _)| when.elapsed() < REST_TIME) {
            return Err(why.clone());
        }
        let made = pool.target.connect().map_err(|why| format!("could not connect: {why}"));
        lock(&pool.line).down = made.as_ref().err().map(|why| (Instant::now(), why.clone()));
        *connection = Some(made?);
    }
    let done = connection.as_mut().expect("made above").run(&job.work);
    *last_used = Instant::now();
    done.map_err(|failed| {
        if failed.broken {
            *connection = None;
        }
        failed.why
    })
}

#[cfg(test)]
mod tests;
