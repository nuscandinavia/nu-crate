use crate::backup;
use crate::book::Book;
use crate::db::{Row, Val};
use crate::guard::{self, Alone, Outcome, Step};
use crate::hash;
use crate::py::{self, truthy, Ask};
use crate::say::say;
use crate::time::{local, Moment};
use crate::trouble::{need, refused, Res};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

const KEPT: usize = 5;
const CHANGED: &str = "Rekordbox has changed since, so this cannot be undone.";
const LEFT: &str = "A track has left Rekordbox since. Refresh the library and try again.";
const WRONG: &str = "Rekordbox did not take the set as planned.";

fn own(key: &str, rest: &str) -> String {
    hash::uuid5(&hash::URL, &format!("nu-crate:set:{key}{rest}"))
}

fn world(at: &Value) -> String {
    let at = Moment::of(py::number(at).unwrap_or(0.0));
    Moment { secs: at.secs, micros: 0 }.stored()
}

#[derive(Clone)]
struct Item {
    id: String,
    seq: Option<i64>,
    name: String,
    kind: Option<i64>,
    parent: String,
    made: String,
    uuid: String,
    gone: bool,
}

struct Shelf(Vec<Item>);

impl Shelf {
    fn read(book: &Book) -> Res<Self> {
        let look = |r: &Row| Item {
            id: r.id(),
            seq: r.at("Seq").whole(),
            name: r.text("Name"),
            kind: r.at("Attribute").whole(),
            parent: r.text("ParentID"),
            made: r.text("DateCreated"),
            uuid: r.text("UUID"),
            gone: r.on("rb_local_deleted"),
        };
        Ok(Shelf(book.rows("select * from djmdHistory order by rowid", &[])?.iter().map(look).collect()))
    }
    fn get(&self, id: &str) -> Option<&Item> {
        self.0.iter().find(|i| i.id == id)
    }
    fn inside(&self, parent: &str) -> Vec<usize> {
        let mut all: Vec<usize> = (0..self.0.len()).filter(|n| self.0[*n].parent == parent && !self.0[*n].gone).collect();
        all.sort_by_key(|n| (self.0[*n].seq.unwrap_or(0), self.0[*n].id.clone()));
        all
    }
    fn order(&mut self, book: &mut Book, rows: &[usize], from: i64) -> Res<()> {
        for (n, row) in rows.iter().enumerate() {
            let seq = from + n as i64;
            if self.0[*row].seq != Some(seq) {
                self.0[*row].seq = Some(seq);
                book.step("djmdHistory", &self.0[*row].id.clone(), vec![("Seq", seq.into())])?;
            }
        }
        Ok(())
    }
    fn place(&mut self, book: &mut Book, mut row: Item, later: impl Fn(&Item, &Item) -> bool) -> Res<i64> {
        let near = self.inside(&row.parent);
        let spot = near.iter().position(|n| later(&self.0[*n], &row)).unwrap_or(near.len());
        self.order(book, &near[..spot], 1)?;
        self.order(book, &near[spot..], spot as i64 + 2)?;
        row.seq = Some(spot as i64 + 1);
        self.0.retain(|i| i.id != row.id);
        self.0.push(row);
        Ok(spot as i64 + 1)
    }
    fn even(&self, parent: &str) -> bool {
        self.inside(parent).iter().enumerate().all(|(n, i)| self.0[*i].seq == Some(n as i64 + 1))
    }
}

type Plays = HashMap<String, (Option<i64>, bool)>;

fn known(book: &Book) -> Res<Plays> {
    Ok(book.rows("select ID, DJPlayCount, rb_local_deleted from djmdContent", &[])?.into_iter().map(|r| (r.vals[0].text(), (r.vals[1].whole(), r.vals[2].truthy()))).collect())
}

fn state(mut cols: Vec<(&'static str, Val)>, usn: i64, made: &str) -> Vec<(&'static str, Val)> {
    for name in ["rb_data_status", "rb_local_data_status", "rb_local_deleted", "rb_local_synced"] {
        cols.push((name, Val::Int(0)));
    }
    cols.extend([("usn", Val::Null), ("rb_local_usn", usn.into()), ("created_at", made.into()), ("updated_at", made.into())]);
    cols
}

fn songs(plan: &Value) -> Vec<(String, Value)> {
    plan["set"].list("plays").iter().map(|p| (p.get(0).map(py::shown).unwrap_or_default(), p.get(1).cloned().unwrap_or(Value::Null))).collect()
}

fn missing(songs: &[(String, Value)], known: &Plays) -> bool {
    songs.iter().any(|(id, _)| known.get(id).is_none_or(|k| k.1))
}

#[derive(Default)]
struct Tally {
    order: Vec<String>,
    count: HashMap<String, i64>,
}

impl Tally {
    fn up(&mut self, id: &str) -> i64 {
        if !self.count.contains_key(id) {
            self.order.push(id.into());
        }
        let n = self.count.entry(id.into()).or_default();
        *n += 1;
        *n
    }
    fn bare(&self, known: &Plays) -> Vec<Value> {
        self.order.iter().filter(|id| known[*id].0.is_none()).map(|id| id.as_str().into()).collect()
    }
}

fn play(book: &mut Book, key: &str, list: &str, n: i64, track: i64, song: &(String, Value), usn: i64) -> Res<String> {
    let (id, uuid) = (own(key, &format!(":song:{n}")), own(key, &format!(":mark:{n}")));
    if book.get("djmdSongHistory", &id)?.is_some() {
        return refused("This part of the set is already in Rekordbox.");
    }
    let cols = vec![("ID", id.as_str().into()), ("HistoryID", list.into()), ("ContentID", song.0.as_str().into()), ("TrackNo", track.into()), ("UUID", uuid.into())];
    book.insert("djmdSongHistory", state(cols, usn, &world(&song.1)))?;
    Ok(id)
}

fn alive(book: &Book, list: &str) -> Res<Vec<Row>> {
    book.rows("select * from djmdSongHistory where HistoryID=? and not rb_local_deleted order by TrackNo", &[&list])
}

fn proven(book: &Book, list: &str, want: &[(String, Value)], more: bool) -> Res<()> {
    let all = alive(book, list)?;
    need(all.len() >= want.len() && !want.is_empty(), WRONG)?;
    let mine = &all[all.len() - want.len()..];
    need(more || all.len() == want.len() && mine[0].int("TrackNo") == 1, WRONG)?;
    let first = mine[0].int("TrackNo");
    let fits = |(n, (row, song)): (usize, (&Row, &(String, Value)))| row.text("ContentID") == song.0 && row.int("TrackNo") == first + n as i64 && row.text("created_at") == world(&song.1);
    need(mine.iter().zip(want).enumerate().all(fits), WRONG)?;
    let shelf = Shelf::read(book)?;
    let parent = shelf.get(list).map(|l| l.parent.clone()).unwrap_or_default();
    need(shelf.get(&parent).is_some_and(|p| shelf.get(&p.parent).is_some()) && (more || shelf.even(&parent)), WRONG)
}

fn extend(book: &mut Book, plan: &Value, id: &str, have: usize) -> Res<Value> {
    let (songs, key) = (songs(plan), plan["set"].get("mark").map(py::shown).unwrap_or_default());
    let (shelf, known) = (Shelf::read(book)?, known(book)?);
    let old = alive(book, id)?;
    let Some(row) = shelf.get(id).filter(|r| !r.gone && !old.is_empty()) else { return refused("This set is gone from Rekordbox. Refresh the library and try again.") };
    if row.kind != Some(0) || have != old.len() || !old.iter().zip(&songs).all(|(row, song)| row.text("ContentID") == song.0) {
        return refused("The start of this set has changed. Refresh the library and try again.");
    }
    if songs.len() <= have || missing(&songs[have..], &known) {
        return refused(LEFT);
    }
    let (add, last) = (plan.get("count").is_none_or(truthy), old.iter().map(|r| r.int("TrackNo")).max().unwrap_or(0));
    let (mut count, mut made) = (Tally::default(), vec![]);
    for (n, song) in songs[have..].iter().enumerate() {
        let (n, usn) = (n as i64 + 1, book.next());
        if n == 1 {
            book.put("djmdHistory", id, usn, vec![])?;
        }
        made.push(Value::from(play(book, &key, id, n, last + n, song, usn)?));
        if add {
            let by = known[&song.0].0.unwrap_or(0).checked_add(count.up(&song.0)).ok_or_else(|| crate::trouble::Trouble::Refused("The play count is too large.".into()))?;
            book.put("djmdContent", &song.0, usn, vec![("DJPlayCount", by.into())])?;
        }
    }
    proven(book, id, &songs[have..], true)?;
    Ok(json!({"history": id, "name": row.name, "at": plan["set"].number("at"), "folders": [], "songs": made, "counted": add, "kept": false, "more": true, "bare": count.bare(&known)}))
}

fn numbered(wanted: &str, taken: &HashSet<String>) -> String {
    let cut = wanted.rfind(" (USB ").filter(|at| {
        let tail = &wanted[at + 6..];
        tail.len() > 1 && tail.ends_with(')') && tail[..tail.len() - 1].chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
    });
    let (head, tail) = wanted.split_at(cut.unwrap_or(wanted.len()));
    let mut name = wanted.to_string();
    let mut n = 0;
    while taken.contains(&name) {
        n += 1;
        name = format!("{head} ({n}){tail}");
    }
    name
}

pub fn send(book: &mut Book, plan: &Value) -> Res<Value> {
    let set = &plan["set"];
    let (at, songs, have) = (set.number("at").unwrap_or(0), songs(plan), set.number("have").unwrap_or(0));
    if let Some(id) = set.some("history") {
        return extend(book, plan, &py::shown(id), have.max(0) as usize);
    }
    let key = set.some("mark").map(py::shown).unwrap_or_else(|| at.to_string());
    let (mut shelf, known, day, mark) = (Shelf::read(book)?, known(book)?, local(at), own(&key, ""));
    let old = shelf.0.iter().find(|i| i.uuid == mark).cloned();
    if old.as_ref().is_some_and(|o| !o.gone) {
        return refused("This set is already in Rekordbox.");
    }
    if songs.is_empty() || missing(&songs, &known) {
        return refused(LEFT);
    }
    let (year, made_at) = (format!("{:04}", day.year), world(&at.into()));
    let month = format!("{year}{:02}", day.month);
    let mut made: Vec<Value> = vec![];
    for (id, name, parent) in [(&year, year.clone(), "root"), (&month, day.month.to_string(), &year)] {
        match shelf.get(id) {
            Some(there) if there.kind == Some(1) && !there.gone => continue,
            Some(_) => return refused("The history folders of Rekordbox look different than usual. Nothing was written."),
            None => {}
        }
        let row = Item { id: id.clone(), seq: Some(0), name: name.clone(), kind: Some(1), parent: parent.into(), made: day.text(), uuid: id.clone(), gone: false };
        let rank = |i: &Item| if i.kind == Some(1) && !i.id.is_empty() && i.id.bytes().all(|b| b.is_ascii_digit()) { i.id.parse::<i128>().unwrap_or(0) } else { 0 };
        let seq = shelf.place(book, row, |a, b| rank(a) > rank(b))?;
        let usn = book.next();
        let cols = vec![("ID", id.into()), ("Seq", seq.into()), ("Name", name.into()), ("Attribute", Val::Int(1)), ("ParentID", parent.into()), ("DateCreated", day.text().into()), ("UUID", id.into())];
        book.swap("djmdHistory", state(cols, usn, &made_at))?;
        made.push(id.as_str().into());
    }
    let wanted = Some(set.text("name").trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("HISTORY {}", day.day_text()));
    let name = numbered(&wanted, &shelf.0.iter().filter(|i| !i.gone).map(|i| i.name.clone()).collect());
    let id = match &old {
        Some(old) => old.id.clone(),
        None => {
            let numbers = (0..1000).map(|n| u32::from_str_radix(&own(&key, &format!(":list:{n}"))[..8], 16).unwrap_or(0));
            match numbers.into_iter().find(|n| *n > 9_999_999 && shelf.get(&n.to_string()).is_none()) {
                Some(n) => n.to_string(),
                None => return refused("Rekordbox has no room for another set."),
            }
        }
    };
    let row = Item { id: id.clone(), seq: Some(0), name: name.clone(), kind: Some(0), parent: month.clone(), made: day.text(), uuid: mark.clone(), gone: false };
    let seq = shelf.place(book, row, |a, b| a.made > b.made)?;
    let (mut count, add, mut entries) = (Tally::default(), plan.get("count").is_none_or(truthy) && old.is_none(), vec![]);
    for (n, song) in songs.iter().enumerate() {
        let (n, usn) = (n as i64 + 1, book.next());
        if n == 1 {
            let cols = vec![("ID", id.as_str().into()), ("Seq", seq.into()), ("Name", name.as_str().into()), ("Attribute", Val::Int(0)), ("ParentID", month.as_str().into()), ("DateCreated", day.text().into()), ("UUID", mark.as_str().into())];
            book.swap("djmdHistory", state(cols, usn, &made_at))?;
            for song in book.rows("select ID from djmdSongHistory where HistoryID=?", &[&id])? {
                book.delete("djmdSongHistory", &song.id())?;
            }
        }
        entries.push(Value::from(play(book, &key, &id, n, n, song, usn)?));
        if add && n > have {
            let by = known[&song.0].0.unwrap_or(0).checked_add(count.up(&song.0)).ok_or_else(|| crate::trouble::Trouble::Refused("The play count is too large.".into()))?;
            book.put("djmdContent", &song.0, usn, vec![("DJPlayCount", by.into())])?;
        }
    }
    proven(book, &id, &songs, false)?;
    Ok(json!({"history": id, "name": name, "at": at, "folders": made, "songs": entries, "counted": add, "have": have, "kept": old.is_some(), "bare": count.bare(&known)}))
}

fn undo(book: &mut Book, receipt: &Value) -> Res<Value> {
    let id = receipt.text("history");
    let (mut shelf, known) = (Shelf::read(book)?, known(book)?);
    let mine = receipt.list("songs");
    let more = receipt.some("more").is_some();
    let mut songs = book.rows("select * from djmdSongHistory where HistoryID=? order by TrackNo", &[&id])?;
    if more {
        songs = if songs.len() > mine.len() { songs.split_off(songs.len() - mine.len()) } else { vec![] };
    }
    let row = shelf.get(id).filter(|r| !r.gone).cloned();
    let expected = receipt.list("contents");
    if expected.is_empty() || !songs.iter().map(|s| s.text("ContentID")).eq(expected.iter().map(py::shown)) {
        return refused(CHANGED);
    }
    let same = songs.iter().map(|s| s.id()).eq(mine.iter().map(py::shown)) && !songs.iter().any(|s| s.on("rb_local_deleted"));
    let Some(row) = row.filter(|_| same) else { return refused(CHANGED) };
    if receipt.some("counted").is_some() {
        let mut count = Tally::default();
        songs.iter().skip(receipt.number("have").unwrap_or(0).max(0) as usize).for_each(|s| {
            count.up(&s.text("ContentID"));
        });
        for song in &count.order {
            let Some((old, _)) = known.get(song) else { continue };
            let by = (old.unwrap_or(0) - count.count[song]).max(0);
            let bare = by == 0 && receipt.list("bare").iter().any(|b| py::shown(b) == *song);
            book.step("djmdContent", song, vec![("DJPlayCount", if bare { Val::Null } else { by.into() })])?;
        }
    }
    let mut done: Map<String, Value> = receipt.as_object().cloned().unwrap_or_default();
    done.insert("undone".into(), true.into());
    if more {
        for song in &songs {
            book.delete("djmdSongHistory", &song.id())?;
        }
        need(!alive(book, id)?.is_empty(), WRONG)?;
        return Ok(Value::Object(done));
    }
    if receipt.some("kept").is_some() {
        let usn = book.next();
        for song in &songs {
            book.put("djmdSongHistory", &song.id(), usn, vec![("rb_local_deleted", Val::Int(1))])?;
        }
        book.put("djmdHistory", id, usn, vec![("rb_local_deleted", Val::Int(1))])?;
    } else {
        for song in &songs {
            book.delete("djmdSongHistory", &song.id())?;
        }
        book.delete("djmdHistory", id)?;
    }
    shelf.0.retain(|i| i.id != id);
    let near = shelf.inside(&row.parent);
    shelf.order(book, &near, 1)?;
    for folder in receipt.list("folders").iter().rev().map(py::shown) {
        let Some(own) = shelf.get(&folder).cloned() else { continue };
        if shelf.0.iter().any(|i| i.parent == folder) {
            continue;
        }
        book.delete("djmdHistory", &folder)?;
        shelf.0.retain(|i| i.id != folder);
        let near = shelf.inside(&own.parent);
        shelf.order(book, &near, 1)?;
    }
    need(alive(book, id)?.is_empty(), WRONG)?;
    Ok(Value::Object(done))
}

struct Sets<'p> {
    plan: &'p Value,
    receipt: Option<&'p Value>,
}

impl Step for Sets<'_> {
    fn change(&self, book: &mut Book) -> Res<Outcome> {
        let start = book.usn;
        let done = match self.receipt {
            Some(receipt) => {
                let answer = undo(book, receipt)?;
                if book.usn == start {
                    book.next();
                }
                answer
            }
            None => {
                let mut result = send(book, self.plan)?;
                result["contents"] = alive(book, result.text("history"))?.iter().rev().take(result.list("songs").len()).rev().map(|s| Value::from(s.text("ContentID"))).collect::<Vec<_>>().into();
                result
            }
        };
        Ok(py::map(vec![("sets", json!([done])), ("steps", (book.usn - start).into())]))
    }
}

pub fn receipt(saved: &Path, value: &Value) -> Res<()> {
    crate::area::put(&saved.join("receipt.json"), py::dumps(value, py::TALK).as_bytes())
}

pub fn run(plan: &Value, library: &Path, backups: Option<&Path>) -> Res<()> {
    if plan.number("version") != Some(1) || plan.get("undo").is_some() == plan.get("set").is_some() {
        return refused("There is nothing to write.");
    }
    crate::shape::set(plan)?;
    let old = plan.get("undo").map(|path| crate::tracks::read(Path::new(&py::shown(path)))).transpose()?;
    let own: Alone = guard::alone(library, backups)?;
    let after = |outcome: &Outcome, saved: &Path, _: i64, _: &Value| receipt(saved, &outcome["sets"][0]);
    let (outcome, saved) = guard::write(&own, if old.is_some() { "undo-set" } else { "set" }, &Sets { plan, receipt: old.as_ref() }, &after)?;
    let done = &outcome["sets"][0];
    let mut all: Vec<_> = backup::named(&own.backups).into_iter().filter(|(_, tag, path)| matches!(tag.as_str(), "set" | "undo-set") && *path != saved && path.join("receipt.json").is_file() && backup::belongs(path, &own.library)).collect();
    let extra = (all.len() + 1).saturating_sub(KEPT);
    for (_, _, path) in all.drain(..extra) {
        let _ = std::fs::remove_dir_all(path);
    }
    say("done", vec![("receipt", saved.join("receipt.json").to_string_lossy().into()), ("history", done["history"].clone()), ("name", done["name"].clone())]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_before_the_stick_name() {
        let taken: HashSet<String> = ["SET", "SET (1)", "SET (USB a1)", "x (USB G)"].iter().map(|s| s.to_string()).collect();
        assert_eq!(numbered("SET", &taken), "SET (2)");
        assert_eq!(numbered("SET (USB a1)", &taken), "SET (1) (USB a1)");
        assert_eq!(numbered("x (USB G)", &taken), "x (USB G) (1)");
        assert_eq!(numbered("new", &taken), "new");
    }
}
