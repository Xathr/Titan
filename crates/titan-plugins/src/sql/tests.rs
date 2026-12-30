use super::*;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("titan-sql-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn ask(sql: &str, params: Vec<Value>) -> Statement {
    Statement { sql: sql.to_owned(), params }
}

/// The answer to one query, as the plugin would read it.
fn wait(hub: &Hub, id: i32) -> Answer {
    let until = Instant::now() + Duration::from_secs(45);
    while Instant::now() < until {
        if let Some(answer) = hub.take(1).pop() {
            assert_eq!(answer.id, id);
            return answer;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("no answer");
}

fn run(hub: &Hub, db: i32, sql: &str, params: Vec<Value>) -> Result<Vec<u8>, String> {
    told(wait(hub, hub.query("p", db, ask(sql, params)).unwrap()))
}

fn told(answer: Answer) -> Result<Vec<u8>, String> {
    match answer.bytes[0] {
        1 => Ok(answer.bytes),
        _ => Err(String::from_utf8(answer.bytes[1..].to_vec()).unwrap()),
    }
}

fn text(t: &str) -> Value {
    Value::Text(t.to_owned())
}

fn rows(affected: u64, last: i64, columns: &[&str], values: Vec<Value>) -> Vec<u8> {
    wire::write_answer(&Ok(Rows { affected, last_insert_id: last, columns: columns.iter().map(|c| (*c).to_owned()).collect(), values }))
}

/// What every kind of database must do alike. `serial` is how it numbers rows by itself.
fn all_kinds(url: &str, dir: &Path, serial: &str, blob: &str, numbers_rows: bool) {
    let hub = Hub::new();
    let db = hub.open("p", url, dir).unwrap();
    let last = |n: i64| if numbers_rows { n } else { 0 };
    run(&hub, db, "DROP TABLE IF EXISTS titan_bans", vec![]).unwrap();
    run(&hub, db, &format!("CREATE TABLE titan_bans (id {serial}, who VARCHAR(64) NOT NULL UNIQUE, until_ms BIGINT, weight DOUBLE PRECISION, mark {blob})"), vec![]).unwrap();
    // Values are bound: whatever is in them stays a value.
    let nasty = "Robert'); DROP TABLE titan_bans; -- ?§é";
    let add = "INSERT INTO titan_bans (who, until_ms, weight, mark) VALUES (?, ?, ?, ?)";
    assert_eq!(run(&hub, db, add, vec![text(nasty), Value::Int(1 << 45), Value::Float(1.5), Value::Bytes(vec![0, 255, 7])]).unwrap(), rows(1, last(1), &[], vec![]));
    run(&hub, db, add, vec![text("Amy"), Value::Null, Value::Null, Value::Null]).unwrap();
    assert_eq!(
        run(&hub, db, "SELECT who, until_ms, weight, mark FROM titan_bans WHERE who = ?", vec![text(nasty)]).unwrap(),
        rows(0, 0, &["who", "until_ms", "weight", "mark"], vec![text(nasty), Value::Int(1 << 45), Value::Float(1.5), Value::Bytes(vec![0, 255, 7])])
    );
    assert_eq!(run(&hub, db, "SELECT until_ms, mark FROM titan_bans WHERE who = ?", vec![text("Amy")]).unwrap(), rows(0, 0, &["until_ms", "mark"], vec![Value::Null, Value::Null]));
    assert_eq!(run(&hub, db, "UPDATE titan_bans SET until_ms = ?", vec![Value::Int(5)]).unwrap()[1], 2, "both rows changed");
    // One statement at a time, the right number of values, and errors said in words.
    assert!(run(&hub, db, "DELETE FROM titan_bans; DELETE FROM titan_bans", vec![]).is_err());
    assert!(run(&hub, db, "SELECT ?", vec![]).is_err());
    assert!(run(&hub, db, "SELECT * FROM titan_nothing", vec![]).unwrap_err().contains("titan_nothing"));
    // A batch is all or nothing.
    let count = |hub: &Hub| run(hub, db, "SELECT COUNT(*) AS n FROM titan_bans", vec![]).unwrap();
    let id = hub.batch("p", db, vec![ask(add, vec![text("Bob"), Value::Null, Value::Null, Value::Null]), ask(add, vec![text("Amy"), Value::Null, Value::Null, Value::Null])]).unwrap();
    assert!(told(wait(&hub, id)).is_err(), "Amy is there already");
    assert_eq!(count(&hub), rows(0, 0, &["n"], vec![Value::Int(2)]), "so Bob was not added either");
    let id = hub.batch("p", db, vec![ask(add, vec![text("Bob"), Value::Null, Value::Null, Value::Null]), ask("SELECT who FROM titan_bans WHERE who = ?", vec![text("Bob")])]).unwrap();
    let answer = told(wait(&hub, id)).unwrap();
    assert_eq!(answer[1], 1);
    assert!(answer.windows(3).any(|w| w == b"Bob"));
    // A transaction left open would hold its rows from everyone else.
    let _ = run(&hub, db, "BEGIN", vec![]).unwrap_err();
    assert_eq!(count(&hub), rows(0, 0, &["n"], vec![Value::Int(3)]));
    // Too much for one answer is refused, and the database is still of use after it.
    let big = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 900) SELECT REPEAT_IT AS t FROM n";
    let repeat = if url.starts_with("sqlite") { "hex(zeroblob(4000))" } else { "REPEAT('x', 8000)" };
    assert!(run(&hub, db, &big.replace("REPEAT_IT", repeat), vec![]).unwrap_err().contains("LIMIT"));
    assert_eq!(count(&hub), rows(0, 0, &["n"], vec![Value::Int(3)]));
    // Many at once, over however many connections: each is answered once.
    let mut asked: Vec<i32> = (0..200).map(|n| hub.query("p", db, ask("SELECT CAST(? AS CHAR(9))", vec![Value::Int(n)])).unwrap()).collect();
    assert!(hub.finish(Duration::from_secs(20)));
    let mut answered: Vec<i32> = hub.take(500).into_iter().map(|a| a.id).collect();
    asked.sort_unstable();
    answered.sort_unstable();
    assert_eq!(asked, answered);
    // Closing does what was asked first.
    let id = hub.query("p", db, ask("DELETE FROM titan_bans WHERE who = ?", vec![text("Amy")])).unwrap();
    hub.close("p", db);
    assert_eq!(told(wait(&hub, id)).unwrap()[1], 1);
    assert_eq!(hub.query("p", db, ask("SELECT 1", vec![])), None);
}

#[test]
fn sqlite_does_all_a_plugin_needs() {
    let dir = folder("all");
    all_kinds("sqlite:bans.db", &dir, "INTEGER PRIMARY KEY", "BLOB", true);
    assert!(dir.join("bans.db").exists());
    let _ = std::fs::remove_dir_all(dir);
}

/// Against real databases: `TITAN_TEST_MYSQL` and `TITAN_TEST_POSTGRES` are their addresses.
#[test]
fn other_databases_do_the_same() {
    if let Ok(url) = std::env::var("TITAN_TEST_MYSQL") {
        all_kinds(&url, Path::new("."), "INTEGER PRIMARY KEY AUTO_INCREMENT", "BLOB", true);
    }
    if let Ok(url) = std::env::var("TITAN_TEST_POSTGRES") {
        all_kinds(&url, Path::new("."), "SERIAL PRIMARY KEY", "BYTEA", false);
        let hub = Hub::new();
        let db = hub.open("p", &url, Path::new(".")).unwrap();
        let sql = "SELECT CAST('-1234567.0890' AS NUMERIC), CAST('0.00012' AS NUMERIC), CAST('120000' AS NUMERIC), CAST('2026-12-30 13:05:09.25' AS TIMESTAMP), CAST('{\"a\": 1}' AS JSONB), TRUE, CAST(? AS UUID), CAST(? AS INTEGER)";
        let id = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
        let answer = run(&hub, db, sql, vec![text(id), Value::Int(7)]).unwrap();
        let mut expected = Vec::new();
        for value in [text("-1234567.0890"), text("0.00012"), text("120000"), text("2026-12-30 13:05:09.25"), text("{\"a\": 1}"), Value::Int(1), text(id), Value::Int(7)] {
            wire::write_value(&mut expected, &value);
        }
        assert!(answer.ends_with(&expected), "{}", String::from_utf8_lossy(&answer));
    }
}

#[test]
fn a_plugin_is_kept_to_its_own_files_and_handles() {
    let dir = folder("kept");
    let hub = Hub::new();
    for bad in ["sqlite:../bans.db", "sqlite:/etc/bans.db", "sqlite:a/b.db", "sqlite:titan.toml", "sqlite:.db", "sqlite:C:x.db", "sqlite:x.db?mode=ro", "sqlite:", "redis://x", "bans.db", "mysql://a/b?sslmode=perhaps"] {
        assert!(hub.open("p", bad, &dir).is_err(), "{bad}");
    }
    let db = hub.open("p", "sqlite:one.db", &dir).unwrap();
    assert_eq!(hub.query("other", db, ask("SELECT 1", vec![])), None, "another plugin's");
    hub.close("other", db);
    run(&hub, db, "CREATE TABLE t (a)", vec![]).unwrap();
    let elsewhere = dir.join("two.db");
    for way_out in [format!("ATTACH DATABASE '{}' AS two", elsewhere.display()), format!("VACUUM INTO '{}'", elsewhere.display())] {
        assert!(run(&hub, db, &way_out, vec![]).is_err(), "{way_out}");
    }
    assert!(!elsewhere.exists());
    run(&hub, db, "VACUUM", vec![]).unwrap();
    for n in 1..MOST_OPEN {
        assert!(hub.open("p", "sqlite::memory:", &dir).is_ok(), "{n}");
    }
    assert!(hub.open("p", "sqlite::memory:", &dir).is_err(), "too many");
    // Loaded again: what was asked is done, and nobody is told.
    hub.query("p", db, ask("INSERT INTO t VALUES (1)", vec![])).unwrap();
    hub.close_all();
    assert!(hub.finish(Duration::from_secs(10)));
    assert!(hub.take(10).is_empty());
    let db = hub.open("p", "sqlite:one.db", &dir).unwrap();
    assert_eq!(run(&hub, db, "SELECT COUNT(*) AS n FROM t", vec![]).unwrap(), rows(0, 0, &["n"], vec![Value::Int(1)]));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_database_that_is_not_there_fails_quickly_for_all_who_wait() {
    // A port nobody listens on.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    for kind in ["mysql", "postgres"] {
        let hub = Hub::new();
        let db = hub.open("p", &format!("{kind}://titan:secret@127.0.0.1:{port}/x"), Path::new(".")).unwrap();
        for _ in 0..20 {
            hub.query("p", db, ask("SELECT 1", vec![])).unwrap();
        }
        assert!(hub.finish(Duration::from_secs(5)));
        for answer in hub.take(100) {
            let why = told(answer).unwrap_err();
            assert!(why.contains("could not connect") && !why.contains("secret"), "{why}");
        }
    }
}

#[test]
fn lists_from_a_plugin_are_read_with_care() {
    let mut list = 2u32.to_le_bytes().to_vec();
    wire::write_value(&mut list, &text("a"));
    wire::write_value(&mut list, &Value::Null);
    assert_eq!(wire::read_values(&list), Some(vec![text("a"), Value::Null]));
    assert_eq!(wire::read_values(&[]), Some(vec![]));
    for cut in 1..list.len() {
        assert_eq!(wire::read_values(&list[..cut]), None);
    }
    assert_eq!(wire::read_values(&[255; 40]), None);
    assert_eq!(wire::read_statements(&[255; 40]), None);
}
