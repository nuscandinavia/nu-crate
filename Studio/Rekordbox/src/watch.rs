use crate::db;
use crate::hash::{self, Digest};
use crate::trouble::{failed, Res, Trouble};
use rusqlite::types::ValueRef;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

pub type Mark = [u8; 16];
pub type Journal = BTreeMap<String, BTreeMap<i64, Option<Mark>>>;

pub struct Scan {
    pub shape: String,
    pub rows: BTreeMap<String, Vec<(i64, Mark)>>,
}

impl Scan {
    pub fn fingerprint(&self) -> String {
        let mut sum = Digest::new();
        sum.add(self.shape.as_bytes());
        for (name, rows) in &self.rows {
            sum.add(name.as_bytes());
            sum.add(&[0]);
            sum.add(&(rows.len() as u64).to_le_bytes());
            for (id, mark) in rows {
                sum.add(&id.to_le_bytes());
                sum.add(mark);
            }
        }
        hash::hex(&sum.done())
    }
}

pub fn mark(row: &rusqlite::Row, from: usize, count: usize, room: &mut Vec<u8>) -> Res<Mark> {
    room.clear();
    for n in from..count {
        match row.get_ref(n)? {
            ValueRef::Null => room.push(0),
            ValueRef::Integer(v) => {
                room.push(1);
                room.extend_from_slice(&v.to_le_bytes());
            }
            ValueRef::Real(v) => {
                room.push(2);
                room.extend_from_slice(&v.to_le_bytes());
            }
            ValueRef::Text(t) => {
                room.push(3);
                room.extend_from_slice(&(t.len() as u64).to_le_bytes());
                room.extend_from_slice(t);
            }
            ValueRef::Blob(t) => {
                room.push(4);
                room.extend_from_slice(&(t.len() as u64).to_le_bytes());
                room.extend_from_slice(t);
            }
        }
    }
    Ok(hash::sha256(room)[..16].try_into().unwrap())
}

fn table(con: &Connection, name: &str) -> Res<Vec<(i64, Mark)>> {
    let own = name.replace('"', "\"\"");
    let mut ask = match con.prepare(&format!("select rowid, * from \"{own}\" order by rowid")) {
        Ok(ask) => ask,
        Err(_) => con.prepare(&format!("select 0, * from \"{own}\""))?,
    };
    let (count, mut out, mut room) = (ask.column_count(), vec![], vec![]);
    let mut rows = ask.query([])?;
    while let Some(row) = rows.next()? {
        let at = match row.get_ref(0)? {
            ValueRef::Integer(n) if n != 0 => n,
            _ => out.len() as i64 + 1,
        };
        out.push((at, mark(row, 1, count, &mut room)?));
    }
    Ok(out)
}

pub fn scan(path: &Path) -> Res<Scan> {
    let con = db::open(path)?;
    let mut shape = Digest::new();
    for row in db::rows(&con, "select type, name, tbl_name, sql from sqlite_master order by type, name", &[])? {
        for v in &row.vals {
            shape.add(v.text().as_bytes());
            shape.add(&[0]);
        }
    }
    const HEAVY: &[&str] = &["djmdCue", "contentCue", "contentFile", "djmdContent", "djmdSongPlaylist", "djmdSongHistory"];
    let mut names = db::tables(&con)?;
    names.sort_by_key(|n| HEAVY.iter().position(|h| h == n).unwrap_or(HEAVY.len()));
    let (next, out, wrong) = (AtomicUsize::new(0), Mutex::new(BTreeMap::new()), Mutex::new(None::<Trouble>));
    let work = |con: &Connection| -> Res<()> {
        while let Some(name) = names.get(next.fetch_add(1, Ordering::SeqCst)) {
            let found = table(con, name)?;
            out.lock().unwrap().insert(name.clone(), found);
        }
        Ok(())
    };
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                if let Err(why) = db::open(path).and_then(|con| work(&con)) {
                    wrong.lock().unwrap().get_or_insert(why);
                }
            });
        }
        if let Err(why) = work(&con) {
            wrong.lock().unwrap().get_or_insert(why);
        }
    });
    if let Some(why) = wrong.into_inner().unwrap() {
        return Err(why);
    }
    Ok(Scan { shape: hash::hex(&shape.done()), rows: out.into_inner().unwrap() })
}

pub fn agree(before: &Scan, after: &Scan, journal: &Journal) -> Res<()> {
    const WRONG: &str = "Something outside the plan changed.";
    if before.shape != after.shape || !before.rows.keys().eq(after.rows.keys()) || journal.keys().any(|t| !before.rows.contains_key(t)) {
        return failed(WRONG);
    }
    let none = BTreeMap::new();
    for (name, old) in &before.rows {
        let own = journal.get(name).unwrap_or(&none);
        let mut want: Vec<(i64, Mark)> = old.iter().filter(|(at, _)| !own.contains_key(at)).copied().collect();
        want.extend(own.iter().filter_map(|(at, mark)| mark.map(|m| (*at, m))));
        want.sort_unstable();
        if want != after.rows[name] {
            return failed(WRONG);
        }
    }
    Ok(())
}
