//! How values and answers are laid out between a plugin and its host. The
//! plugin library (`plugin-sdk`) reads and writes the same.
//!
//! All numbers are little-endian. A value is a kind (one byte) and what it
//! holds: 0 nothing (null), 1 an `i64`, 2 an `f64`, 3 text and 4 bytes, both
//! with their length before them (`u32`).

/// A value handed to a database or read from one.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
}

/// One statement and what fills its places.
#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    pub sql: String,
    pub params: Vec<Value>,
}

/// What a statement gave.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rows {
    pub affected: u64,
    pub last_insert_id: i64,
    pub columns: Vec<String>,
    /// Every row's values, one row after another.
    pub values: Vec<Value>,
}

struct Read<'a>(&'a [u8]);

impl<'a> Read<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn count(&mut self) -> Option<usize> {
        usize::try_from(u32::from_le_bytes(self.take(4)?.try_into().ok()?)).ok()
    }

    fn text(&mut self) -> Option<String> {
        let n = self.count()?;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }

    fn values(&mut self) -> Option<Vec<Value>> {
        // (A value is a byte at least: a count that cannot be true is not believed.)
        let n = self.count().filter(|n| *n <= self.0.len())?;
        (0..n)
            .map(|_| {
                Some(match self.take(1)?[0] {
                    0 => Value::Null,
                    1 => Value::Int(i64::from_le_bytes(self.take(8)?.try_into().ok()?)),
                    2 => Value::Float(f64::from_le_bytes(self.take(8)?.try_into().ok()?)),
                    3 => Value::Text(self.text()?),
                    4 => {
                        let n = self.count()?;
                        Value::Bytes(self.take(n)?.to_vec())
                    }
                    _ => return None,
                })
            })
            .collect()
    }
}

/// A list of values; no bytes at all is an empty list.
pub fn read_values(bytes: &[u8]) -> Option<Vec<Value>> {
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let mut r = Read(bytes);
    let values = r.values()?;
    r.0.is_empty().then_some(values)
}

/// A batch: how many statements, then each one's text and values.
pub fn read_statements(bytes: &[u8]) -> Option<Vec<Statement>> {
    let mut r = Read(bytes);
    let n = r.count().filter(|n| *n <= r.0.len())?;
    let all: Option<Vec<Statement>> = (0..n).map(|_| Some(Statement { sql: r.text()?, params: r.values()? })).collect();
    all.filter(|_| r.0.is_empty())
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

pub fn write_value(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Null => out.push(0),
        Value::Int(n) => {
            out.push(1);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::Float(n) => {
            out.push(2);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::Text(t) => {
            out.push(3);
            put(out, t.as_bytes());
        }
        Value::Bytes(b) => {
            out.push(4);
            put(out, b);
        }
    }
}

/// What came of a query: 1, how many rows it changed, the number the last new row was given,
/// the columns' names, how many rows, and their values; or 0 and what went wrong.
pub fn write_answer(answer: &Result<Rows, String>) -> Vec<u8> {
    let mut out = Vec::new();
    match answer {
        Err(why) => {
            out.push(0);
            out.extend_from_slice(why.as_bytes());
        }
        Ok(rows) => {
            out.push(1);
            out.extend_from_slice(&rows.affected.to_le_bytes());
            out.extend_from_slice(&rows.last_insert_id.to_le_bytes());
            out.extend_from_slice(&(rows.columns.len() as u32).to_le_bytes());
            rows.columns.iter().for_each(|c| put(&mut out, c.as_bytes()));
            out.extend_from_slice(&(rows.values.len().checked_div(rows.columns.len()).unwrap_or(0) as u32).to_le_bytes());
            rows.values.iter().for_each(|v| write_value(&mut out, v));
        }
    }
    out
}
