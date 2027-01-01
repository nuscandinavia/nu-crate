use crate::area::Area;
use crate::db::{self, Row, Val};
use crate::fault;
use crate::hash;
use crate::time::Moment;
use crate::trouble::{failed, Res};
use crate::watch::{self, Journal};
use rusqlite::types::ToSql;
use rusqlite::Connection;
use std::collections::HashMap;

pub const AGAIN: &str = "Rekordbox has newer values. Look at the list and try again.";
pub const VERSION: &str = "This plan was made by another version.";

pub struct Dice {
    seed: [u8; 32],
    turn: u64,
}

impl Dice {
    pub fn new(seed: [u8; 32]) -> Self {
        Dice { seed, turn: 0 }
    }
    fn roll(&mut self) -> [u8; 32] {
        self.turn += 1;
        hash::sha256(&[self.seed.as_slice(), &self.turn.to_le_bytes()].concat())
    }
    pub fn uuid(&mut self) -> String {
        hash::uuid4_of(self.roll()[..16].try_into().unwrap())
    }
    pub fn id(&mut self, short: bool) -> u32 {
        loop {
            let n = u32::from_le_bytes(self.roll()[..4].try_into().unwrap()) >> if short { 4 } else { 0 };
            if n >= 100 {
                return n;
            }
        }
    }
}

pub struct Book<'a> {
    pub con: &'a Connection,
    pub area: &'a mut Area,
    pub now: Moment,
    pub stamp: String,
    pub start: i64,
    pub usn: i64,
    pub dice: Dice,
    pub journal: Journal,
    room: Vec<u8>,
    shapes: HashMap<String, String>,
    pub shared: Option<std::collections::HashSet<String>>,
    trail: Option<Vec<(String, i64, Option<Option<watch::Mark>>)>>,
}

pub type Cols<'c> = Vec<(&'c str, Val)>;

impl<'a> Book<'a> {
    pub fn new(con: &'a Connection, area: &'a mut Area, now: Moment, seed: [u8; 32]) -> Res<Self> {
        let start = db::count(con)?;
        Ok(Book { con, area, now, stamp: now.stored(), start, usn: start, dice: Dice::new(seed), journal: Journal::new(), room: vec![], shapes: HashMap::new(), shared: None, trail: None })
    }
    pub fn attempt<T>(&mut self, run: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        self.con.execute_batch("savepoint song")?;
        let (usn, turn) = (self.usn, self.dice.turn);
        self.trail = Some(vec![]);
        self.area.begin();
        let done = run(self);
        let trail = self.trail.take().unwrap_or_default();
        self.area.end(done.is_ok());
        if done.is_ok() {
            self.con.execute_batch("release song")?;
            return done;
        }
        self.con.execute_batch("rollback to song; release song")?;
        (self.usn, self.dice.turn) = (usn, turn);
        for (table, at, old) in trail.into_iter().rev() {
            let Some(rows) = self.journal.get_mut(&table) else { continue };
            match old {
                Some(mark) => rows.insert(at, mark),
                None => rows.remove(&at),
            };
            if rows.is_empty() {
                self.journal.remove(&table);
            }
        }
        done
    }
    fn note(&mut self, table: &str, at: i64, mark: Option<watch::Mark>) {
        let old = self.journal.entry(table.into()).or_default().insert(at, mark);
        if let Some(trail) = self.trail.as_mut() {
            trail.push((table.into(), at, old));
        }
    }
    pub fn rows(&self, sql: &str, args: &[&dyn ToSql]) -> Res<Vec<Row>> {
        db::rows(self.con, sql, args)
    }
    pub fn row(&self, sql: &str, args: &[&dyn ToSql]) -> Res<Option<Row>> {
        db::row(self.con, sql, args)
    }
    pub fn get(&self, table: &str, id: &str) -> Res<Option<Row>> {
        db::row(self.con, &format!("select * from {table} where ID=?"), &[&id])
    }
    pub fn next(&mut self) -> i64 {
        self.usn += 1;
        self.usn
    }
    pub fn unused(&mut self, table: &str, short: bool) -> Res<String> {
        loop {
            let id = self.dice.id(short).to_string();
            if self.row(&format!("select 1 from {table} where ID=?"), &[&id])?.is_none() {
                return Ok(id);
            }
        }
    }
    fn seen(&mut self, table: &str, at: i64) -> Res<Row> {
        let mut ask = self.con.prepare_cached(&format!("select rowid as \"-\", * from {table} where rowid=?"))?;
        let names: Vec<String> = ask.column_names()[1..].iter().map(|n| n.to_string()).collect();
        let count = ask.column_count();
        let mut found = ask.query([at])?;
        let Some(row) = found.next()? else { return failed("Rekordbox did not take a change.") };
        let mark = watch::mark(row, 1, count, &mut self.room)?;
        let vals = (1..count).map(|n| row.get_ref(n).map(Val::read)).collect::<Result<_, _>>()?;
        drop(found);
        drop(ask);
        self.note(table, at, Some(mark));
        Ok(Row { names: names.into(), vals })
    }
    fn place(&self, table: &str, key: &str, id: &str) -> Res<Option<i64>> {
        Ok(db::row(self.con, &format!("select rowid from {table} where {key}=?"), &[&id])?.map(|r| r.vals[0].int()))
    }
    fn lay(&mut self, verb: &str, table: &str, cols: Cols) -> Res<Row> {
        fault::at("insert")?;
        let names: Vec<&str> = cols.iter().map(|c| c.0).collect();
        let key = format!("{verb}{table}{}", names.join(","));
        let sql = self.shapes.entry(key).or_insert_with(|| format!("{verb} into {table} ({}) values ({})", names.join(","), vec!["?"; names.len()].join(","))).clone();
        let args: Vec<&dyn ToSql> = cols.iter().map(|c| &c.1 as &dyn ToSql).collect();
        self.con.prepare_cached(&sql)?.execute(args.as_slice())?;
        let row = self.seen(table, self.con.last_insert_rowid())?;
        if cols.iter().any(|(name, v)| !v.stored_as(row.at(name))) {
            return failed("Rekordbox did not take a new entry as planned.");
        }
        Ok(row)
    }
    pub fn insert(&mut self, table: &str, cols: Cols) -> Res<Row> {
        self.lay("insert", table, cols)
    }
    pub fn swap(&mut self, table: &str, cols: Cols) -> Res<Row> {
        let id = cols.iter().find(|c| c.0 == "ID").map(|c| c.1.text()).unwrap_or_default();
        let old = self.place(table, "ID", &id)?;
        if let Some(at) = old {
            self.note(table, at, None);
        }
        self.lay("insert or replace", table, cols)
    }
    pub fn add(&mut self, table: &str, mut cols: Cols) -> Res<Row> {
        let usn = self.next();
        for name in ["rb_data_status", "rb_local_data_status", "rb_local_deleted", "rb_local_synced"] {
            cols.push((name, Val::Int(0)));
        }
        cols.push(("rb_local_usn", Val::Int(usn)));
        let made = cols.iter().find(|c| c.0 == "created_at").map(|c| c.1.clone());
        if made.is_none() {
            cols.push(("created_at", self.stamp.as_str().into()));
        }
        cols.push(("updated_at", made.unwrap_or_else(|| self.stamp.as_str().into())));
        self.insert(table, cols)
    }
    fn change(&mut self, table: &str, key: &str, id: &str, cols: Cols) -> Res<Row> {
        fault::at("update")?;
        let Some(at) = self.place(table, key, id)? else { return failed("An entry of Rekordbox is gone.") };
        let before = db::rows(self.con, &format!("select * from {table} where rowid=?"), &[&at])?.remove(0);
        let names: Vec<&str> = cols.iter().map(|c| c.0).collect();
        let sql = self.shapes.entry(format!("={table}{}", names.join(","))).or_insert_with(|| format!("update {table} set {} where rowid=?", names.iter().map(|n| format!("{n}=?")).collect::<Vec<_>>().join(","))).clone();
        let mut args: Vec<&dyn ToSql> = cols.iter().map(|c| &c.1 as &dyn ToSql).collect();
        args.push(&at);
        if self.con.prepare_cached(&sql)?.execute(args.as_slice())? != 1 {
            return failed("Rekordbox did not take a change.");
        }
        let row = self.seen(table, at)?;
        for (n, name) in row.names.iter().enumerate() {
            let fine = match cols.iter().rev().find(|c| c.0 == name) {
                Some((_, v)) => v.stored_as(&row.vals[n]),
                None => before.vals[n].same(&row.vals[n]),
            };
            if !fine {
                return failed("Rekordbox did not take a change as planned.");
            }
        }
        Ok(row)
    }
    pub fn set(&mut self, table: &str, id: &str, cols: Cols) -> Res<Row> {
        self.change(table, "ID", id, cols)
    }
    pub fn put(&mut self, table: &str, id: &str, usn: i64, mut cols: Cols) -> Res<Row> {
        cols.push(("rb_local_usn", Val::Int(usn)));
        cols.push(("updated_at", self.stamp.as_str().into()));
        self.set(table, id, cols)
    }
    pub fn step(&mut self, table: &str, id: &str, cols: Cols) -> Res<Row> {
        let usn = self.next();
        self.put(table, id, usn, cols)
    }
    pub fn delete(&mut self, table: &str, id: &str) -> Res<()> {
        fault::at("delete")?;
        let Some(at) = self.place(table, "ID", id)? else { return failed("An entry of Rekordbox is gone.") };
        self.con.prepare_cached(&format!("delete from {table} where rowid=?"))?.execute([at])?;
        self.note(table, at, None);
        Ok(())
    }
    pub fn close(&mut self) -> Res<()> {
        if self.usn > self.start {
            let cols = vec![("int_1", Val::Int(self.usn)), ("updated_at", self.stamp.as_str().into())];
            self.change("agentRegistry", "registry_id", "localUpdateCount", cols)?;
        }
        Ok(())
    }
}
