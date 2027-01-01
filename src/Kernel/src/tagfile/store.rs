use super::edit::{numbered, Fields, Patch, Wants, ORDER};
use super::layout::{apply, inverse, patches, sounds, untouched, values};
use super::swap::{carry, put, replace, stamp, step, sweep, trace, Fault, Job, Piece, Stamp, Trace, TURN};
use super::{day, genre, kind, number, Kind, Tags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const SCHEMA: u32 = 1;
const KEPT: usize = 16;
const HEAP: usize = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
struct Open {
    was: Fields,
    #[serde(default, skip_serializing_if = "Fields::is_empty")]
    want: Fields,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    path: String,
    #[serde(default)]
    fault: i32,
}

#[derive(Serialize, Deserialize, Default)]
struct Book {
    schema: u32,
    songs: BTreeMap<String, Open>,
}

#[derive(Deserialize, Default, Clone)]
struct Song {
    uuid: String,
    #[serde(default)]
    pending: Option<Open>,
    #[serde(default)]
    path: String,
    #[serde(default)]
    proof: String,
    #[serde(default)]
    was: Fields,
    #[serde(default)]
    now: Fields,
    #[serde(default)]
    fill: Fields,
    #[serde(default)]
    exact: Vec<String>,
    #[serde(default)]
    fault: i32,
}

#[derive(Deserialize)]
struct Request {
    #[serde(rename = "do")]
    act: String,
    #[serde(default)]
    songs: Vec<Song>,
    #[serde(default)]
    step: String,
    #[serde(default)]
    catalog: String,
}

#[derive(Deserialize)]
struct Snapshot {
    #[serde(default)]
    facts: BTreeMap<String, BTreeMap<String, Value>>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Entry {
    before: Stamp,
    after: Stamp,
    was: Fields,
    now: Fields,
    old: Fields,
    #[serde(default, skip_serializing_if = "Fields::is_empty")]
    put: Fields,
    #[serde(default)]
    step: String,
    back: Vec<(u64, u64, usize)>,
    #[serde(skip)]
    bytes: Vec<Vec<u8>>,
}

#[derive(Serialize, Deserialize, Default)]
struct Pile {
    schema: u32,
    entries: Vec<Entry>,
}

fn held(all: &Fields, name: &str) -> String {
    match name {
        "year" => all.get("date").map(|date| date.get(..4).unwrap_or(date).to_owned()),
        name => all.get(name).cloned(),
    }.unwrap_or_default()
}

impl Entry {
    fn patches(&self) -> Vec<Patch> {
        self.back.iter().zip(&self.bytes).map(|((from, to, _), with)| Patch { from: *from, to: *to, with: with.clone() }).collect()
    }
    fn heap(&self) -> usize {
        self.back.iter().map(|(_, _, n)| n).sum()
    }
}

impl Pile {
    fn place(folder: &Path, uuid: &str) -> Option<PathBuf> {
        let plain = !uuid.is_empty() && uuid.len() <= 80 && uuid.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
        plain.then(|| folder.join("undo").join(format!("{uuid}.old")))
    }
    fn load(place: &Path) -> Result<Self, Fault> {
        let data = match fs::read(place) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Pile { schema: SCHEMA, entries: vec![] }),
            other => other?,
        };
        (|| {
            let at = data.iter().position(|&c| c == b'\n')?;
            let mut pile: Pile = serde_json::from_slice(&data[..at]).ok()?;
            if pile.schema != SCHEMA {
                return None;
            }
            let mut rest = &data[at + 1..];
            for entry in &mut pile.entries {
                for (_, _, n) in &entry.back {
                    let (one, more) = rest.split_at_checked(*n)?;
                    entry.bytes.push(one.to_vec());
                    rest = more;
                }
            }
            rest.is_empty().then_some(pile)
        })().ok_or(Fault::History)
    }
    fn save(&mut self, place: &Path) -> io::Result<()> {
        while self.entries.len() > KEPT || self.entries.len() > 1 && self.entries.iter().map(Entry::heap).sum::<usize>() > HEAP {
            self.entries.remove(0);
        }
        if self.entries.is_empty() {
            return match fs::remove_file(place) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let mut out = serde_json::to_vec(self)?;
        out.push(b'\n');
        for bytes in self.entries.iter().flat_map(|entry| &entry.bytes) {
            out.extend(bytes);
        }
        fs::create_dir_all(place.parent().unwrap_or(place))?;
        put(place, &out)
    }
    fn settle(&mut self, here: Stamp) {
        while self.entries.last().is_some_and(|top| top.after != here && top.before == here) {
            self.entries.pop();
        }
    }
    fn reach(&self, here: Stamp, mut found: impl FnMut(&Entry) -> bool) -> Option<usize> {
        let mut next = here;
        for (n, entry) in self.entries.iter().enumerate().rev() {
            if entry.after != next {
                return None;
            }
            if found(entry) {
                return Some(n);
            }
            next = entry.before;
        }
        None
    }
}

fn block(comment: &str) -> Option<&str> {
    let start = comment.find("/*")?;
    comment[start..].find("*/").map(|end| &comment[start..start + end + 2])
}

pub(crate) fn unblocked(comment: &str) -> String {
    let Some(own) = block(comment) else { return comment.trim().to_owned() };
    let (before, after) = comment.split_once(own).unwrap_or((comment, ""));
    format!("{} {}", before.trim(), after.trim()).trim().to_owned()
}

fn joined(file: &str, now: &str) -> String {
    let (theirs, ours) = (unblocked(file), unblocked(now));
    let (words, own) = (if theirs.is_empty() { &ours } else { &theirs }, block(file).or(block(now)).unwrap_or(""));
    let same = *words == ours && block(now).unwrap_or("") == own;
    if same { now.trim().to_owned() } else if *words == theirs && block(file).unwrap_or("") == own { file.trim().to_owned() } else { format!("{words} {own}").trim().to_owned() }
}

fn loosely(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || "/,;&".contains(c)).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ").to_lowercase()
}

fn wheel(key: &str) -> u8 {
    unsafe { crate::keys::nu_studio_camelot(key.as_ptr(), key.len(), 0) }
}

fn alike(name: &str, now: &str, want: &str) -> bool {
    if now == want {
        return true;
    }
    match name {
        "key" => wheel(now) != 0 && wheel(now) == wheel(want),
        "bpm" => (number(now) - number(want)).abs() < 0.01,
        "track" | "disc" => numbered(now, want) == now,
        "genre" => loosely(&genre(now)) == loosely(want),
        "released" | "date" => near(&day(now), &day(want)),
        "year" => now.starts_with(want),
        "comment" => unblocked(now) == want.trim(),
        "artist" | "albumartist" | "remixer" | "composer" | "originalartist" | "lyricist" => loosely(now) == loosely(want),
        _ => false,
    }
}

fn near(a: &str, b: &str) -> bool {
    fn days(date: &str) -> Option<i64> {
        let mut parts = date.split('-').map(|s| s.parse::<i64>().ok());
        let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
        let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
        Some(365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + d)
    }
    match (days(a), days(b)) {
        (Some(a), Some(b)) => (a - b).abs() <= 1,
        _ => !a.is_empty() && !b.is_empty() && (a.starts_with(b) || b.starts_with(a)),
    }
}

fn agrees(wants: &Wants, now: &Fields) -> bool {
    let have = |name: &str| now.get(name).map_or("", String::as_str);
    wants.fields.iter().all(|(name, want)| match name.as_str() {
        "bpm" if !want.is_empty() => (number(have(name)) - number(want)).abs() <= 0.5,
        "track" | "disc" if !want.is_empty() => numbered(have(name), want) == have(name),
        "genre" => genre(have(name)) == want.trim(),
        "date" if wants.fields.contains_key("year") => true,
        "released" | "date" | "year" => want.is_empty() || ["released", "date"].iter().any(|own| have(own).starts_with(want.as_str())) || !now.contains_key("released"),
        "subtitle" | "label" | "composer" | "track" | "disc" | "bpm" if want.is_empty() => true,
        _ => have(name) == want.split('\0').next().unwrap_or("").trim(),
    })
}

static MOVED: Mutex<Vec<(Trace, Trace)>> = Mutex::new(vec![]);

struct Desk<'a> {
    folder: &'a Path,
    step: &'a str,
}

impl Desk<'_> {
    fn moved(&self, song: &Song, path: &Path, old: Option<Trace>, stamps: (Stamp, Stamp)) {
        if !song.proof.is_empty() {
            carry(Path::new(&song.proof), stamps.0, stamps.1);
        }
        if let (Some(old), Ok(new), Ok(mut moved)) = (old, trace(path), MOVED.lock()) {
            moved.push((old, new));
        }
    }
    fn back(&self, song: &Song, path: &Path, pile: &mut Pile, place: &Path, depth: usize) -> Result<bool, Fault> {
        let (goal, old) = (pile.entries[depth].before, trace(path).ok());
        let stamps = replace(
            path,
            Job { mark: "tags", date: Some((goal.1, goal.2)) },
            |_, len| {
                let mut pieces = vec![Piece::Source(0, len)];
                for entry in pile.entries[depth..].iter().rev() {
                    pieces = apply(&pieces, &entry.patches());
                }
                if super::swap::size(&pieces) == goal.0 { Ok((pieces, ())) } else { Err(Fault::Tag) }
            },
            |source, target, len, ()| if sounds(source, source.metadata()?.len(), target, len)? { Ok(()) } else { Err(Fault::Tag) },
            |_, _, ()| Ok(()),
        )?;
        self.moved(song, path, old, stamps);
        pile.entries.truncate(depth);
        let _ = pile.save(place);
        Ok(true)
    }
    fn write(&self, song: &Song, path: &Path, pile: &mut Pile, place: &Path, fields: Fields) -> Result<bool, Fault> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        let now = values(&file, len)?;
        let mut wants = Wants { fields, was: song.was.clone(), ..Wants::default() };
        if let Some(value) = wants.fields.get_mut("comment") {
            let own = now.get("comment").and_then(|now| block(now));
            let open = song.was.get("comment").is_some_and(|was| was.contains("/*")) || value.contains("/*");
            if let Some(own) = own.filter(|_| !open) {
                *value = format!("{own} {value}").trim().into();
            }
        }
        let names: Vec<String> = wants.fields.keys().cloned().collect();
        let made = patches(&file, len, &mut wants)?;
        drop(file);
        if made.is_empty() {
            return Ok(false);
        }
        let of = |all: &Fields| -> Fields { names.iter().map(|name| (name.clone(), held(all, name))).collect() };
        let (prior, put) = (of(&now), RefCell::new(Fields::new()));
        let old = trace(path).ok();
        let stamps = replace(
            path,
            Job { mark: "tags", date: None },
            |source, size| {
                if size != len {
                    return Err(Fault::Changed);
                }
                let back = inverse(source, &made)?;
                Ok((apply(&[Piece::Source(0, size)], &made), back))
            },
            |source, target, size, _| {
                let made = values(target, size)?;
                *put.borrow_mut() = of(&made);
                if untouched(source, len, target, size, &wants.touched)? && agrees(&wants, &made) { Ok(()) } else { Err(Fault::Tag) }
            },
            |before, after, back| {
                let (spots, bytes) = back.into_iter().map(|p| ((p.from, p.to, p.with.len()), p.with)).unzip();
                pile.entries.push(Entry { before, after, was: song.was.clone(), now: song.now.clone(), old: prior, put: put.take(), step: self.step.into(), back: spots, bytes });
                Ok(pile.save(place)?)
            },
        )?;
        self.moved(song, path, old, stamps);
        Ok(true)
    }
    fn pending(&self, song: &mut Song) -> Result<bool, Fault> {
        if let Some(open) = song.pending.take() {
            if open.path != song.path || open.want.is_empty() {
                return Err(Fault::Conflict);
            }
            song.fill.clear();
            song.was = song.now.clone();
            for (name, value) in open.want {
                if name == "key" && !song.now.contains_key(&name) {
                    continue;
                }
                if song.now.get(&name) != Some(&value) {
                    return Err(Fault::Conflict);
                }
                let was = open.was.get(&name).ok_or(Fault::Conflict)?;
                song.was.insert(name, was.clone());
            }
            if song.was == song.now {
                return Ok(false);
            }
        }
        self.settle(song)
    }
    fn settle(&self, song: &Song) -> Result<bool, Fault> {
        let path = &fs::canonicalize(&song.path)?;
        let place = &Pile::place(self.folder, &song.uuid).ok_or(Fault::Disk)?;
        let changed: Vec<&String> = song.now.iter().filter(|(name, value)| song.was.get(*name).map_or("", String::as_str) != value.as_str()).map(|(name, _)| name).collect();
        let mut done = false;
        if !changed.is_empty() {
            let here = stamp(path)?;
            let mut pile = Pile::load(place)?;
            pile.settle(here);
            let back = pile.reach(here, |entry| entry.was == song.now);
            if let Some(depth) = back.filter(|&at| pile.entries[at..].iter().all(|entry| entry.old.keys().all(|name| changed.contains(&name)))) {
                done = self.back(song, path, &mut pile, place, depth)?;
            } else {
                let fields = changed.into_iter().map(|name| {
                    let (was, now) = (song.was.get(name), song.now.get(name));
                    let own = pile.entries.iter().rev().find(|entry| entry.old.contains_key(name)).filter(|entry| entry.now.get(name) == was && entry.was.get(name) == now);
                    (name.clone(), own.map_or_else(|| now.cloned().unwrap_or_default(), |entry| entry.old[name].clone()))
                }).collect();
                done = self.write(song, path, &mut pile, place, fields)?;
            }
        }
        if !song.fill.is_empty() {
            let here = stamp(path)?;
            let mut pile = Pile::load(place)?;
            pile.settle(here);
            let file = File::open(path)?;
            let len = file.metadata()?.len();
            let now = values(&file, len)?;
            let single = matches!(kind(&file, len)?, Some((Kind::Flac | Kind::M4a, _)));
            let fields: Fields = song.fill.iter().filter(|(name, want)| {
                let have = match name.as_str() {
                    "year" => now.get("date"),
                    "released" if single => now.get("released").or(now.get("date")),
                    name => now.get(name),
                }.map_or("", String::as_str);
                !want.is_empty() && ORDER.contains(&name.as_str()) && (have.is_empty() || if song.exact.contains(name) { have != *want } else { !alike(name, have, want) })
            }).map(|(name, want)| (name.clone(), want.clone())).collect();
            if !fields.is_empty() {
                let same = Song { was: song.now.clone(), ..song.clone() };
                done |= self.write(&same, path, &mut pile, place, fields)?;
            }
        }
        Ok(done)
    }
    fn undo(&self, song: &Song) -> Result<bool, Fault> {
        let path = &fs::canonicalize(&song.path)?;
        let place = &Pile::place(self.folder, &song.uuid).ok_or(Fault::Disk)?;
        let here = stamp(path)?;
        let mut pile = Pile::load(place)?;
        pile.settle(here);
        let Some(at) = pile.entries.iter().rposition(|entry| entry.step == self.step) else { return Ok(false) };
        if at + 1 == pile.entries.len() && pile.entries[at].after == here {
            return self.back(song, path, &mut pile, place, at);
        }
        let file = File::open(path)?;
        let now = values(&file, file.metadata()?.len())?;
        drop(file);
        let entry = &mut pile.entries[at];
        let fields: Fields = entry.old.iter().filter(|(name, _)| entry.put.get(*name).is_none_or(|put| *put == held(&now, name))).map(|(name, value)| (name.clone(), value.clone())).collect();
        entry.step.clear();
        if fields.is_empty() {
            pile.save(place)?;
            return Ok(false);
        }
        self.write(song, path, &mut pile, place, fields)
    }
}

fn taken(tags: &Tags, now: &Fields) -> Fields {
    let have = |name: &str| now.get(name).map_or("", String::as_str).trim();
    let comment = joined(&tags.comment, have("comment"));
    const LOW: u8 = 1;
    let rating = if tags.rating >= LOW { tags.rating.to_string() } else { String::new() };
    let [year, track, disc] = [tags.year, tags.track, tags.disc].map(|n| if n > 0 { n.to_string() } else { String::new() });
    let further = [
        ("album", tags.album.as_str()), ("albumartist", &tags.album_artist), ("label", &tags.label), ("remixer", &tags.remixer), ("originalartist", &tags.original_artist),
        ("composer", &tags.composer), ("lyricist", &tags.lyricist), ("subtitle", &tags.subtitle), ("isrc", &tags.isrc), ("year", &year), ("track", &track), ("disc", &disc),
    ];
    [("title", tags.title.as_str()), ("artist", &tags.artist), ("genre", &tags.genre), ("key", &tags.key), ("released", &tags.released), ("comment", &comment), ("rating", &rating)]
        .into_iter()
        .chain(further)
        .map(|(name, value)| (name, value.trim()))
        .filter(|(name, value)| {
            let same = match *name {
                "key" => wheel(value) == 0 || wheel(value) == wheel(have(name)),
                "genre" => value.eq_ignore_ascii_case(have(name)),
                _ => *value == have(name),
            };
            !value.is_empty() && !same
        })
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

fn facts(catalog: &str, songs: &[Song]) -> io::Result<BTreeMap<String, Fields>> {
    let mut all = serde_json::from_slice::<Snapshot>(&fs::read(catalog)?)?.facts;
    let names = [("w", "composer"), ("x", "remixer"), ("o", "originalartist"), ("y", "lyricist"), ("u", "subtitle"), ("i", "isrc"), ("n", "track"), ("d", "disc"), ("e", "year")];
    Ok(songs.iter().filter_map(|song| {
        let row = all.remove(&song.uuid)?;
        let text = |value: &Value| match value {
            Value::String(text) => text.trim().to_owned(),
            Value::Number(n) if n.as_i64() != Some(0) => n.to_string(),
            _ => String::new(),
        };
        let fields = names.iter().filter_map(|(short, name)| Some(((*name).to_owned(), row.get(*short).map(text).filter(|v| !v.is_empty())?))).collect();
        Some((song.uuid.clone(), fields))
    }).collect())
}

fn load(folder: &Path) -> io::Result<Book> {
    let file = folder.join("pending.json");
    let empty = Book { schema: SCHEMA, ..Book::default() };
    match fs::read(&file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(empty),
        Err(e) => Err(e),
        Ok(data) => match serde_json::from_slice::<Book>(&data) {
            Ok(book) if book.schema == SCHEMA => Ok(book),
            _ => {
                let mut n = 1;
                while folder.join(format!("pending.damaged-{n}.json")).exists() {
                    n += 1;
                }
                fs::rename(&file, folder.join(format!("pending.damaged-{n}.json")))?;
                Ok(empty)
            }
        },
    }
}

fn evidence(folder: &Path) -> bool {
    let Ok(mut moved) = MOVED.lock() else { return false };
    let moved = std::mem::take(&mut *moved);
    let Some(file) = folder.parent().map(|data| data.join("intervals.json")).filter(|_| !moved.is_empty()) else { return false };
    let Ok(mut text) = fs::read_to_string(&file) else { return false };
    let shape = |t: Trace| format!("\"stamp\":[{},{},{},{},{}]", t[0], t[1], t[2], t[3], t[4]);
    let mut changed = false;
    for (old, new) in moved {
        if text.matches(&shape(old)).count() == 1 {
            text = text.replace(&shape(old), &shape(new));
            changed = true;
        }
    }
    changed && put(&file, text.as_bytes()).is_ok()
}

pub(super) fn run(folder: &Path, request: &[u8]) -> io::Result<Value> {
    let request: Request = serde_json::from_slice(request)?;
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(folder)?;
    let gate = File::options().create(true).append(true).open(folder.join(".lock"))?;
    gate.lock()?;
    let desk = Desk { folder, step: &request.step };
    let busy = folder.join("busy");
    match request.act.as_str() {
        "open" => {
            if let Ok(path) = fs::read_to_string(&busy) {
                sweep(Path::new(&path), "tags");
                let _ = fs::remove_file(&busy);
            }
            for entry in fs::read_dir(folder.join("undo")).into_iter().flatten().flatten() {
                let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age.as_secs() > 90 * 86_400);
                if old && entry.path().extension().is_some_and(|end| end == "old") {
                    let _ = fs::remove_file(entry.path());
                }
            }
            Ok(json!(load(folder)?.songs))
        }
        "note" => {
            let mut book = load(folder)?;
            for song in request.songs {
                if let Some(pending) = song.pending {
                    book.songs.insert(song.uuid, pending);
                    continue;
                }
                let open = book.songs.entry(song.uuid).or_default();
                for (name, value) in song.was {
                    open.was.entry(name).or_insert(value);
                }
            }
            put(&folder.join("pending.json"), &serde_json::to_vec(&book)?)?;
            Ok(json!({}))
        }
        "close" => {
            let mut book = load(folder)?;
            for song in &request.songs {
                if song.fault == 0 {
                    book.songs.remove(&song.uuid);
                } else if let Some(open) = book.songs.get_mut(&song.uuid) {
                    open.fault = song.fault;
                }
                if !song.path.is_empty() {
                    sweep(Path::new(&song.path), "tags");
                }
            }
            put(&folder.join("pending.json"), &serde_json::to_vec(&book)?)?;
            Ok(json!({ "evidence": evidence(folder), "open": book.songs.len() }))
        }
        "facts" => Ok(json!({ "facts": facts(&request.catalog, &request.songs)? })),
        "reload" => {
            let (mut found, mut failed) = (vec![], vec![]);
            for song in &request.songs {
                match super::scan(Path::new(&song.path)) {
                    Ok(tags) => found.push(json!({"uuid": song.uuid, "set": taken(&tags, &song.now)})),
                    Err(stop) => failed.push(json!({"uuid": song.uuid, "path": song.path, "reason": stop.0})),
                }
            }
            Ok(json!({"songs": found, "failed": failed}))
        }
        "write" | "undo" => {
            let (mut changed, mut failed) = (vec![], vec![]);
            for mut song in request.songs {
                let _ = fs::write(&busy, &song.path);
                let done = if request.act == "write" { desk.pending(&mut song) } else { desk.undo(&song) };
                match done {
                    Ok(true) => changed.push(song.uuid),
                    Ok(false) => {}
                    Err(fault) => failed.push(json!({"uuid": song.uuid, "path": song.path, "fault": fault as i32})),
                }
                let _ = step("song");
            }
            let _ = fs::remove_file(&busy);
            Ok(json!({"changed": changed, "failed": failed}))
        }
        _ => Err(io::ErrorKind::InvalidInput.into()),
    }
}

#[no_mangle]
unsafe extern "C" fn nu_studio_filetags(folder: *const u8, count: usize, request: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    let reply = std::panic::catch_unwind(|| {
        if folder.is_null() || request.is_null() {
            return None;
        }
        let folder = std::str::from_utf8(std::slice::from_raw_parts(folder, count)).ok().filter(|f| f.starts_with('/'))?;
        serde_json::to_vec(&run(Path::new(folder), std::slice::from_raw_parts(request, length)).ok()?).ok()
    });
    let Some(data) = reply.ok().flatten() else { return std::ptr::null_mut() };
    size.write(data.len());
    Box::into_raw(data.into_boxed_slice()) as *mut u8
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
