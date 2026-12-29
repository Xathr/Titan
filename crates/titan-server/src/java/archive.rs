//! What Java knows of the classes it has loaded, kept in a file from one start to the next.
//!
//! Java reads, checks and lays out each class afresh every time it starts, in memory of its
//! own: with three common plugins that is some ten thousand classes, 40 MB and a good part of the
//! work of starting. It can write all that to a file instead (a class data archive) and map
//! the file the next time, which takes hardly any memory of its own.
//!
//! The first start after the plugins (or Java, or the options) change notes which classes are
//! used; the next one makes the archive from that before Java is started, which takes some
//! seconds; those after it only use it. Java checks each class against the archive, so
//! an archive that does not fit costs nothing but the good of it. (The proxy has this file too.)

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How Java is set to take little memory and start quickly. Measured with WorldEdit loaded,
/// these take Java's share from about 160 MB to 80 and a third off the work of starting.
pub(super) const LEAN: &[&str] = &[
    // One simple collector, with no threads of its own.
    "-XX:+UseSerialGC",
    // The quick compiler only: the thorough one costs seconds of work and tens of megabytes
    // for speed that plugins which wait on events seldom need.
    "-XX:TieredStopAtLevel=1",
    // Start small, and hand memory back once it is no longer used.
    "-Xms8m",
    "-XX:MinHeapFreeRatio=5",
    "-XX:MaxHeapFreeRatio=15",
    // A small nursery: by default it is a third of the heap, held whether used or not. Measured
    // with three plugins, this takes 8 MB off and costs nothing in starting.
    "-XX:NewSize=2m",
    "-XX:MaxNewSize=6m",
    "-Xss512k",
    "-XX:ReservedCodeCacheSize=48m",
    "-XX:-UsePerfData",
    // Smaller objects (Java 25 and newer; an older or other Java passes over what it does not know).
    "-XX:+IgnoreUnrecognizedVMOptions",
    "-XX:+UseCompactObjectHeaders",
    // What Java maps from its archives of classes (see `archive`) stays where it was made for, and so
    // unchanged and shared; moved elsewhere, as it would be otherwise, all of it is rewritten.
    "-XX:+UnlockDiagnosticVMOptions",
    "-XX:ArchiveRelocationMode=0",
    // What is only kept in case it is wanted again goes when Java next clears up.
    "-XX:SoftRefLRUPolicyMSPerMB=0",
];

/// How long Java may take over making an archive.
const PATIENCE: Duration = Duration::from_secs(120);

/// What Java is started with.
pub(super) struct Launch<'a> {
    pub home: &'a Path,
    /// The class path, as Java is given it.
    pub path: &'a str,
    pub jars: &'a [PathBuf],
    pub plugins: &'a Path,
    /// Titan's own options, and the owner's.
    pub lean: &'a [&'a str],
    pub owner: &'a str,
}

struct Files {
    archive: PathBuf,
    /// The classes noted, and where jars found inside plugins are put while an archive is made.
    list: PathBuf,
    nested: PathBuf,
    /// What the archive, or the list, was made for.
    made: PathBuf,
    noted: PathBuf,
}

/// The options that have Java use its archive (the files `name`-something in `dir`), or note what
/// is to go in one.
pub(super) fn options(launch: &Launch<'_>, dir: &Path, name: &str) -> Vec<String> {
    // (An owner who sets up archives themselves is left to it.)
    if ["-Xshare", "SharedArchiveFile", "AOTCache", "AOTMode", "DumpLoadedClassList"].iter().any(|o| launch.owner.contains(o)) {
        return Vec::new();
    }
    let at = |end: &str| dir.join(format!("{name}{end}"));
    let files = Files { archive: at(".jsa"), list: at(".txt"), nested: at("-nested"), made: at(".key"), noted: at(".noted") };
    let key = key(launch);
    let is = |file: &Path, what: &str| std::fs::read_to_string(file).is_ok_and(|k| k == what);
    // (It may not be made to work here: then it is not tried again until something changes.)
    if is(&files.made, &format!("no {key}")) {
        return Vec::new();
    }
    let using = vec![format!("-XX:SharedArchiveFile={}", files.archive.display()), "-Xlog:cds*=off".to_owned()];
    if files.archive.exists() && is(&files.made, &key) {
        return using;
    }
    let _ = std::fs::remove_file(&files.archive);
    let _ = std::fs::remove_file(&files.made);
    if files.list.exists() && is(&files.noted, &key) {
        super::say("Getting the plugins' Java classes ready, so that they take less memory (once after plugins change, a few seconds)");
        let made = make(launch, &files);
        for file in [&files.list, &files.noted] {
            let _ = std::fs::remove_file(file);
        }
        let _ = std::fs::remove_dir_all(&files.nested);
        return match made {
            Ok(()) => {
                let _ = std::fs::write(&files.made, &key);
                using
            }
            Err(why) => {
                super::say(&format!("They could not be, and Java does without: {why}"));
                let _ = std::fs::remove_file(&files.archive);
                let _ = std::fs::write(&files.made, format!("no {key}"));
                Vec::new()
            }
        };
    }
    let _ = std::fs::remove_file(&files.list);
    match std::fs::write(&files.noted, &key) {
        Ok(()) => vec![format!("-XX:DumpLoadedClassList={}", files.list.display())],
        Err(_) => Vec::new(),
    }
}

/// What an archive is good for: this Java, these options, these libraries and plugins.
fn key(launch: &Launch<'_>) -> String {
    use sha2::Digest;
    let mut all = sha2::Sha256::new();
    let mut add = |text: &str| {
        all.update(text.as_bytes());
        all.update([0]);
    };
    add(&launch.home.to_string_lossy());
    add(&std::fs::read_to_string(launch.home.join("release")).unwrap_or_default());
    add(launch.path);
    add(&launch.lean.join(" "));
    add(launch.owner);
    let mut jars = launch.jars.to_vec();
    jars.extend(plugin_jars(launch.plugins));
    for jar in jars {
        add(&super::stamp(&jar).unwrap_or_default());
    }
    all.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn plugin_jars(dir: &Path) -> Vec<PathBuf> {
    let mut jars: Vec<PathBuf> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jar")).collect()).unwrap_or_default();
    jars.sort();
    jars
}

/// Has Java make the archive from the classes noted.
fn make(launch: &Launch<'_>, files: &Files) -> Result<(), String> {
    let text = std::fs::read_to_string(&files.list).map_err(|e| e.to_string())?;
    let here = std::env::current_dir().map_err(|e| e.to_string())?;
    let list = settled(&text, &here, launch.plugins, &files.nested);
    std::fs::write(&files.list, list).map_err(|e| e.to_string())?;
    let program = launch.home.join("bin").join(if cfg!(windows) { "java.exe" } else { "java" });
    let mut java = std::process::Command::new(program);
    java.args(["-Xshare:dump", "-Xmx512m", "-XX:+IgnoreUnrecognizedVMOptions", "-Xlog:disable"]);
    // (Only with this collector is part of Java's own heap archived too; the archive suits any.)
    if !launch.owner.contains("GC") {
        java.arg("-XX:+UseG1GC");
    }
    java.args(launch.lean.iter().filter(|o| o.contains("CompactObjectHeaders"))).args(launch.owner.split_whitespace().filter(|o| !o.starts_with("-Xm") && !o.starts_with("-Xlog")));
    java.arg("--enable-native-access=ALL-UNNAMED").arg(format!("-XX:SharedClassListFile={}", files.list.display())).arg(format!("-XX:SharedArchiveFile={}", files.archive.display())).args(["-cp", launch.path]);
    for name in ["JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS"] {
        java.env_remove(name);
    }
    let null = std::process::Stdio::null;
    let mut java = java.stdin(null()).stdout(null()).stderr(null()).spawn().map_err(|e| e.to_string())?;
    let until = Instant::now() + PATIENCE;
    loop {
        match java.try_wait().map_err(|e| e.to_string())? {
            Some(how) if how.success() && files.archive.exists() => return Ok(()),
            Some(how) => return Err(format!("Java stopped with {how}")),
            None if Instant::now() > until => {
                let _ = java.kill();
                let _ = java.wait();
                return Err("Java took too long".to_owned());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// The list of classes as Java noted it, with each jar named so that it will be found: from the
/// server's folder on (Java reads no name with a space in it), and jars that were inside another and put
/// somewhere for a while (LuckPerms does so) taken out again.
fn settled(text: &str, here: &Path, plugins: &Path, nested: &Path) -> String {
    let mut out = String::with_capacity(text.len());
    let mut places: HashMap<&str, Option<String>> = HashMap::new();
    let mut inner: Option<Vec<(PathBuf, String)>> = None;
    // (A line cut short, by the server being killed, is left out.)
    let whole = text.rfind('\n').map_or("", |end| &text[..end]);
    for line in whole.lines() {
        let Some((class, source)) = line.split_once(" source: ") else {
            out.push_str(line);
            out.push('\n');
            continue;
        };
        let place = places.entry(source).or_insert_with(|| {
            let name = line.split(' ').next().unwrap_or("");
            found(source, here).or_else(|| {
                let inner = inner.get_or_insert_with(|| unpacked(plugins, nested));
                let entry = format!("{name}.class");
                inner.iter().find(|(_, names)| names.contains(&entry)).and_then(|(file, _)| plain(file, here))
            })
        });
        if let Some(place) = place {
            out.push_str(class);
            out.push_str(" source: ");
            out.push_str(place);
            out.push('\n');
        }
    }
    out
}

/// Where a jar Java named is, from the server's folder, if it is still there.
fn found(source: &str, here: &Path) -> Option<String> {
    let source = source.strip_prefix("file:").unwrap_or(source);
    // (`/C:/...` on Windows, as in a web address.)
    let source = if cfg!(windows) { source.trim_start_matches('/') } else { source };
    let spaced = source.replace("%20", " ");
    [source, &spaced].into_iter().map(Path::new).find(|p| p.is_file()).and_then(|p| plain(p, here))
}

/// A path as Java can read it in the list: from the server's folder, with no space in it.
fn plain(path: &Path, here: &Path) -> Option<String> {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
    let full = real(path);
    let short = full.strip_prefix(real(here)).unwrap_or(&full).to_string_lossy().replace('\\', "/");
    (!short.contains(' ')).then_some(short)
}

/// The jars inside the plugins' jars, put in `into`; each with the names of what is in it.
fn unpacked(plugins: &Path, into: &Path) -> Vec<(PathBuf, String)> {
    let jar = |name: &str| name.ends_with(".jar") || name.ends_with(".jarinjar");
    let mut out = Vec::new();
    for plugin in plugin_jars(plugins) {
        let Some(inside) = std::fs::read(&plugin).ok().and_then(|raw| crate::unzip::unzip(&raw, &jar)) else { continue };
        for (_, bytes) in inside {
            let names = std::cell::RefCell::new(String::new());
            // (Asked of each name, and none wanted: what is in it is not unpacked.)
            let _ = crate::unzip::unzip(&bytes, &|name| {
                names.borrow_mut().push_str(name);
                names.borrow_mut().push('\n');
                false
            });
            let file = into.join(format!("{}.jar", out.len()));
            if std::fs::create_dir_all(into).and_then(|()| std::fs::write(&file, &bytes)).is_ok() {
                out.push((file, names.into_inner()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jars_in_a_list_are_named_so_that_they_are_found() {
        let here = std::env::temp_dir().join(format!("titan classes {}", std::process::id()));
        let plugins = here.join("plugins");
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::write(plugins.join("a.jar"), b"x").unwrap();
        let nested = here.join("nested");
        let source = plugins.join("a.jar");
        let list = format!("# note\njava/lang/Object id: 0\na/B id: 1 super: 0 source: {}\nc/D id: 2 super: 0 source: /gone/x.jar.tmp\nhalf id: 3 su", source.display());
        let out = settled(&list, &here, &plugins, &nested);
        assert_eq!(out, "# note\njava/lang/Object id: 0\na/B id: 1 super: 0 source: plugins/a.jar\n");
        // Another plugin, and an archive is good for them no more.
        let launch = Launch { home: &here, path: "x", jars: &[], plugins: &plugins, lean: &[], owner: "" };
        let was = key(&launch);
        assert_eq!(was, key(&launch));
        std::fs::write(plugins.join("b.jar"), b"y").unwrap();
        assert_ne!(was, key(&launch));
        // Its classes are noted first; one that could not be made is not tried again.
        let dir = here.join("lib");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(options(&launch, &dir, "java-classes")[0].starts_with("-XX:DumpLoadedClassList="));
        std::fs::write(dir.join("java-classes.txt"), "java/lang/Object id: 0\n").unwrap();
        assert!(options(&launch, &dir, "java-classes").is_empty(), "there is no Java there to make it");
        assert!(options(&launch, &dir, "java-classes").is_empty() && !dir.join("java-classes.txt").exists());
        assert!(options(&Launch { owner: "-Xshare:off", ..launch }, &dir, "java-classes").is_empty());
        std::fs::remove_dir_all(&here).unwrap();
    }
}
