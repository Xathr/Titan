//! PostgreSQL.

use std::error::Error as _;
use std::sync::Arc;

use futures_util::TryStreamExt;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_postgres::config::SslMode;
use tokio_postgres::types::private::BytesMut;
use tokio_postgres::types::{Format, FromSql, IsNull, Kind, ToSql, Type, to_sql_checked};
use tokio_postgres::{Client, Config, Error, NoTls};
use tokio_postgres_rustls::MakeRustlsConnect;

use super::{CONNECT_TIME, Failed, GOODBYE, Gathered, QUERY_TIME, Rows, Statement, Tls, Value, gives_what_it_changed};

#[derive(Clone)]
pub struct Settings {
    config: Config,
    tls: Tls,
}

impl Settings {
    pub fn read(url: &str, tls: Tls) -> Result<Self, String> {
        let mut config: Config = url.parse().map_err(|e: Error| told(&e))?;
        if config.get_hosts().is_empty() {
            return Err("the address names no host".to_owned());
        }
        config.connect_timeout(CONNECT_TIME).ssl_mode(match tls {
            Tls::Off => SslMode::Disable,
            Tls::Prefer => SslMode::Prefer,
            Tls::Require | Tls::Verify => SslMode::Require,
        });
        if config.get_application_name().is_none() {
            config.application_name("titan");
        }
        Ok(Self { config, tls })
    }
}

pub struct Connection {
    client: Option<Client>,
    /// What moves the bytes: it runs beside the query, whenever one is waited for.
    moves: JoinHandle<()>,
    runtime: Runtime,
}

impl Drop for Connection {
    fn drop(&mut self) {
        // The database is told, if that takes no time.
        drop(self.client.take());
        let _ = self.runtime.block_on(async { timeout(GOODBYE, &mut self.moves).await });
    }
}

/// An error in full: the database's own words where there are any.
fn told(error: &Error) -> String {
    match (error.as_db_error(), error.source()) {
        (Some(db), _) => format!("{} ({})", db.message(), db.code().code()),
        (None, Some(source)) => format!("{error}: {source}"),
        (None, None) => error.to_string(),
    }
}

fn failed(error: Error) -> Failed {
    // A value that will not turn into what a column holds is no fault of the connection.
    let broken = error.is_closed() || (error.as_db_error().is_none() && error.source().is_some_and(|s| s.is::<std::io::Error>()));
    Failed { why: told(&error), broken }
}

impl Connection {
    pub fn open(settings: &Settings) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        let client = runtime.block_on(async {
            let made = async {
                if settings.tls == Tls::Off {
                    let (client, moves) = settings.config.connect(NoTls).await?;
                    return Ok((client, tokio::spawn(async move { drop(moves.await) })));
                }
                let (client, moves) = settings.config.connect(MakeRustlsConnect::new(encryption(settings.tls == Tls::Verify))).await?;
                Ok((client, tokio::spawn(async move { drop(moves.await) })))
            };
            timeout(CONNECT_TIME, made).await
        });
        match client {
            Ok(Ok((client, moves))) => Ok(Self { client: Some(client), moves, runtime }),
            Ok(Err(e)) => Err(told(&e)),
            Err(_) => Err(format!("no answer within {} seconds", CONNECT_TIME.as_secs())),
        }
    }

    pub fn alive(&mut self) -> bool {
        let Some(client) = &self.client else { return false };
        self.runtime.block_on(async { matches!(timeout(CONNECT_TIME, client.check_connection()).await, Ok(Ok(()))) })
    }

    pub fn run(&mut self, statements: &[Statement], together: bool) -> Result<Rows, Failed> {
        let Some(client) = self.client.as_mut() else { return Err(Failed::broken("the connection is gone")) };
        self.runtime.block_on(async {
            let work = async {
                let mut out = Gathered::default();
                if together {
                    let all = client.transaction().await.map_err(failed)?;
                    for statement in statements {
                        if let Err(why) = one(all.client(), statement, &mut out).await {
                            if !why.broken {
                                all.rollback().await.map_err(failed)?;
                            }
                            return Err(why);
                        }
                    }
                    all.commit().await.map_err(failed)?;
                } else {
                    for statement in statements {
                        one(client, statement, &mut out).await?;
                    }
                }
                Ok(out.rows)
            };
            timeout(QUERY_TIME, work).await.unwrap_or_else(|_| Err(Failed::too_slow()))
        })
    }
}

async fn one(client: &Client, statement: &Statement, out: &mut Gathered) -> Result<(), Failed> {
    let word = statement.sql.trim_start().split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("").to_ascii_uppercase();
    if matches!(word.as_str(), "BEGIN" | "START" | "COMMIT" | "END" | "ROLLBACK" | "ABORT") {
        return Err(Failed::only("a transaction is run with sql_batch, not BEGIN"));
    }
    let prepared = client.prepare(&numbered(&statement.sql)).await.map_err(failed)?;
    if prepared.params().len() != statement.params.len() {
        return Err(Failed::only(format!("the statement has places for {} values and was given {}", prepared.params().len(), statement.params.len())));
    }
    out.begin(prepared.columns().iter().map(|c| c.name().to_owned()).collect());
    let columns = prepared.columns().len();
    let rows = client.query_raw(&prepared, statement.params.iter()).await.map_err(failed)?;
    let mut rows = std::pin::pin!(rows);
    while let Some(row) = rows.try_next().await.map_err(failed)? {
        for i in 0..columns {
            out.add(row.try_get::<_, Read>(i).map_err(|e| Failed::broken(told(&e)))?.0)?;
        }
    }
    // (Of a query, that is how many rows it gave.)
    if columns == 0 || gives_what_it_changed(&statement.sql) {
        out.rows.affected += rows.rows_affected().unwrap_or(0);
    }
    Ok(())
}

/// Writes `?` places as PostgreSQL's `$1`, `$2`..., so that one statement does for every kind of
/// database. A statement with `$1` in it already is left as it is; `??` stands for a `?` itself.
/// Quoted text, names and comments are passed over.
fn numbered(sql: &str) -> String {
    let b = sql.as_bytes();
    let mut out = String::with_capacity(sql.len() + 16);
    let (mut at, mut copied, mut places, mut own) = (0, 0, 0u32, false);
    // The end of something that runs up to `end`, from `from`.
    let past = |from: usize, end: &str| sql.get(from..).and_then(|rest| rest.find(end)).map_or(b.len(), |n| from + n + end.len());
    while at < b.len() {
        let within_word = at > 0 && (b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_' || b[at - 1] >= 0x80);
        match b[at] {
            quote @ (b'\'' | b'"') => {
                // (`E'...'` takes a backslash before a quote; two quotes together are one either way.)
                let escapes = quote == b'\'' && at > 0 && matches!(b[at - 1], b'e' | b'E') && (at < 2 || !(b[at - 2].is_ascii_alphanumeric() || b[at - 2] == b'_'));
                at += 1;
                while at < b.len() && b[at] != quote {
                    at += if escapes && b[at] == b'\\' { 2 } else { 1 };
                }
                at += 1;
            }
            b'-' if b.get(at + 1) == Some(&b'-') => at = past(at, "\n"),
            b'/' if b.get(at + 1) == Some(&b'*') => {
                let mut deep = 0;
                while at < b.len() {
                    match (b[at], b.get(at + 1)) {
                        (b'/', Some(b'*')) => (deep, at) = (deep + 1, at + 2),
                        (b'*', Some(b'/')) => (deep, at) = (deep - 1, at + 2),
                        _ => at += 1,
                    }
                    if deep == 0 {
                        break;
                    }
                }
            }
            b'$' if !within_word => {
                if b.get(at + 1).is_some_and(u8::is_ascii_digit) {
                    own = true;
                    at += 2;
                } else {
                    // `$$ ... $$` and `$tag$ ... $tag$`.
                    let tag = b[at + 1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count();
                    at = if b.get(at + 1 + tag) == Some(&b'$') { past(at + tag + 2, &sql[at..at + tag + 2]) } else { at + 1 };
                }
            }
            b'?' => {
                out.push_str(&sql[copied..at]);
                if b.get(at + 1) == Some(&b'?') {
                    out.push('?');
                    at += 2;
                } else {
                    places += 1;
                    out.push('$');
                    out.push_str(&places.to_string());
                    at += 1;
                }
                copied = at;
            }
            _ => at += 1,
        }
    }
    if own {
        return sql.to_owned();
    }
    out.push_str(&sql[copied.min(sql.len())..]);
    out
}

impl ToSql for Value {
    fn to_sql(&self, _: &Type, out: &mut BytesMut) -> Result<IsNull, Box<dyn std::error::Error + Sync + Send>> {
        match self {
            Value::Null => return Ok(IsNull::Yes),
            // Written out, for the database to read as whatever the place takes.
            Value::Int(n) => out.extend_from_slice(n.to_string().as_bytes()),
            Value::Float(n) => out.extend_from_slice(n.to_string().as_bytes()),
            Value::Text(t) => out.extend_from_slice(t.as_bytes()),
            Value::Bytes(b) => out.extend_from_slice(b),
        }
        Ok(IsNull::No)
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    fn encode_format(&self, _: &Type) -> Format {
        if matches!(self, Value::Bytes(_)) { Format::Binary } else { Format::Text }
    }

    to_sql_checked!();
}

/// A value of a row.
struct Read(Value);

impl<'a> FromSql<'a> for Read {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        fn whole<const N: usize>(raw: &[u8]) -> Result<[u8; N], Box<dyn std::error::Error + Sync + Send>> {
            raw.try_into().map_err(|_| "a value of the wrong length".into())
        }
        let words = |raw: &[u8]| std::str::from_utf8(raw).map(|t| Value::Text(t.to_owned()));
        if let Kind::Domain(of) = ty.kind() {
            return Self::from_sql(of, raw);
        }
        Ok(Self(match *ty {
            Type::BOOL => Value::Int(i64::from(whole::<1>(raw)?[0] != 0)),
            Type::INT2 => Value::Int(i16::from_be_bytes(whole(raw)?).into()),
            Type::INT4 => Value::Int(i32::from_be_bytes(whole(raw)?).into()),
            Type::OID => Value::Int(u32::from_be_bytes(whole(raw)?).into()),
            Type::INT8 => Value::Int(i64::from_be_bytes(whole(raw)?)),
            Type::FLOAT4 => Value::Float(f32::from_be_bytes(whole(raw)?).into()),
            Type::FLOAT8 => Value::Float(f64::from_be_bytes(whole(raw)?)),
            Type::BYTEA => Value::Bytes(raw.to_vec()),
            Type::VOID => Value::Null,
            Type::UUID => Value::Text(uuid::Uuid::from_bytes(whole(raw)?).to_string()),
            // (A version number comes before the text.)
            Type::JSONB => words(raw.get(1..).unwrap_or_default())?,
            Type::NUMERIC => Value::Text(numeric(raw).ok_or("a number that cannot be read")?),
            Type::DATE => Value::Text(day(i64::from(i32::from_be_bytes(whole(raw)?)))),
            Type::TIMESTAMP => Value::Text(moment(i64::from_be_bytes(whole(raw)?))),
            Type::TIMESTAMPTZ => Value::Text(moment(i64::from_be_bytes(whole(raw)?)) + "+00"),
            Type::TIME => Value::Text(clock(i64::from_be_bytes(whole(raw)?))),
            Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::JSON | Type::UNKNOWN | Type::XML => words(raw)?,
            _ if matches!(ty.kind(), Kind::Enum(_)) || ty.name() == "citext" => words(raw)?,
            _ => return Err(format!("a {ty} cannot be handed over: write the column as CAST(... AS TEXT)").into()),
        }))
    }

    fn from_sql_null(_: &Type) -> Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        Ok(Self(Value::Null))
    }

    fn accepts(_: &Type) -> bool {
        true
    }
}

/// Days since 2000 as `2026-12-30`.
fn day(days: i64) -> String {
    // (Counted in years that begin in March, so that the odd day comes last.)
    let z = days + 10_957 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

/// Millionths of a second since midnight as `13:05:09.25`.
fn clock(micros: i64) -> String {
    let (seconds, part) = (micros / 1_000_000, micros % 1_000_000);
    let part = if part == 0 { String::new() } else { format!(".{part:06}").trim_end_matches('0').to_owned() };
    format!("{:02}:{:02}:{:02}{part}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

/// Millionths of a second since 2000 as `2026-12-30 13:05:09`.
fn moment(micros: i64) -> String {
    const DAY: i64 = 86_400_000_000;
    match micros {
        i64::MAX => "infinity".to_owned(),
        i64::MIN => "-infinity".to_owned(),
        _ => format!("{} {}", day(micros.div_euclid(DAY)), clock(micros.rem_euclid(DAY))),
    }
}

/// A `numeric`: groups of four digits, the place of the first, its sign and how many decimals show.
fn numeric(raw: &[u8]) -> Option<String> {
    let at = |i: usize| Some(i16::from_be_bytes(raw.get(i * 2..i * 2 + 2)?.try_into().ok()?));
    let (count, weight, sign, decimals) = (at(0)?, i32::from(at(1)?), at(2)? as u16, usize::try_from(at(3)?).ok()?);
    match sign {
        0 | 0x4000 => {}
        0xC000 => return Some("NaN".to_owned()),
        0xD000 => return Some("Infinity".to_owned()),
        0xF000 => return Some("-Infinity".to_owned()),
        _ => return None,
    }
    let digits: Vec<i16> = (0..usize::try_from(count).ok()?).map(|i| at(4 + i)).collect::<Option<_>>()?;
    let group = |place: i32| usize::try_from(weight - place).ok().and_then(|i| digits.get(i)).copied().unwrap_or(0);
    let mut out = if sign == 0x4000 { "-".to_owned() } else { String::new() };
    let whole: String = (0..=weight.max(0)).rev().map(|place| format!("{:04}", group(place))).collect();
    let whole = whole.trim_start_matches('0');
    out.push_str(if whole.is_empty() { "0" } else { whole });
    if decimals > 0 {
        let part: String = (1..=decimals.div_ceil(4) as i32).map(|place| format!("{:04}", group(-place))).collect();
        out.push('.');
        out.push_str(&part[..decimals]);
    }
    Some(out)
}

// (The same cryptography everything else here uses, which needs no more tools to build.)
#[allow(deprecated)]
fn encryption(check: bool) -> ClientConfig {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let begun = ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().expect("the usual versions of TLS");
    if check {
        let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        begun.with_root_certificates(roots).with_no_client_auth()
    } else {
        begun.dangerous().with_custom_certificate_verifier(Arc::new(Anyone(provider))).with_no_client_auth()
    }
}

/// Takes any certificate, as `sslmode=require` has always meant for PostgreSQL: nobody can read
/// along, but nothing says whose database it is. `verify-full` is for that.
#[derive(Debug)]
struct Anyone(Arc<CryptoProvider>);

impl ServerCertVerifier for Anyone {
    fn verify_server_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_numbered_but_not_in_quotes_or_comments() {
        assert_eq!(numbered("SELECT * FROM bans WHERE uuid = ? AND until > ?"), "SELECT * FROM bans WHERE uuid = $1 AND until > $2");
        assert_eq!(numbered("SELECT '?', \"a?\", ? -- ?\n, ?"), "SELECT '?', \"a?\", $1 -- ?\n, $2");
        assert_eq!(numbered("SELECT 'it''s ?', ?"), "SELECT 'it''s ?', $1");
        assert_eq!(numbered(r"SELECT E'it\'s ?', ?"), r"SELECT E'it\'s ?', $1");
        assert_eq!(numbered("SELECT $$ ? $$, $a$ ? $$ $a$, ? /* ? /* ? */ ? */"), "SELECT $$ ? $$, $a$ ? $$ $a$, $1 /* ? /* ? */ ? */");
        assert_eq!(numbered("SELECT a ?? 'x' FROM t WHERE b = ?"), "SELECT a ? 'x' FROM t WHERE b = $1");
        assert_eq!(numbered("SELECT a ? 'x' FROM t WHERE b = $1"), "SELECT a ? 'x' FROM t WHERE b = $1");
        for odd in ["", "?", "'", "'?", "E'\\", "$", "$a", "$$", "/*", "--", "é?é", "\"é"] {
            numbered(odd);
        }
    }

    #[test]
    fn days_and_moments_are_written_out() {
        assert_eq!((day(0), day(-1), day(60), day(9860)), ("2000-01-01".into(), "1999-12-31".into(), "2000-03-01".into(), "2026-12-30".into()));
        assert_eq!(moment(-500_000), "1999-12-31 23:59:59.5");
    }
}
