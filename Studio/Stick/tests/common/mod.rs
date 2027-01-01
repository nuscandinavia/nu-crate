#![allow(dead_code)]
use rusqlite::{types::ValueRef, Connection};
use std::{fs, path::PathBuf};

pub fn sticks(name: &str) -> Vec<PathBuf> {
    let Some(root) = std::env::var_os("NU_STICKS") else { return vec![] };
    let mut out = vec![];
    let mut open = vec![PathBuf::from(root)];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            if entry.path().join(name).is_file() {
                out.push(entry.path());
            } else if entry.path().is_dir() {
                open.push(entry.path());
            }
        }
    }
    out.sort();
    println!("{} folders with {name}", out.len());
    out
}

pub fn dump(db: &Connection) -> String {
    let mut out = String::new();
    for name in ["page_size", "encoding", "journal_mode", "auto_vacuum", "user_version", "application_id", "schema_version", "integrity_check"] {
        let value: String = db.query_row(&format!("PRAGMA {name}"), [], |row| Ok(plain(row.get_ref(0)?))).unwrap();
        out.push_str(&format!("{name} = {value}\n"));
    }
    let mut query = db.prepare("SELECT type,name,sql FROM sqlite_master ORDER BY rowid").unwrap();
    let items = query.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?))).unwrap().map(|row| row.unwrap()).collect::<Vec<_>>();
    for (kind, name, sql) in &items {
        out.push_str(&format!("{kind} {name}: {}\n", sql.as_deref().unwrap_or("-")));
    }
    for (_, name, _) in items.iter().filter(|(kind, ..)| kind == "table") {
        let mut query = db.prepare(&format!("SELECT rowid,* FROM \"{name}\" ORDER BY rowid")).unwrap();
        let count = query.column_count();
        out.push_str(&format!("\n[{name}]\n"));
        let mut rows = query.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let cells: Vec<String> = (0..count).map(|at| plain(row.get_ref(at).unwrap())).collect();
            out.push_str(&cells.join(" | "));
            out.push('\n');
        }
    }
    out
}

pub fn plain(value: ValueRef) -> String {
    match value {
        ValueRef::Null => "null".into(),
        ValueRef::Integer(value) => value.to_string(),
        ValueRef::Real(value) => format!("{value:?}"),
        ValueRef::Text(text) => format!("{:?}", String::from_utf8_lossy(text)),
        ValueRef::Blob(data) => format!("{data:?}"),
    }
}

pub fn differs(a: &str, b: &str) -> Option<String> {
    let mut lines = a.lines().zip(b.lines());
    let first = lines.find(|(a, b)| a != b);
    first.map(|(a, b)| format!("\n{a}\n{b}")).or_else(|| (a.len() != b.len()).then(|| format!("{} and {} lines", a.lines().count(), b.lines().count())))
}
