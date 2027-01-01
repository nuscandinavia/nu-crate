use crate::py::{truthy, Ask};
use crate::trouble::{failed, Res};
use serde_json::Value;
use std::collections::HashSet;

enum Like {
    Text,
    Id,
    Whole,
    Number,
    Flag,
    Any,
    Or(&'static Like),
    List(&'static Like),
    Pair(&'static Like, &'static Like),
    Each(&'static Like),
    Of(&'static [Part]),
}

struct Part(&'static str, bool, Like);

use Like::*;

const fn must(name: &'static str, like: Like) -> Part {
    Part(name, true, like)
}

const fn may(name: &'static str, like: Like) -> Part {
    Part(name, false, like)
}

const TEXTS: Like = List(&Text);
const LINES: Like = Pair(&Or(&Text), &Text);
const SUMS: Like = Pair(&Or(&Number), &Number);
const WHOLES: Like = Pair(&Or(&Whole), &Whole);

const CUES: Like = Of(&[must("from", List(&Or(&Whole))), must("now", List(&List(&Any))), must("was", List(&List(&Any))), may("names", Or(&TEXTS))]);

const WRITE: Like = Of(&[
    may("title", LINES), may("artist", LINES), may("genre", LINES), may("key", LINES), may("released", LINES), may("comment", LINES), may("label", LINES), may("remixer", LINES),
    may("originalArtist", LINES), may("composer", LINES), may("lyricist", LINES), may("subtitle", LINES), may("isrc", LINES), may("album", LINES), may("albumArtist", LINES),
    may("rating", WHOLES), may("color", WHOLES), may("year", WHOLES), may("track", WHOLES), may("disc", WHOLES), may("bpm", SUMS),
    may("beats", List(&Pair(&Whole, &Number))), may("cues", CUES),
]);

const TRACK: Like = Of(&[must("id", Text), must("uuid", Text), must("path", Text), may("anlz", Or(&Text)), may("made", Or(&Text)), must("write", WRITE)]);

const SHELF: Like = Of(&[
    must("id", Text), must("list", Text), must("name", Text), must("parent", Text), must("kind", Whole), must("ids", TEXTS), must("was", Or(&Of(&[must("name", Text), must("ids", TEXTS)]))),
]);

const SONG: Like = Of(&[
    must("id", Text), must("uuid", Text), must("path", Text), must("title", Text), must("artist", Text), must("album", Text), must("genre", Text), must("label", Text), must("key", Text),
    must("released", Text), must("comment", Text), must("anlz", Text), must("bpm", Number), must("duration", Number), must("rating", Whole), must("color", Whole),
]);

const FACTS: Like = Of(&[
    must("a", Text), may("c", Text), may("n", Whole), may("d", Whole), may("b", Whole), may("t", Whole), may("r", Whole), may("e", Whole), may("u", Text), may("y", Text), may("i", Text),
    may("x", Or(&Text)), may("o", Or(&Text)), may("w", Or(&Text)),
]);

const ADDED: Like = Of(&[
    may("folder", Or(&Text)),
    must("songs", List(&Of(&[must("song", SONG), must("facts", FACTS), must("extra", Or(&Of(&[may("albumArtist", Or(&Text))]))), may("cover", Or(&Text))]))),
    must("lists", List(&Of(&[must("id", Text), must("was", TEXTS), must("now", TEXTS)]))),
]);

const COVERS: Like = Of(&[must("folder", Text), must("songs", List(&Of(&[must("id", Text), must("uuid", Text), must("cover", Or(&Text)), may("image", Or(&Text))])))]);

const TAGS: Like = Of(&[
    must("create", List(&Of(&[must("id", Text), must("uuid", Text), must("name", Text), must("group", Text)]))),
    must("rename", List(&Of(&[must("id", Text), must("was", Text), must("name", Text)]))),
    must("move", List(&Of(&[must("id", Text), must("was", Text), must("group", Text)]))),
    must("delete", List(&Of(&[must("id", Text), must("name", Text), must("group", Text)]))),
    must("orders", List(&Of(&[must("group", Text), must("ids", TEXTS)]))),
    must("on", List(&Pair(&Text, &Text))), must("off", List(&Pair(&Text, &Text))), must("songs", Each(&Text)),
]);

const REMOVED: Like = Of(&[
    must("songs", List(&Of(&[must("id", Text), must("uuid", Text)]))),
    must("lists", List(&Of(&[must("id", Text), must("was", TEXTS), must("drop", List(&Whole))]))),
]);

const ORDER: Like = Of(&[must("lists", List(&Of(&[must("id", Text), must("was", TEXTS), must("now", TEXTS)])))]);

const FACE: Like = Of(&[must("name", Text), must("parent", Text), must("rule", Text)]);

const SMART: Like = Of(&[must(
    "lists",
    List(&Of(&[must("id", Text), must("act", Text), must("base", Or(&FACE)), must("name", Text), must("parent", Text), must("place", Or(&Whole)), must("rule", Text)])),
)]);

const SET: Like = Of(&[
    may("count", Flag),
    must("set", Of(&[
        must("at", Whole), may("name", Text), may("mark", Or(&Id)), may("history", Or(&Id)), may("have", Whole), must("plays", List(&Pair(&Id, &Whole))),
    ])),
]);

const WHO: Like = Of(&[must("id", Id), must("uuid", Text), must("path", Text), may("comment", Text), may("anlz", Or(&Text))]);

const FILE: Like = Each(&Or(&Number));

const FILES: Like = Of(&[
    may("undo", Text),
    may("relink", List(&Of(&[must("id", Id), must("uuid", Text), must("path", Text), must("anlz", Text), must("to", Text), must("facts", FILE)]))),
    may("merge", List(&Of(&[
        must("keep", WHO), must("drop", List(&WHO)), must("file", Id), may("facts", Or(&FILE)), may("rating", Flag),
        may("adds", List(&Of(&[must("name", Text), may("text", Text), may("from", Id)]))),
    ]))),
]);

const PLAN: Like = Of(&[must("tracks", List(&TRACK)), must("lists", List(&SHELF))]);
const BACK: Like = Of(&[must("undo", Text)]);

fn fits(value: &Value, like: &Like, at: &mut Vec<String>) -> bool {
    let whole = |v: &Value| v.as_i64().is_some() || v.as_f64().is_some_and(|n| n.fract() == 0.0 && n.abs() < 9e15);
    match like {
        Any => true,
        Text => value.is_string(),
        Id => value.is_string() || whole(value),
        Whole => whole(value),
        Number => value.is_number(),
        Flag => value.is_boolean(),
        Or(like) => value.is_null() || fits(value, like, at),
        List(like) => value.as_array().is_some_and(|all| all.iter().enumerate().all(|(n, v)| inside(v, like, n.to_string(), at))),
        Each(like) => value.as_object().is_some_and(|all| all.iter().all(|(k, v)| inside(v, like, k.clone(), at))),
        Pair(a, b) => value.as_array().is_some_and(|all| all.len() == 2 && inside(&all[0], a, "0".into(), at) && inside(&all[1], b, "1".into(), at)),
        Of(parts) => value.is_object() && parts.iter().all(|Part(name, needed, like)| match value.get(name) {
            Some(v) => inside(v, like, name.to_string(), at),
            None if *needed => {
                at.push(name.to_string());
                false
            }
            None => true,
        }),
    }
}

fn inside(value: &Value, like: &Like, name: String, at: &mut Vec<String>) -> bool {
    at.push(name);
    let fine = fits(value, like, at);
    if fine {
        at.pop();
    }
    fine
}

fn odd<T>(at: &str) -> Res<T> {
    failed(format!("The plan cannot be read ({at}). Nothing was written."))
}

fn check(value: &Value, like: &Like, name: &str) -> Res<()> {
    let mut at = vec![name.to_string()];
    if fits(value, like, &mut at) {
        return Ok(());
    }
    at.retain(|part| !part.is_empty());
    odd(&at.join("."))
}

pub fn tracks(plan: &Value) -> Res<()> {
    check(plan, &PLAN, "")?;
    let mut known = HashSet::new();
    if let Some(n) = plan.list("tracks").iter().position(|track| !known.insert(track.text("id"))) {
        return odd(&format!("tracks.{n}.id"));
    }
    let deep = |write: &Value| write.get("cues").is_some() || write.get("beats").is_some();
    if let Some(n) = plan.list("tracks").iter().position(|track| !track["anlz"].is_string() && deep(&track["write"])) {
        return odd(&format!("tracks.{n}.anlz"));
    }
    for (name, like) in [("added", &ADDED), ("tags", &TAGS), ("covers", &COVERS), ("removed", &REMOVED), ("order", &ORDER), ("smart", &SMART)] {
        match plan.get(name).filter(|part| truthy(part)) {
            Some(part) if !part.is_object() || part.number("version") == Some(1) => check(part, like, name)?,
            _ => {}
        }
    }
    if let Some(n) = plan.some("covers").and_then(|part| part.list("songs").iter().position(|song| song["cover"].is_null() && !song["image"].is_string())) {
        return odd(&format!("covers.songs.{n}.image"));
    }
    match plan.get("sets").filter(|part| truthy(part)) {
        Some(Value::Array(all)) => all.iter().enumerate().try_for_each(|(n, one)| match one["set"].get("mark") {
            Some(mark) if truthy(mark) => check(one, &SET, &format!("sets.{n}")),
            _ => odd(&format!("sets.{n}.set.mark")),
        }),
        Some(_) => odd("sets"),
        None => Ok(()),
    }
}

pub fn set(plan: &Value) -> Res<()> {
    check(plan, if plan.get("undo").is_some() { &BACK } else { &SET }, "")
}

pub fn files(plan: &Value) -> Res<()> {
    check(plan, &FILES, "")?;
    for (n, job) in plan.list("merge").iter().enumerate() {
        let Some(at) = job.list("adds").iter().position(|add| add.text("name") == "comment") else { continue };
        if job["adds"][at].get("text").is_none() {
            return odd(&format!("merge.{n}.adds.{at}.text"));
        }
        if job["keep"].get("comment").is_none() {
            return odd(&format!("merge.{n}.keep.comment"));
        }
        if let Some(at) = job.list("drop").iter().position(|song| song.get("comment").is_none()) {
            return odd(&format!("merge.{n}.drop.{at}.comment"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_plan_has_its_shape() {
        let song = json!({"id": "1", "uuid": "u", "path": "/a", "anlz": "", "write": {"title": ["a", "b"], "bpm": [12800, 12800.0], "beats": [[1, 20]], "cues": {"from": [0, null], "now": [["A", 1, 2], ["M", 2, 0]], "was": [["A", 1]]}}});
        let good = json!({"schema": 1, "tracks": [song], "lists": [], "covers": {"version": 1, "folder": "/", "songs": [{"id": "1", "uuid": "u", "cover": null, "image": ""}]}, "tags": null, "removed": {"version": 2}});
        assert_eq!(tracks(&good), Ok(()));
        let told = |path: &str, value: Value| {
            let mut plan = good.clone();
            *plan.pointer_mut(path).unwrap() = value;
            match tracks(&plan) {
                Err(crate::trouble::Trouble::Failed(why)) => why,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(told("/covers/songs/0", Value::Null), "The plan cannot be read (covers.songs.0). Nothing was written.");
        assert_eq!(told("/tracks/0/write/title/1", json!(7)), "The plan cannot be read (tracks.0.write.title.1). Nothing was written.");
        assert_eq!(told("/tracks/0/write/beats/0", json!([1, 20, 20])), "The plan cannot be read (tracks.0.write.beats.0). Nothing was written.");
        assert_eq!(told("/tracks/0/write/cues/now", Value::Null), "The plan cannot be read (tracks.0.write.cues.now). Nothing was written.");
        assert_eq!(told("/lists", json!({})), "The plan cannot be read (lists). Nothing was written.");
        assert_eq!(told("/tracks", json!([song, song])), "The plan cannot be read (tracks.1.id). Nothing was written.");
        assert_eq!(told("/tracks/0/anlz", Value::Null), "The plan cannot be read (tracks.0.anlz). Nothing was written.");
        assert_eq!(tracks(&json!({"schema": 1, "tracks": [{"id": "1", "uuid": "u", "path": "/a", "write": {"key": ["", "8A"]}}], "lists": []})), Ok(()));
        assert_eq!(told("/covers", json!("x")), "The plan cannot be read (covers). Nothing was written.");
        assert!(set(&json!({"version": 1, "set": {"at": 5, "plays": [["1", 5]]}})).is_ok() && set(&json!({"version": 1, "set": {"at": 5, "plays": [["1", null]]}})).is_err());
        assert!(files(&json!({"relink": [{"id": "1", "uuid": "u", "path": "/a", "anlz": "", "to": "/b", "facts": {"size": 5, "seconds": 100.5}}]})).is_ok() && files(&json!({"merge": [null]})).is_err());
        let who = json!({"id": "1", "uuid": "u", "path": "/a"});
        let merge = |adds: Value| files(&json!({"merge": [{"keep": who, "drop": [who], "file": "1", "adds": adds}]}));
        assert!(merge(json!([])).is_ok() && merge(json!([{"name": "genre", "from": "1"}])).is_ok());
        assert_eq!(merge(json!([{"name": "comment", "text": "x"}])), odd("merge.0.keep.comment"));
    }
}
