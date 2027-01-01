use super::files::{day, ending, find, number, stem, unique, Found, Paths};
use crate::journal::hand;
use crate::keys::nu_studio_camelot;
use crate::smart::fold;
use crate::tagfile::{read, Tags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::UNIX_EPOCH;

const CLOSE: f64 = 2.0;
const HANDS: usize = 4;
const EMPTY: &str = "There is no sound in this file.";

#[derive(Deserialize)]
pub struct Known(pub String, pub String, pub String, pub String, pub f64);

#[derive(Deserialize)]
pub struct Ask {
    files: Vec<String>,
    #[serde(default)]
    songs: Vec<Known>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Item {
    pub path: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<usize>,
    pub kind: String,
    #[serde(default)]
    pub theirs: String,
    #[serde(default)]
    pub song: Value,
    #[serde(default)]
    pub facts: Value,
    #[serde(default)]
    pub extra: Value,
}

pub fn camelot(text: &str) -> String {
    match unsafe { nu_studio_camelot(text.as_ptr(), text.len(), 0) } {
        _ if text.is_empty() => String::new(),
        n @ 1..=12 => format!("{n}A"),
        n @ 13..=24 => format!("{}B", n - 12),
        _ => text.trim().to_owned(),
    }
}

pub fn short(path: &str) -> &'static str {
    match ending(Path::new(path)).as_str() {
        "aif" | "aiff" | "aifc" => "AIFF",
        "wav" | "wave" => "WAV",
        "flac" => "FLAC",
        "m4a" | "aac" | "alac" | "mp4" => "M4A",
        _ => "MP3",
    }
}

fn whole(date: &str) -> bool {
    date.len() == 10 && crate::smart::days(date).is_some()
}

fn facts(tags: &Tags, path: &str, today: &str) -> Value {
    let info = std::fs::metadata(path).ok();
    let born = info.as_ref().and_then(|i| i.created().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or_else(|| today.to_owned(), |t| day(t.as_secs() as i64));
    let bits = if matches!(tags.kind.as_str(), "AIFF" | "WAV" | "FLAC") && tags.bits > 0 { tags.bits } else { 16 };
    let mut out = Map::new();
    let texts = [("a", today), ("c", &born), ("w", &tags.composer), ("x", &tags.remixer), ("o", &tags.original_artist), ("y", &tags.lyricist), ("u", &tags.subtitle), ("i", &tags.isrc),
        ("l", if tags.album.is_empty() { &tags.album } else { &tags.album_artist })];
    for (name, text) in texts {
        if !text.is_empty() {
            out.insert(name.into(), json!(text));
        }
    }
    let size = info.map_or(tags.size, |i| i.size());
    let year = u64::from(year(tags));
    let numbers = [("n", u64::from(tags.track)), ("d", u64::from(tags.disc)), ("b", u64::from(tags.bitrate)), ("r", u64::from(tags.sample_rate)), ("t", u64::from(bits)), ("s", size), ("e", year)];
    for (name, number) in numbers {
        if number > 0 {
            out.insert(name.into(), json!(number));
        }
    }
    if !tags.cover {
        out.insert("v".into(), json!(1));
    }
    Value::Object(out)
}

fn year(tags: &Tags) -> u32 {
    if tags.year > 0 { tags.year } else { tags.released.get(..4).or(tags.date.get(..4)).and_then(|y| y.parse().ok()).unwrap_or(0) }
}

pub fn dress(path: &str, tags: &Tags, id: &str, uuid: &str, today: &str) -> (Value, Value, Value) {
    let title = if tags.title.trim().is_empty() { stem(Path::new(path)) } else { tags.title.clone() };
    let released = [&tags.released, &tags.date].into_iter().find(|d| whole(d)).cloned().unwrap_or_default();
    let bpm = if (20.0..=400.0).contains(&tags.bpm) { (tags.bpm * 100.0).round() / 100.0 } else { 0.0 };
    let rating = tags.rating.min(5);
    let song = json!({
        "id": id, "uuid": uuid, "title": title, "artist": tags.artist, "album": tags.album, "genre": tags.genre, "key": camelot(&tags.key),
        "path": path, "stamp": format!("added-{uuid}"), "anlz": "", "released": released, "rating": rating, "color": 0,
        "comment": tags.comment, "label": tags.label, "duration": tags.seconds.floor().max(1.0), "bpm": bpm, "first": 0.0,
        "hot": {}, "memory": [], "pinkHot": [], "pinkMemory": [], "protected": false
    });
    let extra = json!({"albumArtist": tags.album_artist, "kind": tags.kind, "codec": tags.codec, "seconds": tags.seconds, "cover": tags.cover, "channels": tags.channels});
    (song, facts(tags, path, today), extra)
}

#[derive(Clone, Copy)]
pub enum Spot {
    Here(usize),
    Drop(usize),
}

#[derive(Default)]
pub struct Shelf(HashMap<String, Vec<(Spot, f64)>>);

impl Shelf {
    fn marks(title: &str, artist: &str, path: &str) -> Vec<String> {
        let (title, artist) = (fold(title.trim()), fold(artist.trim()));
        let mut out = Vec::new();
        if !title.is_empty() && !artist.is_empty() {
            out.push(format!("{title}\0{artist}"));
        }
        out.push(format!("\u{1}{}", fold(&stem(Path::new(path)))));
        out
    }
    pub fn put(&mut self, spot: Spot, title: &str, artist: &str, path: &str, seconds: f64) {
        for mark in Self::marks(title, artist, path) {
            self.0.entry(mark).or_default().push((spot, seconds));
        }
    }
    pub fn like(&self, title: &str, artist: &str, path: &str, seconds: f64) -> Vec<Spot> {
        Self::marks(title, artist, path).iter().filter_map(|mark| self.0.get(mark)).flatten()
            .filter(|(_, long)| (long.floor() - seconds.floor()).abs() <= CLOSE).map(|(spot, _)| *spot).collect()
    }
}

pub fn look(ask: &Ask) -> Value {
    let Found { paths, groups, refused, .. } = find(&ask.files);
    let mut places = Paths::default();
    for (at, song) in ask.songs.iter().enumerate() {
        places.put(&song.1, at);
    }
    let paths: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let here: Vec<Option<usize>> = paths.iter().map(|p| places.get(p, |i| &ask.songs[i].1)).collect();
    let next = AtomicUsize::new(0);
    let mut read: Vec<(usize, Result<Tags, String>)> = std::thread::scope(|all| {
        let work = || {
            let mut out = Vec::new();
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(path) = paths.get(at) else { return out };
                if here[at].is_none() {
                    out.push((at, read(path)));
                }
            }
        };
        let hands: Vec<_> = (0..HANDS.min(paths.len().div_ceil(4))).map(|_| all.spawn(work)).collect();
        hands.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    read.sort_by_key(|(at, _)| *at);
    let mut read = read.into_iter().peekable();
    let mut shelf = Shelf::default();
    for (at, song) in ask.songs.iter().enumerate() {
        shelf.put(Spot::Here(at), &song.2, &song.3, &song.1, song.4);
    }
    let mut taken: HashSet<String> = ask.songs.iter().map(|s| s.0.clone()).collect();
    let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
    let today = day(now as i64);
    let name = |path: &str| Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut items: Vec<Item> = Vec::new();
    let mut spots: Vec<Option<usize>> = Vec::new();
    let mut bad: Vec<Value> = refused.iter().map(|r| json!({"name": r.name, "why": r.why})).collect();
    for (at, path) in paths.iter().enumerate() {
        let item = Item { path: path.clone(), kind: short(path).into(), ..Item::default() };
        let item = if let Some(found) = here[at] {
            Item { state: "here".into(), id: Some(ask.songs[found].0.clone()), ..item }
        } else {
            let tags = read.next_if(|(n, _)| *n == at).map_or(Err(EMPTY.to_owned()), |(_, tags)| tags).and_then(|tags| if tags.seconds > 0.0 { Ok(tags) } else { Err(EMPTY.to_owned()) });
            let tags = match tags {
                Ok(tags) => tags,
                Err(why) => {
                    spots.push(None);
                    bad.push(json!({"name": name(path), "why": why}));
                    continue;
                }
            };
            let (id, uuid) = (number(|id| taken.contains(id)), unique());
            taken.insert(id.clone());
            let (song, facts, extra) = dress(path, &tags, &id, &uuid, &today);
            Item { state: "new".into(), song, facts, extra, ..item }
        };
        spots.push(Some(items.len()));
        items.push(item);
    }
    let mut order: Vec<usize> = (0..items.len()).filter(|&at| items[at].state == "new").collect();
    order.sort_by_key(|&at| items[at].kind != "AIFF");
    for at in order {
        let (title, artist) = (items[at].song["title"].as_str().unwrap_or("").to_owned(), items[at].song["artist"].as_str().unwrap_or("").to_owned());
        let (path, seconds) = (items[at].path.clone(), items[at].song["duration"].as_f64().unwrap_or(0.0));
        let same = shelf.like(&title, &artist, &path, seconds);
        let kind = |spot: &Spot| match spot {
            Spot::Here(n) => short(&ask.songs[*n].1).to_owned(),
            Spot::Drop(n) => items[*n].kind.clone(),
        };
        match same.iter().find(|s| kind(s) == "AIFF").or(same.first()).copied() {
            Some(best) => {
                let theirs = kind(&best);
                let item = &mut items[at];
                (item.state, item.theirs) = ("like".into(), theirs);
                match best {
                    Spot::Here(n) => item.id = Some(ask.songs[n].0.clone()),
                    Spot::Drop(n) => item.of = Some(n),
                }
            }
            None => shelf.put(Spot::Drop(at), &title, &artist, &path, seconds),
        }
    }
    let groups: Vec<Value> = groups.iter().map(|g| json!({"name": g.name, "list": g.list, "items": g.items.iter().filter_map(|&at| spots[at]).collect::<Vec<_>>()})).collect();
    json!({"items": items, "groups": groups, "refused": bad})
}

pub(super) unsafe fn text<'a>(from: *const u8, length: usize) -> &'a [u8] {
    if from.is_null() || length == 0 { &[] } else { std::slice::from_raw_parts(from, length) }
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_added_look(ask: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if size.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(ask) = serde_json::from_slice::<Ask>(text(ask, length)) else { return std::ptr::null_mut() };
    match std::panic::catch_unwind(|| look(&ask)) {
        Ok(found) => hand(serde_json::to_vec(&found).unwrap_or_default(), size),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_added_camelot(name: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    let name = std::str::from_utf8(text(name, length)).unwrap_or("");
    if size.is_null() { std::ptr::null_mut() } else { hand(camelot(name).into_bytes(), size) }
}
