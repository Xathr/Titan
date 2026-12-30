//! Databases: SQLite files, MySQL, MariaDB and PostgreSQL, on the server and on Titan Proxy.
//!
//! They work only for plugins the owner named in `plugin_sql` in the settings. A query returns
//! at once with a number; what came of it arrives at [`on_sql!`](crate::on_sql) with the same number.
//!
//! ```ignore
//! let db = sql_open("mysql://titan:secret@127.0.0.1/network")?;
//! let id = sql_query(db, "SELECT reason FROM bans WHERE uuid = ? AND until > ?", &params![uuid, now_millis()])?;
//! ```

use crate::net::Error;
use crate::sys;

/// A value handed to a database or read from one.
#[derive(Debug, Clone, PartialEq)]
pub enum SqlValue {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
}

impl SqlValue {
    pub fn is_null(&self) -> bool {
        *self == Self::Null
    }

    /// As a whole number (one kept as text is read too).
    pub fn int(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            Self::Float(n) => Some(*n as i64),
            Self::Text(t) => t.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn float(&self) -> Option<f64> {
        match self {
            Self::Int(n) => Some(*n as f64),
            Self::Float(n) => Some(*n),
            Self::Text(t) => t.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(t) => Some(t),
            Self::Bytes(b) => core::str::from_utf8(b).ok(),
            _ => None,
        }
    }

    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Text(t) => Some(t.as_bytes()),
            Self::Bytes(b) => Some(b),
            _ => None,
        }
    }
}

macro_rules! from_number {
    ($($kind:ty => $into:ident as $wide:ty;)*) => {$(
        impl From<$kind> for SqlValue {
            fn from(n: $kind) -> Self {
                Self::$into(n as $wide)
            }
        }
    )*};
}

from_number! {
    i64 => Int as i64;
    i32 => Int as i64;
    u32 => Int as i64;
    bool => Int as i64;
    f64 => Float as f64;
    f32 => Float as f64;
}

impl From<&str> for SqlValue {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for SqlValue {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<&String> for SqlValue {
    fn from(text: &String) -> Self {
        Self::Text(text.clone())
    }
}

impl From<&[u8]> for SqlValue {
    fn from(bytes: &[u8]) -> Self {
        Self::Bytes(bytes.to_vec())
    }
}

impl From<Vec<u8>> for SqlValue {
    fn from(bytes: Vec<u8>) -> Self {
        Self::Bytes(bytes)
    }
}

impl<T: Into<SqlValue>> From<Option<T>> for SqlValue {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Null, Into::into)
    }
}

/// The values for a query's `?` places, of any of the kinds a database takes; `SqlValue::Null`
/// or an `Option` for nothing. `params![uuid, 5, reason]`
#[macro_export]
macro_rules! params {
    ($($value:expr),* $(,)?) => { [$($crate::SqlValue::from($value)),*] as [$crate::SqlValue; $crate::params!(@count $($value),*)] };
    (@count) => { 0 };
    (@count $first:expr $(, $rest:expr)*) => { 1 + $crate::params!(@count $($rest),*) };
}

/// What a query gave.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SqlRows {
    /// How many rows it changed.
    pub affected: u64,
    /// The number the last new row was given (MySQL, MariaDB and SQLite; with PostgreSQL ask
    /// for it with `RETURNING`).
    pub last_insert_id: i64,
    pub columns: Vec<String>,
    values: Vec<SqlValue>,
}

impl SqlRows {
    /// How many rows there are.
    pub fn len(&self) -> usize {
        if self.columns.is_empty() { 0 } else { self.values.len() / self.columns.len() }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The value in a row (from 0) under a column's name.
    pub fn get(&self, row: usize, column: &str) -> Option<&SqlValue> {
        let at = self.columns.iter().position(|c| c.eq_ignore_ascii_case(column))?;
        self.values.get(row.checked_mul(self.columns.len())?.checked_add(at)?)
    }

    /// Each row's values, in the order of the columns.
    pub fn rows(&self) -> impl Iterator<Item = &[SqlValue]> {
        self.values.chunks(self.columns.len().max(1))
    }
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn write_values(out: &mut Vec<u8>, values: &[SqlValue]) {
    out.extend_from_slice(&(values.len() as u32).to_le_bytes());
    for value in values {
        match value {
            SqlValue::Null => out.push(0),
            SqlValue::Int(n) => {
                out.push(1);
                out.extend_from_slice(&n.to_le_bytes());
            }
            SqlValue::Float(n) => {
                out.push(2);
                out.extend_from_slice(&n.to_le_bytes());
            }
            SqlValue::Text(t) => {
                out.push(3);
                put(out, t.as_bytes());
            }
            SqlValue::Bytes(b) => {
                out.push(4);
                put(out, b);
            }
        }
    }
}

struct Read<'a>(&'a [u8]);

impl<'a> Read<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn eight(&mut self) -> Option<[u8; 8]> {
        self.take(8)?.try_into().ok()
    }

    fn count(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.count()?;
        self.take(n)
    }

    fn text(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?.to_vec()).ok()
    }

    fn value(&mut self) -> Option<SqlValue> {
        Some(match self.take(1)?[0] {
            0 => SqlValue::Null,
            1 => SqlValue::Int(i64::from_le_bytes(self.eight()?)),
            2 => SqlValue::Float(f64::from_le_bytes(self.eight()?)),
            3 => SqlValue::Text(self.text()?),
            4 => SqlValue::Bytes(self.bytes()?.to_vec()),
            _ => return None,
        })
    }
}

#[doc(hidden)]
pub fn read_answer(bytes: &[u8]) -> Result<SqlRows, String> {
    let Some((kind, rest)) = bytes.split_first() else { return Err("no answer".to_owned()) };
    if *kind == 0 {
        return Err(String::from_utf8_lossy(rest).into_owned());
    }
    let mut r = Read(rest);
    let mut read = || {
        let affected = u64::from_le_bytes(r.eight()?);
        let last_insert_id = i64::from_le_bytes(r.eight()?);
        let columns: Vec<String> = (0..r.count()?).map(|_| r.text()).collect::<Option<_>>()?;
        let rows = r.count()?;
        let values = (0..rows * columns.len()).map(|_| r.value()).collect::<Option<_>>()?;
        Some(SqlRows { affected, last_insert_id, columns, values })
    };
    read().ok_or_else(|| "the answer could not be read".to_owned())
}

fn number(result: i32) -> Result<i32, Error> {
    match result {
        -2 => Err(Error::NotAllowed),
        n if n >= 0 => Ok(n),
        _ => Err(Error::Failed),
    }
}

/// Opens a database: `sqlite:bans.db` (a file in the folder the owner chose),
/// `mysql://user:password@host:3306/name` (MariaDB too) or `postgres://user:password@host:5432/name`.
/// It connects when it is first used, and again by itself after the database was away.
pub fn sql_open(url: &str) -> Result<i32, Error> {
    number(unsafe { sys::sql_open(url.as_ptr(), url.len()) })
}

/// Asks a database something, with a value for each `?` in it (never put them in the text
/// yourself: what a player typed could then be read as SQL). Returns the number
/// [`on_sql!`](crate::on_sql) brings the answer with.
pub fn sql_query(handle: i32, sql: &str, params: &[SqlValue]) -> Result<i32, Error> {
    let mut values = Vec::new();
    write_values(&mut values, params);
    number(unsafe { sys::sql_query(handle, sql.as_ptr(), sql.len(), values.as_ptr(), values.len()) })
}

/// Several statements as one: either all of them are done or, if any fails, none.
/// `sql_batch(db, &[("UPDATE a SET n = ?", &params![1]), ("DELETE FROM b", &params![])])`
pub fn sql_batch(handle: i32, statements: &[(&str, &[SqlValue])]) -> Result<i32, Error> {
    let mut all = (statements.len() as u32).to_le_bytes().to_vec();
    for (sql, params) in statements {
        put(&mut all, sql.as_bytes());
        write_values(&mut all, params);
    }
    number(unsafe { sys::sql_batch(handle, all.as_ptr(), all.len()) })
}

/// Closes a database. What was asked of it already is still done, and answered.
pub fn sql_close(handle: i32) {
    unsafe { sys::sql_close(handle) }
}

/// What came of a query or batch: its rows, or what went wrong.
/// `on_sql!(|id, result| match result { Ok(rows) => ..., Err(why) => ... });`
#[macro_export]
macro_rules! on_sql {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_sql(p: *const u8, l: usize, id: i32) {
            let handler: fn(i32, Result<$crate::SqlRows, String>) = $handler;
            handler(id, $crate::__private::read_answer(unsafe { $crate::__private::bytes(p, l) }))
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read_as_the_server_writes_it() {
        let mut bytes = vec![1];
        bytes.extend_from_slice(&2u64.to_le_bytes());
        bytes.extend_from_slice(&7i64.to_le_bytes());
        bytes.extend_from_slice(&2u32.to_le_bytes());
        put(&mut bytes, b"who");
        put(&mut bytes, b"until");
        bytes.extend_from_slice(&2u32.to_le_bytes());
        for value in params!["Amy", 5, "Ben", None::<i64>] {
            let mut one = Vec::new();
            write_values(&mut one, &[value]);
            bytes.extend_from_slice(&one[4..]);
        }
        let rows = read_answer(&bytes).unwrap();
        assert_eq!((rows.affected, rows.last_insert_id, rows.len()), (2, 7, 2));
        assert_eq!(rows.get(1, "who").and_then(SqlValue::text), Some("Ben"));
        assert_eq!(rows.get(0, "UNTIL").and_then(SqlValue::int), Some(5));
        assert!(rows.get(1, "until").unwrap().is_null());
        assert_eq!(rows.get(2, "who"), None);
        assert_eq!(rows.rows().count(), 2);
        assert_eq!(read_answer(b"\0no such table"), Err("no such table".to_owned()));
        assert!(read_answer(&bytes[..bytes.len() - 1]).is_err());
    }
}
