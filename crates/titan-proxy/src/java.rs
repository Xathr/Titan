//! Velocity plugins: `.jar` files in the proxy's `plugins` folder, run by a Java started
//! inside the proxy when `java_plugins` is on. A small bridge (in `java/`, built into the
//! proxy) stands between them and the proxy: it gives plugins the Velocity API, and asks
//! the proxy for what they want through the calls registered here.
//!
//! Java is found as on the server (`java_home`, then `JAVA_HOME`, then the `java` a terminal
//! runs) and must be version 25 or newer, which the Velocity API is built for. The API and
//! the libraries it stands on are fetched once into `libraries`, each checked against the
//! checksum listed in `data/java_libraries.txt`.

#[path = "../../titan-server/src/java/archive.rs"]
mod archive;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use jni::objects::{GlobalRef, JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::{jboolean, jint, jobjectArray};
use jni::{InitArgsBuilder, JNIEnv, JNIVersion, JavaVM, NativeMethod};

use titan_protocol::packets::login::Property;

use crate::state::{Control, Proxy};
use crate::{error, info, warn};

/// The bridge, built from `java/src` (see `java/README.md`).
const BRIDGE: &[u8] = include_bytes!("../java/titan-proxy-bridge.jar");
/// What Velocity plugins are written against: a checksum, a size and a path in the repository, a line each.
const LIBRARIES: &str = include_str!("../data/java_libraries.txt");
const REPOSITORY: &str = "https://repo.papermc.io/repository/maven-public/";
const JAVA_NEEDED: u32 = 25;

struct Java {
    vm: JavaVM,
    host: GlobalRef,
}

static JAVA: OnceLock<Java> = OnceLock::new();
static PROXY: Mutex<Weak<Proxy>> = Mutex::new(Weak::new());
/// The commands Velocity plugins have added: each one's name and whose it is.
static COMMANDS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn proxy() -> Option<Arc<Proxy>> {
    PROXY.lock().unwrap_or_else(|e| e.into_inner()).upgrade()
}

pub fn running() -> bool {
    JAVA.get().is_some()
}

/// The commands Velocity plugins have added, each with the plugin it is of.
pub fn commands() -> Vec<(String, String)> {
    COMMANDS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Starts Java and the Velocity plugins in `dir`, if the settings say to and there are any.
pub fn start(proxy: &Arc<Proxy>, dir: &Path) {
    let config = proxy.config();
    if !config.java_plugins || running() {
        return;
    }
    let any = std::fs::read_dir(dir).is_ok_and(|all| all.flatten().any(|f| f.path().extension().is_some_and(|e| e == "jar")));
    if !any {
        return;
    }
    *PROXY.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(proxy);
    match launch(&config, dir) {
        Ok(java) => {
            let _ = JAVA.set(java);
            let count = with(|env, host| env.call_static_method(host, "count", "()I", &[])?.i()).unwrap_or(0);
            info!("Velocity plugins: {count} running");
        }
        Err(why) => error!("Velocity plugins could not be started: {why}"),
    }
}

fn launch(config: &crate::config::Config, dir: &Path) -> Result<Java, String> {
    let home = java_home(&config.java_home)?;
    let library = ["bin/server/jvm.dll", "lib/server/libjvm.so", "lib/server/libjvm.dylib"]
        .iter()
        .map(|rel| home.join(rel))
        .find(|p| p.exists())
        .ok_or_else(|| format!("{} holds no Java runtime (no jvm.dll or libjvm)", home.display()))?;
    let jars = libraries(Path::new("libraries"))?;
    let path = jars.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join(if cfg!(windows) { ";" } else { ":" });
    let mut args = InitArgsBuilder::new()
        .version(JNIVersion::V8)
        .option(format!("-Djava.class.path={path}"))
        // The proxy answers Ctrl+C itself; Java is to leave the signals alone.
        .option("-Xrs")
        .option(format!("-Xmx{}m", config.java_memory_mb.max(64)))
        .option("-Djava.awt.headless=true")
        .option("-Dfile.encoding=UTF-8")
        .option("--enable-native-access=ALL-UNNAMED");
    // Little memory and a quick start, as on the server.
    for option in archive::LEAN {
        args = args.option(*option);
    }
    let known = archive::Launch { home: &home, path: &path, jars: &jars, plugins: dir, lean: archive::LEAN, owner: &config.java_options };
    for option in archive::options(&known, Path::new("libraries"), "velocity-classes") {
        args = args.option(option);
    }
    // The owner's own come last, and so win.
    for option in config.java_options.split_whitespace() {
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
        let native = match env.find_class("titan/proxy/Native") {
            Ok(class) => class,
            Err(e) => return Err(told(&mut env, e)),
        };
        if let Err(e) = register_natives(&mut env, &native) {
            return Err(told(&mut env, e));
        }
        let host = match env.find_class("titan/proxy/Host") {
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

/// Where the Java to run is installed, and that it is new enough.
fn java_home(named: &str) -> Result<PathBuf, String> {
    let program = |home: &Path| home.join("bin").join(if cfg!(windows) { "java.exe" } else { "java" });
    let from = if !named.is_empty() { Some(PathBuf::from(named)) } else { std::env::var_os("JAVA_HOME").map(PathBuf::from).filter(|h| program(h).exists()) };
    let asked = from.as_deref().map_or_else(|| PathBuf::from("java"), program);
    let out = std::process::Command::new(&asked)
        .args(["-XshowSettings:properties", "-version"])
        .output()
        .map_err(|_| format!("no Java was found (looked for {}). Install Java {JAVA_NEEDED} or newer, or set java_home in titan-proxy.toml", asked.display()))?;
    let text = String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    let property = |key: &str| text.lines().find_map(|l| l.trim().strip_prefix(key)?.trim().strip_prefix('=').map(|v| v.trim().to_owned()));
    let home = property("java.home").ok_or("Java did not say where it is installed")?;
    let version: u32 = property("java.specification.version").and_then(|v| v.parse().ok()).unwrap_or(0);
    if version < JAVA_NEEDED {
        return Err(format!("the Java at {home} is version {version}, and Velocity plugins need Java {JAVA_NEEDED} or newer. Install it, or set java_home in titan-proxy.toml"));
    }
    Ok(PathBuf::from(home))
}

fn say(what: &str) {
    info!("{what}");
}

/// How long a file is and when it was written.
fn stamp(file: &Path) -> Option<String> {
    let about = std::fs::metadata(file).ok()?;
    let when = about.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(format!("{} {} {}", file.file_name()?.to_string_lossy(), about.len(), when.as_nanos()))
}

/// The files Java is started with, in `dir`: the bridge (written afresh, since it goes with
/// this build of the proxy) and the libraries, fetched the first time and checked every time.
fn libraries(dir: &Path) -> Result<Vec<PathBuf>, String> {
    use sha2::Digest;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let bridge = dir.join("titan-proxy-bridge.jar");
    if std::fs::read(&bridge).ok().as_deref() != Some(BRIDGE) {
        std::fs::write(&bridge, BRIDGE).map_err(|e| format!("{}: {e}", bridge.display()))?;
    }
    let mut all = vec![bridge];
    let mut fetched = 0;
    for line in LIBRARIES.lines() {
        let mut parts = line.split(' ');
        let (Some(hash), Some(_size), Some(rel)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let file = dir.join(rel.rsplit('/').next().unwrap_or(rel));
        let right = |bytes: &[u8]| sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>() == hash;
        if !std::fs::read(&file).is_ok_and(|bytes| right(&bytes)) {
            if fetched == 0 {
                info!("Fetching what Velocity plugins are written against into {} (once, about 8 MB)", dir.display());
            }
            let bytes = fetch(&format!("{REPOSITORY}{rel}"))?;
            if !right(&bytes) {
                return Err(format!("{rel} did not arrive as it should (its checksum is wrong)"));
            }
            std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
            fetched += 1;
        }
        all.push(file);
    }
    Ok(all)
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(120)).build();
    let mut bytes = Vec::new();
    agent.get(url).call().map_err(|e| format!("{url}: {e}"))?.into_reader().take(64 << 20).read_to_end(&mut bytes).map_err(|e| format!("{url}: {e}"))?;
    Ok(bytes)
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
            String::new()
        }
    }
}

/// Calls into the bridge on whatever thread asks, if Java runs.
fn with<R>(call: impl FnOnce(&mut JNIEnv<'_>, &JClass<'_>) -> jni::errors::Result<R>) -> Option<R> {
    let java = JAVA.get()?;
    let mut env = java.vm.attach_current_thread_as_daemon().ok()?;
    let host: &JClass<'_> = java.host.as_obj().into();
    let made = env.with_local_frame(32, |env| -> jni::errors::Result<Result<R, (jni::errors::Error, String)>> { Ok(call(env, host).map_err(|e| (e, describe(env)))) });
    match made {
        Ok(Ok(value)) => Some(value),
        Err(e) => {
            error!("A call into the Velocity plugins failed: {e}");
            None
        }
        Ok(Err((e, why))) => {
            error!("A call into the Velocity plugins failed: {}", if why.is_empty() { e.to_string() } else { why });
            None
        }
    }
}

fn id_of(proxy: &Proxy, name: &str) -> Option<String> {
    proxy.find(name).map(|p| p.identity.uuid.to_string())
}

pub fn stop() {
    with(|env, host| env.call_static_method(host, "stop", "()V", &[]).map(|_| ()));
}

/// A player came in. `Some` with the reason if a Velocity plugin would not have them.
pub fn joined(proxy: &Proxy, name: &str) -> Option<String> {
    let id = id_of(proxy, name).filter(|_| running())?;
    with(|env, host| {
        let (name, id) = (env.new_string(name)?, env.new_string(id)?);
        let refused = env.call_static_method(host, "joined", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&name), JValue::Object(&id)])?.l()?;
        if refused.is_null() {
            return Ok(None);
        }
        Ok(Some(String::from(env.get_string(&JString::from(refused))?)))
    })
    .flatten()
}

/// The signature of the bridge's profile call, which only a bridge built with it has.
const PROFILE_SIG: &str = "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)[Ljava/lang/String;";

/// Where the bridge was built with the profile call. The bridge is used as it is shipped,
/// so a proxy newer than its bridge must leave the question be rather than fail.
static BRIDGE_HAS_PROFILE: OnceLock<bool> = OnceLock::new();

fn bridge_has_profile() -> bool {
    with(|env, host| {
        let found = env.get_static_method_id(host, "profile", PROFILE_SIG).is_ok();
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        Ok(found)
    })
    .unwrap_or(false)
}

/// A property as one line for Java: `name=value`, and `|signature` after it when signed.
fn property_line(name: &str, value: &str, signature: Option<&str>) -> String {
    match signature {
        Some(signature) => format!("{name}={value}|{signature}"),
        None => format!("{name}={value}"),
    }
}

/// What plugins make of a player's profile as they come in (Velocity's
/// `GameProfileRequestEvent`, which a skin plugin uses): the name, id and properties to go on
/// with. `None` when no plugin listens, when Java is not running, or when the bridge shipped
/// with the proxy has no such call.
pub fn profile(name: &str, uuid: uuid::Uuid, properties: &[Property], from: &str, online: bool) -> Option<(String, uuid::Uuid, Vec<Property>)> {
    if !running() || !*BRIDGE_HAS_PROFILE.get_or_init(bridge_has_profile) {
        return None;
    }
    let lines: Vec<String> = properties.iter().map(|one| property_line(&one.name, &one.value, one.signature.as_deref())).collect();
    let lines = lines.join("\n");
    with(|env, host| {
        let (name, id, from, props) = (env.new_string(name)?, env.new_string(uuid.to_string())?, env.new_string(from)?, env.new_string(lines)?);
        let given = env
            .call_static_method(
                host,
                "profile",
                PROFILE_SIG,
                &[JValue::Object(&name), JValue::Object(&id), JValue::Object(&props), JValue::Object(&from), JValue::Bool(u8::from(online))],
            )?
            .l()?;
        if given.is_null() {
            return Ok(None);
        }
        let made = JObjectArray::from(given);
        let mut said = Vec::new();
        for i in 0..env.get_array_length(&made)? {
            let one = JString::from(env.get_object_array_element(&made, i)?);
            said.push(String::from(env.get_string(&one)?));
            let _ = env.delete_local_ref(one);
        }
        let mut words = said.into_iter();
        let Some((made_name, made_id)) = words.next().zip(words.next()) else { return Ok(None) };
        let Ok(made_id) = uuid::Uuid::parse_str(&made_id) else { return Ok(None) };
        let made_properties = words
            .filter_map(|line| {
                let (name, rest) = line.split_once('=')?;
                if name.is_empty() {
                    return None;
                }
                let (value, signature) = match rest.split_once('|') {
                    Some((value, signature)) => (value, Some(signature.to_owned())),
                    None => (rest, None),
                };
                Some(Property { name: name.to_owned(), value: value.to_owned(), signature })
            })
            .collect();
        Ok(Some((made_name, made_id, made_properties)))
    })
    .flatten()
}

/// The proxy's entry in the server list as Velocity plugins would have it (the JSON the game
/// reads, in and out); `None` to leave it as it is.
pub fn ping(status: &str, from: &str) -> Option<String> {
    if !running() {
        return None;
    }
    with(|env, host| {
        let (status, from) = (env.new_string(status)?, env.new_string(from)?);
        let made = env.call_static_method(host, "ping", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&status), JValue::Object(&from)])?.l()?;
        if made.is_null() {
            return Ok(None);
        }
        Ok(Some(String::from(env.get_string(&JString::from(made))?)))
    })
    .flatten()
}

/// A player went (told by their id, since by now the proxy no longer has them by name).
pub fn left(uuid: uuid::Uuid) {
    if !running() {
        return;
    }
    with(|env, host| {
        let id = env.new_string(uuid.to_string())?;
        env.call_static_method(host, "left", "(Ljava/lang/String;)V", &[JValue::Object(&id)]).map(|_| ())
    });
}

pub fn switched(proxy: &Proxy, name: &str, from: &str, to: &str) {
    let Some(id) = id_of(proxy, name).filter(|_| running()) else { return };
    with(|env, host| {
        let (id, from, to) = (env.new_string(id)?, env.new_string(from)?, env.new_string(to)?);
        env.call_static_method(host, "switched", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&id), JValue::Object(&from), JValue::Object(&to)]).map(|_| ())
    });
}

/// A command typed by a player (or, with no name, at the console): true if a Velocity plugin took it.
pub fn command(proxy: &Proxy, name: &str, line: &str) -> bool {
    if !running() {
        return false;
    }
    let id = if name.is_empty() { String::new() } else { id_of(proxy, name).unwrap_or_default() };
    if !name.is_empty() && id.is_empty() {
        return false;
    }
    with(|env, host| {
        let (id, line) = (env.new_string(id)?, env.new_string(line)?);
        env.call_static_method(host, "command", "(Ljava/lang/String;Ljava/lang/String;)Z", &[JValue::Object(&id), JValue::Object(&line)])?.z()
    })
    .unwrap_or(false)
}

/// Whether a command is one a Velocity plugin added.
pub fn owns(command: &str) -> bool {
    let command = command.to_ascii_lowercase();
    COMMANDS.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(name, _)| *name == command)
}

/// What a Velocity plugin offers for the word being typed of one of its commands (`line` has no slash before it).
pub fn complete(proxy: &Proxy, name: &str, line: &str) -> Vec<String> {
    let Some(id) = id_of(proxy, name).filter(|_| running()) else { return Vec::new() };
    with(|env, host| {
        let (id, line) = (env.new_string(id)?, env.new_string(line)?);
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

/// The Velocity plugins: each one's name, version and whether it runs.
pub fn list() -> Vec<(String, String, bool)> {
    with(|env, host| {
        let all = JObjectArray::from(env.call_static_method(host, "list", "()[Ljava/lang/String;", &[])?.l()?);
        let mut out = Vec::new();
        for i in 0..env.get_array_length(&all)? {
            let one = JString::from(env.get_object_array_element(&all, i)?);
            let line = String::from(env.get_string(&one)?);
            let mut words = line.split('\t').next().unwrap_or("").split(' ');
            let (name, version, on) = (words.next().unwrap_or(""), words.next().unwrap_or(""), words.next().unwrap_or(""));
            out.push((name.replace('_', " "), version.to_owned(), on == "true"));
        }
        Ok(out)
    })
    .unwrap_or_default()
}

fn said(env: &mut JNIEnv<'_>, text: &JString<'_>) -> String {
    env.get_string(text).map(String::from).unwrap_or_default()
}

fn strings(env: &mut JNIEnv<'_>, lines: &[String]) -> jobjectArray {
    let Ok(array) = env.new_object_array(lines.len() as i32, "java/lang/String", JObject::null()) else { return std::ptr::null_mut() };
    for (i, line) in lines.iter().enumerate() {
        if let Ok(one) = env.new_string(line) {
            let _ = env.set_object_array_element(&array, i as i32, &one);
            let _ = env.delete_local_ref(one);
        }
    }
    array.into_raw()
}

extern "system" fn native_log<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, level: jint, line: JString<'l>) {
    let line = said(&mut env, &line);
    match level {
        2 => error!("{line}"),
        1 => warn!("{line}"),
        _ => info!("{line}"),
    }
}

extern "system" fn native_tell<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, text: JString<'l>) {
    let (player, text) = (said(&mut env, &player), said(&mut env, &text));
    if let Some(player) = proxy().and_then(|p| p.find(&player)) {
        player.ask(Control::Chat(text));
    }
}

extern "system" fn native_kick<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, reason: JString<'l>) {
    let (player, reason) = (said(&mut env, &player), said(&mut env, &reason));
    if let Some(player) = proxy().and_then(|p| p.find(&player)) {
        player.ask(Control::Kick(reason));
    }
}

extern "system" fn native_send<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, server: JString<'l>) -> jboolean {
    let (player, server) = (said(&mut env, &player), said(&mut env, &server));
    let Some(proxy) = proxy() else { return 0 };
    let config = proxy.config();
    match (proxy.find(&player), config.place_named(&server)) {
        (Some(player), Some(place)) => u8::from(player.ask(Control::Connect(place.clone()))),
        _ => 0,
    }
}

extern "system" fn native_command<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, line: JString<'l>) {
    let line = said(&mut env, &line);
    if let Some(proxy) = proxy() {
        crate::console_command(&proxy, &line);
    }
}

/// A plugin message from a Velocity plugin, passing through the player to the server
/// they are on (Velocity's `PluginMessageEvent` in the other direction).
extern "system" fn native_message<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>, channel: JString<'l>, data: jni::objects::JByteArray<'l>) {
    let (player, channel) = (said(&mut env, &player), said(&mut env, &channel));
    let len = env.get_array_length(&data).unwrap_or(0);
    let mut raw = vec![0i8; len as usize];
    if len > 0 && env.get_byte_array_region(&data, 0, &mut raw).is_err() {
        return;
    }
    let bytes = raw.into_iter().map(|b| b as u8).collect();
    if let Some(player) = proxy().and_then(|p| p.find(&player)) {
        player.ask(Control::ToServer(channel, bytes));
    }
}

extern "system" fn native_online<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>) -> jobjectArray {
    let lines: Vec<String> = proxy()
        .map(|p| {
            p.everyone()
                .iter()
                .map(|one| {
                    let on = one.server();
                    // What they are known by beyond their name and id follows, after a tab, so a
                    // bridge built before it simply reads the five words it knows.
                    let carried: String = one.identity.properties.iter().map(|one| format!("\t{}", property_line(&one.name, &one.value, one.signature.as_deref()))).collect();
                    format!("{} {} {} {} {}{carried}", one.identity.name, one.identity.uuid, if on.is_empty() { "-" } else { &on }, one.identity.addr, one.identity.protocol)
                })
                .collect()
        })
        .unwrap_or_default();
    strings(&mut env, &lines)
}

extern "system" fn native_servers<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>) -> jobjectArray {
    let lines: Vec<String> = proxy().map(|p| p.config().servers.iter().map(|(name, address)| format!("{name} {address}")).collect()).unwrap_or_default();
    strings(&mut env, &lines)
}

extern "system" fn native_register<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, name: JString<'l>, plugin: JString<'l>) {
    let (name, plugin) = (said(&mut env, &name).to_ascii_lowercase(), said(&mut env, &plugin));
    let mut commands = COMMANDS.lock().unwrap_or_else(|e| e.into_inner());
    if !name.is_empty() && !commands.iter().any(|(n, _)| *n == name) {
        commands.push((name, plugin));
    }
}

extern "system" fn native_is_admin<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, player: JString<'l>) -> jboolean {
    let name = said(&mut env, &player);
    let Some(proxy) = proxy() else { return 0 };
    u8::from(proxy.find(&name).is_some_and(|p| proxy.config().is_admin(&name, p.identity.uuid)))
}

extern "system" fn native_setting<'l>(mut env: JNIEnv<'l>, _this: JObject<'l>, name: JString<'l>) -> jni::sys::jstring {
    let name = said(&mut env, &name);
    let value = proxy().map_or_else(String::new, |p| {
        let config = p.config();
        match name.as_str() {
            "version" => env!("CARGO_PKG_VERSION").to_owned(),
            "bind" => config.bind.clone(),
            "motd" => config.motd.clone(),
            "max_players" => config.max_players.to_string(),
            "online_mode" => config.online_mode.to_string(),
            // Velocity's `RegisteredServer.ping()` reads the last status a server answered with.
            _ => match name.strip_prefix("ping:") {
                Some(server) => crate::backend::cached_ping(&p, server).unwrap_or_default(),
                None => String::new(),
            },
        }
    });
    env.new_string(value).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

fn natives() -> Vec<NativeMethod> {
    const S: &str = "Ljava/lang/String;";
    let one = |name: &str, sig: &str, at: *mut std::ffi::c_void| NativeMethod { name: name.into(), sig: sig.into(), fn_ptr: at };
    vec![
        one("log", &format!("(I{S})V"), native_log as *mut _),
        one("tell", &format!("({S}{S})V"), native_tell as *mut _),
        one("kick", &format!("({S}{S})V"), native_kick as *mut _),
        one("send", &format!("({S}{S})Z"), native_send as *mut _),
        one("command", &format!("({S})V"), native_command as *mut _),
        one("message", &format!("({S}{S}[B)V"), native_message as *mut _),
        one("online", &format!("()[{S}"), native_online as *mut _),
        one("servers", &format!("()[{S}"), native_servers as *mut _),
        one("registerCommand", &format!("({S}{S})V"), native_register as *mut _),
        one("isAdmin", &format!("({S})Z"), native_is_admin as *mut _),
        one("setting", &format!("({S}){S}"), native_setting as *mut _),
    ]
}

/// Registers only the natives the bridge being used declares. A bridge built before a
/// method was added lacks it, and `register_native_methods` would fail on the whole set
/// if asked for one that is not there.
fn register_natives(env: &mut JNIEnv<'_>, class: &JClass<'_>) -> jni::errors::Result<()> {
    let known: Vec<NativeMethod> = natives()
        .into_iter()
        .filter(|one| {
            let name = unsafe { std::ffi::CStr::from_ptr(one.name.as_ptr()) }.to_str().unwrap_or("");
            let sig = unsafe { std::ffi::CStr::from_ptr(one.sig.as_ptr()) }.to_str().unwrap_or("");
            let there = env.get_method_id(class, name, sig).is_ok();
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            there
        })
        .collect();
    env.register_native_methods(class, &known)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_libraries_are_listed_whole() {
        let mut names = std::collections::HashSet::new();
        for line in LIBRARIES.lines() {
            let parts: Vec<&str> = line.split(' ').collect();
            assert_eq!(parts.len(), 3, "{line}");
            assert!(parts[0].len() == 64 && parts[0].bytes().all(|b| b.is_ascii_hexdigit()), "a SHA-256: {line}");
            assert!(parts[1].parse::<u64>().is_ok_and(|n| n > 0) && parts[2].ends_with(".jar") && !parts[2].contains(".."), "{line}");
            assert!(names.insert(parts[2].rsplit('/').next().unwrap()), "listed once: {line}");
        }
        assert!(LIBRARIES.contains("velocity-api") && BRIDGE.starts_with(b"PK"));
    }

    #[test]
    fn nothing_is_asked_of_java_while_it_is_off() {
        assert!(!running() && list().is_empty() && commands().is_empty());
        assert!(profile("Amy", uuid::Uuid::nil(), &[], "127.0.0.1:25565", false).is_none());
        left(uuid::Uuid::nil());
        stop();
    }

    #[test]
    fn native_methods_have_distinct_names_and_descriptors() {
        let all = natives();
        let mut names = std::collections::HashSet::new();
        for one in &all {
            let name = one.name.to_str().unwrap();
            let sig = one.sig.to_str().unwrap();
            assert!(names.insert(name), "declared once: {name}");
            assert!(sig.starts_with('(') && sig.rsplit_once(')').is_some_and(|(_, ret)| !ret.is_empty()), "{name}: {sig}");
            assert!(!one.fn_ptr.is_null(), "{name}");
        }
        assert!(all.iter().any(|one| one.name.to_str().unwrap() == "message" && one.sig.to_str().unwrap() == "(Ljava/lang/String;Ljava/lang/String;[B)V"));
    }
}
