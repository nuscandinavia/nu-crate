use crate::hash;
use crate::phrase::{GIVEN, MASK, MISSING, PASS};
use crate::trouble::{failed, Res};
use rusqlite::types::{ToSql, ToSqlOutput, ValueRef};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;

#[derive(Clone, Debug)]
pub enum Val {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Raw(Vec<u8>),
    Blob(Vec<u8>),
}

impl Val {
    pub fn read(v: ValueRef) -> Val {
        match v {
            ValueRef::Null => Val::Null,
            ValueRef::Integer(n) => Val::Int(n),
            ValueRef::Real(n) => Val::Real(n),
            ValueRef::Text(t) => match std::str::from_utf8(t) {
                Ok(t) => Val::Text(t.to_string()),
                Err(_) => Val::Raw(t.to_vec()),
            },
            ValueRef::Blob(b) => Val::Blob(b.to_vec()),
        }
    }
    pub fn text(&self) -> String {
        match self {
            Val::Null => String::new(),
            Val::Int(n) => n.to_string(),
            Val::Real(n) => crate::py::float(*n),
            Val::Text(t) => t.clone(),
            Val::Raw(b) | Val::Blob(b) => String::from_utf8_lossy(b).into_owned(),
        }
    }
    pub fn int(&self) -> i64 {
        self.whole().unwrap_or(0)
    }
    pub fn whole(&self) -> Option<i64> {
        match self {
            Val::Int(n) => Some(*n),
            Val::Real(n) => Some(*n as i64),
            Val::Text(t) => t.trim().parse().ok(),
            _ => None,
        }
    }
    pub fn real(&self) -> f64 {
        match self {
            Val::Int(n) => *n as f64,
            Val::Real(n) => *n,
            Val::Text(t) => t.trim().parse().unwrap_or(0.0),
            _ => 0.0,
        }
    }
    pub fn truthy(&self) -> bool {
        match self {
            Val::Null => false,
            Val::Int(n) => *n != 0,
            Val::Real(n) => *n != 0.0,
            Val::Text(t) => !t.is_empty(),
            Val::Raw(b) | Val::Blob(b) => !b.is_empty(),
        }
    }
    pub fn null(&self) -> bool {
        matches!(self, Val::Null)
    }
    pub fn json(&self) -> Value {
        match self {
            Val::Null => Value::Null,
            Val::Int(n) => (*n).into(),
            Val::Real(n) => serde_json::Number::from_f64(*n).map(Value::Number).unwrap_or(Value::Null),
            other => Value::String(other.text()),
        }
    }
    pub fn of(v: &Value) -> Val {
        match v {
            Value::Null => Val::Null,
            Value::Bool(b) => Val::Int(*b as i64),
            Value::Number(n) => n.as_i64().map(Val::Int).unwrap_or_else(|| Val::Real(n.as_f64().unwrap_or(0.0))),
            Value::String(s) => Val::Text(s.clone()),
            other => Val::Text(other.to_string()),
        }
    }
    pub fn same(&self, other: &Val) -> bool {
        match (self, other) {
            (Val::Null, Val::Null) => true,
            (Val::Int(a), Val::Int(b)) => a == b,
            (Val::Int(a), Val::Real(b)) | (Val::Real(b), Val::Int(a)) => *a as f64 == *b,
            (Val::Real(a), Val::Real(b)) => a == b,
            (Val::Text(a), Val::Text(b)) => a == b,
            (Val::Raw(a), Val::Raw(b)) | (Val::Blob(a), Val::Blob(b)) => a == b,
            _ => false,
        }
    }
    pub fn stored_as(&self, found: &Val) -> bool {
        if self.same(found) {
            return true;
        }
        match (self, found) {
            (Val::Text(t), Val::Int(n)) => t.trim().parse::<f64>().is_ok_and(|v| v == *n as f64),
            (Val::Text(t), Val::Real(n)) => t.trim().parse::<f64>().is_ok_and(|v| v == *n),
            (Val::Int(n), Val::Text(t)) => *t == n.to_string(),
            (Val::Real(n), Val::Text(t)) => t.parse::<f64>().is_ok_and(|v| v == *n),
            _ => false,
        }
    }
}

impl ToSql for Val {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Borrowed(match self {
            Val::Null => ValueRef::Null,
            Val::Int(n) => ValueRef::Integer(*n),
            Val::Real(n) => ValueRef::Real(*n),
            Val::Text(t) => ValueRef::Text(t.as_bytes()),
            Val::Raw(b) => ValueRef::Text(b),
            Val::Blob(b) => ValueRef::Blob(b),
        }))
    }
}

impl From<&str> for Val {
    fn from(v: &str) -> Val {
        Val::Text(v.into())
    }
}
impl From<String> for Val {
    fn from(v: String) -> Val {
        Val::Text(v)
    }
}
impl From<&String> for Val {
    fn from(v: &String) -> Val {
        Val::Text(v.clone())
    }
}
impl From<i64> for Val {
    fn from(v: i64) -> Val {
        Val::Int(v)
    }
}
impl From<Option<String>> for Val {
    fn from(v: Option<String>) -> Val {
        v.map(Val::Text).unwrap_or(Val::Null)
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub names: Arc<Vec<String>>,
    pub vals: Vec<Val>,
}

static NOTHING: Val = Val::Null;

impl Row {
    pub fn at(&self, name: &str) -> &Val {
        self.names.iter().position(|n| n == name).map(|n| &self.vals[n]).unwrap_or(&NOTHING)
    }
    pub fn text(&self, name: &str) -> String {
        self.at(name).text()
    }
    pub fn int(&self, name: &str) -> i64 {
        self.at(name).int()
    }
    pub fn on(&self, name: &str) -> bool {
        self.at(name).truthy()
    }
    pub fn id(&self) -> String {
        self.at("ID").text()
    }
}

type Known = Mutex<Option<HashMap<[u8; 16], [u8; 32]>>>;
static KNOWN: Known = Mutex::new(None);

pub fn salt(path: &Path) -> Res<[u8; 16]> {
    if !GIVEN {
        return failed(MISSING);
    }
    let mut salt = [0; 16];
    let mut file = std::fs::File::open(path)?;
    if file.read_exact(&mut salt).is_err() || &salt == b"SQLite format 3\0" {
        return failed(crate::trouble::DAMAGED);
    }
    Ok(salt)
}

fn unlock(salt: [u8; 16]) -> String {
    let mut known = KNOWN.lock().unwrap();
    let key = *known.get_or_insert_with(HashMap::new).entry(salt).or_insert_with(|| {
        let pass: String = PASS.iter().zip(MASK.iter().cycle()).map(|(a, b)| (a ^ b) as char).collect();
        hash::derived(&pass, &salt, 256_000)
    });
    format!("pragma key=\"x'{}{}'\"", hash::hex(&key), hash::hex(&salt))
}

fn prepared(con: Connection, salt: [u8; 16]) -> Res<Connection> {
    con.execute_batch(&unlock(salt))?;
    con.execute_batch("pragma foreign_keys=0; pragma cache_size=-65536; pragma temp_store=2")?;
    con.set_prepared_statement_cache_capacity(128);
    con.query_row("select count(*) from sqlite_master", [], |_| Ok(()))?;
    Ok(con)
}

#[cfg(test)]
pub fn made(path: &Path) -> Res<Connection> {
    prepared(Connection::open(path)?, *b"synthetic-tables")
}

#[cfg(test)]
pub fn create(path: &Path, salt: [u8; 16]) -> Connection {
    let con = Connection::open(path).unwrap();
    con.execute_batch(&format!("{}; pragma journal_mode=wal", unlock(salt))).unwrap();
    con
}

pub fn open(path: &Path) -> Res<Connection> {
    let salt = salt(path)?;
    let con = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    con.busy_timeout(std::time::Duration::from_secs(5))?;
    prepared(con, salt)
}

pub fn look(path: &Path) -> Res<Connection> {
    let salt = salt(path)?;
    let wal = path.with_file_name("master.db-wal");
    if std::fs::metadata(wal).map(|m| m.len()).unwrap_or(0) == 0 {
        return alone(path);
    }
    let con = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    con.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    let con = prepared(con, salt)?;
    con.execute_batch("pragma query_only=1")?;
    Ok(con)
}

pub fn alone(path: &Path) -> Res<Connection> {
    let salt = salt(path)?;
    let text = path.to_str().ok_or_else(|| crate::trouble::Trouble::Failed("The folder of the Rekordbox library has a name that cannot be read.".into()))?;
    let uri = format!("file:{}?immutable=1", crate::py::quoted(text));
    let con = Connection::open_with_flags(uri, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI)?;
    prepared(con, salt)
}

pub fn rows(con: &Connection, sql: &str, args: &[&dyn ToSql]) -> Res<Vec<Row>> {
    let mut ask = con.prepare_cached(sql)?;
    let names = Arc::new(ask.column_names().iter().map(|n| n.to_string()).collect::<Vec<_>>());
    let mut found = ask.query(args)?;
    let mut out = Vec::new();
    while let Some(row) = found.next()? {
        let vals = (0..names.len()).map(|n| row.get_ref(n).map(Val::read)).collect::<Result<_, _>>()?;
        out.push(Row { names: names.clone(), vals });
    }
    Ok(out)
}

pub fn row(con: &Connection, sql: &str, args: &[&dyn ToSql]) -> Res<Option<Row>> {
    Ok(rows(con, sql, args)?.into_iter().next())
}

pub fn one(con: &Connection, sql: &str, args: &[&dyn ToSql]) -> Res<Val> {
    Ok(row(con, sql, args)?.map(|r| r.vals.into_iter().next().unwrap_or(Val::Null)).unwrap_or(Val::Null))
}

pub fn count(con: &Connection) -> Res<i64> {
    match one(con, "select int_1 from agentRegistry where registry_id='localUpdateCount'", &[])? {
        Val::Int(n) => Ok(n),
        _ => failed("The Rekordbox library has no change counter. Open Rekordbox once, quit it and try again."),
    }
}

pub fn tables(con: &Connection) -> Res<Vec<String>> {
    Ok(rows(con, "select name from sqlite_master where type='table' and name not like 'sqlite_%' order by name", &[])?.into_iter().map(|r| r.vals[0].text()).collect())
}

pub fn columns(con: &Connection, table: &str) -> Res<Vec<String>> {
    Ok(rows(con, &format!("pragma table_info(\"{}\")", table.replace('"', "\"\"")), &[])?.into_iter().map(|r| r.text("name")).collect())
}
