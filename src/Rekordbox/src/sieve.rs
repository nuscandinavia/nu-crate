use crate::added::{kind, PARTS};
use crate::book::Book;
use crate::covers::SIZES;
use crate::cues::NAMELESS;
use crate::hash;
use crate::py::{self, Ask};
use crate::trouble::Res;
use crate::writer::{Cut, GONE};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::Path;

const STRANGE: &str = "Rekordbox cannot play this kind of file.";
const MISSING: &str = "The audio file is missing.";
const BARE: &str = "The analysis is gone. Analyze the track again.";
const HERE: &str = "Rekordbox already has this track.";
const COVER: &str = "The cover file is missing. Choose the cover again.";

pub fn skipped(id: &str, groups: Value, reason: &str) -> Value {
    json!({"id": id, "groups": groups, "reason": reason})
}

fn list<'v>(plan: &'v mut Value, path: &str) -> impl Iterator<Item = &'v mut Vec<Value>> {
    plan.pointer_mut(path).and_then(Value::as_array_mut).into_iter()
}

fn pictured(folder: &str, name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".jpg").filter(|_| !name.contains('/')) else { return false };
    SIZES.iter().all(|(part, _)| File::open(Path::new(folder).join(format!("{stem}{part}.jpg"))).is_ok())
}

fn arriving(book: &Book, part: &Value) -> Res<Vec<(String, &'static str)>> {
    let key = |path: &str| py::nfc(path).to_lowercase();
    let (mut here, mut known, mut ids) = (HashSet::new(), HashSet::new(), HashSet::new());
    for row in book.rows("select ID, UUID, FolderPath, rb_local_deleted from djmdContent", &[])? {
        ids.insert(row.vals[0].text());
        known.insert(row.vals[1].text().to_lowercase());
        if !row.vals[3].truthy() {
            here.insert(key(&row.vals[2].text()));
        }
    }
    let mut out = vec![];
    for row in part.list("songs") {
        let song = &row["song"];
        let (id, own, path, anlz) = (song.text("id"), song.text("uuid"), song.text("path"), song.text("anlz"));
        let analyzed = || PARTS.iter().all(|part| File::open(Path::new(anlz).with_file_name(format!("ANLZ0000{part}"))).is_ok());
        let why = if kind(path).is_none() {
            STRANGE
        } else if !Path::new(path).is_file() {
            MISSING
        } else if !anlz.is_empty() && !analyzed() {
            BARE
        } else if row.some("cover").and_then(Value::as_str).is_some_and(|name| !pictured(part.text("folder"), name)) {
            COVER
        } else if own.is_empty() || own.contains('/') || ids.contains(id) || known.contains(&own.to_lowercase()) || here.contains(&key(path)) {
            HERE
        } else {
            ids.insert(id.into());
            known.insert(own.to_lowercase());
            here.insert(key(path));
            continue;
        };
        out.push((id.to_string(), why));
    }
    Ok(out)
}

fn without(plan: &mut Value, gone: &HashSet<String>) -> Vec<Value> {
    let named = |id: &Value| gone.contains(&py::shown(id));
    list(plan, "/added/songs").for_each(|all| all.retain(|row| !gone.contains(row["song"].text("id"))));
    for path in ["/tracks", "/covers/songs", "/removed/songs"] {
        list(plan, path).for_each(|all| all.retain(|row| !gone.contains(row.text("id"))));
    }
    for (path, keys) in [("/lists", &["ids"][..]), ("/added/lists", &["now"]), ("/order/lists", &["was", "now"])] {
        for item in list(plan, path).flatten() {
            for key in keys {
                item.get_mut(*key).and_then(Value::as_array_mut).into_iter().for_each(|ids| ids.retain(|id| !named(id)));
            }
        }
    }
    for item in list(plan, "/removed/lists").flatten() {
        let mut place = 0;
        let mut spots: Vec<Option<i64>> = vec![];
        for id in item.list("was") {
            spots.push((!named(id)).then_some(place));
            place += i64::from(!named(id));
        }
        let drop: Vec<i64> = item.list("drop").iter().filter_map(|at| *spots.get(usize::try_from(py::int(at)?).ok()?)?).collect();
        let left: Vec<Value> = item.list("was").iter().filter(|id| !named(id)).cloned().collect();
        (item["was"], item["drop"]) = (left.into(), drop.into());
    }
    for path in ["/tags/on", "/tags/off"] {
        list(plan, path).for_each(|all| all.retain(|pair| !pair.get(1).is_some_and(named)));
    }
    let mut sets = vec![];
    list(plan, "/sets").for_each(|all| all.retain(|one| {
        let fine = !one["set"].list("plays").iter().any(|play| play.get(0).is_some_and(named));
        if !fine {
            sets.push(json!({"set": one["set"]["mark"], "reason": "One of its tracks could not be added."}));
        }
        fine
    }));
    sets
}

pub fn sift(book: &Book, plan: &mut Value) -> Res<Vec<Value>> {
    let current = |plan: &Value, key: &str| plan.some(key).filter(|part| part.number("version") == Some(1)).cloned();
    let mut out = vec![];
    if let Some(part) = current(plan, "added") {
        let gone = arriving(book, &part)?;
        out.extend(gone.iter().map(|(id, why)| skipped(id, json!(["added"]), why)));
        if !gone.is_empty() {
            out.extend(without(plan, &gone.into_iter().map(|(id, _)| id).collect()));
        }
    }
    let fresh: HashSet<String> = plan.pointer("/added/songs").and_then(Value::as_array).into_iter().flatten().map(|row| row["song"].text("id").to_string()).collect();
    let mut owners: HashMap<String, Option<String>> = HashMap::new();
    let mut owner = |id: &str| -> Res<Option<String>> {
        if let Some(own) = owners.get(id) {
            return Ok(own.clone());
        }
        let own = book.row("select UUID from djmdContent where ID=? and not rb_local_deleted", &[&id])?.map(|row| row.vals[0].text());
        owners.insert(id.into(), own.clone());
        Ok(own)
    };
    if let Some(part) = current(plan, "covers") {
        let mut gone = HashSet::new();
        for song in part.list("songs").iter().filter(|song| !fresh.contains(song.text("id"))) {
            let Some(own) = owner(song.text("id"))? else { continue };
            let cover = song.some("cover").and_then(Value::as_str);
            let why = if own != song.text("uuid") {
                GONE
            } else if cover.is_some_and(|name| !pictured(part.text("folder"), name)) {
                COVER
            } else if cover.is_some() && hash::uuid_bytes(&own).is_none() {
                NAMELESS
            } else {
                continue;
            };
            if gone.insert(song.text("id").to_string()) {
                out.push(skipped(song.text("id"), json!(["cover"]), why));
            }
        }
        list(plan, "/covers/songs").for_each(|all| all.retain(|song| !gone.contains(song.text("id"))));
    }
    if let Some(part) = current(plan, "removed") {
        let mut gone = HashSet::new();
        for song in part.list("songs") {
            if owner(song.text("id"))?.is_some_and(|own| own != song.text("uuid")) && gone.insert(song.text("id").to_string()) {
                out.push(skipped(song.text("id"), json!(["removed"]), GONE));
            }
        }
        list(plan, "/removed/songs").for_each(|all| all.retain(|song| !gone.contains(song.text("id"))));
    }
    if let Some(part) = current(plan, "tags") {
        let mut gone = HashSet::new();
        for pair in part.list("on").iter().chain(part.list("off")) {
            let id = pair.get(1).map(py::shown).unwrap_or_default();
            if !fresh.contains(&id) && owner(&id)?.is_some_and(|own| own != part["songs"].text(&id)) && gone.insert(id.clone()) {
                out.push(skipped(&id, json!(["tags"]), GONE));
            }
        }
        for path in ["/tags/on", "/tags/off"] {
            list(plan, path).for_each(|all| all.retain(|pair| !pair.get(1).is_some_and(|id| gone.contains(&py::shown(id)))));
        }
    }
    for item in list(plan, "/lists").flatten() {
        let mut gone = vec![];
        for id in item.list("ids").iter().map(py::shown) {
            if !fresh.contains(&id) && !gone.contains(&id) && owner(&id)?.is_none() {
                out.push(skipped(&id, json!(["lists"]), GONE));
                gone.push(id);
            }
        }
        item["ids"].as_array_mut().into_iter().for_each(|ids| ids.retain(|id| !gone.contains(&py::shown(id))));
    }
    Ok(out)
}

pub fn cut(plan: &mut Value, cuts: Vec<Cut>) -> Vec<Value> {
    let Some(tracks) = plan["tracks"].as_array_mut() else { return vec![] };
    let mut out = vec![];
    let mut left: Vec<Option<Value>> = std::mem::take(tracks).into_iter().map(Some).collect();
    for cut in cuts {
        let Some(track) = &mut left[cut.at] else { continue };
        out.push(skipped(track.text("id"), cut.groups, &cut.reason));
        *track = match cut.rest {
            Some(rest) => rest,
            None => {
                left[cut.at] = None;
                continue;
            }
        };
    }
    *tracks = left.into_iter().flatten().collect();
    out
}
