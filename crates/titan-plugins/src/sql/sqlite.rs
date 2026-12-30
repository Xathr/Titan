//! SQLite: a file in the folder kept for plugins, and nothing outside it.

use std::path::{Path, PathBuf};
use std::time::Instant;

use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::{ToSqlOutput, ValueRef};
use rusqlite::{ErrorCode, ToSql};

use super::{Failed, Gathered, QUERY_TIME, Rows, Statement, Value};

/// The file for a name, or `None` for `:memory:`. Only a plain name: a database is no way
/// to the rest of the computer.
pub fn file(name: &str, folder: &Path) -> Result<Option<PathBuf>, String> {
    if name == ":memory:" {
        return Ok(None);
    }
    let plain = !name.starts_with('.') && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'));
    let known = [".db", ".sqlite", ".sqlite3"].iter().any(|end| name.len() > end.len() && name.ends_with(end));
    if !plain || !known {
        return Err("an SQLite database is a file name ending in .db (sqlite:bans.db), with no folders".to_owned());
    }
    Ok(Some(folder.join(name)))
}

pub struct Connection(rusqlite::Connection);

impl ToSql for Value {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Borrowed(match self {
            Value::Null => ValueRef::Null,
            Value::Int(n) => ValueRef::Integer(*n),
            Value::Float(n) => ValueRef::Real(*n),
            Value::Text(t) => ValueRef::Text(t.as_bytes()),
            Value::Bytes(b) => ValueRef::Blob(b),
        }))
    }
}

/// Keeps a plugin to its own file: no other may be attached (or written, by `VACUUM INTO`).
fn may(context: AuthContext<'_>) -> Authorization {
    match context.action {
        // (`VACUUM` attaches a nameless one for itself.)
        AuthAction::Attach { filename } if !filename.is_empty() => Authorization::Deny,
        AuthAction::Pragma { pragma_name, .. } if pragma_name.ends_with("_store_directory") => Authorization::Deny,
        _ => Authorization::Allow,
    }
}

fn failed(error: rusqlite::Error) -> Failed {
    match error.sqlite_error_code() {
        Some(ErrorCode::OperationInterrupted) => Failed::too_slow(),
        _ => Failed::only(error),
    }
}

impl Connection {
    pub fn open(file: Option<&Path>) -> Result<Self, String> {
        let open = || {
            let db = match file {
                Some(file) => {
                    if let Some(folder) = file.parent() {
                        let _ = std::fs::create_dir_all(folder);
                    }
                    rusqlite::Connection::open(file)?
                }
                None => rusqlite::Connection::open_in_memory()?,
            };
            // Another program may have the file too (the proxy and a server on one computer).
            db.busy_timeout(std::time::Duration::from_secs(5))?;
            // Readers and a writer at once, and fewer writes to the disk.
            let _: String = db.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
            db.execute_batch("PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA cache_size = -512;")?;
            db.authorizer(Some(may));
            Ok(db)
        };
        open().map(Self).map_err(|e: rusqlite::Error| e.to_string())
    }

    pub fn run(&mut self, statements: &[Statement], together: bool) -> Result<Rows, Failed> {
        let until = Instant::now() + QUERY_TIME;
        self.0.progress_handler(10_000, Some(move || Instant::now() > until));
        let mut gathered = Gathered::default();
        let done = if together {
            self.0.unchecked_transaction().map_err(failed).and_then(|all| {
                // (Dropped before it is committed, it takes everything back.)
                statements.iter().try_for_each(|s| one(&all, s, &mut gathered))?;
                all.commit().map_err(failed)
            })
        } else {
            statements.iter().try_for_each(|s| one(&self.0, s, &mut gathered))
        };
        // A `BEGIN` of the plugin's own would hold the file until who knows when.
        if !self.0.is_autocommit() {
            let _ = self.0.execute_batch("ROLLBACK");
            done?;
            return Err(Failed::only("a transaction is run with sql_batch, not BEGIN"));
        }
        done.map(|()| gathered.rows)
    }
}

fn one(db: &rusqlite::Connection, statement: &Statement, out: &mut Gathered) -> Result<(), Failed> {
    let before = db.total_changes();
    let mut prepared = db.prepare(&statement.sql).map_err(failed)?;
    out.begin(prepared.column_names().into_iter().map(str::to_owned).collect());
    let columns = out.rows.columns.len();
    let mut rows = prepared.query(rusqlite::params_from_iter(&statement.params)).map_err(failed)?;
    while let Some(row) = rows.next().map_err(failed)? {
        for i in 0..columns {
            out.add(match row.get_ref(i).map_err(failed)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(n) => Value::Int(n),
                ValueRef::Real(n) => Value::Float(n),
                ValueRef::Text(t) => Value::Text(String::from_utf8_lossy(t).into_owned()),
                ValueRef::Blob(b) => Value::Bytes(b.to_vec()),
            })?;
        }
    }
    let changed = db.total_changes() - before;
    out.rows.affected += changed;
    if changed > 0 {
        out.rows.last_insert_id = db.last_insert_rowid();
    }
    Ok(())
}
