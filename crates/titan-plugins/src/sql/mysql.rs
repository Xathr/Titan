//! MySQL and MariaDB.

use mysql_async::consts::{ColumnFlags, ColumnType};
use mysql_async::prelude::Queryable;
use mysql_async::{Column, Error, Opts, OptsBuilder, Params, SslOpts, TxOpts, Value as Theirs};
use tokio::runtime::Runtime;
use tokio::time::timeout;

use super::{CONNECT_TIME, Failed, GOODBYE, Gathered, QUERY_TIME, Rows, Statement, Tls, Value, gives_what_it_changed};

#[derive(Clone)]
pub struct Settings {
    opts: Opts,
    tls: Tls,
}

impl Settings {
    pub fn read(url: &str, tls: Tls) -> Result<Self, String> {
        let opts = Opts::from_url(url).map_err(|e| e.to_string())?;
        Ok(Self { opts, tls })
    }

    fn with(&self, encrypted: bool) -> OptsBuilder {
        let loose = self.tls != Tls::Verify;
        let ssl = encrypted.then(|| SslOpts::default().with_danger_accept_invalid_certs(loose).with_danger_skip_domain_validation(loose));
        OptsBuilder::from_opts(self.opts.clone()).ssl_opts(ssl).prefer_socket(false).stmt_cache_size(32)
    }
}

pub struct Connection {
    conn: Option<mysql_async::Conn>,
    runtime: Runtime,
}

impl Drop for Connection {
    fn drop(&mut self) {
        // The database is told, if that takes no time.
        if let Some(conn) = self.conn.take() {
            let _ = self.runtime.block_on(async { timeout(GOODBYE, conn.disconnect()).await });
        }
    }
}

fn failed(error: Error) -> Failed {
    match &error {
        // What the database itself says; anything else is the connection's fault.
        Error::Server(e) => Failed::only(format!("{} (error {})", e.message, e.code)),
        _ => Failed::broken(error),
    }
}

impl Connection {
    pub fn open(settings: &Settings) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        let conn = runtime.block_on(async {
            timeout(CONNECT_TIME, async {
                if settings.tls == Tls::Off {
                    return mysql_async::Conn::new(settings.with(false)).await;
                }
                match mysql_async::Conn::new(settings.with(true)).await {
                    // A database without encryption is taken as it is, unless that was asked for.
                    Err(Error::Driver(mysql_async::DriverError::NoClientSslFlagFromServer)) if settings.tls == Tls::Prefer => mysql_async::Conn::new(settings.with(false)).await,
                    other => other,
                }
            })
            .await
        });
        match conn {
            Ok(Ok(conn)) => Ok(Self { conn: Some(conn), runtime }),
            Ok(Err(e)) => Err(failed(e).why),
            Err(_) => Err(format!("no answer within {} seconds", CONNECT_TIME.as_secs())),
        }
    }

    pub fn alive(&mut self) -> bool {
        let Some(conn) = self.conn.as_mut() else { return false };
        self.runtime.block_on(async { matches!(timeout(CONNECT_TIME, conn.ping()).await, Ok(Ok(()))) })
    }

    pub fn run(&mut self, statements: &[Statement], together: bool) -> Result<Rows, Failed> {
        let Some(conn) = self.conn.as_mut() else { return Err(Failed::broken("the connection is gone")) };
        self.runtime.block_on(async {
            let work = async {
                let mut out = Gathered::default();
                if together {
                    let mut all = conn.start_transaction(TxOpts::default()).await.map_err(failed)?;
                    for statement in statements {
                        if let Err(why) = one(&mut all, statement, &mut out).await {
                            // (A broken connection takes everything back by itself.)
                            if !why.broken {
                                all.rollback().await.map_err(failed)?;
                            }
                            return Err(why);
                        }
                    }
                    all.commit().await.map_err(failed)?;
                } else {
                    for statement in statements {
                        one(conn, statement, &mut out).await?;
                    }
                }
                Ok(out.rows)
            };
            timeout(QUERY_TIME, work).await.unwrap_or_else(|_| Err(Failed::too_slow()))
        })
    }
}

async fn one<Q: Queryable>(on: &mut Q, statement: &Statement, out: &mut Gathered) -> Result<(), Failed> {
    let word = statement.sql.trim_start().split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("").to_ascii_uppercase();
    if matches!(word.as_str(), "BEGIN" | "START" | "COMMIT" | "ROLLBACK") {
        // The next query may be on another connection, and this one would be left holding its rows.
        return Err(Failed::only("a transaction is run with sql_batch, not BEGIN"));
    }
    let params: Vec<Theirs> = statement
        .params
        .iter()
        .map(|v| match v {
            Value::Null => Theirs::NULL,
            Value::Int(n) => Theirs::Int(*n),
            Value::Float(n) => Theirs::Double(*n),
            Value::Text(t) => Theirs::Bytes(t.clone().into_bytes()),
            Value::Bytes(b) => Theirs::Bytes(b.clone()),
        })
        .collect();
    // Prepared always, so a statement is one statement whatever is in it.
    let prepared = on.prep(statement.sql.as_str()).await.map_err(failed)?;
    if usize::from(prepared.num_params()) != params.len() {
        return Err(Failed::only(format!("the statement has places for {} values and was given {}", prepared.num_params(), params.len())));
    }
    let params = if params.is_empty() { Params::Empty } else { Params::Positional(params) };
    let mut result = on.exec_iter(&prepared, params).await.map_err(failed)?;
    let columns = result.columns().map(|c| c.to_vec()).unwrap_or_default();
    out.begin(columns.iter().map(|c| c.name_str().into_owned()).collect());
    // (With rows to give, that number is something else.)
    if columns.is_empty() {
        out.rows.affected += result.affected_rows();
    }
    if let Some(id) = result.last_insert_id().filter(|id| *id != 0) {
        out.rows.last_insert_id = id as i64;
    }
    let changes = gives_what_it_changed(&statement.sql);
    while let Some(row) = result.next().await.map_err(failed)? {
        out.rows.affected += u64::from(changes);
        for (value, column) in row.unwrap_raw().into_iter().zip(&columns) {
            out.add(ours(value.unwrap_or(Theirs::NULL), column))?;
        }
    }
    drop(result);
    Ok(())
}

fn ours(value: Theirs, column: &Column) -> Value {
    match value {
        Theirs::NULL => Value::Null,
        Theirs::Int(n) => Value::Int(n),
        Theirs::UInt(n) => i64::try_from(n).map_or_else(|_| Value::Text(n.to_string()), Value::Int),
        Theirs::Float(n) => Value::Float(f64::from(n)),
        Theirs::Double(n) => Value::Float(n),
        Theirs::Bytes(b) => {
            use ColumnType::{MYSQL_TYPE_BIT, MYSQL_TYPE_DECIMAL, MYSQL_TYPE_JSON, MYSQL_TYPE_NEWDECIMAL};
            const BINARY: u16 = 63;
            let kind = column.column_type();
            let words = matches!(kind, MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL | MYSQL_TYPE_JSON)
                || (kind != MYSQL_TYPE_BIT && (column.character_set() != BINARY || !column.flags().contains(ColumnFlags::BINARY_FLAG)));
            match words {
                true => String::from_utf8(b).map_or_else(|e| Value::Bytes(e.into_bytes()), Value::Text),
                false => Value::Bytes(b),
            }
        }
        Theirs::Date(y, mo, d, h, mi, s, micro) => {
            let day = format!("{y:04}-{mo:02}-{d:02}");
            if column.column_type() == ColumnType::MYSQL_TYPE_DATE {
                return Value::Text(day);
            }
            let part = if micro == 0 { String::new() } else { format!(".{micro:06}") };
            Value::Text(format!("{day} {h:02}:{mi:02}:{s:02}{part}"))
        }
        Theirs::Time(minus, days, h, mi, s, micro) => {
            let part = if micro == 0 { String::new() } else { format!(".{micro:06}") };
            Value::Text(format!("{}{:02}:{mi:02}:{s:02}{part}", if minus { "-" } else { "" }, days * 24 + u32::from(h)))
        }
    }
}
