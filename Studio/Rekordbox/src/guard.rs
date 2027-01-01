use crate::area::{beside, put, settle_folder, stamp, Area, Staged, Stamp, REHEARSED};
use crate::backup::{self, Old};
use crate::book::Book;
use crate::db;
use crate::fault;
use crate::hash;
use crate::layout;
use crate::place;
use crate::py::{self, Ask};
use crate::say::say;
use crate::time::Moment;
use crate::trouble::{failed, need, refused, Res, Trouble, FULL, GONE};
use crate::watch::{self, Journal, Scan};
use crate::xml::TREE;
use serde_json::{json, Map, Value};
use std::cell::Cell;
use std::fs::{self, File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

pub const PENDING: &str = ".publish-pending.json";
pub const WAITING: &str = ".publish-waiting.json";
pub const LAST: &str = ".publish-last.json";
pub const RESTORED: &str = ".library-restored.json";
const LEFT: &str = ".publish-left.json";
pub const TORN: &str = "A write to Rekordbox was cut off and the library is damaged. Restore a backup in Rekordbox first.";
const CHANGED: &str = "The library was changed after it.";
const OPENED: &str = "Rekordbox or another program opened the library before the change was finished and checked. Quit it, then try again.";
pub const MOVED: &str = "Rekordbox changed its library meanwhile. Try again.";
const BROKEN: &str = "The Rekordbox library is damaged. Nothing was written. Restore a backup in Rekordbox first.";

pub type Outcome = Map<String, Value>;

pub struct Alone {
    pub library: PathBuf,
    pub share: PathBuf,
    pub backups: PathBuf,
    drive: u64,
    _lock: File,
    _library_lock: File,
}

impl Alone {
    pub fn there(&self) -> Res<()> {
        if self.library.is_dir() && device(&self.library) == self.drive {
            return Ok(());
        }
        refused(GONE)
    }
}

fn stamps(library: &Path) -> Vec<(&'static str, Option<Stamp>)> {
    backup::FILES.iter().map(|n| (*n, stamp(&library.join(n)))).collect()
}

fn calm(library: &Path, before: &[(&'static str, Option<Stamp>)]) -> bool {
    let held = |all: &[(&'static str, Option<Stamp>)]| all.iter().copied().filter(|(name, s)| !name.ends_with("-wal") || s.is_some_and(|s| s.1 > 0)).collect::<Vec<_>>();
    held(&stamps(library)) == held(before)
}

pub fn home(backups: Option<&Path>) -> Res<PathBuf> {
    match backups {
        Some(own) => Ok(place::real(own)),
        None if !place::copied() => Ok(place::real(&place::backups())),
        None => refused("A copy of the library needs its own backup folder."),
    }
}

pub fn alone(library: &Path, backups: Option<&Path>) -> Res<Alone> {
    let library = place::real(library);
    let backups = home(backups)?;
    place::direct(&library)?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&backups)?;
    let lock = OpenOptions::new().append(true).create(true).mode(0o600).open(backups.join(".publish.lock"))?;
    let library_lock = File::open(&library)?;
    if taken(&lock) || taken(&library_lock) {
        return refused("Another change to Rekordbox is being written.");
    }
    let mark = pending(&backups.join(PENDING)).unwrap_or(None);
    backup::unfinished(&backups, mark.as_ref().map(|m| m.text("backup")));
    let share = place::share(&library);
    let drive = device(&library);
    Ok(Alone { library, share, backups, drive, _lock: lock, _library_lock: library_lock, })
}

fn taken(lock: &File) -> bool {
    let held = unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0;
    held && !matches!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ENOTSUP | libc::EOPNOTSUPP))
}

pub fn count(library: &Path) -> Res<i64> {
    db::count(&db::look(&library.join("master.db"))?)
}

pub fn keep(path: &Path, value: &Value) -> Res<()> {
    put(path, py::dumps(value, py::PLAIN).as_bytes())
}

pub fn marked(own: &Alone, value: &Value) -> Res<()> {
    let mark = own.backups.join(PENDING);
    keep(&mark, value).inspect_err(|_| {
        let _ = fs::remove_file(&mark);
    })
}

pub fn room_for(folder: &Path, size: u64) -> Res<()> {
    let mut own: libc::statfs = unsafe { std::mem::zeroed() };
    let text = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).unwrap_or_default();
    if unsafe { libc::statfs(text.as_ptr(), &mut own) } != 0 {
        return Ok(());
    }
    let free = own.f_bavail * own.f_bsize as u64;
    if free < size {
        return refused(format!("The disk is almost full. Free {} MB and try again. Nothing was written.", (size - free) / 1_000_000 + 1));
    }
    Ok(())
}

pub fn device(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).map(|m| m.dev()).unwrap_or(0)
}

pub fn clones(path: &Path) -> bool {
    let mut own: libc::statfs = unsafe { std::mem::zeroed() };
    let text = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap_or_default();
    unsafe { libc::statfs(text.as_ptr(), &mut own) == 0 && own.f_fstypename[..4].iter().map(|c| *c as u8).eq(*b"apfs") }
}

fn spacious(library: &Path, room: &Path, backups: &Path) -> Res<()> {
    let size: u64 = backup::FILES.iter().filter_map(|n| stamp(&library.join(n))).map(|s| s.1).sum();
    let base = 48_000_000 + size / 8;
    let own = device(library);
    let away = |other: &Path| if clones(library) && device(other) == own { 0 } else { size };
    room_for(room, base + away(room))?;
    room_for(backups, base + away(backups))?;
    room_for(library, base + away(backups))
}

pub fn file_sum(path: &Path) -> Res<Value> {
    match fs::metadata(path) {
        Ok(_) => Ok(hash::sha256_file(path)?.into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Err(e) => Err(e.into()),
    }
}

pub fn unchanged(own: &Alone, states: &Value, interrupted: bool) -> Res<bool> {
    for (rel, pair) in states.get(2).and_then(Value::as_object).into_iter().flatten() {
        let Some(path) = Area::place(&own.library, &own.share, rel) else { return Ok(false) };
        let current = file_sum(&path)?;
        if current != pair[1] && !(interrupted && current == pair[0]) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn fingerprint(library: &Path) -> Res<String> {
    let room = Room::new()?;
    let before = stamps(library);
    for (name, stamp) in &before {
        if *name != TREE && stamp.is_some() {
            fs::copy(library.join(name), room.0.join(name))?;
        }
    }
    if stamps(library) != before {
        return refused(MOVED);
    }
    Ok(watch::scan(&room.0.join("master.db"))?.fingerprint())
}

fn pending(mark: &Path) -> Res<Option<Value>> {
    let bytes = match fs::read(mark) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) if v.number("schema") == Some(1) && !v.text("library").is_empty() && !v.text("backup").is_empty() && v.list("counts").len() == 2 => Ok(Some(v)),
        _ => refused("The record of a write that was cut off cannot be read. The backups are kept. Check the library in Rekordbox, then try again."),
    }
}

pub fn undo(saved: &Path, own: &Alone, new: &Value) -> Res<()> {
    put_back(saved, own, new).map_err(|why| {
        if own.there().is_err() {
            return Trouble::Refused("The drive with your Rekordbox library went away while it was written. Connect it again and restore the backup.".into());
        }
        match why {
            Trouble::Refused(why) if [OPENED, CHANGED].contains(&why.as_str()) => Trouble::Refused(OPENED.into()),
            Trouble::Refused(why) | Trouble::Failed(why) => Trouble::Refused(format!("{why} Recovery could not finish. Keep the backup and check the library.")),
            why => why,
        }
    })
}

pub fn held(path: &Path) -> Res<Value> {
    if fs::metadata(path).is_ok_and(|m| m.len() == 0) && path.extension().is_some_and(|end| end == "db-wal") {
        return Ok(Value::Null);
    }
    file_sum(path)
}

fn between(own: &Alone, sums: &Map<String, Value>) -> Res<bool> {
    for (rel, pair) in sums {
        let Some(path) = Area::place(&own.library, &own.share, rel) else { return Ok(false) };
        let now = held(&path)?;
        let missing = now.is_null() && (rel == TREE || rel.ends_with("-wal"));
        if !missing && now != pair[0] && now != pair[1] {
            return Ok(false);
        }
    }
    Ok(true)
}

fn stranger(saved: &Path, own: &Alone, mark: &Value) -> Res<Option<&'static str>> {
    let states = mark.list("states");
    let Some(all) = backup::manifest(saved).filter(|_| backup::whole(saved).is_ok()) else { return Ok(Some("Its backup cannot be used.")) };
    if let Some(sums) = mark["sums"].as_object() {
        return Ok((!between(own, sums)?).then_some(CHANGED));
    }
    if states.len() < 2 || !states[..2].iter().all(|v| v.as_str().is_some_and(|s| s.len() == 64)) {
        return Ok(Some("It was started by an older version."));
    }
    if !unchanged(own, &mark["states"], true)? {
        return Ok(Some(CHANGED));
    }
    let bare = !own.library.join("master.db-wal").exists() && all["files"]["master.db-wal"].is_string() && hash::sha256_file(&own.library.join("master.db")).is_ok_and(|s| all["files"]["master.db"] == s);
    let known = bare || {
        let current = fingerprint(&own.library)?;
        states[..2].iter().any(|s| s == &current)
    };
    Ok((!known).then_some(CHANGED))
}

fn more(own: &Alone, mark: &Value) -> Vec<Old> {
    let read = |row: &Value| Some(Old { rel: row[0].as_str()?.into(), from: own.backups.join(row[1].as_str()?), sum: row[2].as_str()?.into() });
    mark.list("files").iter().filter_map(read).filter(|old| old.from.join("files").join(&old.rel).is_file()).collect()
}

fn put_back(saved: &Path, own: &Alone, new: &Value) -> Res<()> {
    back(saved, own, new, &Cell::new(false))
}

pub fn back(saved: &Path, own: &Alone, new: &Value, begun: &Cell<bool>) -> Res<()> {
    own.there()?;
    let before = stamps(&own.library);
    let Some(mark) = pending(&own.backups.join(PENDING))? else { return refused(MOVED) };
    if let Some(why) = stranger(saved, own, &mark)? {
        return refused(why);
    }
    let share = mark["sums"].is_object().then_some(own.share.as_path());
    backup::put_back(saved, &own.library, share, &more(own, &mark), || {
        place::closed().and_then(|_| place::free(&own.library)).or_else(|_| refused(OPENED))?;
        place::direct(&own.library)?;
        if stamps(&own.library) != before || !unchanged(own, &mark["states"], true)? { return refused(MOVED) }
        begun.set(true);
        Ok(())
    })?;
    for (rel, sum) in new.as_object().into_iter().flatten() {
        let Some(path) = Area::place(&own.library, &own.share, rel) else { continue };
        let _ = fs::remove_file(beside(&path, ".nu"));
        if hash::sha256_file(&path).is_ok_and(|now| sum == now.as_str()) {
            fs::remove_file(&path)?;
        }
        for folder in path.ancestors().skip(1).take(2) {
            let _ = fs::remove_dir(folder);
        }
    }
    Ok(())
}

fn last_as(own: &Alone, was: Option<&Value>) -> Res<()> {
    let path = own.backups.join(LAST);
    match was {
        Some(was) if was.is_object() => keep(&path, was),
        Some(_) if path.exists() => Ok(fs::remove_file(&path)?),
        _ => Ok(()),
    }
}

fn put_aside(own: &Alone) -> Res<()> {
    let mark = own.backups.join(PENDING);
    if let Some(other) = fs::read(&mark).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok()).filter(|m| Path::new(m.text("library")) != own.library) {
        let saved = PathBuf::from(other.text("backup"));
        if saved.join("master.db").is_file() {
            fs::rename(&mark, saved.join(WAITING))?;
        }
    }
    for (_, _, path) in backup::named(&own.backups) {
        let left = path.join(WAITING);
        let ours = fs::read(&left).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok()).is_some_and(|m| Path::new(m.text("library")) == own.library);
        if ours && !mark.exists() {
            fs::rename(&left, &mark)?;
        }
    }
    Ok(())
}

fn let_go(own: &Alone, to: &Path, why: String) -> Res<Mended> {
    own.there()?;
    if !healthy(own) {
        return refused(TORN);
    }
    let mark = own.backups.join(PENDING);
    fs::rename(&mark, to.join(PENDING)).or_else(|_| fs::rename(&mark, own.backups.join(LEFT)))?;
    refused(why)
}

pub fn landed(own: &Alone) -> Res<()> {
    last_as(own, Some(&Value::Null))?;
    fault::at("last gone")?;
    fs::rename(own.backups.join(PENDING), own.backups.join(RESTORED))?;
    settle_folder(&own.backups);
    fault::at("landed")
}

pub fn aside(own: &Alone) -> Res<()> {
    Ok(fs::rename(own.backups.join(PENDING), own.backups.join(LEFT))?)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mended {
    Nothing,
    Write,
    Back,
}

impl Mended {
    pub fn word(self) -> &'static str {
        match self {
            Mended::Back => "The last restore was cut off. It is finished now. Try again.",
            _ => "The last write was cut off. It is undone now. Try again.",
        }
    }
}

pub fn recover(own: &Alone) -> Res<Mended> {
    put_aside(own)?;
    let mark = own.backups.join(PENDING);
    let left = match pending(&mark) {
        Ok(None) => return Ok(Mended::Nothing),
        Ok(Some(left)) => left,
        Err(Trouble::Refused(why)) => {
            place::closed()?;
            place::free(&own.library)?;
            return let_go(own, &own.backups.join(LEFT), why);
        }
        Err(why) => return Err(why),
    };
    if Path::new(left.text("library")) != own.library {
        fs::rename(&mark, own.backups.join(LEFT))?;
        return Ok(Mended::Nothing);
    }
    place::closed()?;
    place::free(&own.library)?;
    let saved = PathBuf::from(left.text("backup"));
    let mut fine: Vec<i64> = left.list("counts").iter().filter_map(py::int).collect();
    fine.extend(left.number("bare"));
    let near = if left["sums"].is_object() { Ok(true) } else { count(&own.library).map(|now| fine.contains(&now)) };
    let found = near.and_then(|near| if near { stranger(&saved, own, &left) } else { Ok(Some(CHANGED)) });
    if found.is_err() && own.there().is_ok() && !healthy(own) {
        return refused(TORN);
    }
    if let Some(why) = found? {
        let kept = if saved.is_dir() { format!(" The backup is kept as {}.", saved.file_name().unwrap_or_default().to_string_lossy()) } else { String::new() };
        return let_go(own, &saved, format!("A write to Rekordbox was cut off and cannot be undone. {why}{kept} Check the library in Rekordbox, then try again."));
    }
    undo(&saved, own, &left["new"])?;
    let _ = fs::remove_file(beside(&mark, ".nu"));
    let forward = left["notes"].is_array();
    if forward {
        landed(own)?;
    } else {
        last_as(own, if left.get("again").is_some() { Some(&Value::Null) } else { left.get("last") })?;
        fs::remove_file(&mark)?;
        if left.get("again").is_none() {
            let _ = fs::remove_file(saved.join("receipt.json"));
        }
    }
    say("restored", vec![("backup", saved.to_string_lossy().into())]);
    Ok(if forward { Mended::Back } else { Mended::Write })
}

fn rooms() -> PathBuf {
    std::env::var_os("NU_ROOM").filter(|r| !r.is_empty()).map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

pub struct Room(pub PathBuf);

impl Room {
    pub fn new() -> Res<Self> {
        let base = rooms();
        let old = Moment::now().secs - 86400;
        let gone = |name: &str| {
            let pid = name.split('-').nth(2).and_then(|p| p.parse::<libc::pid_t>().ok());
            pid.is_some_and(|pid| unsafe { libc::kill(pid, 0) } != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH))
        };
        for item in fs::read_dir(&base).into_iter().flatten().flatten() {
            use std::os::unix::fs::MetadataExt;
            let name = item.file_name().to_string_lossy().into_owned();
            let stale = name.starts_with("nu-publish-") && item.path().join(".nu-rehearsal").is_file() && item.metadata().is_ok_and(|m| m.is_dir() && (m.mtime() < old || gone(&name)));
            if stale {
                let _ = fs::remove_dir_all(item.path());
            }
        }
        let mut mark = [0; 8];
        hash::chance(&mut mark);
        let path = base.join(format!("nu-publish-{}-{}", std::process::id(), hash::hex(&mark)));
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        let room = Room(place::real(&path));
        File::create_new(room.0.join(".nu-rehearsal"))?;
        Ok(room)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub trait Step {
    fn change(&self, book: &mut Book) -> Res<Outcome>;
}

struct Done {
    outcome: Outcome,
    journal: Journal,
    counts: [i64; 2],
    staged: Vec<Staged>,
    reads: std::collections::BTreeMap<PathBuf, Stamp>,
}

struct Turn {
    now: Moment,
    seed: [u8; 32],
}

fn perform(root: &Path, share: &Path, under: Option<&Path>, drafts: &Path, turn: &Turn, step: &dyn Step, ready: &dyn Fn() -> Res<()>) -> Res<Done> {
    let live = under.is_none();
    let con = db::open(&root.join("master.db"))?;
    if live {
        con.execute_batch("pragma synchronous=full; pragma fullfsync=1; pragma checkpoint_fullfsync=1")?;
    } else {
        con.execute_batch("pragma synchronous=off")?;
        layout::writable(&con)?;
    }
    con.execute_batch("begin immediate")?;
    ready()?;
    fault::at("begun")?;
    let mut area = Area::new(root, share, under, drafts);
    let done = (|| {
        let mut book = Book::new(&con, &mut area, turn.now, turn.seed)?;
        let outcome = step.change(&mut book)?;
        book.close()?;
        Ok((outcome, std::mem::take(&mut book.journal), [book.start, book.usn]))
    })()
    .and_then(|done| if live { area.flush().map(|_| done) } else { Ok(done) });
    let (outcome, journal, counts) = match done {
        Ok(done) => done,
        Err(why) => {
            let _ = con.execute_batch("rollback");
            return Err(why);
        }
    };
    fault::at("written")?;
    con.execute_batch("commit")?;
    fault::at("committed")?;
    con.close().map_err(|(_, why)| why)?;
    fault::at("closed")?;
    if live {
        area.landed()?;
    }
    Ok(Done { outcome, journal, counts, staged: area.staged, reads: area.reads })
}

fn proven(root: &Path, before: &Scan, done: &Done, whole: bool) -> Res<String> {
    fault::at("to prove")?;
    let path = root.join("master.db");
    let (after, sound) = std::thread::scope(|s| {
        let sound = s.spawn(|| db::open(&path).and_then(|con| layout::sound(&con, whole)));
        (watch::scan(&path), sound.join().unwrap_or(Ok(false)))
    });
    let after = after?;
    watch::agree(before, &after, &done.journal)?;
    fault::at("agreed")?;
    if !sound? {
        return failed("The library is damaged.");
    }
    if count(root)? != done.counts[1] {
        return failed("The change counter is wrong.");
    }
    Ok(if whole { after.fingerprint() } else { String::new() })
}

fn healthy(own: &Alone) -> bool {
    let Ok(room) = Room::new() else { return true };
    for name in backup::FILES {
        let from = own.library.join(name);
        if from.is_file() && backup::clone(&from, &room.0.join(name)).is_err() {
            return true;
        }
    }
    db::open(&room.0.join("master.db")).and_then(|con| layout::sound(&con, true)).unwrap_or(false)
}

fn guarded<T>(run: impl FnOnce() -> Res<T>) -> Res<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|_| failed("Something in the library was not as expected."))
}

pub type After<'a> = &'a dyn Fn(&Outcome, &Path, i64, &Value) -> Res<()>;

pub fn write(own: &Alone, tag: &str, step: &dyn Step, after: After) -> Res<(Outcome, PathBuf)> {
    let mended = recover(own)?;
    if mended != Mended::Nothing {
        return refused(mended.word());
    }
    place::closed()?;
    let mut turn = Turn { now: Moment::now(), seed: [0; 32] };
    hash::chance(&mut turn.seed);
    let before = stamps(&own.library);
    say("stage", vec![("stage", "rehearse".into())]);
    spacious(&own.library, &rooms(), &own.backups)?;
    let room = Room::new()?;
    for (name, _) in before.iter().filter(|(_, s)| s.is_some()) {
        backup::clone(&own.library.join(name), &room.0.join(name))?;
    }
    if stamps(&own.library) != before {
        return refused(MOVED);
    }
    fault::at("copied")?;
    let old = watch::scan(&room.0.join("master.db"))?;
    fault::at("scanned")?;
    let (share, drafts) = (room.0.join("share"), room.0.join("drafts"));
    let first = perform(&room.0, &share, Some(&own.share), &drafts, &turn, step, &|| Ok(())).and_then(|done| proven(&room.0, &old, &done, true).map(|state| (done, json!([old.fingerprint(), state]))));
    let (done, mut states) = match first {
        Err(Trouble::Failed(why)) if !healthy(own) => return refused(format!("{BROKEN} ({why})")),
        other => other?,
    };
    place::closed()?;
    fault::at("rehearsed")?;
    if stamps(&own.library) != before {
        return refused(MOVED);
    }
    say("stage", vec![("stage", "backup".into())]);
    room_for(&own.library, 48_000_000 + done.staged.iter().map(|s| s.size).sum::<u64>())?;
    let there = |rel: &String| Area::place(&own.library, &own.share, rel).is_some_and(|p| p.is_file());
    let extra: Vec<String> = done.staged.iter().map(|s| s.rel.clone()).filter(|rel| rel != TREE && there(rel)).collect();
    let new: Value = done.staged.iter().filter(|s| s.rel != TREE && !there(&s.rel)).map(|s| (s.rel.clone(), Value::from(s.sum.clone()))).collect::<Map<_, _>>().into();
    let saved = backup::make(&own.library, &own.share, &own.backups, tag, &extra, &[])?;
    say("stage", vec![("stage", "write".into()), ("backup", saved.to_string_lossy().into())]);
    let bare = db::alone(&room.0.join("master.db")).and_then(|con| db::count(&con)).ok();
    place::closed()?;
    place::free(&own.library)?;
    let reads = done.reads.iter().filter(|(path, _)| path.starts_with(&own.share));
    if stamps(&own.library) != before || reads.clone().any(|(path, was)| stamp(path) != Some(*was)) || !backup::same(&saved, &own.library) {
        return refused(MOVED);
    }
    let bare = db::alone(&saved.join("master.db")).and_then(|con| db::count(&con)).ok().or(bare);
    let mut protected = Map::new();
    let tree = file_sum(&own.library.join(TREE))?;
    protected.insert(TREE.into(), json!([tree, tree]));
    for file in &done.staged {
        let Some(path) = Area::place(&own.library, &own.share, &file.rel) else { return refused(MOVED) };
        protected.insert(file.rel.clone(), json!([file_sum(&path)?, file.sum]));
    }
    states.as_array_mut().unwrap().push(protected.into());
    let mark = own.backups.join(PENDING);
    let last = fs::read(own.backups.join(LAST)).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok()).unwrap_or_default();
    marked(own, &json!({"schema": 1, "library": own.library.to_string_lossy(), "backup": saved.to_string_lossy(), "counts": done.counts, "states": states, "bare": bare, "new": new, "last": last, "date": turn.now.float()}))?;
    let begun = Cell::new(false);
    let ready = || {
        own.there()?;
        begun.set(calm(&own.library, &before));
        if begun.get() { Ok(()) } else { refused(MOVED) }
    };
    let again = guarded(|| {
        fault::at("marked")?;
        let again = perform(&own.library, &own.share, None, &drafts, &turn, step, &ready)?;
        proven(&own.library, &old, &again, false)?;
        for (what, same) in [("answer", again.outcome == done.outcome), ("rows", again.journal == done.journal), ("numbers", again.counts == done.counts), ("files", again.staged == done.staged)] {
            need(same, &format!("{REHEARSED} ({what})"))?;
        }
        fault::at("proven")?;
        after(&again.outcome, &saved, again.counts[1], &states)
    });
    if let Err(mut why) = again {
        if why == Trouble::Refused(GONE.into()) && own.there().is_ok() && room_for(&own.library, 8_000_000).is_err() {
            why = Trouble::Refused(FULL.into());
        }
        if !begun.get() && own.there().is_ok() {
            fs::remove_file(&mark)?;
            return Err(why);
        }
        undo(&saved, own, &new)?;
        last_as(own, Some(&last))?;
        fs::remove_file(&mark)?;
        let _ = fs::remove_file(saved.join("receipt.json"));
        say("restored", vec![("backup", saved.to_string_lossy().into())]);
        return Err(why);
    }
    fs::remove_file(&mark)?;
    Ok((done.outcome, saved))
}

pub fn finish(run: Res<()>) -> i32 {
    match run {
        Ok(()) => 0,
        Err(Trouble::Settled) => 0,
        Err(Trouble::Refused(why)) => {
            say("refused", vec![("reason", why.into())]);
            2
        }
        Err(Trouble::Failed(why)) => {
            say("failed", vec![("reason", why.into())]);
            1
        }
    }
}
