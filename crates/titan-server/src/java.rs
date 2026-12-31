//! Java plugins: plugins made for Paper, Spigot or Bukkit (`.jar` files in the `plugins`
//! folder), run by a Java runtime loaded into the server itself.
//!
//! It is off unless `java_plugins = true`, and even then Java is only loaded when there is
//! a `.jar` to run: a server without Java plugins never touches it. The Java side (the
//! bridge, `java/src`) stands in for the game's server as plugins know it and is carried
//! inside this program; what the plugins are written against (the Paper API and what it
//! needs) is fetched once into `libraries`. Titan calls the bridge when something happens
//! (a tick, a player joining, a command typed), and the bridge calls back through the
//! functions at the foot of this file.
//!
//! This is a start and not all of the game's API: a plugin that asks for something Titan
//! does not have yet is told nothing (and the log says what it asked for, once).

mod archive;
pub mod looks;
pub mod heard;
pub use looks::stack_of;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use jni::objects::{GlobalRef, JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::{jboolean, jdouble, jdoubleArray, jfloat, jint, jobjectArray};
use jni::{InitArgsBuilder, JNIEnv, JNIVersion, JavaVM, NativeMethod};
use uuid::Uuid;

use crate::plugins::Action;
use crate::state::Shared;

/// The bridge, built from `java/src` (see `java/README.md`).
const BRIDGE: &[u8] = include_bytes!("../java/titan-bridge.jar");
/// What the plugins are written against: each file's SHA-256, its size, and where it is in a Maven repository.
const LIBRARIES: &str = include_str!("../data/java_libraries.txt");
/// Where those are fetched from (it carries Maven Central's files as well as Paper's own).
const REPOSITORY: &str = "https://repo.papermc.io/repository/maven-public/";
/// The oldest Java the game's API runs on.
const JAVA_NEEDED: u32 = 25;

struct Java {
    vm: JavaVM,
    host: GlobalRef,
}

static JAVA: OnceLock<Java> = OnceLock::new();
static SHARED: Mutex<Weak<Shared>> = Mutex::new(Weak::new());
/// The commands Java plugins have added: each one's name, what it is for, and whose it is.
static COMMANDS: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());
/// Who is in the world as the bridge knows them (a player who has left is still told of by name).
static KNOWN: Mutex<Option<HashMap<String, Uuid>>> = Mutex::new(None);

fn shared() -> Option<Arc<Shared>> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner()).upgrade()
}

/// Whether Java plugins are running.
pub fn running() -> bool {
    JAVA.get().is_some()
}

/// The commands Java plugins have added.
pub fn commands() -> Vec<(String, String, String)> {
    COMMANDS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A command as a Java plugin would add it, for tests of what is done with them.
#[cfg(test)]
pub fn add_command_for_tests(name: &str, help: &str, plugin: &str) {
    COMMANDS.lock().unwrap_or_else(|e| e.into_inner()).push((name.to_owned(), help.to_owned(), plugin.to_owned()));
}

/// Starts Java and the plugins in `dir`, if the settings ask for them and there are any.
pub fn start(shared: &Arc<Shared>, dir: &Path) {
    if !shared.config.java_plugins || running() {
        return;
    }
    let jars = std::fs::read_dir(dir).map(|d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "jar")).count()).unwrap_or(0);
    if jars == 0 {
        tracing::info!("java_plugins is on, but there are no .jar files in {}: Java is not started", dir.display());
        return;
    }
    *SHARED.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(shared);
    match launch(shared, dir) {
        Ok(java) => {
            let _ = JAVA.set(java);
            let count = with(|env, host| env.call_static_method(host, "count", "()I", &[])?.i()).unwrap_or(0);
            tracing::info!("Java plugins: {count} running");
            heard::server_loaded(count.max(0) as usize);
            // (Starting takes a good deal that is not needed after.)
            crate::stats::give_back_memory();
        }
        Err(why) => tracing::error!("Java plugins could not be started: {why}"),
    }
}

fn launch(shared: &Arc<Shared>, dir: &Path) -> Result<Java, String> {
    let home = java_home(&shared.config.java_home)?;
    let library = [("bin/server/jvm.dll"), ("lib/server/libjvm.so"), ("lib/server/libjvm.dylib")]
        .iter()
        .map(|rel| home.join(rel))
        .find(|p| p.exists())
        .ok_or_else(|| format!("{} holds no Java runtime (no jvm.dll or libjvm)", home.display()))?;
    let jars = libraries(Path::new("libraries"))?;
    let path = jars.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join(if cfg!(windows) { ";" } else { ":" });
    let mut args = InitArgsBuilder::new()
        .version(JNIVersion::V8)
        .option(format!("-Djava.class.path={path}"))
        // Titan answers Ctrl+C itself; Java is to leave the signals alone.
        .option("-Xrs")
        .option(format!("-Xmx{}m", shared.config.java_memory_mb.max(64)))
        .option("-Djava.awt.headless=true")
        .option(format!("-Dtitan.packages={}", Path::new("libraries").join(PACKAGES).display()))
        .option("-Dfile.encoding=UTF-8")
        .option("--enable-native-access=ALL-UNNAMED");
    for option in archive::LEAN {
        args = args.option(*option);
    }
    let known = archive::Launch { home: &home, path: &path, jars: &jars, plugins: dir, lean: archive::LEAN, owner: &shared.config.java_options };
    for option in archive::options(&known, Path::new("libraries"), "java-classes") {
        args = args.option(option);
    }
    // The owner's own come last, and so win over Titan's.
    for option in shared.config.java_options.split_whitespace() {
        args = args.option(option);
    }
    let args = args.build().map_err(|e| e.to_string())?;
    let vm = JavaVM::with_libjvm(args, || Ok(library.clone())).map_err(|e| format!("{} would not start: {e}", library.display()))?;
    let host = {
        let mut env = vm.attach_current_thread_as_daemon().map_err(|e| e.to_string())?;
        let told = |env: &mut JNIEnv<'_>, what: jni::errors::Error| {
            let why = describe(env);
            if why.is_empty() { what.to_string() } else { why }
        };
        let native = match env.find_class("titan/bridge/Native") {
            Ok(class) => class,
            Err(e) => return Err(told(&mut env, e)),
        };
        if let Err(e) = env.register_native_methods(&native, &natives()) {
            return Err(told(&mut env, e));
        }
        let host = match env.find_class("titan/bridge/Host") {
            Ok(class) => class,
            Err(e) => return Err(told(&mut env, e)),
        };
        let folder = env.new_string(dir.to_string_lossy()).map_err(|e| e.to_string())?;
        if let Err(e) = env.call_static_method(&host, "start", "(Ljava/lang/String;)V", &[JValue::Object(&folder)]) {
            return Err(told(&mut env, e));
        }
        env.new_global_ref(&host).map_err(|e| e.to_string())?
    };
    Ok(Java { vm, host })
}

/// The Java to use: the one the settings name, else `JAVA_HOME`, else the `java` that a
/// terminal would run. It has to be new enough for the game's API.
fn java_home(named: &str) -> Result<PathBuf, String> {
    let program = |home: &Path| home.join("bin").join(if cfg!(windows) { "java.exe" } else { "java" });
    let from = if !named.is_empty() {
        Some(PathBuf::from(named))
    } else {
        std::env::var_os("JAVA_HOME").map(PathBuf::from).filter(|h| program(h).exists())
    };
    let asked = from.as_deref().map_or_else(|| PathBuf::from("java"), program);
    // Java says what it is in a file beside it: asking it means starting it, which takes a while.
    if let Some((home, version)) = from.clone().or_else(on_path).and_then(|home| Some((stated(&home)?, home))).map(|(v, h)| (h, v))
        && version >= JAVA_NEEDED
    {
        return Ok(home);
    }
    let out = std::process::Command::new(&asked)
        .args(["-XshowSettings:properties", "-version"])
        .output()
        .map_err(|_| format!("no Java was found (looked for {}). Install Java {JAVA_NEEDED} or newer, or set java_home in titan.toml", asked.display()))?;
    let text = String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    let property = |key: &str| text.lines().find_map(|l| l.trim().strip_prefix(key)?.trim().strip_prefix('=').map(|v| v.trim().to_owned()));
    let home = property("java.home").ok_or("Java did not say where it is installed")?;
    let version: u32 = property("java.specification.version").and_then(|v| v.parse().ok()).unwrap_or(0);
    if version < JAVA_NEEDED {
        return Err(format!("the Java at {home} is version {version}, and plugins for this version of the game need Java {JAVA_NEEDED} or newer. Install it, or set java_home in titan.toml to one that is"));
    }
    Ok(PathBuf::from(home))
}

/// Where the `java` that a terminal would run is installed, if that can be told.
fn on_path() -> Option<PathBuf> {
    let name = if cfg!(windows) { "java.exe" } else { "java" };
    let first = std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(|p| p.is_file())?;
    let real = std::fs::canonicalize(first).ok()?;
    let home = real.parent()?.parent()?.to_string_lossy().into_owned();
    // (Windows writes a path it has worked out in a way of its own, which Java does not read.)
    Some(PathBuf::from(home.strip_prefix(r"\\?\").unwrap_or(&home)))
}

/// The version of the Java in a folder, as its `release` file has it.
fn stated(home: &Path) -> Option<u32> {
    let about = std::fs::read_to_string(home.join("release")).ok()?;
    let version = about.lines().find_map(|l| l.strip_prefix("JAVA_VERSION="))?.trim().trim_matches('"').to_owned();
    version.split(['.', '-', '+']).next()?.parse().ok()
}

/// The files Java is started with, in `dir`: the bridge (written afresh, since it goes with
/// this build of Titan) and the libraries, fetched the first time and checked every time.
fn libraries(dir: &Path) -> Result<Vec<PathBuf>, String> {
    use sha2::Digest;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let bridge = dir.join("titan-bridge.jar");
    if std::fs::read(&bridge).ok().as_deref() != Some(BRIDGE) {
        std::fs::write(&bridge, BRIDGE).map_err(|e| format!("{}: {e}", bridge.display()))?;
    }
    let mut all = vec![bridge];
    let mut fetched = 0;
    // What was found right before, and has not been touched since, is not read through again.
    let noted = dir.join("java-checked.txt");
    let before = std::fs::read_to_string(&noted).unwrap_or_default();
    let before: std::collections::HashSet<&str> = before.lines().collect();
    let mut now = String::new();
    for line in LIBRARIES.lines() {
        let mut parts = line.split(' ');
        let (Some(hash), Some(_size), Some(rel)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let file = dir.join(rel.rsplit('/').next().unwrap_or(rel));
        let right = |bytes: &[u8]| sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>() == hash;
        if stamp(&file).is_some_and(|s| before.contains(format!("{hash} {s}").as_str())) {
            now += &format!("{hash} {}\n", stamp(&file).unwrap_or_default());
            all.push(file);
            continue;
        }
        if !std::fs::read(&file).is_ok_and(|bytes| right(&bytes)) {
            if fetched == 0 {
                tracing::info!("Fetching what Java plugins are written against into {} (once, about 45 MB)", dir.display());
            }
            let bytes = fetch(&format!("{REPOSITORY}{rel}"))?;
            if !right(&bytes) {
                return Err(format!("{rel} did not arrive as it should (its checksum is wrong)"));
            }
            std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
            fetched += 1;
        }
        now += &format!("{hash} {}\n", stamp(&file).unwrap_or_default());
        all.push(file);
    }
    now += &format!("bridge {}\n", stamp(&all[0]).unwrap_or_default());
    if now.lines().any(|l| !before.contains(l)) || !dir.join(PACKAGES).exists() {
        std::fs::write(dir.join(PACKAGES), packages(&all)).map_err(|e| e.to_string())?;
        std::fs::write(&noted, now).map_err(|e| e.to_string())?;
    }
    Ok(all)
}

/// The file with every package the libraries have, which has the bridge look for a plugin's own
/// classes in the plugin alone.
const PACKAGES: &str = "java-packages.txt";

fn packages(jars: &[PathBuf]) -> String {
    let all = std::cell::RefCell::new(std::collections::BTreeSet::new());
    for jar in jars {
        let Ok(raw) = std::fs::read(jar) else { continue };
        let _ = crate::unzip::unzip(&raw, &|name| {
            if let Some((package, class)) = name.rsplit_once('/')
                && class.ends_with(".class")
            {
                all.borrow_mut().insert(package.replace('/', "."));
            }
            false
        });
    }
    all.into_inner().into_iter().map(|p| p + "\n").collect()
}

fn say(what: &str) {
    tracing::info!("{what}");
}

/// How long a file is and when it was written.
fn stamp(file: &Path) -> Option<String> {
    let about = std::fs::metadata(file).ok()?;
    let when = about.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(format!("{} {} {}", file.file_name()?.to_string_lossy(), about.len(), when.as_nanos()))
}

#[cfg(feature = "online")]
fn fetch(url: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(120)).build();
    let mut bytes = Vec::new();
    agent.get(url).call().map_err(|e| format!("{url}: {e}"))?.into_reader().take(64 << 20).read_to_end(&mut bytes).map_err(|e| format!("{url}: {e}"))?;
    Ok(bytes)
}

#[cfg(not(feature = "online"))]
fn fetch(url: &str) -> Result<Vec<u8>, String> {
    Err(format!("this build of Titan cannot fetch files; put {url} in the libraries folder by hand"))
}

/// What Java has to say about what just went wrong, with the exception put away.
fn describe(env: &mut JNIEnv<'_>) -> String {
    if !env.exception_check().unwrap_or(false) {
        return String::new();
    }
    let Ok(thrown) = env.exception_occurred() else { return String::new() };
    let _ = env.exception_clear();
    let text = env.call_method(&thrown, "toString", "()Ljava/lang/String;", &[]).and_then(|v| v.l());
    match text {
        Ok(text) => env.get_string(&JString::from(text)).map(String::from).unwrap_or_default(),
        Err(_) => {
            let _ = env.exception_clear();
            "an exception".to_owned()
        }
    }
}

/// Calls into the bridge, from whichever thread this is. `None` if Java is not running or
/// the call failed (which is logged).
fn with<R>(call: impl FnOnce(&mut JNIEnv<'_>, &JClass<'_>) -> jni::errors::Result<R>) -> Option<R> {
    let java = JAVA.get()?;
    let mut env = java.vm.attach_current_thread_as_daemon().ok()?;
    let host: &JClass<'_> = java.host.as_obj().into();
    // (What a call makes is let go of when it is done, not kept for as long as the thread lives.)
    let made = env.with_local_frame(32, |env| -> jni::errors::Result<Result<R, (jni::errors::Error, String)>> { Ok(call(env, host).map_err(|e| (e, describe(env)))) });
    match made {
        Ok(Ok(value)) => Some(value),
        Err(e) => {
            tracing::error!("A call into the Java plugins failed: {e}");
            None
        }
        Ok(Err((e, why))) => {
            tracing::error!("A call into the Java plugins failed: {}", if why.is_empty() { e.to_string() } else { why });
            None
        }
    }
}

fn text<'l>(env: &mut JNIEnv<'l>, value: &str) -> jni::errors::Result<JString<'l>> {
    env.new_string(value)
}

fn uuid_of(name: &str) -> Option<Uuid> {
    if let Some(id) = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|k| k.get(&name.to_ascii_lowercase()).copied()) {
        return Some(id);
    }
    shared()?.players.uuid_of(name).map(|(id, _)| id)
}

/// One tick of the server: the plugins' tasks that are due are run.
pub fn tick() {
    with(|env, host| env.call_static_method(host, "tick", "()V", &[]).map(|_| ()));
    if LISTENS.load(std::sync::atomic::Ordering::Relaxed) >> 25 != 0
        && let Some(shared) = shared()
    {
        heard::tick(&shared);
    }
}

pub fn stop() {
    if !running() {
        return;
    }
    // (Those still coming or going are told of first.)
    let (done, told) = std::sync::mpsc::channel();
    later(Coming::Told(done));
    let _ = told.recv_timeout(std::time::Duration::from_secs(10));
    with(|env, host| env.call_static_method(host, "stop", "()V", &[]).map(|_| ()));
}

pub fn joined(shared: &Shared, name: &str) {
    if !running() {
        return;
    }
    let Some((id, _)) = shared.players.uuid_of(name) else { return };
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(name.to_ascii_lowercase(), id);
    later(Coming::Joined(name.to_owned(), id));
}

/// A player coming or going, told to the plugins in the order it happened.
enum Coming {
    Joined(String, Uuid),
    Left(Uuid),
    /// Everything before this has been told: the sender is answered.
    Told(std::sync::mpsc::Sender<()>),
}

/// Tells the plugins of a player coming or going on a thread of its own. A plugin may read a
/// file or a database as somebody comes in (LuckPerms loads their permissions), and the
/// world's tick is not to stand still for that.
fn later(what: Coming) {
    static QUEUE: OnceLock<Mutex<std::sync::mpsc::Sender<Coming>>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (send, receive) = std::sync::mpsc::channel::<Coming>();
        let _ = std::thread::Builder::new().name("java players".to_owned()).spawn(move || {
            for what in receive {
                match what {
                    Coming::Joined(name, id) => {
                        with(|env, host| {
                            let (name, id) = (text(env, &name)?, text(env, &id.to_string())?);
                            env.call_static_method(host, "joined", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&name), JValue::Object(&id)]).map(|_| ())
                        });
                    }
                    Coming::Left(id) => {
                        with(|env, host| {
                            let id = text(env, &id.to_string())?;
                            env.call_static_method(host, "left", "(Ljava/lang/String;)V", &[JValue::Object(&id)]).map(|_| ())
                        });
                    }
                    Coming::Told(done) => {
                        let _ = done.send(());
                    }
                }
            }
        });
        Mutex::new(send)
    });
    let _ = queue.lock().unwrap_or_else(|e| e.into_inner()).send(what);
}

pub fn left(name: &str) {
    if !running() {
        return;
    }
    let Some(id) = uuid_of(name) else { return };
    later(Coming::Left(id));
    if let Some(known) = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        known.remove(&name.to_ascii_lowercase());
    }
}

/// What a player said, after the plugins have had it: `None` if one stopped it, else the
/// words to be said (which a plugin may have changed). A plugin that shapes chat itself
/// (its own format, its own channels) has shown the line to whom it would: `None` then too.
pub fn chat(name: &str, said: &str) -> Option<String> {
    if !listens(CHAT) {
        return Some(said.to_owned());
    }
    let Some(id) = uuid_of(name) else { return Some(said.to_owned()) };
    with(|env, host| {
        let (id, words) = (text(env, &id.to_string())?, text(env, said)?);
        let back = env.call_static_method(host, "chat", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&id), JValue::Object(&words)])?.l()?;
        if back.is_null() {
            return Ok(None);
        }
        Ok(Some(String::from(env.get_string(&JString::from(back))?)))
    })
    .unwrap_or_else(|| Some(said.to_owned()))
    // A line a chat plugin shaped and showed to those it chose: it is logged, and the server says nothing more.
    .and_then(|back| match back.strip_prefix('\0') {
        Some(shown) => {
            tracing::info!("{shown}");
            None
        }
        None => Some(back),
    })
}

/// A command somebody typed (no slash; an empty name is the console). True if a Java
/// plugin took it or stopped it, so that the server is to do nothing more with it.
/// Which of the things players do some Java plugin listens for, as the bridge last said: Titan
/// does not call into Java at all for what nobody there wants to hear of.
static LISTENS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub const MOVE: u64 = 1;
const BREAK: u64 = 2;
const PLACE: u64 = 4;
const INTERACT: u64 = 8;
const CHAT: u64 = 16;
const DEATH: u64 = 32;
const RESPAWN: u64 = 64;
/// A plugin listens for players coming in, or going: what is said of it in chat is then the plugin's to say.
pub const JOIN: u64 = 128;
pub const QUIT: u64 = 256;
/// Being hurt, hitting another player, killing a creature, using what is in hand, dropping it,
/// going to another dimension, and finishing an advancement.
pub const DAMAGE: u64 = 512;
pub const ATTACK: u64 = 1024;
pub const KILL: u64 = 2048;
pub const USE: u64 = 4096;
pub const DROP: u64 = 8192;
pub const WORLD: u64 = 16384;
pub const ADVANCE: u64 = 32768;
/// Striking or using what is no player: a creature, a frame, a boat.
const TOUCH: u64 = 65536;
/// Buckets emptied and filled, and frames and paintings hung.
const POUR: u64 = 131072;
const EXPLODE: u64 = 262144;
/// Fire lit, spreading and eating blocks.
const FIRE: u64 = 524288;
pub const PISTON: u64 = 1 << 20;
const FLOW: u64 = 1 << 21;
/// Creatures (and arrows) changing blocks.
pub const CHANGE: u64 = 1 << 22;
const SIGN: u64 = 1 << 23;
pub const PICKUP: u64 = 1 << 24;
// (25 to 43, and 45 to 58, are in `heard`.)
/// Starting to break a block.
const DIG: u64 = 1 << 44;

/// The kind of thing a plugin may listen for that goes with one of the server's own plugin events.
pub fn kind_of(export: &str) -> Option<u64> {
    Some(match export {
        "on_move" => MOVE,
        "on_damage" => DAMAGE,
        "on_attack" => ATTACK,
        "on_kill" => KILL,
        "on_item_use" => USE,
        "on_drop" => DROP,
        "on_world_change" => WORLD,
        "on_advancement" => ADVANCE,
        _ => return None,
    })
}

/// Tells the plugins of something a player did or had done to them: what (`damage`, `attack`,
/// `kill`, `use`, `drop`, `world`, `advance`), two words about it and a number. True if a plugin
/// would have it not happen.
pub fn told_of(kind: u64, what: &str, name: &str, first: &str, second: &str, number: f64) -> bool {
    if !listens(kind) {
        return false;
    }
    let Some(id) = uuid_of(name) else { return false };
    with(|env, host| {
        let (what, id, first, second) = (text(env, what)?, text(env, &id.to_string())?, text(env, first)?, text(env, second)?);
        env.call_static_method(host, "event", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;D)Z", &[JValue::Object(&what), JValue::Object(&id), JValue::Object(&first), JValue::Object(&second), JValue::Double(number)])?.z()
    })
    .unwrap_or(false)
}

/// Whether Java runs and a plugin there listens for a kind of thing.
pub fn listens(kind: u64) -> bool {
    crate::happen::own_older(kind) || java_listens(kind)
}

fn java_listens(kind: u64) -> bool {
    LISTENS.load(std::sync::atomic::Ordering::Relaxed) & kind != 0 && running()
}

/// Tells the server's own plugins of what Java's are told of by a call of its own: true if one
/// of them stopped it.
fn own_stopped(kind: u64, what: &str, about: impl FnOnce() -> String) -> bool {
    crate::happen::own_older(kind) && crate::happen::tell_older(what, &about()) == "no"
}

extern "system" fn native_listening<'l>(_env: JNIEnv<'l>, _this: JObject<'l>, kinds: jni::sys::jlong) {
    LISTENS.store(kinds as u64, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a command is one a Java plugin added.
pub fn owns(command: &str) -> bool {
    let command = command.to_ascii_lowercase();
    COMMANDS.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(name, ..)| *name == command)
}

/// What a Java plugin offers for the word being typed of one of its commands (`line` has no slash before it).
pub fn complete(name: &str, line: &str) -> Vec<String> {
    if !running() {
        return Vec::new();
    }
    let Some(id) = uuid_of(name) else { return Vec::new() };
    with(|env, host| {
        let (id, line) = (text(env, &id.to_string())?, text(env, line)?);
        let all = JObjectArray::from(env.call_static_method(host, "complete", "(Ljava/lang/String;Ljava/lang/String;)[Ljava/lang/String;", &[JValue::Object(&id), JValue::Object(&line)])?.l()?);
        let mut out = Vec::new();
        for i in 0..env.get_array_length(&all)? {
            let one = JString::from(env.get_object_array_element(&all, i)?);
            out.push(String::from(env.get_string(&one)?));
            env.delete_local_ref(one)?;
        }
        Ok(out)
    })
    .unwrap_or_default()
}

/// Whether a plugin that manages permissions (LuckPerms, say) gives a player a permission.
/// False when no plugin has a say: Titan's own rules then stand.
pub fn permitted(name: &str, permission: &str) -> bool {
    if !running() {
        return false;
    }
    let Some(id) = uuid_of(name) else { return false };
    with(|env, host| {
        let (id, permission) = (text(env, &id.to_string())?, text(env, permission)?);
        env.call_static_method(host, "permitted", "(Ljava/lang/String;Ljava/lang/String;)Z", &[JValue::Object(&id), JValue::Object(&permission)])?.z()
    })
    .unwrap_or(false)
}

pub fn command(name: &str, line: &str) -> bool {
    if !running() {
        return false;
    }
    let id = if name.is_empty() || name.eq_ignore_ascii_case(crate::commands::CONSOLE) {
        String::new()
    } else {
        match uuid_of(name) {
            Some(id) => id.to_string(),
            None => return false,
        }
    };
    let Some(line) = heard::command_typed(&id, line) else { return true };
    with(|env, host| {
        let (id, line) = (text(env, &id)?, text(env, &line)?);
        env.call_static_method(host, "command", "(Ljava/lang/String;Ljava/lang/String;)Z", &[JValue::Object(&id), JValue::Object(&line)])?.z()
    })
    .unwrap_or(false)
}

/// Tells the plugins of something a player did at a block; true if one of them stopped it.
fn at_block(name: &str, what: &str, pos: (i32, i32, i32), block: Option<&str>) -> bool {
    if !running() {
        return false;
    }
    let Some(id) = uuid_of(name) else { return false };
    with(|env, host| {
        let id = text(env, &id.to_string())?;
        let place = [JValue::Object(&id), JValue::Int(pos.0), JValue::Int(pos.1), JValue::Int(pos.2)];
        match block {
            Some(block) => {
                let block = text(env, block)?;
                env.call_static_method(host, what, "(Ljava/lang/String;IIILjava/lang/String;)Z", &[place[0], place[1], place[2], place[3], JValue::Object(&block)])?.z()
            }
            None => env.call_static_method(host, what, "(Ljava/lang/String;III)Z", &place)?.z(),
        }
    })
    .unwrap_or(false)
}

pub fn block_broken(name: &str, pos: (i32, i32, i32)) -> bool {
    listens(BREAK) && at_block(name, "blockBroken", pos, None)
}

pub fn block_placed(name: &str, pos: (i32, i32, i32), block: &str) -> bool {
    listens(PLACE) && at_block(name, "blockPlaced", pos, Some(block))
}

/// A player hit a block (the first of breaking it); true if a plugin took the hit for itself.
pub fn hit(name: &str, pos: (i32, i32, i32)) -> bool {
    own_stopped(DIG, "hit", || format!("{name} {} {} {}", pos.0, pos.1, pos.2)) || java_listens(INTERACT | DIG) && at_block(name, "hit", pos, None)
}

/// A block was clicked. Whether a plugin would have the block not used, and what is in the hand not.
pub fn interacted(name: &str, pos: (i32, i32, i32), off_hand: bool) -> (bool, bool) {
    if !listens(INTERACT) {
        return (false, false);
    }
    let Some(id) = uuid_of(name) else { return (false, false) };
    let denied = with(|env, host| {
        let id = text(env, &id.to_string())?;
        let about = [JValue::Object(&id), JValue::Int(pos.0), JValue::Int(pos.1), JValue::Int(pos.2), JValue::Bool(u8::from(off_hand))];
        env.call_static_method(host, "interacted", "(Ljava/lang/String;IIIZ)I", &about)?.i()
    })
    .unwrap_or(0);
    (denied & 1 != 0, denied & 2 != 0)
}

/// A bucket is about to be emptied into a block (`empty`) or filled from it (`fill`), or a frame
/// or painting hung there (`hang`). True if a plugin stopped it.
pub fn pouring(what: &str, slot: &crate::players::PlayerSlot<'_>, pos: (i32, i32, i32), face: i32, item: &str, off_hand: bool) -> bool {
    if !listens(POUR) {
        return false;
    }
    let id = slot.uuid().to_string();
    if own_stopped(POUR, "pour", || format!("{id} {what} {} {} {} {face} {item} {off_hand}", pos.0, pos.1, pos.2)) {
        return true;
    }
    if !java_listens(POUR) {
        return false;
    }
    with(|env, host| {
        let (what, id, item) = (text(env, what)?, text(env, &id)?, text(env, item)?);
        let about = [
            JValue::Object(&what),
            JValue::Object(&id),
            JValue::Int(pos.0),
            JValue::Int(pos.1),
            JValue::Int(pos.2),
            JValue::Int(face),
            JValue::Object(&item),
            JValue::Bool(u8::from(off_hand)),
        ];
        env.call_static_method(host, "pouring", "(Ljava/lang/String;Ljava/lang/String;IIIILjava/lang/String;Z)Z", &about)?.z()
    })
    .unwrap_or(false)
}

/// A player struck, or used, something that is not a player. True if a plugin stopped it.
pub fn touched(shared: &Shared, who: Uuid, entity: i32, struck: bool, off_hand: bool) -> bool {
    if !listens(TOUCH) {
        return false;
    }
    let Some((kind, at)) = what_is(shared, entity) else { return false };
    if own_stopped(TOUCH, "touch", || format!("{who} {entity} {kind} {:.3} {:.3} {:.3} {struck} {off_hand}", at.0, at.1, at.2)) {
        return true;
    }
    if !java_listens(TOUCH) {
        return false;
    }
    with(|env, host| {
        let (id, kind) = (text(env, &who.to_string())?, text(env, kind)?);
        let about = [
            JValue::Object(&id),
            JValue::Int(entity),
            JValue::Object(&kind),
            JValue::Double(at.0),
            JValue::Double(at.1),
            JValue::Double(at.2),
            JValue::Bool(u8::from(struck)),
            JValue::Bool(u8::from(off_hand)),
        ];
        env.call_static_method(host, "touched", "(Ljava/lang/String;ILjava/lang/String;DDDZZ)Z", &about)?.z()
    })
    .unwrap_or(false)
}

/// Tells plugins of something that has no call of its own: `what` it is and, in words, what it is
/// about. Their answer: nothing to let it be, `no` to stop it, or what they made of it.
fn happening(kind: u64, what: &str, about: impl FnOnce() -> String) -> String {
    if !listens(kind) {
        return String::new();
    }
    let about = about();
    let mut answer = String::new();
    if crate::happen::own_older(kind) {
        answer = crate::happen::tell_older(what, &about);
        if answer == "no" {
            return answer;
        }
    }
    if !java_listens(kind) {
        return answer;
    }
    match ask_of(what, &about) {
        said if said.is_empty() => answer,
        said => said,
    }
}

/// What Java's plugins make of something: see [`happening`].
pub fn ask_of(what: &str, about: &str) -> String {
    with(|env, host| {
        let (what, about) = (text(env, what)?, text(env, about)?);
        let answer = env.call_static_method(host, "happening", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&what), JValue::Object(&about)])?.l()?;
        Ok(if answer.is_null() { String::new() } else { said(env, &JString::from(answer)) })
    })
    .unwrap_or_default()
}

/// A piston is about to put out its head or draw it in, by way of side `face`, moving or breaking
/// these blocks. True if a plugin stopped it.
pub fn piston(dim: u8, out: bool, pos: (i32, i32, i32), face: usize, cells: &[(i32, i32, i32)]) -> bool {
    happening(PISTON, if out { "piston_out" } else { "piston_in" }, || {
        let mut about = format!("{dim} {} {} {} {face}", pos.0, pos.1, pos.2);
        for c in cells {
            about += &format!(" {} {} {}", c.0, c.1, c.2);
        }
        about
    }) == "no"
}

/// Water or lava is about to flow from one block into another. True if a plugin stopped it.
pub fn flowed(dim: u8, from: (i32, i32, i32), to: (i32, i32, i32)) -> bool {
    happening(FLOW, "flow", || format!("{dim} {} {} {} {} {} {}", from.0, from.1, from.2, to.0, to.1, to.2)) == "no"
}

/// A creature or an arrow (`id` and `kind`, at `at`, shot by `by`) is about to make `state` of the
/// block at `pos`. True if a plugin stopped it. (Never asked while the creatures are being worked
/// on: see `Mobs::would`.)
pub fn block_changed(shared: &Shared, (id, kind, at): (i32, &str, (f64, f64, f64)), by: Option<Uuid>, pos: (i32, i32, i32), state: u16) -> bool {
    happening(CHANGE, "change", || {
        let by = by.map_or_else(|| "-".to_owned(), |b| b.to_string());
        format!("{} {id} {kind} {:.3} {:.3} {:.3} {by} {} {} {} minecraft:{}", shared.dim, at.0, at.1, at.2, pos.0, pos.1, pos.2, shared.world.blocks().describe(state))
    }) == "no"
}

/// A player wrote on a sign: what is to stand there, which a plugin may have changed. `None` if
/// one stopped it.
pub fn sign_written(who: Uuid, pos: (i32, i32, i32), front: bool, lines: [String; 4]) -> Option<[String; 4]> {
    let answer = happening(SIGN, "sign", || format!("{who} {} {} {} {front}\n{}", pos.0, pos.1, pos.2, lines.join("\n")));
    match answer.as_str() {
        "" => Some(lines),
        "no" => None,
        // (Each line comes after a mark, so four empty ones are not taken for no answer.)
        said => {
            let mut new = said.split('\n').map(|l| l.trim_start_matches('=').to_owned());
            Some(std::array::from_fn(|_| new.next().unwrap_or_default()))
        }
    }
}

/// A player is about to pick up what lies there (an arrow, if `arrow` says which kind). True if a
/// plugin stopped it.
pub fn picked_up(who: Uuid, id: i32, stack: &[u8], at: (f64, f64, f64), arrow: Option<&str>) -> bool {
    happening(PICKUP, "pickup", || {
        let item = crate::container::item_of(stack).and_then(crate::drops::item_name).unwrap_or("air");
        format!("{who} {id} {item} {} {:.3} {:.3} {:.3} {}", crate::drops::count_of(stack), at.0, at.1, at.2, arrow.unwrap_or("-"))
    }) == "no"
}

/// An arrow or trident is about to hurt somebody or something. `by` is the entity that shot it.
/// True if a plugin stopped it.
pub fn shot(shared: &Shared, (id, kind, at): (i32, &str, (f64, f64, f64)), by: i32, victim: i32, damage: f64) -> bool {
    happening(TOUCH, "shot", || {
        // (An entity as its number, what it is (a player's own id) and where.)
        let who = |id: i32| {
            if let Some((uuid, at)) = shared.players.target_by_entity(id) {
                return format!("{id} {uuid} {:.3} {:.3} {:.3}", at.0, at.1, at.2);
            }
            let found = what_is(shared, id).unwrap_or(("-", at));
            format!("{id} {} {:.3} {:.3} {:.3}", found.0, found.1.0, found.1.1, found.1.2)
        };
        format!("{} {id} {kind} {:.3} {:.3} {:.3} {} {} {damage}", shared.dim, at.0, at.1, at.2, who(by), who(victim))
    }) == "no"
}

/// A player came down on farmland, or the like. True if a plugin stopped what comes of it.
pub fn trod(who: Uuid, pos: (i32, i32, i32)) -> bool {
    happening(INTERACT, "trod", || format!("{who} {} {} {}", pos.0, pos.1, pos.2)) == "no"
}

/// What kind of thing an entity that is no player is, and where.
fn what_is(shared: &Shared, entity: i32) -> Option<(&'static str, (f64, f64, f64))> {
    shared.mobs.what(entity).or_else(|| shared.props.seen_one(entity).map(|p| (p.kind, p.pos))).or_else(|| shared.vehicles.what(entity))
}

/// Fire is about to be lit at `pos` (`cause` as Bukkit names it), or a block there eaten by it
/// (`BURN`), by way of the fire or lava at `from`. True if a plugin stopped it.
pub fn ignited(dim: u8, cause: &str, pos: (i32, i32, i32), from: (i32, i32, i32), who: Option<Uuid>) -> bool {
    if own_stopped(FIRE, "fire", || format!("{dim} {cause} {} {} {} {} {} {} {}", pos.0, pos.1, pos.2, from.0, from.1, from.2, who.map_or_else(|| "-".to_owned(), |w| w.to_string()))) {
        return true;
    }
    if !java_listens(FIRE) {
        return false;
    }
    with(|env, host| {
        let (cause, who) = (text(env, cause)?, text(env, &who.map(|w| w.to_string()).unwrap_or_default())?);
        let about = [
            JValue::Object(&cause),
            JValue::Object(&who),
            JValue::Int(i32::from(dim)),
            JValue::Int(pos.0),
            JValue::Int(pos.1),
            JValue::Int(pos.2),
            JValue::Int(from.0),
            JValue::Int(from.1),
            JValue::Int(from.2),
        ];
        env.call_static_method(host, "ignited", "(Ljava/lang/String;Ljava/lang/String;IIIIIII)Z", &about)?.z()
    })
    .unwrap_or(false)
}

/// Something goes off and would break these blocks: which of them plugins let it (`None` for
/// all). `kind` is the entity that goes off, or nothing for a block (a bed, say).
pub fn exploding(dim: u8, kind: &str, at: (f64, f64, f64), power: f32, hit: &std::collections::BTreeSet<(i32, i32, i32)>) -> Option<std::collections::BTreeSet<(i32, i32, i32)>> {
    if hit.is_empty() || !listens(EXPLODE) {
        return None;
    }
    let cells: Vec<(i32, i32, i32)> = hit.iter().copied().collect();
    let about = || {
        let list: Vec<String> = cells.iter().map(|c| format!("{} {} {}", c.0, c.1, c.2)).collect();
        format!("{dim} {} {:.3} {:.3} {:.3} {power} {}", if kind.is_empty() { "-" } else { kind }, at.0, at.1, at.2, list.join(" "))
    };
    // (The server's own plugins let it break all of them or none.)
    if own_stopped(EXPLODE, "explode", about) {
        return Some(std::collections::BTreeSet::new());
    }
    if !java_listens(EXPLODE) {
        return None;
    }
    let row: Vec<jint> = cells.iter().flat_map(|c| [c.0, c.1, c.2]).collect();
    let kept = with(|env, host| {
        let kind = text(env, kind)?;
        let list = env.new_int_array(row.len() as i32)?;
        env.set_int_array_region(&list, 0, &row)?;
        let about = [JValue::Object(&kind), JValue::Int(i32::from(dim)), JValue::Double(at.0), JValue::Double(at.1), JValue::Double(at.2), JValue::Float(1.0 / power.max(1.0)), JValue::Object(&list)];
        let out = env.call_static_method(host, "exploding", "(Ljava/lang/String;IDDDF[I)[I", &about)?.l()?;
        if out.is_null() {
            return Ok(None);
        }
        let out = jni::objects::JIntArray::from(out);
        let mut kept = vec![0; env.get_array_length(&out)? as usize];
        env.get_int_array_region(&out, 0, &mut kept)?;
        Ok(Some(kept))
    })??;
    Some(kept.into_iter().filter_map(|i| cells.get(i as usize).copied()).collect())
}

/// A player stepped into another block.
pub fn moved(name: &str, pos: (i32, i32, i32)) {
    if !listens(MOVE) {
        return;
    }
    let Some(id) = uuid_of(name) else { return };
    with(|env, host| {
        let id = text(env, &id.to_string())?;
        env.call_static_method(host, "moved", "(Ljava/lang/String;III)V", &[JValue::Object(&id), JValue::Int(pos.0), JValue::Int(pos.1), JValue::Int(pos.2)]).map(|_| ())
    });
}

/// A player died (`died`) or came back (`respawned`).
pub fn told(name: &str, what: &str) {
    if !listens(if what == "died" { DEATH } else { RESPAWN }) {
        return;
    }
    let Some(id) = uuid_of(name) else { return };
    with(|env, host| {
        let id = text(env, &id.to_string())?;
        env.call_static_method(host, what, "(Ljava/lang/String;)V", &[JValue::Object(&id)]).map(|_| ())
    });
}

/// The plugins there are: each one's name, version and whether it is on.
/// A Java plugin as `/plugins` tells of it.
#[derive(Debug, Clone, Default)]
pub struct About {
    pub name: String,
    pub version: String,
    pub on: bool,
    pub description: String,
    pub authors: String,
    pub website: String,
}

/// The Java plugins, with what each says of itself.
pub fn details() -> Vec<About> {
    with(|env, host| {
        let all = JObjectArray::from(env.call_static_method(host, "list", "()[Ljava/lang/String;", &[])?.l()?);
        let mut out = Vec::new();
        for i in 0..env.get_array_length(&all)? {
            let one = JString::from(env.get_object_array_element(&all, i)?);
            let line = String::from(env.get_string(&one)?);
            let mut fields = line.split('\t');
            let mut parts = fields.next().unwrap_or("").rsplitn(3, ' ');
            let (on, version, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let mut next = || fields.next().unwrap_or("").to_owned();
            out.push(About { name: name.to_owned(), version: version.to_owned(), on: on == "true", description: next(), authors: next(), website: next() });
        }
        Ok(out)
    })
    .unwrap_or_default()
}

// ---- What the bridge asks of Titan (`titan.bridge.Native`) ----

fn said(env: &mut JNIEnv<'_>, value: &JString<'_>) -> String {
    env.get_string(value).map(String::from).unwrap_or_default()
}

fn act(action: Action) {
    if let Some(shared) = shared() {
        crate::plugins::apply(&shared, "java", action);
    }
}

extern "system" fn native_log<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, level: jint, line: JString<'l>) {
    let line = said(&mut env, &line);
    match level {
        2 => tracing::error!("{line}"),
        1 => tracing::warn!("{line}"),
        _ => tracing::info!("{line}"),
    }
}

extern "system" fn native_tell<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, words: JString<'l>) {
    let (player, text) = (said(&mut env, &player), said(&mut env, &words));
    act(Action::Message { player, text });
}

/// The creatures within reach of a spot, each as `id kind x y z`.
extern "system" fn native_entities<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, x: jni::sys::jdouble, y: jni::sys::jdouble, z: jni::sys::jdouble, reach: jni::sys::jdouble) -> jobjectArray {
    let lines: Vec<String> = shared().map(|s| s.mobs.nearby((x, y, z), reach.clamp(0.0, 512.0)).iter().map(|(id, kind, p)| format!("{id} {kind} {:.3} {:.3} {:.3}", p.0, p.1, p.2)).collect()).unwrap_or_default();
    strings(&mut env, &lines)
}

/// Makes a creature of a kind at a spot; its number, or -1 if there is no such kind.
extern "system" fn native_spawn_entity<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, kind: JString<'l>, x: jni::sys::jdouble, y: jni::sys::jdouble, z: jni::sys::jdouble) -> jni::sys::jint {
    let kind = said(&mut env, &kind);
    let name = kind.trim_start_matches("minecraft:");
    let Some(shared) = shared() else { return -1 };
    if crate::mobs::entity_type_of(name).is_none() {
        return -1;
    }
    let id = shared.next_entity_id();
    if shared.mobs.summon_as(&shared, name, (x, y, z), id) { id } else { -1 }
}

extern "system" fn native_remove_entity<'l>(_env: JNIEnv<'l>, _this: JObject<'l>, id: jni::sys::jint) {
    if let Some(shared) = shared() {
        shared.mobs.despawn(&shared, id);
    }
}

/// Sends one player a packet, by their name.
fn send(player: &str, packet: &(impl titan_protocol::Packet + titan_protocol::Encode)) {
    if let Some((shared, (entity, _))) = shared().and_then(|s| s.players.entity_of(player).map(|found| (s, found))) {
        shared.players.send_to(entity, crate::players::frame(packet));
    }
}

// A scoreboard a plugin keeps is shown to the players the plugin chooses, each told of it
// directly: the server's own scoreboard knows nothing of it.

/// How the number beside a line shows: as it is (-1), not at all (0), or as fixed words in its place (2).
fn write_format(out: &mut Vec<u8>, kind: i32, words: &str) {
    use titan_protocol::WriteExt;
    match kind {
        0 => {
            out.write_bool(true);
            out.write_varint(0);
        }
        2 => {
            out.write_bool(true);
            out.write_varint(2);
            titan_protocol::text::write_styled_nbt(out, words);
        }
        _ => out.write_bool(false),
    }
}

/// An objective as a plugin keeps it, with how its numbers show.
struct PluginObjective {
    name: String,
    method: u8,
    title: String,
    hearts: bool,
    format: (i32, String),
}

impl titan_protocol::Packet for PluginObjective {
    const ID: i32 = 0x6D;
}

impl titan_protocol::Encode for PluginObjective {
    fn encode(&self, out: &mut Vec<u8>) {
        use titan_protocol::WriteExt;
        out.write_string(&self.name);
        out.write_u8(self.method);
        if self.method != 1 {
            titan_protocol::text::write_styled_nbt(out, &self.title);
            out.write_varint(i32::from(self.hearts));
            write_format(out, self.format.0, &self.format.1);
        }
    }
}

/// A score as a plugin keeps it: with words of its own for the line, if it has any, and how its number shows.
struct PluginScore {
    owner: String,
    objective: String,
    value: i32,
    shown: Option<String>,
    format: (i32, String),
}

impl titan_protocol::Packet for PluginScore {
    const ID: i32 = 0x71;
}

impl titan_protocol::Encode for PluginScore {
    fn encode(&self, out: &mut Vec<u8>) {
        use titan_protocol::WriteExt;
        out.write_string(&self.owner);
        out.write_string(&self.objective);
        out.write_varint(self.value);
        out.write_bool(self.shown.is_some());
        if let Some(shown) = &self.shown {
            titan_protocol::text::write_styled_nbt(out, shown);
        }
        write_format(out, self.format.0, &self.format.1);
    }
}

/// An objective made (0), taken away (1) or changed (2) on a player's screen.
#[allow(clippy::too_many_arguments)]
extern "system" fn native_objective<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, name: JString<'l>, method: jni::sys::jint, display: JString<'l>, hearts: jboolean, format: jni::sys::jint, words: JString<'l>) {
    let (player, name, title, words) = (said(&mut env, &player), said(&mut env, &name), said(&mut env, &display), said(&mut env, &words));
    send(&player, &PluginObjective { name, method: method.clamp(0, 2) as u8, title, hearts: hearts != 0, format: (format, words) });
}

/// Where an objective shows: the player list (0), the sidebar (1), under names (2), or a team colour's sidebar (3 and up). "" clears the place.
extern "system" fn native_display<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, slot: jni::sys::jint, objective: JString<'l>) {
    let (player, objective) = (said(&mut env, &player), said(&mut env, &objective));
    send(&player, &titan_protocol::packets::play::SetDisplayObjective { slot: slot.clamp(0, 18), objective });
}

/// A score: its line's own words come after a mark (\u{1}) when it has any, as "\u{1}words".
#[allow(clippy::too_many_arguments)]
extern "system" fn native_score<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, entry: JString<'l>, objective: JString<'l>, value: jni::sys::jint, shown: JString<'l>, format: jni::sys::jint, words: JString<'l>) {
    let (player, owner, objective, shown, words) = (said(&mut env, &player), said(&mut env, &entry), said(&mut env, &objective), said(&mut env, &shown), said(&mut env, &words));
    send(&player, &PluginScore { owner, objective, value, shown: shown.strip_prefix('\u{1}').map(str::to_owned), format: (format, words) });
}

/// A score taken away: in one objective, or ("" for it) in all.
extern "system" fn native_reset_score<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, entry: JString<'l>, objective: JString<'l>) {
    let (player, owner, objective) = (said(&mut env, &player), said(&mut env, &entry), said(&mut env, &objective));
    send(&player, &titan_protocol::packets::play::ResetScore { owner, objective: (!objective.is_empty()).then_some(objective) });
}

/// A team made (0), taken away (1), changed (2), or given (3) or losing (4) members. Its
/// settings come as lines: display name, prefix, suffix, colour (0 to 15, or -1), how name tags
/// show, how members push, and its options; its members one a line.
extern "system" fn native_team<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, name: JString<'l>, method: jni::sys::jint, settings: JString<'l>, members: JString<'l>) {
    let (player, name, settings, members) = (said(&mut env, &player), said(&mut env, &name), said(&mut env, &settings), said(&mut env, &members));
    let mut lines = settings.split('\n');
    let mut word = || lines.next().unwrap_or("").to_owned();
    let (display, prefix, suffix) = (word(), word(), word());
    let mut number = || word().parse::<i32>().unwrap_or(0);
    let (color, nametag, collision, options) = (number(), number(), number(), number());
    let settings = titan_protocol::packets::play::TeamSettings { display, prefix, suffix, nametag: nametag.clamp(0, 3), collision: collision.clamp(0, 3), color: (0..=15).contains(&color).then_some(color), options: options.clamp(0, 3) as u8 };
    let players = members.split('\n').filter(|m| !m.is_empty()).map(str::to_owned).collect();
    send(&player, &titan_protocol::packets::play::SetPlayerTeam { name, method: method.clamp(0, 4) as u8, settings: Some(settings), players });
}

/// A bar across the top of a player's screen, as a plugin keeps it: shown (0, with everything
/// about it), taken away (1), or its fullness (2), title (3), look (4) or flags (5) changed.
struct Bar {
    id: Uuid,
    action: i32,
    title: String,
    progress: f32,
    color: i32,
    notches: i32,
    flags: u8,
}

impl titan_protocol::Packet for Bar {
    const ID: i32 = 0x0A;
}

impl titan_protocol::Encode for Bar {
    fn encode(&self, out: &mut Vec<u8>) {
        use titan_protocol::WriteExt;
        out.write_uuid(self.id);
        out.write_varint(self.action);
        match self.action {
            0 => {
                titan_protocol::text::write_styled_nbt(out, &self.title);
                out.write_f32(self.progress);
                out.write_varint(self.color);
                out.write_varint(self.notches);
                out.write_u8(self.flags);
            }
            2 => out.write_f32(self.progress),
            3 => titan_protocol::text::write_styled_nbt(out, &self.title),
            4 => {
                out.write_varint(self.color);
                out.write_varint(self.notches);
            }
            5 => out.write_u8(self.flags),
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
extern "system" fn native_boss_bar<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, id: JString<'l>, action: jni::sys::jint, title: JString<'l>, progress: jni::sys::jfloat, color: jni::sys::jint, notches: jni::sys::jint, flags: jni::sys::jint) {
    let (player, id, title) = (said(&mut env, &player), said(&mut env, &id), said(&mut env, &title));
    let Ok(id) = Uuid::parse_str(&id) else { return };
    send(&player, &Bar { id, action: action.clamp(0, 5), title, progress: progress.clamp(0.0, 1.0), color: color.clamp(0, 6), notches: notches.clamp(0, 4), flags: flags.clamp(0, 7) as u8 });
}

/// Words a player's game is to offer while they type in chat (a plugin's emoji, say): added
/// to those it has (0), taken from them (1), or in their place (2).
struct ChatCompletions {
    action: i32,
    words: Vec<String>,
}

impl titan_protocol::Packet for ChatCompletions {
    const ID: i32 = 0x18;
}

impl titan_protocol::Encode for ChatCompletions {
    fn encode(&self, out: &mut Vec<u8>) {
        use titan_protocol::WriteExt;
        out.write_varint(self.action);
        out.write_varint(self.words.len() as i32);
        for word in &self.words {
            out.write_string(word);
        }
    }
}

extern "system" fn native_chat_completions<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, action: jni::sys::jint, words: JString<'l>) {
    let (player, words) = (said(&mut env, &player), said(&mut env, &words));
    let Some(shared) = shared() else { return };
    let Some((entity, _)) = shared.players.entity_of(&player) else { return };
    let words: Vec<String> = words.split('\n').filter(|w| !w.is_empty()).map(str::to_owned).collect();
    shared.players.send_to(entity, crate::players::frame(&ChatCompletions { action: action.clamp(0, 2), words }));
}

/// Text as a plugin wrote it, whole: its colours, what shows when the pointer rests on it, what
/// a click does, a player's head. It comes as the JSON the game's text is written in.
extern "system" fn native_tell_rich<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, json: JString<'l>) {
    let (player, json) = (said(&mut env, &player), said(&mut env, &json));
    let Some(shared) = shared() else { return };
    let Some((entity, _)) = shared.players.entity_of(&player) else { return };
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&json) else { return };
    // (A list of parts holds things of one kind: bare words among them are made parts like the rest.)
    fn even(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Array(all) => {
                let mixed = all.iter().any(serde_json::Value::is_object);
                for one in all.iter_mut() {
                    if mixed && !one.is_object() {
                        let words = one.as_str().map_or_else(|| one.to_string(), str::to_owned);
                        *one = serde_json::json!({ "text": words });
                    }
                    even(one);
                }
            }
            serde_json::Value::Object(all) => all.values_mut().for_each(even),
            _ => {}
        }
    }
    even(&mut value);
    let nbt = crate::nbt::write_network(&crate::script::from_json(&value));
    shared.players.send_to(entity, crate::players::frame(&titan_protocol::packets::play::SystemChatNbt { nbt, overlay: false }));
}

extern "system" fn native_broadcast<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, words: JString<'l>) {
    act(Action::Broadcast(said(&mut env, &words)));
}

extern "system" fn native_kick<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, reason: JString<'l>) {
    let (player, reason) = (said(&mut env, &player), said(&mut env, &reason));
    act(Action::Kick { player, reason });
}

/// A player's permissions changed: the commands they may use are sent to them afresh.
extern "system" fn native_refresh<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>) {
    let player = said(&mut env, &player);
    if let Some(shared) = shared() {
        crate::commands::send_permissions(&shared, &player);
    }
}

extern "system" fn native_command<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, line: JString<'l>) {
    act(Action::Command(said(&mut env, &line)));
}

extern "system" fn native_command_as<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, line: JString<'l>) {
    let (player, line) = (said(&mut env, &player), said(&mut env, &line));
    act(Action::Command(format!("execute as {player} at {player} run {line}")));
}

extern "system" fn native_online<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>) -> jobjectArray {
    let lines: Vec<String> = shared().map(|s| s.players.names().into_iter().filter_map(|n| s.players.uuid_of(&n).map(|(id, name)| format!("{name} {id}"))).collect()).unwrap_or_default();
    let Ok(array) = env.new_object_array(lines.len() as i32, "java/lang/String", JObject::null()) else { return std::ptr::null_mut() };
    for (i, line) in lines.iter().enumerate() {
        if let Ok(one) = env.new_string(line) {
            let _ = env.set_object_array_element(&array, i as i32, one);
        }
    }
    array.into_raw()
}

extern "system" fn native_is_op<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>) -> jboolean {
    u8::from(crate::access::is_op(&said(&mut env, &player)))
}

extern "system" fn native_state<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>) -> jdoubleArray {
    let name = said(&mut env, &player);
    let Some(shared) = shared() else { return std::ptr::null_mut() };
    let Some((_, at)) = shared.players.position_of(&name) else { return std::ptr::null_mut() };
    let view = shared.players.plugin_view(&name);
    let (yaw, pitch, health, food, mode, dim) = view.as_ref().map_or((0.0, 0.0, 20.0, 20.0, 0.0, 0.0), |v| (f64::from(v.yaw), f64::from(v.pitch), f64::from(v.health), f64::from(v.food), f64::from(v.game_mode), f64::from(v.dim)));
    // (And which hotbar slot is in hand.)
    let held = view.and_then(|v| shared.players.held_key(v.uuid)).map_or(0.0, |key| f64::from(key.saturating_sub(36)));
    let Ok(array) = env.new_double_array(10) else { return std::ptr::null_mut() };
    let _ = env.set_double_array_region(&array, 0, &[at.0, at.1, at.2, yaw, pitch, health, food, mode, dim, held]);
    array.into_raw()
}

/// The server as one of its dimensions has it (0 the overworld, 1 the nether, 2 the end).
fn world_of(dim: jint) -> Option<Arc<Shared>> {
    shared().map(|s| s.dimension(dim.clamp(0, 2) as u8))
}

/// The block at a place, its chunk read or made if it must be: plugins count on it, as when they
/// look for a safe place to stand far from everyone.
fn looked_at(shared: &Shared, x: i32, y: i32, z: i32) -> Option<u16> {
    shared.world.block_at_resident(x, y, z).or_else(|| shared.world.block_at(x, y, z))
}

extern "system" fn native_block<'l>(env: JNIEnv<'l>, _this: JObject<'l>, dim: jint, x: jint, y: jint, z: jint) -> jni::sys::jstring {
    let name = world_of(dim).and_then(|s| looked_at(&s, x, y, z).map(|state| format!("minecraft:{}", s.world.blocks().name_of(state))));
    name.and_then(|n| env.new_string(n).ok()).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

extern "system" fn native_set_block<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, dim: jint, x: jint, y: jint, z: jint, block: JString<'l>) {
    let state = said(&mut env, &block);
    if let Some(there) = world_of(dim) {
        crate::plugins::apply(&there, "java", Action::SetBlock { pos: (x, y, z), state });
    }
}

/// A player sent to a spot in a dimension.
extern "system" fn native_travel<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, dim: jint, x: jdouble, y: jdouble, z: jdouble) {
    let player = said(&mut env, &player);
    act(Action::Travel { player, dim: dim.clamp(0, 2) as u8, to: (x, y, z) });
}

/// A player let fly (or no longer), and put in the air or on their feet.
extern "system" fn native_flight<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, may: jboolean, flying: jboolean) {
    let name = said(&mut env, &player);
    if let Some((shared, (id, _))) = shared().and_then(|s| s.players.uuid_of(&name).map(|found| (s, found))) {
        shared.players.grant_flight(id, may != 0, flying != 0);
    }
}

extern "system" fn native_set_game_mode<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, mode: jint) {
    let player = said(&mut env, &player);
    if (0..=3).contains(&mode) {
        act(Action::GameMode { player, mode });
    }
}

extern "system" fn native_give<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, item: JString<'l>, count: jint) {
    let (player, item) = (said(&mut env, &player), said(&mut env, &item));
    act(Action::Give { player, item, count });
}

extern "system" fn native_action_bar<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, words: JString<'l>) {
    let (player, text) = (said(&mut env, &player), said(&mut env, &words));
    act(Action::Hotbar { player, text });
}

#[allow(clippy::too_many_arguments)]
extern "system" fn native_title<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, title: JString<'l>, subtitle: JString<'l>, fade_in: jint, stay: jint, fade_out: jint) {
    let (player, title, subtitle) = (said(&mut env, &player), said(&mut env, &title), said(&mut env, &subtitle));
    act(Action::Title { player, title, subtitle, times: (fade_in, stay, fade_out) });
}

extern "system" fn native_sound<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, sound: JString<'l>, volume: jfloat, pitch: jfloat) {
    let (player, sound) = (said(&mut env, &player), said(&mut env, &sound));
    act(Action::Sound { player, sound: sound.trim_start_matches("minecraft:").to_owned(), volume, pitch });
}

extern "system" fn native_particle<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, name: JString<'l>, x: jdouble, y: jdouble, z: jdouble, count: jint) {
    let name = said(&mut env, &name);
    act(Action::Particle { name: name.trim_start_matches("minecraft:").to_owned(), pos: (x, y, z), count });
}

extern "system" fn native_inventory<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>) -> jobjectArray {
    let name = said(&mut env, &player);
    let mut lines = Vec::new();
    if let Some((shared, (uuid, _))) = shared().and_then(|s| s.players.uuid_of(&name).map(|id| (s, id))) {
        for index in 0..=40 {
            let Some(raw) = crate::players::window_key(index).and_then(|key| shared.players.slot_of(uuid, key)) else { continue };
            if let Some(stack) = looks::stack_text(&raw) {
                lines.push(format!("{index} {stack}"));
            }
        }
    }
    let Ok(array) = env.new_object_array(lines.len() as i32, "java/lang/String", JObject::null()) else { return std::ptr::null_mut() };
    for (i, line) in lines.iter().enumerate() {
        if let Ok(one) = env.new_string(line) {
            let _ = env.set_object_array_element(&array, i as i32, one);
        }
    }
    array.into_raw()
}

extern "system" fn native_set_slot<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, slot: jint, item: JString<'l>, count: jint) {
    let (player, item) = (said(&mut env, &player), said(&mut env, &item));
    // (A stack in full, or an item's name.)
    if item.starts_with('{') {
        if let (Some((shared, (uuid, _))), Some(key)) = (shared().and_then(|s| s.players.uuid_of(&player).map(|found| (s, found))), crate::players::window_key(slot)) {
            shared.players.set_slot(uuid, key, looks::stack_of(&item));
        }
        return;
    }
    act(Action::SetSlot { player, index: slot, item, count });
}

fn strings<'l>(env: &mut JNIEnv<'l>, lines: &[String]) -> jobjectArray {
    let Ok(array) = env.new_object_array(lines.len() as i32, "java/lang/String", JObject::null()) else { return std::ptr::null_mut() };
    for (i, line) in lines.iter().enumerate() {
        if let Ok(one) = env.new_string(line) {
            let _ = env.set_object_array_element(&array, i as i32, &one);
            let _ = env.delete_local_ref(one);
        }
    }
    array.into_raw()
}

extern "system" fn native_names<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, kind: JString<'l>) -> jobjectArray {
    let lines: Vec<String> = match said(&mut env, &kind).as_str() {
        "block" => crate::anvil::States::get().names().map(|n| format!("minecraft:{n}")).collect(),
        "item" => (0..).map_while(crate::drops::item_name).map(|n| format!("minecraft:{n}")).collect(),
        _ => Vec::new(),
    };
    strings(&mut env, &lines)
}

/// The menus Java plugins have made, by number: what lies in each slot, as the game writes a stack.
static MENUS: Mutex<Option<HashMap<i64, Vec<Vec<u8>>>>> = Mutex::new(None);

fn menus<R>(with: impl FnOnce(&mut HashMap<i64, Vec<Vec<u8>>>) -> R) -> R {
    with(MENUS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// What is in a plugin's menu, if there is one of that number.
pub fn menu_stacks(menu: i64) -> Option<Vec<Vec<u8>>> {
    menus(|all| all.get(&menu).cloned())
}

/// What a player's clicks left in a plugin's menu: kept, and the plugin told of each slot that
/// changed. False, with nothing kept, if it is not as it `was` when the click was worked out.
pub fn menu_put(menu: i64, was: &[Vec<u8>], stacks: Vec<Vec<u8>>) -> bool {
    let changed: Option<Vec<(usize, Vec<u8>)>> = menus(|all| {
        let old = all.get_mut(&menu).filter(|old| old.as_slice() == was)?;
        let changed = stacks.iter().enumerate().filter(|(i, s)| old.get(*i) != Some(*s)).map(|(i, s)| (i, s.clone())).collect();
        *old = stacks;
        Some(changed)
    });
    let Some(changed) = changed else { return false };
    for (slot, raw) in changed {
        let item = looks::stack_text(&raw).unwrap_or_default();
        let count = crate::drops::count_of(&raw) as i32;
        with(|env, host| {
            let item = text(env, &item)?;
            env.call_static_method(host, "menuChanged", "(JIILjava/lang/String;)V", &[JValue::Long(menu), JValue::Int(slot as i32), JValue::Int(count), JValue::Object(&item)]).map(|_| ())
        });
    }
    true
}

/// A player clicked in a plugin's menu; true if the plugin would have nothing come of it.
pub fn menu_click(name: &str, menu: i64, slot: i32, button: i32, mode: i32) -> bool {
    let Some(id) = uuid_of(name) else { return true };
    with(|env, host| {
        let id = text(env, &id.to_string())?;
        env.call_static_method(host, "menuClicked", "(Ljava/lang/String;JIII)Z", &[JValue::Object(&id), JValue::Long(menu), JValue::Int(slot), JValue::Int(button), JValue::Int(mode)])?.z()
    })
    .unwrap_or(true)
}

/// The same of a drag across several slots, with commas between them.
pub fn menu_drag(name: &str, menu: i64, one_each: bool, slots: &str) -> bool {
    let Some(id) = uuid_of(name) else { return true };
    with(|env, host| {
        let (id, slots) = (text(env, &id.to_string())?, text(env, slots)?);
        env.call_static_method(host, "menuDragged", "(Ljava/lang/String;JZLjava/lang/String;)Z", &[JValue::Object(&id), JValue::Long(menu), JValue::Bool(one_each.into()), JValue::Object(&slots)])?.z()
    })
    .unwrap_or(true)
}

/// A player closed a plugin's menu.
pub fn menu_closed(name: &str, menu: i64) {
    let Some(id) = uuid_of(name) else { return };
    with(|env, host| {
        let id = text(env, &id.to_string())?;
        env.call_static_method(host, "menuClosed", "(Ljava/lang/String;J)V", &[JValue::Object(&id), JValue::Long(menu)]).map(|_| ())
    });
}

/// A stack as the game writes it, from an item's name, how many, and its components as JSON ("" for none).
fn stack_from(item: &str, count: i32, components: &str) -> Vec<u8> {
    let Some(id) = crate::drops::item_named(item.trim_start_matches("minecraft:")).filter(|_| count > 0) else { return vec![0] };
    let mut stack = crate::menu::Stack::from_raw(&crate::drops::stack_of(id, count.clamp(1, 99) as u32));
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(components) {
        stack.data = crate::components::from_nbt(Some(&crate::script::from_json(&json)));
    }
    stack.to_raw()
}

extern "system" fn native_menu_make<'l>(_env: JNIEnv<'l>, _this: JObject<'l>, menu: jni::sys::jlong, slots: jni::sys::jint) {
    menus(|all| all.insert(menu, vec![vec![0]; slots.clamp(1, 54) as usize]));
}

extern "system" fn native_menu_set<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, menu: jni::sys::jlong, slot: jni::sys::jint, item: JString<'l>, count: jni::sys::jint, components: JString<'l>) {
    let (item, components) = (said(&mut env, &item), said(&mut env, &components));
    let stack = if item.starts_with('{') { looks::stack_of(&item) } else { stack_from(&item, count, &components) };
    menus(|all| {
        if let Some(place) = all.get_mut(&menu).and_then(|m| usize::try_from(slot).ok().and_then(|i| m.get_mut(i))) {
            *place = stack;
        }
    });
}

/// Words as the game's packets have them, from JSON.
pub fn words_from(json: &str) -> Vec<u8> {
    let json = serde_json::from_str::<serde_json::Value>(json).unwrap_or_else(|_| json.into());
    crate::nbt::write_network(&crate::script::from_json(&json))
}

extern "system" fn native_menu_drop<'l>(_env: JNIEnv<'l>, _this: JObject<'l>, menu: jni::sys::jlong) {
    menus(|all| all.remove(&menu));
}

extern "system" fn native_menu_open<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, menu: jni::sys::jlong, screen: jni::sys::jint, title: JString<'l>) {
    let (name, title) = (said(&mut env, &player), said(&mut env, &title));
    if let Some((shared, (id, _))) = shared().and_then(|s| s.players.uuid_of(&name).map(|found| (s, found))) {
        shared.players.ask_menu(id, Some((menu, screen, words_from(&title))));
    }
}

extern "system" fn native_menu_close<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>) {
    let name = said(&mut env, &player);
    if let Some((shared, (id, _))) = shared().and_then(|s| s.players.uuid_of(&name).map(|found| (s, found))) {
        shared.players.ask_menu(id, None);
    }
}

/// The kind of thing a tag is of, by the name the game's data has it under.
fn tag_kind(kind: &str) -> Option<&'static str> {
    ["block", "item", "entity_type", "fluid"].into_iter().find(|k| *k == kind)
}

/// What is in one of the game's tags (or a data pack's), by full name: `block`, `minecraft:logs`.
extern "system" fn native_tag<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, kind: JString<'l>, name: JString<'l>) -> jobjectArray {
    let (kind, name) = (said(&mut env, &kind), said(&mut env, &name));
    let lines: Vec<String> = tag_kind(&kind)
        .zip(shared())
        .and_then(|(kind, shared)| shared.script.packs().tag(kind, &name))
        .unwrap_or_default()
        .into_iter()
        .map(|n| if n.contains(':') { n } else { format!("minecraft:{n}") })
        .collect();
    strings(&mut env, &lines)
}

/// The names of the game's tags of a kind.
extern "system" fn native_tag_names<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, kind: JString<'l>) -> jobjectArray {
    let kind = said(&mut env, &kind);
    let mut lines = Vec::new();
    let mut inside = false;
    for line in include_str!("../data/tags.txt").lines() {
        if let Some(section) = line.strip_prefix('[') {
            inside = section.trim_end_matches(']') == kind;
        } else if inside {
            lines.extend(line.split(' ').next().map(|name| format!("minecraft:{name}")));
        }
    }
    strings(&mut env, &lines)
}

/// Who is on one of the server's lists: `ops`, `banned`, `banned-ips` or `whitelist`.
extern "system" fn native_listed<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, list: JString<'l>) -> jobjectArray {
    let lines = match said(&mut env, &list).as_str() {
        "ops" => crate::access::names_on(crate::access::List::Ops),
        "banned" => crate::access::names_on(crate::access::List::Banned),
        "banned-ips" => crate::access::names_on(crate::access::List::BannedIps),
        "whitelist" => crate::access::names_on(crate::access::List::Whitelist),
        _ => Vec::new(),
    };
    strings(&mut env, &lines)
}

extern "system" fn native_feed<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, nutrition: jni::sys::jint) {
    let name = said(&mut env, &player);
    if let Some((shared, (id, _))) = shared().and_then(|s| s.players.uuid_of(&name).map(|found| (s, found))) {
        shared.players.feed(id, nutrition, nutrition as f32 * 0.25);
    }
}

extern "system" fn native_ignite<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, seconds: jni::sys::jint) {
    let name = said(&mut env, &player);
    if let Some((shared, (id, _))) = shared().and_then(|s| s.players.uuid_of(&name).map(|found| (s, found))) {
        shared.players.ignite(id, seconds.max(0) as u32);
    }
}

extern "system" fn native_block_properties<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, block: JString<'l>) -> jobjectArray {
    let name = said(&mut env, &block);
    let lines: Vec<String> = crate::anvil::States::get().properties(name.trim_start_matches("minecraft:")).iter().map(|(key, values)| format!("{key}={}", values.join(","))).collect();
    strings(&mut env, &lines)
}

extern "system" fn native_default_state<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, block: JString<'l>) -> jni::sys::jstring {
    let name = said(&mut env, &block);
    let bare = name.trim_start_matches("minecraft:");
    let state = shared().and_then(|s| s.world.blocks().state_of(bare).map(|state| format!("minecraft:{}", s.world.blocks().describe(state)))).unwrap_or(name);
    env.new_string(state).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

extern "system" fn native_block_state<'l>(env: JNIEnv<'l>, _this: JObject<'l>, dim: jint, x: jint, y: jint, z: jint) -> jni::sys::jstring {
    let state = world_of(dim).and_then(|s| looked_at(&s, x, y, z).map(|state| format!("minecraft:{}", s.world.blocks().describe(state))));
    state.and_then(|n| env.new_string(n).ok()).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

extern "system" fn native_state_at<'l>(_env: JNIEnv<'l>, _this: JObject<'l>, dim: jint, x: jint, y: jint, z: jint) -> jint {
    world_of(dim).and_then(|s| looked_at(&s, x, y, z)).map_or(-1, jint::from)
}

extern "system" fn native_state_text<'l>(env: JNIEnv<'l>, _this: JObject<'l>, state: jint) -> jni::sys::jstring {
    let text = shared().zip(u16::try_from(state).ok()).map_or_else(|| "minecraft:air".to_owned(), |(s, state)| format!("minecraft:{}", s.world.blocks().describe(state)));
    env.new_string(text).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

extern "system" fn native_time<'l>(_env: JNIEnv<'l>, _this: JObject<'l>) -> jni::sys::jlong {
    shared().map_or(0, |s| s.day_time())
}

extern "system" fn native_teleport<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, x: jdouble, y: jdouble, z: jdouble, _yaw: jfloat, _pitch: jfloat) {
    let player = said(&mut env, &player);
    act(Action::Teleport { player, to: (x, y, z) });
}

extern "system" fn native_register<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, name: JString<'l>, description: JString<'l>, plugin: JString<'l>) {
    let (name, description, plugin) = (said(&mut env, &name).to_ascii_lowercase(), said(&mut env, &description), said(&mut env, &plugin));
    let mut commands = COMMANDS.lock().unwrap_or_else(|e| e.into_inner());
    if !name.is_empty() && !commands.iter().any(|(n, ..)| *n == name) {
        commands.push((name, description, plugin));
    }
}

extern "system" fn native_setting<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, name: JString<'l>) -> jni::sys::jstring {
    let name = said(&mut env, &name);
    let value = shared().map_or_else(String::new, |s| match name.as_str() {
        // (What the server would say of somebody coming or going, in its own words.)
        joined if joined.starts_with("joined:") => crate::lang::tr_with("player_joined", &[("name", &joined[7..])]),
        left if left.starts_with("left:") => crate::lang::tr_with("player_left", &[("name", &left[5..])]),
        "minecraft" => titan_protocol::GAME_VERSION.to_owned(),
        "data_version" => crate::anvil::DATA_VERSION.to_string(),
        "protocol" => titan_protocol::PROTOCOL_VERSION.to_string(),
        "version" => crate::updates::version().to_owned(),
        "motd" => s.live.motd().to_string(),
        "max_players" => s.players.max().to_string(),
        "port" => s.config.port.to_string(),
        "online_mode" => s.config.online_mode.to_string(),
        "view_distance" => s.live.view_distance().to_string(),
        "simulation_distance" => s.live.simulation_distance().to_string(),
        "hardcore" => s.config.hardcore.to_string(),
        "allow_flight" => s.live.allow_flight().to_string(),
        "default_gamemode" => s.config.default_gamemode.clone(),
        // Where each dimension's files are kept.
        "world_dir" => s.config.world_dir.display().to_string(),
        "world_dir_1" => crate::state::dimension_dir(&s.config.world_dir, crate::layout::NETHER).display().to_string(),
        "world_dir_2" => crate::state::dimension_dir(&s.config.world_dir, crate::layout::END).display().to_string(),
        "spawn_protection" => s.live.spawn_protection().to_string(),
        _ => String::new(),
    });
    env.new_string(value).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

/// A plugin asks something of the server, or has it do something small, by name: the one door
/// for what has no native of its own. `a` and `b` are what the asking is about.
extern "system" fn native_ask<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, what: JString<'l>, a: JString<'l>, b: JString<'l>) -> jni::sys::jstring {
    let (what, a, b) = (said(&mut env, &what), said(&mut env, &a), said(&mut env, &b));
    let answer = shared().and_then(|s| asked(&s, &what, &a, &b)).unwrap_or_default();
    env.new_string(answer).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

/// Java has a packet, or something else, to say of a connection (see `wire`).
extern "system" fn native_wire<'l>(env: JNIEnv<'l>, _this: JObject<'l>, id: jint, what: jint, data: jni::objects::JByteArray<'l>) {
    use crate::wire::{Heard, heard};
    let bytes = || if data.is_null() { Vec::new() } else { env.convert_byte_array(&data).unwrap_or_default() };
    heard(id, match what {
        0 => Heard::ToClient(bytes()),
        1 => Heard::ToServer(bytes()),
        2 => Heard::Read,
        3 => Heard::Written,
        _ => Heard::Closed,
    });
}

/// A connection is opened that plugins are to know of.
pub fn wire_opened(id: i32, peer: std::net::SocketAddr) {
    let told = with(|env, host| {
        let address = text(env, &peer.ip().to_string())?;
        env.call_static_method(host, "wireOpened", "(ILjava/lang/String;I)V", &[JValue::Int(id), JValue::Object(&address), JValue::Int(i32::from(peer.port()))])?;
        Ok(())
    });
    if told.is_none() {
        crate::wire::heard(id, crate::wire::Heard::Closed);
    }
}

/// A packet the player's game sent goes through the plugins' handlers.
pub fn wire_read(id: i32, packet: &[u8]) {
    wire_packet("wireRead", id, packet);
}

/// A packet for the player's game goes through the plugins' handlers.
pub fn wire_write(id: i32, packet: &[u8]) {
    wire_packet("wireWrite", id, packet);
}

fn wire_packet(how: &str, id: i32, packet: &[u8]) {
    let told = with(|env, host| {
        let bytes = env.byte_array_from_slice(packet)?;
        env.call_static_method(host, how, "(I[B)V", &[JValue::Int(id), JValue::Object(&bytes)])?;
        Ok(())
    });
    if told.is_none() {
        crate::wire::heard(id, crate::wire::Heard::Closed);
    }
}

pub fn wire_over(id: i32) {
    with(|env, host| env.call_static_method(host, "wireOver", "(I)V", &[JValue::Int(id)]).map(|_| ()));
}

/// The same door for the server's own plugins, as far as it is open to them.
pub fn asked_by_own(s: &Arc<Shared>, what: &str, a: &str, b: &str) -> Option<String> {
    if !looks::OPEN.contains(&what) {
        return None;
    }
    asked(s, what, a, b)
}

fn asked(s: &Arc<Shared>, what: &str, a: &str, b: &str) -> Option<String> {
    // A place: "dim x y z".
    let place = |text: &str| -> Option<(Arc<Shared>, i32, i32, i32)> {
        let n: Vec<i32> = text.split(' ').filter_map(|w| w.parse().ok()).collect();
        Some((s.dimension((*n.first()?).clamp(0, 2) as u8), *n.get(1)?, *n.get(2)?, *n.get(3)?))
    };
    Some(match what {
        // Everything there is to listen for: its name, and what is said of it.
        "events" => crate::happen::list().map(|(name, about)| format!("{name} {about}\n")).collect(),
        "hears" => {
            crate::happen::java_hears(a);
            String::new()
        }
        // Whether connections go by way of plugins from now on.
        "wired" => {
            crate::wire::want(a == "1");
            String::new()
        }
        // A player's number among the entities.
        "entity_id" => s.players.entity_of(a)?.0.to_string(),
        "address" => s.players.address_of(a)?,
        "more" => s.players.plugin_more(a)?,
        // How far a player has fallen is set (to nothing, so that a landing does not hurt).
        "fell" => {
            s.players.plugin_fell(a, b.parse().unwrap_or(0.0));
            String::new()
        }
        // What a kind of block is like: whether it stands in the way, is air, and gives way to what is placed on it (1 or 0 each).
        "block_is" => {
            let bare = a.trim_start_matches("minecraft:");
            let state = s.world.blocks().state_of(bare)?;
            format!("{} {} {}", u8::from(!crate::physics::boxes_of(state).is_empty()), u8::from(s.world.blocks().is_air(state)), u8::from(crate::building::replaceable(bare)))
        }
        // A sound stopped for a player: its name ("" for every sound).
        "stop_sound" => {
            s.players.send_to(s.players.entity_of(a)?.0, crate::players::frame(&titan_protocol::packets::play::StopSound { source: None, name: (!b.is_empty()).then(|| b.to_owned()) }));
            String::new()
        }
        // An effect the game shows and sounds by itself: its number, where, and what goes with it.
        "effect" => {
            let w: Vec<&str> = b.split(' ').collect();
            let n = |i: usize| w.get(i).and_then(|v| v.parse::<i32>().ok());
            if let (Some(event), Some(x), Some(y), Some(z)) = (n(0), n(1), n(2), n(3)) {
                let data = n(4).or_else(|| s.world.blocks().state_of(w.get(4)?).map(i32::from)).unwrap_or(0);
                s.players.send_to(s.players.entity_of(a)?.0, crate::players::frame(&titan_protocol::packets::play::LevelEvent { event, pos: (x, y, z), data }));
            }
            String::new()
        }
        "push" => {
            let (w, x, y, z) = place(a)?;
            let state = w.world.block_at(x, y, z)?;
            let extended = w.world.blocks().property(state, "extended") == Some("true");
            let push = if extended { crate::redstone::Push::Stays } else { crate::redstone::push_of(&w, state) };
            match push {
                crate::redstone::Push::Moves => "MOVE",
                crate::redstone::Push::Stays => "BLOCK",
                crate::redstone::Push::Breaks => "BREAK",
                crate::redstone::Push::PushedOnly => "PUSH_ONLY",
            }
            .to_owned()
        }
        "alive" => {
            let id = a.parse().unwrap_or(-1);
            u8::from((0..3).any(|dim| world_of(dim).is_some_and(|w| w.mobs.position_of(id).is_some()))).to_string()
        }
        "tps" => s.stats.tps(std::time::Duration::from_secs(60)).to_string(),
        "ticks" => s.stats.last_ticks(100).iter().map(|took| format!("{took} ")).collect(),
        "mspt" => s.stats.tick_times(std::time::Duration::from_secs(10)).map_or(0.0, |t| t.average).to_string(),
        "seed" => (s.world.seed() as i64).to_string(),
        "spawn" => {
            let at = s.players.spawn();
            format!("{} {} {}", at.0, at.1, at.2)
        }
        "difficulty" => s.rules.difficulty_name().to_owned(),
        "rule" => s.rules.get(a.trim_start_matches("minecraft:"))?,
        // 0 clear, 1 rain, 2 thunder.
        "weather" => s.skies.meant().to_string(),
        "day_time" => s.day_time().to_string(),
        "full_time" => s.clock_total(crate::clock::OVERWORLD).to_string(),
        // The sky's light and the blocks' at a place, as "sky block" (only for land in memory).
        "light" => {
            let (world, x, y, z) = place(a)?;
            let (sky, block) = world.world.light_resident(x, y, z)?;
            format!("{sky} {block}")
        }
        "biome" => {
            let (world, x, y, z) = place(a)?;
            if !world.world.is_resident(x >> 4, z >> 4) {
                return None;
            }
            world.world.biome_at(x, y, z)
        }
        // The chunks in memory of a dimension, as "x z" a line.
        "chunks" => {
            let world = s.dimension(a.parse::<u8>().unwrap_or(0).min(2));
            let players: Vec<(f64, f64, f64)> = world.players.targets().into_iter().map(|t| t.1).collect();
            world.world.chunks_near(&players, world.live.simulation_distance() as i32).iter().map(|(x, z)| format!("{x} {z}\n")).collect()
        }
        // (Sent through `s`, not `send`, which knows the server only while Java runs.)
        // The words over and under the list of players, for one player: header, a line break, footer.
        "tab" => {
            let (header, footer) = b.split_once('\u{0}').unwrap_or((b, ""));
            s.players.send_to(s.players.entity_of(a)?.0, crate::players::frame(&titan_protocol::packets::play::TabList { header: header.to_owned(), footer: footer.to_owned() }));
            String::new()
        }
        // A plugin message to a player's game: the channel, a line break, and the bytes in hex.
        "payload" => {
            let (channel, hex) = b.split_once('\u{0}')?;
            let data: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
            s.players.send_to(s.players.entity_of(a)?.0, crate::players::frame(&titan_protocol::packets::play::PluginMessage { channel: channel.to_owned(), data }));
            String::new()
        }
        _ => return looks::asked(s, what, a, b),
    })
}

/// A plugin message came from a player's game: the Java plugins that listen on its channel are told.
pub fn plugin_message(name: &str, channel: &str, data: &[u8]) {
    if !running() {
        return;
    }
    let Some(id) = uuid_of(name) else { return };
    let on = match channel {
        "minecraft:register" => Some(true),
        "minecraft:unregister" => Some(false),
        _ => None,
    };
    if let (Some(on), true) = (on, listens(heard::CHANNEL_CHANGED)) {
        for one in String::from_utf8_lossy(data).split('\0').filter(|s| !s.is_empty()) {
            heard::channel_changed(id, one, on);
        }
    }
    if heard::plugin_told(id, channel, data) {
        return;
    }
    with(|env, host| {
        let (name, channel) = (text(env, &id.to_string())?, text(env, channel)?);
        let bytes = env.byte_array_from_slice(data)?;
        env.call_static_method(host, "pluginMessage", "(Ljava/lang/String;Ljava/lang/String;[B)V", &[JValue::Object(&name), JValue::Object(&channel), JValue::Object(&bytes)])?;
        Ok(())
    });
}

fn natives() -> Vec<NativeMethod> {
    let one = |name: &str, sig: &str, at: *mut std::ffi::c_void| NativeMethod { name: name.into(), sig: sig.into(), fn_ptr: at };
    const S: &str = "Ljava/lang/String;";
    vec![
        one("log", &format!("(I{S})V"), native_log as *mut _),
        one("tell", &format!("({S}{S})V"), native_tell as *mut _),
        one("broadcast", &format!("({S})V"), native_broadcast as *mut _),
        one("kick", &format!("({S}{S})V"), native_kick as *mut _),
        one("tellRich", &format!("({S}{S})V"), native_tell_rich as *mut _),
        one("entities", &format!("(DDDD)[{S}"), native_entities as *mut _),
        one("spawnEntity", &format!("({S}DDD)I"), native_spawn_entity as *mut _),
        one("removeEntity", "(I)V", native_remove_entity as *mut _),
        one("objective", &format!("({S}{S}I{S}ZI{S})V"), native_objective as *mut _),
        one("display", &format!("({S}I{S})V"), native_display as *mut _),
        one("score", &format!("({S}{S}{S}I{S}I{S})V"), native_score as *mut _),
        one("resetScore", &format!("({S}{S}{S})V"), native_reset_score as *mut _),
        one("team", &format!("({S}{S}I{S}{S})V"), native_team as *mut _),
        one("bossBar", &format!("({S}{S}I{S}FIII)V"), native_boss_bar as *mut _),
        one("chatCompletions", &format!("({S}I{S})V"), native_chat_completions as *mut _),
        one("listening", "(J)V", native_listening as *mut _),
        one("refreshCommands", &format!("({S})V"), native_refresh as *mut _),
        one("command", &format!("({S})V"), native_command as *mut _),
        one("commandAs", &format!("({S}{S})V"), native_command_as as *mut _),
        one("online", &format!("()[{S}"), native_online as *mut _),
        one("isOp", &format!("({S})Z"), native_is_op as *mut _),
        one("state", &format!("({S})[D"), native_state as *mut _),
        one("block", &format!("(IIII){S}"), native_block as *mut _),
        one("stateAt", "(IIII)I", native_state_at as *mut _),
        one("stateText", &format!("(I){S}"), native_state_text as *mut _),
        one("setBlock", &format!("(IIII{S})V"), native_set_block as *mut _),
        one("travel", &format!("({S}IDDD)V"), native_travel as *mut _),
        one("flight", &format!("({S}ZZ)V"), native_flight as *mut _),
        one("setGameMode", &format!("({S}I)V"), native_set_game_mode as *mut _),
        one("give", &format!("({S}{S}I)V"), native_give as *mut _),
        one("actionBar", &format!("({S}{S})V"), native_action_bar as *mut _),
        one("title", &format!("({S}{S}{S}III)V"), native_title as *mut _),
        one("sound", &format!("({S}{S}FF)V"), native_sound as *mut _),
        one("particle", &format!("({S}DDDI)V"), native_particle as *mut _),
        one("inventory", &format!("({S})[{S}"), native_inventory as *mut _),
        one("setSlot", &format!("({S}I{S}I)V"), native_set_slot as *mut _),
        one("names", &format!("({S})[{S}"), native_names as *mut _),
        one("menuMake", "(JI)V", native_menu_make as *mut _),
        one("menuSet", &format!("(JI{S}I{S})V"), native_menu_set as *mut _),
        one("menuDrop", "(J)V", native_menu_drop as *mut _),
        one("menuOpen", &format!("({S}JI{S})V"), native_menu_open as *mut _),
        one("menuClose", &format!("({S})V"), native_menu_close as *mut _),
        one("tag", &format!("({S}{S})[{S}"), native_tag as *mut _),
        one("tagNames", &format!("({S})[{S}"), native_tag_names as *mut _),
        one("listed", &format!("({S})[{S}"), native_listed as *mut _),
        one("feed", &format!("({S}I)V"), native_feed as *mut _),
        one("ignite", &format!("({S}I)V"), native_ignite as *mut _),
        one("blockProperties", &format!("({S})[{S}"), native_block_properties as *mut _),
        one("defaultState", &format!("({S}){S}"), native_default_state as *mut _),
        one("blockState", &format!("(IIII){S}"), native_block_state as *mut _),
        one("time", "()J", native_time as *mut _),
        one("teleport", &format!("({S}DDDFF)V"), native_teleport as *mut _),
        one("registerCommand", &format!("({S}{S}{S})V"), native_register as *mut _),
        one("setting", &format!("({S}){S}"), native_setting as *mut _),
        one("ask", &format!("({S}{S}{S}){S}"), native_ask as *mut _),
        one("wire", "(II[B)V", native_wire as *mut _),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_libraries_are_listed_whole() {
        let mut names = Vec::new();
        for line in LIBRARIES.lines() {
            let parts: Vec<&str> = line.split(' ').collect();
            assert_eq!(parts.len(), 3, "{line}");
            assert!(parts[0].len() == 64 && parts[0].bytes().all(|b| b.is_ascii_hexdigit()), "a SHA-256: {line}");
            assert!(parts[1].parse::<u64>().is_ok_and(|n| n > 0) && parts[2].ends_with(".jar") && !parts[2].contains(".."), "{line}");
            names.push(parts[2].rsplit('/').next().unwrap());
        }
        assert!(names.iter().any(|n| n.starts_with("paper-api-")) && names.iter().any(|n| n.starts_with("adventure-api-")));
        // The bridge is a jar (a zip) holding the class Titan starts.
        assert!(BRIDGE.starts_with(b"PK") && BRIDGE.windows(b"titan/bridge/Host.class".len()).any(|w| w == b"titan/bridge/Host.class"));
    }

    #[test]
    fn nothing_is_asked_of_java_while_it_is_off() {
        assert!(!running());
        assert_eq!(chat("Nobody", "hello"), Some("hello".to_owned()));
        assert!(!command("Nobody", "hello") && details().is_empty());
        tick();
        stop();
    }

    #[test]
    fn new_java_events_let_things_pass_when_java_is_off() {
        assert!(!heard::plugin_told(Uuid::nil(), "minecraft:register", &[1, 2]));
        assert_eq!(heard::command_typed("", "help"), Some("help".to_owned()));
        heard::channel_changed(Uuid::nil(), "titan:msg", true);
        heard::server_loaded(2);
    }
}
