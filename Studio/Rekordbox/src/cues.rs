use crate::book::{Book, AGAIN};
use crate::db::{Row, Val};
use crate::flac;
use crate::py::{self, truthy, Ask};
use crate::time;
use crate::trouble::{failed, need, refused, Res};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::Path;

const FLAC: i64 = 5;
const UNREAD: &str = "The FLAC file cannot be read.";
const SPLIT: &str = "Rekordbox has two different cue lists for this track.";
const SEEK: &str = "Only Rekordbox can set the cues of this track.";
pub const NAMELESS: &str = "Rekordbox has no usable ID for this track.";

const COPIED: [&str; 20] = [
    "ID", "ContentID", "ContentUUID", "InMsec", "InFrame", "InMpegFrame", "InMpegAbs", "OutMsec", "OutFrame", "OutMpegFrame", "OutMpegAbs", "Kind", "Color", "ColorTableIndex", "ActiveLoop",
    "BeatLoopSize", "CueMicrosec", "InPointSeekInfo", "OutPointSeekInfo", "UUID",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Face {
    slot: char,
    at: Option<i64>,
    code: i64,
    end: Option<(i64, i64, bool)>,
}

pub fn slot(kind: i64) -> char {
    match kind {
        0 => 'M',
        4 => 'L',
        1..=3 => (b'A' + kind as u8 - 1) as char,
        5..=9 => (b'D' + kind as u8 - 5) as char,
        _ => '?',
    }
}

fn kind(slot: char) -> Option<i64> {
    (0..10).find(|k| self::slot(*k) == slot)
}

pub fn face(row: &Row) -> Face {
    let kind = row.at("Kind").whole().unwrap_or(-1);
    let (at, end) = (row.at("InMsec").whole(), row.int("OutMsec"));
    let code = if matches!(kind, 0 | 4) { row.at("Color").whole().filter(|c| (0..8).contains(c)).map_or(0, |c| c + 1) } else { row.int("ColorTableIndex") };
    let loop_ = (end > at.unwrap_or(0).max(0)).then(|| (end, row.int("BeatLoopSize"), kind == 4 || row.on("ActiveLoop")));
    Face { slot: slot(kind), at, code, end: loop_ }
}

fn asked(cue: &Value, painted: bool) -> Res<Face> {
    let odd = || failed("The plan has a cue that cannot be read.");
    let Some(item) = cue.as_array() else { return odd() };
    let skip = if painted { 3 } else { 2 };
    let (Some(slot), Some(at)) = (item.first().and_then(Value::as_str).and_then(|s| s.chars().next()), item.get(1).and_then(py::int)) else { return odd() };
    if item.len() != skip && item.len() != skip + 3 {
        return odd();
    }
    let code = if painted { item.get(2).and_then(py::int).unwrap_or(0) } else { 0 };
    let end = item.get(skip..skip + 3).map(|l| (py::int(&l[0]).unwrap_or(0), py::int(&l[1]).unwrap_or(0), truthy(&l[2])));
    Ok(Face { slot, at: Some(at), code, end })
}

fn unpainted(face: Face) -> Face {
    Face { code: 0, ..face }
}

fn bounds(kind: i64, code: i64, end: i64, size: i64, active: bool) -> (Vec<(&'static str, Val)>, Vec<(&'static str, Val)>) {
    let some = |v: i64| if v != 0 { Val::Int(v) } else { Val::Null };
    let paint = if matches!(kind, 0 | 4) { vec![("Color", Val::Int(if code != 0 { code - 1 } else { 255 }))] } else { vec![("ColorTableIndex", some(code))] };
    let loop_ = vec![
        ("OutMsec", Val::Int(if end != 0 { end } else { -1 })),
        ("OutFrame", Val::Int((end * 150).div_euclid(1000))),
        ("BeatLoopSize", some(size)),
        ("ActiveLoop", Val::Int((active && kind != 4) as i64)),
    ];
    (paint, loop_)
}

fn join(own: &mut Vec<(&'static str, Val)>, more: Vec<(&'static str, Val)>) {
    for (name, v) in more {
        match own.iter_mut().find(|c| c.0 == name) {
            Some(old) => old.1 = v,
            None => own.push((name, v)),
        }
    }
}

fn fresh(kind: i64, code: i64, end: i64, size: i64, active: bool) -> Vec<(&'static str, Val)> {
    let (paint, _) = bounds(kind, code, end, size, active);
    let (flat, flag) = (matches!(kind, 0 | 4), (active && kind != 4) as i64);
    let mut own = vec![("Kind", Val::Int(kind)), ("Color", Val::Int(-1))];
    join(&mut own, paint);
    if size != 0 {
        if !flat {
            join(&mut own, vec![("Color", Val::Int(255))]);
        }
        let more = vec![("ColorTableIndex", Val::Int(if flat { 0 } else { code })), ("ActiveLoop", Val::Int(flag)), ("BeatLoopSize", Val::Int(size)), ("CueMicrosec", Val::Int(0)), ("Comment", "".into())];
        join(&mut own, more);
    } else if end != 0 {
        if kind == 4 && code == 0 {
            join(&mut own, vec![("Color", Val::Int(-1))]);
        }
        join(&mut own, vec![("ActiveLoop", if flag != 0 { Val::Int(1) } else { Val::Null })]);
    }
    own
}

fn iso(v: &Val) -> Val {
    match time::read(&v.text()) {
        Some(at) => at.iso().into(),
        None => v.clone(),
    }
}

pub fn copied(row: &Row) -> Map<String, Value> {
    let mut own: Vec<(String, Val)> = COPIED.iter().map(|k| (k.to_string(), row.at(k).clone())).collect();
    own.push(("created_at".into(), iso(row.at("created_at"))));
    own.push(("updated_at".into(), iso(row.at("updated_at"))));
    own.push(("Comment".into(), row.at("Comment").clone()));
    own.into_iter().filter(|(_, v)| !v.null()).map(|(k, v)| (k, v.json())).collect()
}

fn frame(at: i64) -> i64 {
    (at * 150).div_euclid(1000)
}

pub fn title(c: &Row) -> String {
    Some(c.text("Title")).filter(|title| !title.is_empty()).unwrap_or_else(|| stem(&c.text("FolderPath")))
}

pub fn stem(path: &str) -> String {
    Path::new(path).file_stem().map_or_else(|| path.into(), |name| name.to_string_lossy().into_owned())
}

struct Points(Option<HashMap<i64, String>>);

impl Points {
    fn read<'a>(c: &Row, moved: impl Iterator<Item = &'a Face>) -> Res<Self> {
        let mut times: Vec<i64> = moved.flat_map(|w| [w.at, w.end.map(|e| e.0)]).flatten().collect();
        if c.int("FileType") != FLAC || times.is_empty() {
            return Ok(Self(None));
        }
        times.sort_unstable();
        times.dedup();
        match flac::seeks(Path::new(&c.text("FolderPath")), &times) {
            Some(all) => Ok(Self(Some(times.into_iter().zip(all).collect()))),
            None => refused(UNREAD),
        }
    }
    fn at(&self, name: &'static str, ms: Option<i64>) -> Option<(&'static str, Val)> {
        let all = self.0.as_ref()?;
        Some((name, ms.and_then(|ms| all.get(&ms)).map_or(flac::NONE, String::as_str).into()))
    }
}

fn found(book: &Book, id: &str) -> Res<Vec<Row>> {
    book.rows("select * from djmdCue where ContentID=? and rb_local_deleted=0 order by ID", &[&id])
}

fn strange(row: &Row) -> bool {
    slot(row.at("Kind").whole().unwrap_or(-1)) == '?' || row.at("InMsec").whole().is_none()
}

fn mirrored(book: &Book, id: &str) -> Res<(Option<Row>, Vec<Map<String, Value>>)> {
    let mirror = book.row("select * from contentCue where ContentID=? limit 1", &[&id])?;
    let records = match &mirror {
        Some(row) => match serde_json::from_str::<Value>(&row.text("Cues")) {
            Ok(Value::Array(all)) => all.into_iter().map(|v| if let Value::Object(o) = v { Ok(o) } else { failed("The cue copy of a track cannot be read.") }).collect::<Res<_>>()?,
            _ => return failed("The cue copy of a track cannot be read."),
        },
        None => vec![],
    };
    Ok((mirror, records))
}

fn named(record: &Map<String, Value>) -> String {
    record.get("ID").map(py::shown).unwrap_or_default()
}

pub fn write(book: &mut Book, c: &Row, plan: &Value) -> Res<bool> {
    let (id, uuid) = (c.id(), c.text("UUID"));
    let (odd, rows): (Vec<Row>, Vec<Row>) = found(book, &id)?.into_iter().partition(strange);
    let have: HashMap<String, Face> = rows.iter().map(|r| (r.id(), face(r))).collect();
    let wanted: Vec<Face> = plan.list("now").iter().map(|w| asked(w, true)).collect::<Res<_>>()?;
    let sorted = |all: Vec<Face>| {
        let mut all = all;
        all.sort();
        all
    };
    if sorted(have.values().copied().collect()) == sorted(wanted.clone()) {
        return Ok(false);
    }
    let was: Vec<Face> = plan.list("was").iter().map(|w| asked(w, false)).collect::<Res<_>>()?;
    let from = plan.list("from");
    if sorted(have.values().copied().map(unpainted).collect()) != sorted(was.clone()) || from.len() != wanted.len() {
        return refused(AGAIN);
    }
    let notes: Vec<Option<String>> = match plan.some("names") {
        Some(names) => names.as_array().into_iter().flatten().map(|n| n.as_str().map(String::from)).collect(),
        None => vec![None; wanted.len()],
    };
    need(notes.len() == wanted.len(), "The plan has another number of cue names than cues.")?;
    let Ok((mirror, all)) = mirrored(book, &id) else { return refused(SPLIT) };
    let records: HashMap<String, Map<String, Value>> = all.into_iter().map(|r| (named(&r), r)).collect();
    let extra = records.keys().any(|k| !have.contains_key(k) && !odd.iter().any(|row| row.id() == *k));
    if extra || mirror.as_ref().is_some_and(|m| m.at("rb_cue_count").whole() != Some(records.len() as i64)) {
        return refused(SPLIT);
    }
    if mirror.is_none() && (uuid.is_empty() || book.get("contentCue", &uuid)?.is_some()) {
        return refused(NAMELESS);
    }
    let (mut left, mut pairs) = (rows.clone(), vec![]);
    for ((item, at), name) in wanted.iter().zip(from).zip(&notes) {
        let place = if at.is_null() { None } else { Some(py::int(at).and_then(|n| was.get(n as usize)).copied()) };
        let row = match place {
            None => None,
            Some(want) => {
                let fits = left.iter().filter(|q| Some(unpainted(have[&q.id()])) == want);
                fits.min_by_key(|q| (have[&q.id()] != *item, name.as_ref().is_some_and(|n| *n != q.text("Comment")), q.id())).cloned()
            }
        };
        if row.is_none() != at.is_null() {
            return refused(AGAIN);
        }
        if let Some(row) = &row {
            left.retain(|q| q.id() != row.id());
        }
        pairs.push((*item, row, name.clone()));
    }
    for q in &left {
        book.delete("djmdCue", &q.id())?;
    }
    let still = |item: &Face, q: &Option<Row>| q.as_ref().is_some_and(|q| (have[&q.id()].at, have[&q.id()].end) == (item.at, item.end));
    let points = Points::read(c, pairs.iter().filter(|(item, q, _)| !still(item, q)).map(|(item, ..)| item))?;
    let (mut payload, stamp): (Vec<Map<String, Value>>, String) = (vec![], book.now.iso());
    for (item, q, name) in pairs {
        let ((end, size, active), at) = (item.end.unwrap_or((0, 0, false)), item.at.unwrap_or(0));
        let Some(kind) = kind(item.slot) else { return failed("The plan has a cue that cannot be read.") };
        let Some(q) = q else {
            let key = book.unused("djmdCue", false)?;
            let mut own: Vec<(&'static str, Val)> = vec![
                ("ID", key.into()), ("ContentID", id.as_str().into()), ("ContentUUID", c.at("UUID").clone()), ("InMsec", at.into()), ("InFrame", frame(at).into()), ("InMpegFrame", Val::Int(0)), ("InMpegAbs", Val::Int(0)),
                ("OutMsec", if end != 0 { end } else { -1 }.into()), ("OutFrame", frame(end).into()), ("OutMpegFrame", Val::Int(0)), ("OutMpegAbs", Val::Int(0)),
            ];
            let mut more = fresh(kind, item.code, end, size, active);
            if let Some(name) = name.filter(|n| !n.is_empty()) {
                join(&mut more, vec![("Comment", name.into())]);
            }
            own.extend(more);
            for (after, point) in [("InMpegAbs", points.at("InPointSeekInfo", Some(at))), ("OutMpegAbs", points.at("OutPointSeekInfo", (end != 0).then_some(end)))] {
                if let (Some(point), Some(place)) = (point, own.iter().position(|c| c.0 == after)) {
                    own.insert(place + 1, point);
                }
            }
            own.push(("UUID", book.dice.uuid().into()));
            let mut cols = own.clone();
            for name in ["rb_data_status", "rb_local_data_status", "rb_local_deleted", "rb_local_synced"] {
                cols.push((name, Val::Int(0)));
            }
            cols.push(("created_at", book.stamp.as_str().into()));
            cols.push(("updated_at", book.stamp.as_str().into()));
            book.insert("djmdCue", cols)?;
            let note = own.iter().position(|c| c.0 == "Comment").map(|n| own.remove(n));
            let mut record: Map<String, Value> = own.into_iter().filter(|c| !c.1.null()).map(|(k, v)| (k.to_string(), v.json())).collect();
            record.insert("created_at".into(), stamp.as_str().into());
            record.insert("updated_at".into(), stamp.as_str().into());
            if let Some((key, v)) = note {
                record.insert(key.into(), v.json());
            }
            payload.push(record);
            continue;
        };
        let was = have[&q.id()];
        let mut record = records.get(&q.id()).filter(|r| !r.is_empty()).cloned().unwrap_or_else(|| copied(&q));
        let mut put: Vec<(&'static str, Val)> = vec![];
        if let Some(name) = name.filter(|n| *n != q.text("Comment")) {
            record.insert("Comment".into(), name.as_str().into());
            record.insert("updated_at".into(), stamp.as_str().into());
            put.push(("Comment", name.into()));
        }
        if was != item {
            if c.int("FileType") != FLAC && (q.on("InPointSeekInfo") || q.on("OutPointSeekInfo")) {
                return refused(SEEK);
            }
            let ((paint, loop_), mut more) = (bounds(kind, item.code, end, size, active), vec![]);
            if was.slot != item.slot {
                more.push(("Kind", Val::Int(kind)));
            }
            if was.at != item.at {
                more.extend([("InMsec", at.into()), ("InFrame", frame(at).into())]);
            }
            if was.code != item.code {
                more.extend(paint);
            }
            if was.end != item.end {
                more.extend(loop_.into_iter().filter(|(k, v)| *k != "ActiveLoop" || v.truthy() || q.on(k) || size != 0));
            }
            if was.at != item.at || was.end != item.end {
                more.extend(points.at("InPointSeekInfo", Some(at)));
                more.extend(points.at("OutPointSeekInfo", (end != 0).then_some(end)));
            }
            for (k, v) in &more {
                record.insert(k.to_string(), v.json());
            }
            record.insert("updated_at".into(), stamp.as_str().into());
            record = record.into_iter().filter(|(_, v)| !v.is_null()).collect();
            put.extend(more);
        }
        if was != item || !put.is_empty() {
            put.push(("updated_at", book.stamp.as_str().into()));
            book.set("djmdCue", &q.id(), put)?;
        }
        payload.push(record);
    }
    payload.extend(odd.iter().map(|q| records.get(&q.id()).filter(|r| !r.is_empty()).cloned().unwrap_or_else(|| copied(q))));
    let rank = |r: &Map<String, Value>| (r.get("InMsec").and_then(py::int).unwrap_or(0), -r.get("Kind").and_then(py::int).unwrap_or(0));
    payload.sort_by_key(rank);
    match (&mirror, payload.is_empty()) {
        (Some(row), true) => book.delete("contentCue", &row.id())?,
        (None, true) => {}
        (_, false) => {
            let size = Val::Int(payload.len() as i64);
            let text = py::dumps(&Value::Array(payload.into_iter().map(Value::Object).collect()), py::TIGHT);
            match &mirror {
                Some(row) => {
                    let mut cols = vec![("Cues", text.into()), ("rb_cue_count", size)];
                    if row.on("rb_local_deleted") {
                        cols.push(("rb_local_deleted", Val::Int(0)));
                    }
                    book.step("contentCue", &row.id(), cols)?;
                }
                None => {
                    let own = book.dice.uuid();
                    book.add("contentCue", vec![("ID", uuid.into()), ("ContentID", id.as_str().into()), ("UUID", own.into()), ("Cues", text.into()), ("rb_cue_count", size)])?;
                }
            }
        }
    }
    let turns = c.at("CueUpdated").whole().unwrap_or(0) + 1;
    book.set("djmdContent", &id, vec![("CueUpdated", turns.to_string().into())])?;
    let before: Vec<Row> = rows.into_iter().chain(odd).collect();
    proven(book, c, &wanted, &notes, plan.some("names").is_some(), &before, &records)?;
    Ok(true)
}

fn same(record: &Map<String, Value>, name: &str, row: &Row) -> bool {
    match record.get(name) {
        None | Some(Value::Null) => row.at(name).null(),
        Some(v) => Val::of(v).same(row.at(name)),
    }
}

fn proven(book: &Book, c: &Row, wanted: &[Face], notes: &[Option<String>], named_: bool, before: &[Row], copies: &HashMap<String, Map<String, Value>>) -> Res<()> {
    let id = c.id();
    let now = found(book, &id)?;
    let mut faces: Vec<_> = now.iter().filter(|r| !strange(r)).map(|r| (face(r), if named_ { r.text("Comment") } else { String::new() })).collect();
    let mut want: Vec<_> = wanted.iter().zip(notes).map(|(w, n)| (*w, n.clone().unwrap_or_default())).collect();
    faces.sort();
    want.sort();
    need(faces == want, "The cues were not written.")?;
    need(named_ || wanted.is_empty() || now.iter().chain(before).filter(|r| !strange(r)).all(|r| !r.on("Comment")), "A cue name changed.")?;
    let (mirror, records) = mirrored(book, &id)?;
    need(mirror.as_ref().is_some_and(|m| !m.on("rb_local_deleted")) == !now.is_empty(), "The cue copy is missing.")?;
    need(records.len() == now.len() && mirror.is_none_or(|m| m.int("rb_cue_count") == now.len() as i64), "The cue copy has another size.")?;
    for record in &records {
        let Some(row) = now.iter().find(|r| r.id() == named(record)) else { return failed("The cue copy differs.") };
        let (old, copy) = (before.iter().find(|r| r.id() == row.id()), copies.get(&row.id()));
        let kept = |k: &str| old.is_some_and(|r| r.at(k).same(row.at(k))) && copy.is_some_and(|c| c.get(k).filter(|v| !v.is_null()) == record.get(k).filter(|v| !v.is_null()));
        need(["InMsec", "OutMsec", "Kind", "ContentID"].iter().all(|k| same(record, k, row) || kept(k)), "The cue copy differs.")?;
        let new = old.is_none();
        need(!new || COPIED.iter().chain(&["Comment"]).all(|k| same(record, k, row)), "The cue copy differs.")?;
        need(row.int("InFrame") == frame(row.int("InMsec")) || !new, "A cue is damaged.")?;
    }
    Ok(())
}
