//! Places saved edits on the current library record, one group of fields at a time.
//! The journal itself is never changed. The app and the helpers share this rule.
use crate::publish::{lands, recolored, restored, Home};
use crate::section::{follow, pink};
use serde::de::{Deserializer, SeqAccess, Visitor};
use serde_json::{json, value::RawValue, Value as V};
use std::{
    cell::LazyCell,
    collections::HashMap,
    ffi::{c_int, OsStr},
    fmt,
    fs::{File, OpenOptions},
    io::{self, ErrorKind},
    os::{fd::AsRawFd, unix::{ffi::OsStrExt, fs::{FileExt, OpenOptionsExt}}},
    path::Path,
    process::ChildStdin,
};

const NOTHING: V = V::Null;
/// Grid and cues move together. A replaced recording has another length.
const GROUPS: [(&str, &[&str], &[&str]); 23] = [
    ("cues", &["bpm", "first", "gridless", "hot", "memory", "pinkHot", "pinkMemory", "manualColors", "cueColors", "cueLoops", "beats"], &["duration"]),
    ("genre", &["genre"], &[]),
    ("color", &["color", "style"], &[]),
    ("title", &["title"], &[]),
    ("artist", &["artist"], &[]),
    ("key", &["key"], &[]),
    ("released", &["released"], &[]),
    ("rating", &["rating"], &[]),
    ("comment", &["comment"], &[]),
    ("analysisNote", &["analysisNote"], &[]),
    ("artOverride", &["artOverride"], &[]),
    ("album", &["album"], &[]),
    ("albumArtist", &["albumArtist"], &[]),
    ("remixer", &["remixer"], &[]),
    ("label", &["label"], &[]),
    ("year", &["year"], &[]),
    ("track", &["track"], &[]),
    ("disc", &["disc"], &[]),
    ("originalArtist", &["originalArtist"], &[]),
    ("composer", &["composer"], &[]),
    ("lyricist", &["lyricist"], &[]),
    ("subtitle", &["subtitle"], &[]),
    ("isrc", &["isrc"], &[]),
];

const GRID: [&str; 3] = ["bpm", "first", "gridless"];

fn same(a: &V, b: &V) -> bool {
    let empty = |v: &V| match v {
        V::Null => true,
        V::String(s) => s.is_empty(),
        V::Object(o) => o.is_empty(),
        _ => false,
    };
    match (a, b) {
        _ if empty(a) && empty(b) => true,
        (V::Number(x), V::Number(y)) => x.as_f64().zip(y.as_f64()).is_some_and(|(x, y)| (x - y).abs() < 1e-6),
        (V::Array(x), V::Array(y)) => {
            x.len() == y.len() && x.iter().all(|v| y.iter().any(|w| same(v, w))) && y.iter().all(|v| x.iter().any(|w| same(v, w)))
        }
        (V::Object(x), V::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w))),
        _ => a == b,
    }
}

fn agree(a: &V, b: &V, fields: &[&str]) -> bool {
    fields.iter().all(|f| {
        if *f == "beats" { return a[f] == b[f]; }
        same(a.get(f).unwrap_or(&NOTHING), b.get(f).unwrap_or(&NOTHING)) || *f == "pinkHot" && same(&pink(a), &pink(b))
    })
}

fn beside(a: &V, b: &V, fields: &[&str]) -> bool {
    let unknown = |v: &V, f: &str| v.get(f).and_then(V::as_f64) == Some(0.);
    fields.iter().all(|f| unknown(a, f) || unknown(b, f) || agree(a, b, &[*f]))
}

#[derive(Debug, PartialEq)]
pub struct Edit {
    pub id: String,
    pub uuid: String,
    /// Group and the rows that changed it, each starting from the one before.
    spans: Vec<(usize, Vec<usize>)>,
    pub(crate) rows: Vec<usize>,
}

impl Edit {
    pub(crate) fn home(&self, rows: &[V]) -> Home {
        Home::new(self.rows.iter().flat_map(|n| [&rows[*n]["original"], &rows[*n]["proposed"]]))
    }
    pub(crate) fn last(&self, group: &str) -> Option<usize> {
        self.spans.iter().find(|(g, _)| GROUPS[*g].0 == group)?.1.last().copied()
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub take: Vec<(&'static str, usize)>,
    pub held: Vec<&'static str>,
}

pub fn fold(rows: &[V]) -> Vec<Edit> {
    let mut edits: Vec<Edit> = vec![];
    let mut found = HashMap::new();
    for (n, row) in rows.iter().enumerate() {
        let (old, new) = (&row["original"], &row["proposed"]);
        let (Some(id), Some(uuid)) = (old["id"].as_str(), old["uuid"].as_str()) else { continue };
        if new["id"] != id || new["uuid"] != uuid {
            continue;
        }
        let at = *found.entry((id, uuid)).or_insert_with(|| {
            edits.push(Edit { id: id.into(), uuid: uuid.into(), spans: vec![], rows: vec![] });
            edits.len() - 1
        });
        edits[at].rows.push(n);
        for (g, (_, fields, _)) in GROUPS.iter().enumerate() {
            if agree(old, new, fields) {
                continue;
            }
            match edits[at].spans.iter_mut().find(|(group, ..)| *group == g) {
                Some((_, chain)) if agree(&rows[chain[chain.len() - 1]]["proposed"], old, fields) => chain.push(n),
                Some((_, chain)) => *chain = vec![n],
                None => edits[at].spans.push((g, vec![n])),
            }
        }
    }
    edits
}

fn weigh(edit: &Edit, rows: &[V], base: &V) -> (Outcome, Vec<(&'static str, usize)>) {
    let (mut out, mut there) = (Outcome::default(), vec![]);
    let mut genre = None;
    let home = LazyCell::new(|| edit.home(rows));
    for (g, chain) in &edit.spans {
        let (name, fields, also) = GROUPS[*g];
        let last = chain[chain.len() - 1];
        let new = &rows[last]["proposed"];
        let done = beside(base, new, also) && lands(name, base, new, &home);
        if agree(base, new, fields) && (name != "cues" || done) {
            continue;
        }
        let known = |old: &V| {
            beside(base, old, also) && (lands(name, base, old, &home) || agree(base, old, fields) && !(name == "cues" && recolored(base, old, &home)))
        };
        if done {
            there.push((name, last));
        } else if chain.iter().any(|n| known(&rows[*n]["original"])) {
            out.take.push((name, last));
        } else if !agree(&rows[chain[0]]["original"], new, fields) {
            out.held.push(name);
            if name == "genre" {
                genre = Some(last);
            }
        }
    }
    if let Some(at) = out.take.iter().position(|t| t.0 == "color" && Some(t.1) == genre) {
        out.take.remove(at);
        out.held.push("color");
    }
    (out, there)
}

pub fn settle(edit: &Edit, rows: &[V], base: &V) -> Outcome {
    weigh(edit, rows, base).0
}

/// The library record and the same record with the surviving edits, for every edited track.
pub fn current(rows: &[V], tracks: &[V]) -> Vec<(V, V)> {
    let known: HashMap<_, _> = tracks.iter().map(|t| ((t["id"].as_str(), t["uuid"].as_str()), t)).collect();
    fold(rows).iter().filter_map(|edit| {
        let base = *known.get(&(Some(&edit.id), Some(&edit.uuid)))?;
        let mut next = base.clone();
        for (name, row) in settle(edit, rows, base).take {
            let silent = rows[row]["proposed"]["gridless"] == true && base["gridless"] != true;
            for field in GROUPS.iter().find(|g| g.0 == name)?.1.iter().filter(|field| !silent || !GRID.contains(field)) {
                next[*field] = rows[row]["proposed"][*field].clone();
            }
            if name == "cues" {
                if let Some(loops) = restored(base, &rows[row]["proposed"], &edit.home(rows)) {
                    next["cueLoops"] = json!(loops);
                }
                follow(&mut next);
            }
        }
        Some((base.clone(), next))
    }).collect()
}

fn report(journal: &[u8], bases: &[u8]) -> Option<Vec<u8>> {
    let rows: Vec<V> = serde_json::from_slice(journal).ok()?;
    let bases: Vec<V> = serde_json::from_slice(bases).ok()?;
    let known: HashMap<_, _> = bases.iter().map(|t| ((t["id"].as_str(), t["uuid"].as_str()), t)).collect();
    let list: Vec<V> = fold(&rows).iter().filter_map(|edit| {
        let base = known.get(&(Some(&edit.id), Some(&edit.uuid)))?;
        let (out, there) = weigh(edit, &rows, base);
        let loops = out.take.iter().find(|take| take.0 == "cues").and_then(|take| restored(base, &rows[take.1]["proposed"], &edit.home(&rows)));
        let take: serde_json::Map<_, _> = out.take.into_iter().chain(there).map(|(name, row)| (name.to_string(), json!(row))).collect();
        let mut found = json!({"id": edit.id, "take": take, "held": out.held});
        if let Some(loops) = loops {
            found["loops"] = json!(loops);
        }
        Some(found)
    }).collect();
    serde_json::to_vec(&list).ok()
}

/// The complete entries at the start of a damaged array.
fn intact(input: &[u8]) -> Vec<u8> {
    struct Walk<'a, 'de>(&'a mut Vec<&'de str>);
    impl<'de> Visitor<'de> for Walk<'_, 'de> {
        type Value = ();
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("an array")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
            while let Some(row) = seq.next_element::<&RawValue>()? {
                self.0.push(row.get());
            }
            Ok(())
        }
    }
    let mut found = vec![];
    let _ = serde_json::Deserializer::from_slice(input).deserialize_seq(Walk(&mut found));
    format!("[{}]", found.join(",")).into_bytes()
}

fn blank(byte: &u8) -> bool {
    matches!(byte, b' ' | b'\n' | b'\r' | b'\t')
}

fn gate(path: &Path, make: bool) -> io::Result<File> {
    let name = [b".", path.file_name().ok_or(ErrorKind::InvalidInput)?.as_bytes(), b".lock"].concat();
    OpenOptions::new().read(true).write(true).create(make).truncate(false).mode(0o600)
        .open(path.with_file_name(OsStr::from_bytes(&name)))
}

pub(crate) fn exclusive(path: &Path) -> io::Result<File> {
    let lock = gate(path, true)?;
    lock.lock()?;
    Ok(lock)
}

pub(crate) fn shared(path: &Path) -> io::Result<Option<File>> {
    match gate(path, false) {
        Ok(lock) => {
            lock.lock_shared()?;
            Ok(Some(lock))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

extern "C" {
    fn fcntl(file: c_int, command: c_int, ...) -> c_int;
}
const FULL: c_int = 51;
pub(crate) const BARRIER: c_int = 85;
pub(crate) fn settled(file: &File, how: c_int) -> io::Result<()> {
    if unsafe { fcntl(file.as_raw_fd(), how) } == -1 { file.sync_all() } else { Ok(()) }
}
const QUIET: c_int = 73;
pub(crate) fn quiet(pipe: ChildStdin) -> ChildStdin {
    unsafe { fcntl(pipe.as_raw_fd(), QUIET, 1 as c_int) };
    pipe
}

fn seam(file: &File, size: u64) -> io::Result<(u64, bool)> {
    let (mut end, mut close, mut tail) = (size, None, [0; 4096]);
    while end > 0 {
        let from = end.saturating_sub(tail.len() as u64);
        let part = &mut tail[..(end - from) as usize];
        file.read_exact_at(part, from)?;
        for (i, byte) in part.iter().enumerate().rev().filter(|(_, b)| !blank(b)) {
            match close {
                None if *byte == b']' => close = Some(from + i as u64),
                Some(at) if matches!(byte, b'}' | b'[') => return Ok((at, *byte == b'[')),
                _ => return Err(ErrorKind::InvalidData.into()),
            }
        }
        end = from;
    }
    Err(ErrorKind::InvalidData.into())
}

fn end(bytes: &[u8]) -> Option<usize> {
    let mut rows = serde_json::Deserializer::from_slice(bytes).into_iter::<Vec<&RawValue>>();
    rows.next()?.ok().map(|_| rows.byte_offset())
}

fn whole(file: &File, size: u64) -> io::Result<u64> {
    let mut bytes = vec![0; size as usize];
    file.read_exact_at(&mut bytes, 0)?;
    end(&bytes).map(|size| size as u64).ok_or(ErrorKind::InvalidData.into())
}

pub fn append(path: &Path, rows: &[u8], known: u64) -> io::Result<u64> {
    let _lock = exclusive(path)?;
    let file = OpenOptions::new().read(true).write(true).open(path)?;
    let (Some(from), Some(to)) = (rows.iter().position(|b| !blank(b)), rows.iter().rposition(|b| !blank(b))) else {
        return Err(ErrorKind::InvalidInput.into());
    };
    if to <= from || rows[from] != b'[' || rows[to] != b']' {
        return Err(ErrorKind::InvalidInput.into());
    }
    let mut size = file.metadata()?.len();
    if size != known {
        size = whole(&file, size)?;
    }
    let (at, empty) = seam(&file, size)?;
    if rows[from + 1..to].iter().all(blank) {
        return Ok(size);
    }
    let (rows, end) = (&rows[from + 1..=to], at + 1 + (to - from) as u64);
    let joined = file.write_all_at(rows, at + 1)
        .and_then(|()| file.set_len(end))
        .and_then(|()| settled(&file, BARRIER))
        .and_then(|()| file.write_all_at(if empty { b" " } else { b"," }, at))
        .and_then(|()| settled(&file, BARRIER));
    if let Err(error) = joined {
        file.write_all_at(b"]", at)?;
        file.set_len(at + 1)?;
        return Err(error);
    }
    Ok(end)
}

pub fn read(path: &Path) -> io::Result<Vec<V>> {
    let lock = shared(path)?;
    let bytes = std::fs::read(path)?;
    drop(lock);
    let mut rows: Vec<V> = serde_json::from_slice(&bytes).or_else(|_| serde_json::from_slice(&intact(&bytes)))?;
    for row in &mut rows {
        for side in ["original", "proposed"] {
            if let Some(track) = row.get_mut(side).filter(|track| track.is_object()) {
                follow(track);
            }
        }
    }
    Ok(rows)
}

pub(crate) fn hand(bytes: Vec<u8>, size: *mut usize) -> *mut u8 {
    unsafe { *size = bytes.len() };
    Box::into_raw(bytes.into_boxed_slice()).cast()
}

/// # Safety
/// input points to length readable bytes and size is writable. The result is
/// null or belongs to the caller, who releases it with nu_journal_release.
#[no_mangle]
pub unsafe extern "C" fn nu_journal_rows(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return std::ptr::null_mut();
    }
    let bytes = std::slice::from_raw_parts(input, length);
    std::panic::catch_unwind(|| intact(bytes)).map_or(std::ptr::null_mut(), |found| hand(found, size))
}

/// # Safety
/// Both inputs point to readable bytes of the given sizes. size is writable. The
/// result is null or belongs to the caller, who releases it with nu_journal_release.
#[no_mangle]
pub unsafe extern "C" fn nu_journal_settle(
    journal: *const u8, length: usize, bases: *const u8, count: usize, size: *mut usize,
) -> *mut u8 {
    if journal.is_null() || bases.is_null() || size.is_null() {
        return std::ptr::null_mut();
    }
    let (rows, tracks) = (std::slice::from_raw_parts(journal, length), std::slice::from_raw_parts(bases, count));
    match std::panic::catch_unwind(|| report(rows, tracks)) {
        Ok(Some(bytes)) => hand(bytes, size),
        _ => std::ptr::null_mut(),
    }
}

/// # Safety
/// path and rows point to readable bytes of the given sizes. size holds the known size of
/// the file and receives the new one. Returns 0 or the system's error number.
#[no_mangle]
pub unsafe extern "C" fn nu_journal_append(path: *const u8, length: usize, rows: *const u8, count: usize, size: *mut u64) -> c_int {
    const INVALID: c_int = 22;
    if path.is_null() || rows.is_null() || size.is_null() {
        return INVALID;
    }
    let (path, rows) = (std::slice::from_raw_parts(path, length), std::slice::from_raw_parts(rows, count));
    match std::panic::catch_unwind(|| append(Path::new(OsStr::from_bytes(path)), rows, *size)) {
        Ok(Ok(now)) => {
            *size = now;
            0
        }
        Ok(Err(error)) => error.raw_os_error().unwrap_or(INVALID),
        Err(_) => INVALID,
    }
}

/// # Safety
/// path points to length readable bytes.
#[no_mangle]
pub unsafe extern "C" fn nu_journal_keep(path: *const u8, length: usize) {
    if path.is_null() {
        return;
    }
    let path = Path::new(OsStr::from_bytes(std::slice::from_raw_parts(path, length)));
    let _ = File::open(path).and_then(|file| settled(&file, FULL));
}

/// # Safety
/// input points to length readable bytes. Returns the size of the complete array at
/// the start, or 0. Bytes after it belong to a save that was cut off.
#[no_mangle]
pub unsafe extern "C" fn nu_journal_end(input: *const u8, length: usize) -> usize {
    if input.is_null() {
        return 0;
    }
    let bytes = std::slice::from_raw_parts(input, length);
    std::panic::catch_unwind(|| end(bytes)).ok().flatten().unwrap_or(0)
}

/// # Safety
/// data and size came from one call to nu_journal_settle.
#[no_mangle]
pub unsafe extern "C" fn nu_journal_release(data: *mut u8, size: usize) {
    if !data.is_null() {
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(data, size)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> V {
        json!({"id": "1", "uuid": "u", "stamp": "r1", "path": "/a.aiff", "duration": 200, "title": "T", "artist": "A", "genre": "", "key": "8A",
               "label": "", "comment": null, "rating": 0, "color": 0, "released": "", "bpm": 174, "first": 0.1, "hot": {"C": 60.1},
               "memory": [0.1, 60.1], "pinkHot": [], "pinkMemory": []})
    }
    fn with(base: &V, fields: V) -> V {
        let mut next = base.clone();
        next.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        next
    }
    fn row(old: &V, new: &V) -> V {
        json!({"original": old, "proposed": new, "action": "x"})
    }
    fn outcome(rows: &[V], base: &V) -> Outcome {
        settle(&fold(rows)[0], rows, base)
    }

    #[test]
    fn an_edit_survives_other_fields_changing() {
        let a = track();
        let b = with(&a, json!({"hot": {"C": 71.1}, "memory": [0.1, 71.1]}));
        let rows = [row(&a, &b)];
        let base = with(&a, json!({"stamp": "r2", "label": "X", "key": "9A", "genre": "DNB", "bpm": 174.0, "comment": ""}));
        assert_eq!(outcome(&rows, &base), Outcome { take: vec![("cues", 0)], held: vec![] });
        let (old, new) = current(&rows, &[base.clone()]).pop().unwrap();
        assert_eq!(old, base);
        assert_eq!((&new["stamp"], &new["label"], &new["key"], &new["hot"]["C"]), (&json!("r2"), &json!("X"), &json!("9A"), &json!(71.1)));
    }

    #[test]
    fn a_field_changed_on_both_sides_is_held_alone() {
        let a = track();
        let b = with(&a, json!({"key": "1A"}));
        let c = with(&b, json!({"rating": 4}));
        let d = with(&c, json!({"first": 0.12, "hot": {"C": 60.12}, "memory": [0.12, 60.12]}));
        let rows = [row(&a, &b), row(&b, &c), row(&c, &d)];
        let keyed = with(&a, json!({"stamp": "r2", "key": "9A"}));
        assert_eq!(outcome(&rows, &keyed), Outcome { take: vec![("rating", 1), ("cues", 2)], held: vec!["key"] });
        let cued = with(&a, json!({"stamp": "r2", "memory": [0.1, 30.0, 60.1]}));
        assert_eq!(outcome(&rows, &cued), Outcome { take: vec![("key", 0), ("rating", 1)], held: vec!["cues"] });
        let same = with(&a, json!({"stamp": "r2", "key": "1A"}));
        assert_eq!(outcome(&rows, &same).held, Vec::<&str>::new());
        assert_eq!(outcome(&rows, &with(&a, json!({"duration": 260}))).held, ["cues"]);
    }

    #[test]
    fn a_length_nobody_knows_holds_nothing() {
        let a = track();
        let b = with(&a, json!({"hot": {"C": 71.1}, "memory": [0.1, 71.1]}));
        let (known, unknown) = ([row(&a, &b)], [row(&with(&a, json!({"duration": 0})), &with(&b, json!({"duration": 0})))]);
        let taken = Outcome { take: vec![("cues", 0)], held: vec![] };
        assert_eq!(outcome(&known, &with(&a, json!({"duration": 0}))), taken);
        assert_eq!(outcome(&unknown, &a), taken);
        assert_eq!(outcome(&known, &with(&a, json!({"duration": 260}))).held, ["cues"]);
    }

    #[test]
    fn chains_follow_each_group_and_undo_cancels() {
        let a = track();
        let b = with(&a, json!({"key": "1A"}));
        assert_eq!(outcome(&[row(&a, &b), row(&b, &a)], &a), Outcome::default());
        let moved = with(&a, json!({"stamp": "r2", "key": "5A"}));
        let again = with(&moved, json!({"key": "6A"}));
        let rows = [row(&a, &b), row(&moved, &again)];
        assert_eq!(outcome(&rows, &moved), Outcome { take: vec![("key", 1)], held: vec![] });
        let labeled = with(&b, json!({"stamp": "r2", "label": "L"}));
        let third = with(&labeled, json!({"key": "2A"}));
        let rows = [row(&a, &b), row(&labeled, &third)];
        assert_eq!(outcome(&rows, &with(&a, json!({"stamp": "r3"}))), Outcome { take: vec![("key", 1)], held: vec![] });
    }

    #[test]
    fn edits_already_in_rekordbox_do_not_hold_the_next_one() {
        let a = track();
        let (b, c) = (with(&a, json!({"key": "1A"})), with(&a, json!({"key": "2A"})));
        let written = with(&b, json!({"stamp": "r2"}));
        assert_eq!(outcome(&[row(&a, &b), row(&b, &c)], &written), Outcome { take: vec![("key", 1)], held: vec![] });
        assert_eq!(outcome(&[row(&a, &b), row(&b, &a)], &written), Outcome { take: vec![("key", 1)], held: vec![] });
        assert_eq!(outcome(&[row(&a, &b), row(&b, &a)], &with(&a, json!({"key": "9A"}))), Outcome::default());
        assert_eq!(outcome(&[row(&a, &b), row(&b, &c)], &with(&a, json!({"key": "9A"}))).held, ["key"]);
    }

    #[test]
    fn color_follows_a_held_genre_and_strangers_are_left_out() {
        let a = with(&track(), json!({"genre": "DNB", "color": 3}));
        let b = with(&a, json!({"genre": "UKG", "color": 0}));
        let rows = [row(&a, &b)];
        let base = with(&a, json!({"genre": "140"}));
        assert_eq!(outcome(&rows, &base), Outcome { take: vec![], held: vec!["genre", "color"] });
        assert!(current(&rows, &[with(&a, json!({"uuid": "other"}))]).is_empty());
        assert!(fold(&[row(&a, &with(&a, json!({"id": "2"})))]).is_empty());
    }

    #[test]
    fn chosen_colors_belong_to_the_cues() {
        let a = track();
        let red = with(&a, json!({"cueColors": {"hot": {"C": 42}, "memory": []}}));
        let both = with(&a, json!({"cueColors": {"hot": {"C": 42}, "memory": [{"at": 60.1, "color": 3}]}}));
        let rows = [row(&a, &red), row(&red, &both)];
        let base = with(&a, json!({"stamp": "r2", "key": "9A"}));
        assert_eq!(outcome(&rows, &base), Outcome { take: vec![("cues", 1)], held: vec![] });
        assert_eq!(current(&rows, &[base]).pop().unwrap().1["cueColors"], both["cueColors"]);
        assert_eq!(outcome(&rows, &with(&a, json!({"memory": [0.1, 30.0]}))).held, ["cues"]);
        assert_eq!(outcome(&[row(&a, &red), row(&red, &a)], &a), Outcome::default());
        assert!(fold(&[row(&a, &with(&a, json!({"cueColors": null})))])[0].spans.is_empty());
    }

    #[test]
    fn order_of_vocal_marks_and_number_format_do_not_matter() {
        assert!(same(&json!([1.0, 2]), &json!([2, 1])) && !same(&json!([1, 1]), &json!([1, 2])));
        assert!(same(&json!(174), &json!(174.0)) && !same(&json!(174), &json!(173.99)) && same(&V::Null, &json!({})));
        assert!(!same(&json!(0), &V::Null) && !same(&json!([]), &json!([0])));
    }

    #[test]
    fn a_damaged_file_gives_its_complete_entries() {
        let text = |input: &str| String::from_utf8(intact(input.as_bytes())).unwrap();
        assert_eq!(text("[{\"a\":1}, [2] ,{\"b\":"), "[{\"a\":1},[2]]");
        assert_eq!(text("[1,2]"), "[1,2]");
        assert_eq!(text("[1,2]trailing"), "[1,2]");
        for bad in ["", "{\"a\":1}", "[", "null", "\0\0"] {
            assert_eq!(text(bad), "[]");
        }
    }

    struct Room(std::path::PathBuf);
    impl Room {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("nu-journal-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
        fn put(&self, bytes: &[u8]) -> std::path::PathBuf {
            let path = self.0.join("changes.json");
            std::fs::write(&path, bytes).unwrap();
            path
        }
    }
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn text(rows: &[V]) -> Vec<u8> {
        serde_json::to_vec(rows).unwrap()
    }
    fn long(n: usize, size: usize) -> V {
        json!({"n": n, "text": "x]}[{\"é".repeat(size)})
    }

    #[test]
    fn unavailable_lock_blocks_writes() {
        let room = Room::new("lock");
        let path = room.put(b"[]");
        std::fs::create_dir(room.0.join(".changes.json.lock")).unwrap();
        assert!(append(&path, b"[{}]", 2).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"[]");
    }

    #[test]
    fn a_save_adds_only_its_own_bytes() {
        let room = Room::new("add");
        let mut rows = vec![long(0, 10)];
        let path = room.put(&text(&rows));
        let mut size = text(&rows).len() as u64;
        for n in 1..40 {
            let new = vec![long(n, n * 40), long(n, 1)];
            size = append(&path, &text(&new), size).unwrap();
            rows.extend(new);
            assert_eq!(std::fs::read(&path).unwrap(), text(&rows));
            assert_eq!(size, text(&rows).len() as u64);
        }
        assert_eq!(append(&path, b" [ ] ", size).unwrap(), size);
        assert_eq!(read(&path).unwrap(), rows);
        for bad in ["", "[", "{}", "]["] {
            assert!(append(&path, bad.as_bytes(), size).is_err());
        }
        assert_eq!(std::fs::read(&path).unwrap(), text(&rows));
        assert_eq!(append(&room.0.join("none.json"), b"[1]", 0).unwrap_err().kind(), ErrorKind::NotFound);
    }

    #[test]
    fn spaces_and_empty_arrays_are_read() {
        let room = Room::new("space");
        let gap = " ".repeat(9000);
        for start in ["[]".to_string(), " [ \n] \n".into(), format!("[{gap}]{gap}")] {
            let path = room.put(start.as_bytes());
            append(&path, b"[{\"a\":1}]\n", 0).unwrap();
            assert_eq!(read(&path).unwrap(), [json!({"a": 1})]);
            serde_json::from_slice::<Vec<V>>(&std::fs::read(&path).unwrap()).unwrap();
        }
        let path = room.put(format!("[{{\"a\":1}}{gap}]{gap}").as_bytes());
        append(&path, b"[{\"a\":2}]", 0).unwrap();
        assert_eq!(serde_json::from_slice::<Vec<V>>(&std::fs::read(&path).unwrap()).unwrap().len(), 2);
    }

    #[test]
    fn power_can_go_at_any_byte() {
        let room = Room::new("cut");
        let old = vec![long(0, 300), long(1, 200)];
        let new = vec![long(2, 900)];
        let (before, after) = (text(&old), text(&[old.clone(), new.clone()].concat()));
        let seam = before.len() - 1;
        let mut states = vec![];
        for cut in (seam + 1..=after.len()).filter(|cut| cut - seam < 40 || after.len() - cut < 40 || cut % 61 == 0) {
            let mut bytes = after[..cut].to_vec();
            bytes[seam] = b']';
            states.push(bytes);
        }
        for block in (0..after.len()).step_by(4096) {
            for kept in [&[0u8; 4096][..], &before[block.min(before.len())..before.len().min(block + 4096)]] {
                let mut bytes = after.clone();
                bytes[seam] = b']';
                let end = (block + 4096).min(bytes.len());
                if block > seam {
                    bytes[block..end].fill(0);
                } else if !kept.is_empty() && kept[0] != 0 {
                    bytes[block..end].fill(0);
                    let size = kept.len().min(end - block);
                    bytes[block..block + size].copy_from_slice(&kept[..size]);
                }
                states.push(bytes);
            }
        }
        for bytes in states {
            assert_eq!(unsafe { nu_journal_end(bytes.as_ptr(), bytes.len()) }, before.len());
            let path = room.put(&bytes);
            assert_eq!(read(&path).unwrap(), old);
            let size = append(&path, &text(&new), before.len() as u64 + 7_000_000).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), after);
            assert_eq!(size, after.len() as u64);
        }
        let path = room.put(&after[..after.len() - 3]);
        assert_eq!(read(&path).unwrap(), old);
        assert!(append(&path, &text(&new), 0).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), after[..after.len() - 3]);
    }

    #[test]
    fn two_copies_and_a_reader_share_one_file() {
        let room = Room::new("two");
        let path = room.put(b"[{\"who\":9,\"n\":0}]");
        std::thread::scope(|scope| {
            for who in 0..2 {
                let path = &path;
                scope.spawn(move || {
                    let mut size = 0;
                    for n in 0..60 {
                        size = append(path, &text(&[json!({"who": who, "n": n, "text": "y".repeat(3000)})]), size).unwrap();
                    }
                });
            }
            let mut last = 0;
            while last < 121 {
                let rows: Vec<V> = read(&path).unwrap();
                assert!(rows.len() >= last);
                last = rows.len();
            }
        });
        let rows: Vec<V> = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for who in 0..2 {
            let own: Vec<_> = rows.iter().filter(|r| r["who"] == who).map(|r| r["n"].as_u64().unwrap()).collect();
            assert_eq!(own, (0..60).collect::<Vec<_>>());
        }
    }

    #[test]
    #[ignore]
    fn speed() {
        let room = Room::new("speed");
        let row = with(&json!({"date": 1.5, "action": "Set C"}), json!({"original": track(), "proposed": track(), "more": "z".repeat(1200)}));
        for count in [76, 5000] {
            let rows = vec![row.clone(); count];
            let path = room.put(&text(&rows));
            let (mut size, one) = (text(&rows).len() as u64, text(&rows[..1]));
            println!("{count} edits, {size} bytes, one is {}", one.len());
            for full in [false, true] {
                let mut all: Vec<f64> = (0..200).map(|_| {
                    let start = std::time::Instant::now();
                    size = append(&path, &one, size).unwrap();
                    if full {
                        settled(&File::open(&path).unwrap(), FULL).unwrap();
                    }
                    start.elapsed().as_secs_f64() * 1e3
                }).collect();
                all.sort_by(f64::total_cmp);
                println!("  append{}: p50 {:.3} p95 {:.3} worst {:.3} ms", if full { " and flush" } else { "" }, all[100], all[190], all[199]);
            }
        }
    }
}
