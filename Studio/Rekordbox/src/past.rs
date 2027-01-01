use crate::area::{stamp, Area};
use crate::backup::{self, prune, Old, FILES};
use crate::db;
use crate::fault;
use crate::guard::{self, held, Alone, Mended, Room, LAST, MOVED, PENDING, RESTORED, TORN};
use crate::hash;
use crate::layout;
use crate::place;
use crate::py::Ask;
use crate::say::say;
use crate::time::{self, Moment};
use crate::trouble::{failed, refused, Res, Trouble};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::cell::{Cell, OnceCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

#[cfg(all(test, feature = "faults"))]
mod tests;

pub const TAG: &str = "before-restore";
pub const KEPT: usize = 5;
const THEN: &str = "restore the backup";
const LOST: &str = "This backup is not there any more.";
const OTHER: &str = "This backup belongs to another library. Nothing was restored.";
const PART: &str = "Only a part of this backup is left. It cannot be restored.";
const HURT: &str = "This backup is damaged. Nothing was restored.";
const OLDER: &str = "This backup has an older layout than NU CRATE knows. Nothing was restored.";
const NEWER: &str = "This backup has a newer layout than NU CRATE knows. Nothing was restored. Look for an update of NU CRATE.";
const GROWN: &str = "Rekordbox has given your library a layout NU CRATE does not know. Nothing was restored. Look for an update of NU CRATE.";
const SAME: &str = "Your library is already in this state.";
const CLOUD: &str = "Cloud Library Sync is on for this library and would bring the newer state back. Turn it off in Rekordbox, quit Rekordbox and try again. Nothing was restored.";
const SYNCED: &str = "This backup is from a time when Cloud Library Sync was on. Rekordbox could mix both states. Nothing was restored.";
const WRONG: &str = "The library could not be read back the way it was saved.";

struct Facts {
    tracks: i64,
    lists: i64,
    owner: String,
    cloud: bool,
    count: i64,
    turn: String,
}

fn facts(con: &Connection) -> Res<Facts> {
    let whole = |sql: &str| db::one(con, sql, &[]).map(|v| v.int());
    let turn = db::row(con, "select int_1, updated_at from agentRegistry where registry_id='localUpdateCount'", &[])?;
    Ok(Facts {
        tracks: whole("select count(*) from djmdContent where rb_local_deleted=0")?,
        lists: whole("select count(*) from djmdPlaylist where rb_local_deleted=0 and Attribute<>1")?,
        owner: db::one(con, "select DBID from djmdProperty", &[])?.text(),
        cloud: synced(con)?,
        count: turn.as_ref().map_or(0, |row| row.vals[0].int()),
        turn: turn.map_or(String::new(), |row| format!("{} {}", row.vals[0].text(), row.vals[1].text())),
    })
}

fn synced(con: &Connection) -> Res<bool> {
    let rows = db::rows(con, "select registry_id, int_1, coalesce(date_1, date_2, '') from agentRegistry where registry_id in ('lastUpdateCount', 'lastSyncTime')", &[])?;
    let count = rows.iter().find(|row| row.vals[0].text() == "lastUpdateCount");
    Ok(count.map_or_else(|| rows.iter().any(|row| row.vals[2].truthy()), |row| row.vals[1].int() > 0))
}

struct Held {
    con: Connection,
    _room: Option<Room>,
}

fn opened(saved: &Path, cheap: bool) -> Res<Held> {
    if stamp(&saved.join("master.db-wal")).is_none_or(|own| own.1 == 0) {
        return Ok(Held { con: db::alone(&saved.join("master.db"))?, _room: None });
    }
    let room = Room::new()?;
    if cheap && !(guard::clones(saved) && guard::device(saved) == guard::device(&room.0)) {
        return refused("");
    }
    for name in &FILES[..2] {
        backup::clone(&saved.join(name), &room.0.join(name))?;
    }
    Ok(Held { con: db::open(&room.0.join("master.db"))?, _room: Some(room) })
}

fn tag_words(tag: &str) -> String {
    let own = match tag {
        "publish" => "Before publishing",
        "set" => "Before adding a set",
        "undo-set" => "Before removing a set",
        "merge" => "Before merging duplicates",
        "relink" => "Before linking files",
        "undo-files" => "Before undoing a merge or a link",
        TAG => "Before restoring a backup",
        _ => "",
    };
    if !own.is_empty() {
        return own.into();
    }
    let bare = tag.strip_prefix("before-").unwrap_or(tag);
    let bare = bare.strip_prefix("nu-crate-").unwrap_or(bare);
    format!("Before {}", bare.replace(['-', '_'], " ").trim())
}

fn read(folder: &Path, name: &str) -> Value {
    fs::read(folder.join(name)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn since(manifest: &Value, name: &str) -> f64 {
    let own = |at: usize, to: usize| name.get(at..to).unwrap_or("00");
    let text = format!("{}-{}-{} {}:{}:{}", own(0, 4), own(4, 6), own(6, 8), own(9, 11), own(11, 13), own(13, 15));
    time::read(manifest.text("created")).or_else(|| time::read(&text)).map_or(0.0, Moment::float)
}

struct Saved {
    name: String,
    tag: String,
    path: PathBuf,
    all: Value,
    size: u64,
    state: &'static str,
}

impl Saved {
    fn order(&self) -> (f64, &str) {
        (since(&self.all, &self.name), &self.name)
    }
}

fn parts(path: &Path, all: &Value) -> Vec<PathBuf> {
    let home = |key: &str, home: PathBuf| all[key].as_object().into_iter().flatten().filter(|(rel, _)| !rel.ends_with("-shm")).map(|(rel, _)| home.join(rel)).collect::<Vec<_>>();
    [home("files", path.into()), home("extra", path.join("files"))].concat()
}

fn saved((name, tag, path): (String, String, PathBuf), library: &Path) -> Option<Saved> {
    let all = backup::manifest(&path).filter(|all| Path::new(all.text("rb_dir")) == library)?;
    let files = parts(&path, &all);
    let sizes: Vec<Option<u64>> = files.iter().map(|file| stamp(file).map(|own| own.1)).collect();
    let state = match () {
        _ if all.get("thinned").is_some() => "thinned",
        _ if all["files"].get("master.db").is_none() || sizes.iter().any(Option::is_none) => "incomplete",
        _ => "ready",
    };
    Some(Saved { size: sizes.into_iter().flatten().sum(), name, tag, path, all, state })
}

fn wrote(own: &Saved, last: &Value) -> Value {
    if own.tag != "publish" {
        return Value::Null;
    }
    let note = read(&own.path, "receipt.json");
    let note = if note.is_object() { &note } else if last.text("backup") == own.name { last } else { return Value::Null };
    let count = |key: &str| (key.to_string(), Value::from(note.number(key).unwrap_or(0)));
    Value::Object(["tracks", "lists", "tags", "sets"].into_iter().map(count).collect())
}

fn title(own: &Saved) -> String {
    let words = tag_words(&own.tag);
    let named = read(&own.path, "receipt.json");
    match (own.tag.as_str(), named.text("name")) {
        ("set", name) if !name.is_empty() => format!("Before adding the set “{name}”"),
        ("undo-set", name) if !name.is_empty() => format!("Before removing the set “{name}”"),
        _ => words,
    }
}

type Look = Result<(Facts, &'static str), ()>;

fn looked(all: &[Saved]) -> Vec<Option<Look>> {
    let (next, out) = (AtomicUsize::new(0), Mutex::new(Vec::from_iter(all.iter().map(|_| None))));
    let work = || {
        while let Some((at, own)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|at| Some((at, all.get(at)?))) {
            if own.state != "ready" {
                continue;
            }
            let found = match opened(&own.path, true) {
                Ok(held) => Some(facts(&held.con).map(|facts| (facts, layout::state(&held.con))).map_err(|_| ())),
                Err(Trouble::Failed(_)) => Some(Err(())),
                Err(_) => None,
            };
            out.lock().unwrap()[at] = found;
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..4.min(all.len()) {
            scope.spawn(work);
        }
    });
    out.into_inner().unwrap()
}

pub fn list(library: &Path, backups: Option<&Path>) -> Res<()> {
    let library = place::real(library);
    let home = guard::home(backups)?;
    let live = db::look(&library.join("master.db")).and_then(|con| facts(&con)).ok();
    let cloud = live.as_ref().is_some_and(|live| live.cloud);
    let mut all: Vec<Saved> = backup::named(&home).into_iter().filter_map(|own| saved(own, &library)).collect();
    all.sort_by(|a, b| b.order().partial_cmp(&a.order()).unwrap_or(std::cmp::Ordering::Equal));
    let looks = looked(&all);
    let last = read(&home, LAST);
    let now: OnceCell<Vec<Value>> = OnceCell::new();
    let size = stamp(&library.join("master.db")).map(|own| own.1);
    let equal = |own: &Saved, facts: &Facts| {
        if live.as_ref().is_none_or(|live| live.turn != facts.turn) || stamp(&own.path.join("master.db")).map(|own| own.1) != size {
            return false;
        }
        let sums = now.get_or_init(|| FILES.iter().map(|name| held(&library.join(name)).unwrap_or_default()).collect());
        FILES.iter().zip(sums).all(|(name, sum)| own.all["files"].get(name).unwrap_or(&Value::Null) == sum)
    };
    let mut rows = vec![];
    for (own, look) in all.iter().zip(looks) {
        let (facts, state) = match look {
            Some(Ok((facts, "ready"))) if facts.cloud && !cloud => (Some(facts), "synced"),
            Some(Ok((facts, layout))) => (Some(facts), layout),
            Some(Err(())) => (None, "damaged"),
            None => (None, own.state),
        };
        if live.as_ref().zip(facts.as_ref()).is_some_and(|(live, facts)| live.owner != facts.owner) {
            continue;
        }
        rows.push(json!({
            "name": own.name, "at": since(&own.all, &own.name), "tag": own.tag, "reason": title(own), "wrote": wrote(own, &last), "size": own.size, "state": state,
            "tracks": facts.as_ref().map(|f| f.tracks), "lists": facts.as_ref().map(|f| f.lists), "current": facts.as_ref().is_some_and(|f| equal(own, f)),
        }));
    }
    say("backups", vec![("list", rows.into()), ("cloud", cloud.into()), ("broken", live.is_none().into())]);
    Ok(())
}

fn chosen(own: &Alone, name: &str) -> Res<Saved> {
    let Some(found) = backup::named(&own.backups).into_iter().find(|item| item.0 == name) else { return refused(LOST) };
    if backup::manifest(&found.2).is_none() {
        return refused(if found.2.join(".nu-incomplete").is_file() { PART } else { HURT });
    }
    match saved(found, &own.library) {
        None => refused(OTHER),
        Some(own) if own.state != "ready" => refused(PART),
        Some(own) => Ok(own),
    }
}

fn hurt(why: Trouble) -> Trouble {
    match why {
        Trouble::Failed(_) => Trouble::Refused(HURT.into()),
        why => why,
    }
}

fn roomy(own: &Alone, saved: &Saved) -> Res<()> {
    let now: u64 = FILES.iter().filter_map(|name| stamp(&own.library.join(name))).map(|s| s.1).sum();
    let base = 48_000_000 + now / 8;
    let (here, there) = (guard::device(&own.library), guard::device(&own.backups));
    if here == there {
        let copied = if guard::clones(&own.library) { 0 } else { now + saved.size };
        return guard::room_for(&own.library, base + copied);
    }
    guard::room_for(&own.backups, base + now)?;
    guard::room_for(&own.library, base + saved.size)
}

fn current(own: &Alone, then: &Facts) -> Res<Option<Connection>> {
    let live = db::look(&own.library.join("master.db")).and_then(|con| facts(&con).map(|now| (con, now)));
    let (con, now) = match live {
        Err(Trouble::Failed(_)) => return Ok(None),
        live => live?,
    };
    match layout::state(&con) {
        "ready" => {}
        "older" | "newer" if layout::sound(&con, true)? => return refused(GROWN),
        _ => return Ok(None),
    }
    if now.owner != then.owner {
        return refused(OTHER);
    }
    if now.cloud {
        return refused(CLOUD);
    }
    Ok(Some(con))
}

struct Row {
    sum: String,
    size: i64,
    song: String,
}

fn rows(con: &Connection) -> Res<HashMap<String, Row>> {
    let found = db::rows(con, "select Path, Hash, Size, ContentID from contentFile where rb_local_deleted=0 and Path<>''", &[])?;
    Ok(found.into_iter().map(|row| (row.vals[0].text(), Row { sum: row.vals[1].text().to_lowercase(), size: row.vals[2].int(), song: row.vals[3].text() })).collect())
}

struct Files {
    more: Vec<Old>,
    lost: usize,
}

fn analysis(own: &Alone, saved: &Saved, then: &Connection, live: Option<&Connection>) -> Res<Files> {
    let none = Map::new();
    let mine = saved.all["extra"].as_object().unwrap_or(&none);
    let wanted = rows(then)?;
    let now = live.map(rows).transpose()?;
    let (mut seen, mut more, mut sure): (HashSet<String>, Vec<Old>, HashSet<String>) = (mine.keys().cloned().collect(), vec![], mine.keys().cloned().collect());
    if live.is_some() || own.share.is_dir() {
        for (name, _, path) in backup::named(&own.backups) {
            let all = backup::manifest(&path).unwrap_or_default();
            if Path::new(all.text("rb_dir")) != own.library || (since(&all, &name), name.as_str()) <= saved.order() {
                continue;
            }
            let mut then: Option<HashMap<String, Row>> = None;
            for (rel, sum) in all["extra"].as_object().unwrap_or(&none) {
                let Some(row) = rel.strip_prefix("share").and_then(|own| wanted.get(own)) else { continue };
                let from = path.join("files").join(rel);
                if !seen.insert(rel.clone()) {
                    continue;
                }
                let Ok(data) = fs::read(&from) else { continue };
                if *sum != hash::hex(&hash::sha256(&data)) {
                    continue;
                }
                let exact = row.sum == hash::md5(&data) || {
                    let old = then.get_or_insert_with(|| opened(&path, true).and_then(|held| rows(&held.con)).unwrap_or_default());
                    old.get(&rel["share".len()..]).is_some_and(|old| old.sum == row.sum)
                };
                let here = Area::place(&own.library, &own.share, rel).and_then(|to| fs::read(to).ok());
                if exact {
                    sure.insert(rel.clone());
                } else if here.as_ref().is_some_and(|here| hash::md5(here) == row.sum) {
                    continue;
                }
                if here.is_none_or(|here| here != data) {
                    more.push(Old { rel: rel.clone(), from: path.clone(), sum: sum.as_str().unwrap_or("").into() });
                }
            }
        }
    }
    let mut lost = HashSet::new();
    for (path, row) in &wanted {
        let rel = format!("share{path}");
        if sure.contains(&rel) || now.as_ref().and_then(|now| now.get(path)).is_some_and(|now| now.sum == row.sum) {
            continue;
        }
        let there = Area::place(&own.library, &own.share, &rel).filter(|to| stamp(to).is_some_and(|own| own.1 as i64 == row.size));
        if !there.is_some_and(|to| now.is_none() || fs::read(to).is_ok_and(|data| hash::md5(&data) == row.sum)) {
            lost.insert(row.song.as_str());
        }
    }
    Ok(Files { lost: lost.len(), more })
}

fn proven(own: &Alone, sums: &Map<String, Value>, then: &Facts) -> Res<()> {
    fault::at("to prove")?;
    for (rel, pair) in sums {
        let path = Area::place(&own.library, &own.share, rel).unwrap_or_default();
        if held(&path)? != pair[1] {
            return failed(WRONG);
        }
    }
    if sums["master.db-wal"][1].is_null() {
        let con = db::alone(&own.library.join("master.db"))?;
        let now = facts(&con)?;
        if (now.tracks, now.lists, now.count, &now.owner) != (then.tracks, then.lists, then.count, &then.owner) || !layout::sound(&con, false)? {
            return failed(WRONG);
        }
    }
    fault::at("proven")
}

fn said(why: Trouble) -> String {
    match why {
        Trouble::Refused(why) | Trouble::Failed(why) => why,
        Trouble::Settled => String::new(),
    }
}

fn mend(own: &Alone, fresh: &Path, mark: &Value, new: &Value, begun: bool, why: Trouble) -> Trouble {
    let left = own.backups.join(PENDING);
    let why = said(why);
    let ended = |end: &str| Trouble::Refused(if why.ends_with(end) { why.clone() } else { format!("{why} {end}") });
    if own.there().is_err() {
        return Trouble::Refused("The drive with your Rekordbox library went away while the backup was restored. Connect it again and restore the backup once more.".into());
    }
    if !begun {
        if fs::remove_file(&left).is_ok() {
            let _ = fs::remove_dir_all(fresh);
        }
        return ended("Nothing was restored.");
    }
    let undo = json!({"schema": 1, "library": mark["library"], "backup": fresh.to_string_lossy(), "counts": mark["counts"], "sums": mark["sums"], "new": new});
    let done = guard::keep(&left, &undo).and_then(|_| guard::back(fresh, own, new, &Cell::new(false))).and_then(|_| Ok(fs::remove_file(&left)?));
    match done {
        Ok(()) => ended("Your library is as it was before."),
        Err(_) => ended("The restore did not finish. Leave Rekordbox closed and restore the backup once more."),
    }
}

pub fn restore(name: &str, library: &Path, backups: Option<&Path>) -> Res<()> {
    let own = guard::alone(library, backups)?;
    place::shut(THEN)?;
    place::free(&own.library)?;
    match guard::recover(&own) {
        Ok(Mended::Nothing) => {}
        Ok(Mended::Back) if read(&own.backups, RESTORED).list("notes").last().is_some_and(|note| note.text("to") == name) => {
            say("back", vec![("backup", name.into())]);
            return Ok(());
        }
        Ok(mended) => return refused(mended.word()),
        Err(Trouble::Refused(why)) if why == TORN => guard::aside(&own)?,
        Err(why) => return Err(why),
    }
    say("stage", vec![("stage", "check".into())]);
    let saved = chosen(&own, name)?;
    roomy(&own, &saved)?;
    backup::whole(&saved.path).map_err(hurt)?;
    let held = opened(&saved.path, false).map_err(hurt)?;
    let state = layout::state(&held.con);
    if !layout::sound(&held.con, true).map_err(hurt)? {
        return refused(HURT);
    }
    match state {
        "ready" => {}
        "older" => return refused(OLDER),
        "newer" => return refused(NEWER),
        _ => return refused(HURT),
    }
    let then = facts(&held.con).map_err(hurt)?;
    let live = current(&own, &then)?;
    if then.cloud {
        return refused(SYNCED);
    }
    if live.is_some() && backup::same(&saved.path, &own.library) {
        return refused(SAME);
    }
    let Files { more, lost } = analysis(&own, &saved, &held.con, live.as_ref())?;
    drop((live, held));
    fault::at("checked")?;
    say("stage", vec![("stage", "backup".into())]);
    let mine = saved.all["extra"].as_object().cloned().unwrap_or_default();
    let puts: Vec<(String, Value)> = mine.into_iter().chain(more.iter().map(|old| (old.rel.clone(), old.sum.as_str().into()))).collect();
    let extra: Vec<String> = puts.iter().map(|put| put.0.clone()).filter(|rel| Area::place(&own.library, &own.share, rel).is_some_and(|path| path.is_file())).collect();
    let fresh = backup::make(&own.library, &own.share, &own.backups, TAG, &extra, &[&saved.path])?;
    let kept = backup::manifest(&fresh).unwrap_or_default();
    let mut sums: Map<String, Value> = FILES.iter().map(|name| (name.to_string(), json!([kept["files"].get(name), saved.all["files"].get(name)]))).collect();
    sums.extend(puts.iter().map(|(rel, sum)| (rel.clone(), json!([kept["extra"].get(rel), sum]))));
    let new: Value = puts.iter().filter(|(rel, _)| kept["extra"].get(rel).is_none()).cloned().collect::<Map<_, _>>().into();
    let mut notes = read(&own.backups, RESTORED).list("notes").to_vec();
    let after = fresh.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let last = Some(read(&own.backups, LAST).text("backup").to_string()).filter(|last| last.as_str() >= name).unwrap_or_default();
    notes.push(json!({"to": name, "kept": after, "since": since(&saved.all, name), "at": Moment::now().float(), "lost": lost, "last": last}));
    let files: Vec<Value> = more.iter().map(|old| json!([old.rel, old.from.file_name().unwrap_or_default().to_string_lossy(), old.sum])).collect();
    let mark = json!({"schema": 1, "library": own.library.to_string_lossy(), "backup": saved.path.to_string_lossy(), "counts": [then.count, then.count], "sums": sums, "files": files, "notes": notes});
    let ready = if backup::same(&fresh, &own.library) { guard::marked(&own, &mark) } else { refused(MOVED) };
    if let Err(why) = ready {
        let _ = fs::remove_dir_all(&fresh);
        return Err(why);
    }
    say("stage", vec![("stage", "write".into()), ("backup", fresh.to_string_lossy().into())]);
    let begun = Cell::new(false);
    let done = fault::at("marked").and_then(|_| guard::back(&saved.path, &own, &Value::Null, &begun)).and_then(|_| proven(&own, &sums, &then));
    if let Err(why) = done {
        return Err(mend(&own, &fresh, &mark, &new, begun.get(), why));
    }
    if let Err(why) = guard::landed(&own) {
        return refused(format!("{} The backup is back, but this could not be noted. Leave Rekordbox closed and restore the backup once more.", said(why)));
    }
    prune(&own.backups, &own.library, TAG, KEPT, &fresh, &[&saved.path]);
    say("back", vec![("backup", name.into()), ("kept", after.into()), ("tracks", then.tracks.into()), ("lists", then.lists.into()), ("lost", lost.into())]);
    Ok(())
}
