use std::sync::Arc;
use std::time::Duration;

use uuid::Uuid;

use super::*;

/// A plugin that keeps the door: asks its database when somebody logs in, and once it has the
/// answer says what they may do and turns away those whose name begins with B. Adds /warn (for
/// `staff.warn`), also /w2, and suggests words after it.
const DOOR: &str = r#"
    (module
      (import "titan" "sql_open" (func $open (param i32 i32) (result i32)))
      (import "titan" "sql_query" (func $query (param i32 i32 i32 i32 i32) (result i32)))
      (import "titan" "login_allow" (func $allow (param i32)))
      (import "titan" "login_deny" (func $deny (param i32 i32 i32)))
      (import "titan" "set_permissions" (func $set (param i32 i32 i32 i32) (result i32)))
      (import "titan" "register_command_with" (func $register (param i32 i32 i32 i32 i32 i32 i32 i32)))
      (import "titan" "answer" (func $answer (param i32 i32)))
      (import "titan" "log" (func $log (param i32 i32)))
      (memory (export "memory") 2)
      (data (i32.const 0) "sqlite::memory:")
      (data (i32.const 32) "SELECT 1")
      (data (i32.const 48) "\u{a7}cBanned\nuntil Monday")
      (data (i32.const 80) "staff.*\n-minecraft.command.help\nminecraft.command.time")
      (data (i32.const 160) "warn")
      (data (i32.const 176) "warns a player")
      (data (i32.const 192) "staff.warn")
      (data (i32.const 208) "w2\n/caution")
      (data (i32.const 224) "1d\n1w\nforever")
      (global $next (mut i32) (i32.const 4096))
      (global $db (mut i32) (i32.const 0))
      (global $login (mut i32) (i32.const 0))
      (global $first (mut i32) (i32.const 0))
      (func (export "titan_alloc") (param i32) (result i32) (local $p i32)
        (local.set $p (global.get $next))
        (global.set $next (i32.add (global.get $next) (local.get 0)))
        (local.get $p))
      (func (export "on_load")
        (global.set $db (call $open (i32.const 0) (i32.const 15)))
        (call $register (i32.const 160) (i32.const 4) (i32.const 176) (i32.const 14) (i32.const 192) (i32.const 10) (i32.const 208) (i32.const 11)))
      (func (export "handle") (result i32) (global.get $db))
      (func (export "on_login") (param i32 i32 i32 i32 i32 i32 i32)
        (global.set $login (local.get 6))
        (global.set $first (i32.load8_u (local.get 0)))
        (memory.copy (i32.const 1024) (local.get 2) (local.get 3))
        (drop (call $query (global.get $db) (i32.const 32) (i32.const 8) (i32.const 0) (i32.const 0))))
      (func (export "on_sql") (param i32 i32 i32)
        (if (i32.ne (i32.load8_u (local.get 0)) (i32.const 1)) (then (call $log (local.get 0) (local.get 1)) (return)))
        (drop (call $set (i32.const 1024) (i32.const 36) (i32.const 80) (i32.const 54)))
        (if (i32.eq (global.get $first) (i32.const 66))
          (then (call $deny (global.get $login) (i32.const 48) (i32.const 22)))
          (else (call $allow (global.get $login)))))
      (func (export "on_tab_complete") (param i32 i32 i32 i32) (call $answer (i32.const 224) (i32.const 13)))
      (func (export "on_command") (param i32 i32 i32 i32) (call $log (local.get 2) (local.get 3))))
"#;

fn server(test: &str, set: impl FnOnce(&mut crate::config::Config)) -> (Arc<Shared>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("titan-plugin-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("door.wasm"), wat::parse_str(DOOR).unwrap()).unwrap();
    let mut config = crate::config::Config { world_dir: PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, plugins: false, spawn_monsters: false, spawn_animals: false, plugin_login_timeout: 1, ..Default::default() };
    set(&mut config);
    let plugins = Plugins::load(&dir, &config);
    let mut shared = Shared::new(config, Default::default()).unwrap();
    shared.plugins = Arc::new(plugins);
    let shared = Arc::new(shared);
    shared.plugins.start(&shared);
    (shared, dir)
}

/// The world standing still, with only the plugins going on (as on an empty server).
fn stand_still(shared: &Arc<Shared>) -> tokio::task::JoinHandle<()> {
    let shared = shared.clone();
    tokio::spawn(async move {
        loop {
            shared.plugins.idle(&shared);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_login_waits_for_the_database_and_permissions_last_until_they_leave() {
    let (shared, dir) = server("door", |c| c.plugin_sql = vec!["Door".to_owned()]);
    assert!(shared.plugins.wakeful());
    let still = stand_still(&shared);
    let ip = std::net::IpAddr::from([127, 0, 0, 1]);
    let (amy, ben) = (Uuid::from_u128(1), Uuid::from_u128(2));

    let here = shared.plugins.permissions.arrives(ben);
    assert_eq!(shared.plugins.ask_login(&shared, ben, "Ben", ip).await.as_deref(), Some("§cBanned\nuntil Monday"));
    drop(here);
    assert_eq!(shared.plugins.permissions.has(ben, "staff.warn"), None, "nothing is kept of somebody who did not get in");

    let here = shared.plugins.permissions.arrives(amy);
    assert_eq!(shared.plugins.ask_login(&shared, amy, "Amy", ip).await, None);
    let slot = shared.players.reserve(amy, "Amy", 5).unwrap();
    let _ = slot.announce();
    let run = |line: &str, op: bool| crate::commands::run(line, &crate::commands::Context { players: &shared.players, name: "Amy", world: &shared.world, position: (0.5, -60.0, 0.5), stats: None, latency: None, server: Some(&shared), op, source: None }).join(" ");
    let refused = |line: &str, op: bool| run(line, op).contains("may not use");
    assert!(!refused("time set 1000", false), "given to somebody who is no operator");
    assert!(!refused("execute run time set 2000", true) && refused("weather clear", false));
    // What is denied is denied to operators as well, whatever it is called by.
    for line in ["help", "?", "minecraft:help"] {
        assert!(refused(line, true), "{line}");
    }
    assert!(!refused("warn Ben", false) && !refused("caution Ben", false), "by the node, under any of its names");
    assert_eq!(shared.plugins.complete(&shared, "Amy", "w2 Ben 1", false), Some(vec!["1d".to_owned(), "1w".to_owned()]));
    let tree = format!("{:?}", crate::commands::tree_for(&shared, 0, "Amy"));
    assert!(tree.contains("\"time\"") && tree.contains("\"caution\"") && !tree.contains("\"help\"") && !tree.contains("\"weather\""), "{tree}");

    // They leave: it is all forgotten, and operators may do as before.
    drop(here);
    assert!(refused("time set 1000", false) && refused("warn Ben", false) && !refused("help", true) && !refused("warn Ben", true));
    drop(slot);
    still.abort();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_not_allowed_databases_is_told_so_and_its_silence_is_as_the_owner_set() {
    let ip = std::net::IpAddr::from([127, 0, 0, 1]);
    for lets_in in [false, true] {
        let (shared, dir) = server(&format!("silent-{lets_in}"), |c| c.plugin_login_timeout_lets_in = lets_in);
        let handle = shared.plugins.loaded.lock().unwrap()[0].call_raw("handle", &[], &[], &[]);
        assert_eq!(handle, Some(NOT_ALLOWED));
        let answer = shared.plugins.ask_login(&shared, Uuid::from_u128(1), "Amy", ip).await;
        assert_eq!(answer.is_none(), lets_in, "{answer:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
