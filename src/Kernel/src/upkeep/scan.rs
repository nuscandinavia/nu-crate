use super::carry::Detail;
use super::files::{homes, local, look, mark, walk, Look, Stamp};
use super::job::{waited, Job};
use super::missing::{self, Lost};
use super::pair::Pair;
use super::twins::{self, Group, Kept};
use super::{shape, store};
use crate::watch::plain;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILES: u32 = 1;
pub const SEARCH: u32 = 2;
pub const SHAPES: u32 = 3;
pub const SOUND: u32 = 4;
const CACHE: u64 = 1;

#[derive(Deserialize)]
pub struct Request {
    pub catalog: PathBuf,
    pub cache: Option<PathBuf>,
    #[serde(default)]
    pub edited: HashSet<String>,
    #[serde(default)]
    pub apart: HashSet<String>,
    #[serde(default)]
    pub more: Vec<Row>,
}

#[derive(Clone, Deserialize)]
pub struct Row {
    id: String,
    title: String,
    #[serde(default)]
    artist: String,
    path: String,
    duration: f64,
    #[serde(default)]
    anlz: String,
    #[serde(default)]
    released: String,
    #[serde(default)]
    rating: u8,
    #[serde(default)]
    protected: bool,
    #[serde(default)]
    hot: HashMap<String, f64>,
    #[serde(default)]
    memory: Vec<f64>,
    #[serde(default, rename = "rawCues")]
    raw: Vec<Point>,
    #[serde(default)]
    album: String,
    #[serde(default)]
    genre: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    comment: String,
    #[serde(default)]
    color: u8,
    #[serde(default)]
    size: Option<u64>,
}

#[derive(Clone, Deserialize)]
struct Point {
    loop_time_ms: Option<i64>,
}

#[derive(Deserialize, Default)]
struct Fact {
    s: Option<u64>,
    a: Option<String>,
    n: Option<i64>,
    d: Option<i64>,
    e: Option<i64>,
    w: Option<String>,
    x: Option<String>,
    o: Option<String>,
    y: Option<String>,
    u: Option<String>,
    i: Option<String>,
    v: Option<i64>,
}

impl Row {
    fn detail(&self, fact: Fact) -> Detail {
        let number = |n: Option<i64>| n.map(|n| n.to_string()).unwrap_or_default();
        Detail::new([
            ("color", self.color.to_string()),
            ("genre", self.genre.clone()),
            ("label", self.label.clone()),
            ("album", self.album.clone()),
            ("artist", self.artist.clone()),
            ("key", self.key.clone()),
            ("released", self.released.clone()),
            ("year", number(fact.e)),
            ("track", number(fact.n)),
            ("disc", number(fact.d)),
            ("composer", fact.w.unwrap_or_default()),
            ("remixer", fact.x.unwrap_or_default()),
            ("original", fact.o.unwrap_or_default()),
            ("lyricist", fact.y.unwrap_or_default()),
            ("subtitle", fact.u.unwrap_or_default()),
            ("isrc", fact.i.unwrap_or_default()),
            ("cover", if fact.v.is_some() { "" } else { "yes" }.into()),
            ("added", fact.a.unwrap_or_default()),
        ])
    }
}

#[derive(Deserialize)]
struct Catalog {
    tracks: Vec<Row>,
    #[serde(default)]
    facts: HashMap<String, Fact>,
}

pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub path: String,
    pub rating: u8,
    pub protected: bool,
    pub edited: bool,
    pub hot: usize,
    pub memory: usize,
    pub loops: usize,
    pub comment: String,
    pub detail: Detail,
    pub size: Option<u64>,
    pub shape: Option<Vec<f32>>,
    pub drawn: u64,
    guest: bool,
    anlz: String,
    seconds: f64,
}

impl Track {
    pub fn length(&self) -> f64 {
        self.seconds
    }

    fn draw(&mut self) {
        let Some(wave) = crate::preview::load(Path::new(&self.anlz), self.seconds) else { return };
        self.shape = shape::signature(&wave.bars);
        if self.shape.is_some() {
            self.seconds = wave.duration;
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct Memory {
    version: u64,
    #[serde(default)]
    pairs: BTreeMap<String, Option<Pair>>,
    #[serde(default)]
    heard: BTreeMap<String, f32>,
    #[serde(default)]
    near: Option<(u64, Vec<(String, String)>)>,
    #[serde(skip)]
    used: HashSet<String>,
    #[serde(skip)]
    fresh: bool,
}

impl Memory {
    pub fn pair(&mut self, key: &str) -> Option<Option<Pair>> {
        self.used.insert(key.to_owned());
        self.pairs.get(key).copied()
    }

    pub fn keep(&mut self, key: String, pair: Option<Pair>) {
        self.pairs.insert(key, pair);
        self.fresh = true;
    }

    pub fn heard(&mut self, key: &str) -> Option<f32> {
        self.used.insert(key.to_owned());
        self.heard.get(key).copied()
    }

    pub fn hear(&mut self, key: String, value: f32) {
        self.heard.insert(key, value);
        self.fresh = true;
    }

    fn save(&mut self, path: Option<&PathBuf>, whole: bool) {
        if whole {
            let count = self.pairs.len() + self.heard.len();
            self.pairs.retain(|k, _| self.used.contains(k));
            self.heard.retain(|k, _| self.used.contains(k));
            self.fresh |= count != self.pairs.len() + self.heard.len();
        }
        if let Some(path) = path.filter(|_| self.fresh) {
            self.version = CACHE;
            let _ = store::save(path, self);
        }
    }
}

#[derive(Serialize)]
pub struct Volume {
    pub name: String,
    pub count: usize,
}

#[derive(Serialize)]
pub struct Report {
    pub checked: usize,
    pub volumes: Vec<Volume>,
    pub unreadable: Vec<String>,
    pub missing: Vec<Lost>,
    pub groups: Vec<Group>,
    pub apart: usize,
}

pub fn joined(ids: impl Iterator<Item = String>) -> String {
    let mut ids: Vec<String> = ids.collect();
    ids.sort_unstable();
    ids.join(" ")
}

fn library(request: &Request) -> Result<Vec<Track>, String> {
    let bytes = std::fs::read(&request.catalog).map_err(|e| e.to_string())?;
    let mut catalog: Catalog = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let there: HashSet<String> = catalog.tracks.iter().map(|t| t.id.clone()).collect();
    let more: Vec<(bool, Row)> = request.more.iter().filter(|t| !there.contains(&t.id)).map(|t| (true, t.clone())).collect();
    Ok(catalog
        .tracks
        .into_iter()
        .map(|t| (false, t))
        .chain(more)
        .filter(|(_, t)| local(&t.path))
        .map(|(guest, t)| (guest, catalog.facts.remove(&t.id).unwrap_or_default(), t))
        .map(|(guest, fact, t)| Track {
            guest,
            size: fact.s.or(t.size),
            detail: t.detail(fact),
            edited: request.edited.contains(&t.id),
            id: t.id,
            title: t.title,
            artist: t.artist,
            path: t.path,
            rating: t.rating,
            protected: t.protected,
            hot: t.hot.len(),
            memory: t.memory.len(),
            loops: t.raw.iter().filter(|p| p.loop_time_ms.is_some()).count(),
            comment: t.comment,
            shape: None,
            drawn: 0,
            anlz: t.anlz,
            seconds: t.duration,
        })
        .collect())
}

pub fn run(request: &Request, job: &Job) -> Result<Option<Report>, String> {
    waited();
    let mut memory: Memory = request.cache.as_ref().and_then(|p| store::load(p, CACHE).ok().flatten()).unwrap_or_default();
    let known = memory.near.take();
    let memory = Mutex::new(memory);
    let found = check(request, job, &memory, known)?;
    memory.into_inner().unwrap().save(request.cache.as_ref(), found.is_some());
    Ok(found)
}

fn check(request: &Request, job: &Job, memory: &Mutex<Memory>, known: Option<(u64, Vec<(String, String)>)>) -> Result<Option<Report>, String> {
    let mut tracks = library(request)?;
    job.enter(FILES, tracks.len());
    let Some(looks) = job.each(&tracks, |t| (look(&t.path), match look(&t.anlz) { Look::Here(s) => mark(&t.anlz, s), _ => 0 })) else { return Ok(None) };
    let mut volumes: BTreeMap<String, usize> = BTreeMap::new();
    let mut unreadable = Vec::new();
    let mut stamps: Vec<Option<Stamp>> = Vec::with_capacity(tracks.len());
    let mut lost = Vec::new();
    for (n, (seen, drawn)) in looks.into_iter().enumerate() {
        tracks[n].drawn = drawn;
        stamps.push(None);
        match seen {
            Look::Here(stamp) => stamps[n] = Some(stamp),
            Look::Away(name) => *volumes.entry(name).or_default() += 1,
            Look::Shut => unreadable.push(tracks[n].id.clone()),
            Look::Gone => lost.push(n),
        }
    }
    let print = tracks.iter().zip(&stamps).fold(0u64, |all, (t, s)| {
        let text = format!("{}{} {} {:x} {}\n{}\n{}", if t.guest { "+" } else { "" }, t.id, t.seconds, t.drawn, s.is_some(), t.title, t.artist);
        mark(&text, Stamp { size: all, at: 0 })
    });
    let known = known.filter(|k| k.0 == print);
    let drawn = known.is_none() || !lost.is_empty();
    if drawn {
        job.enter(SHAPES, tracks.len());
        let needed = known.as_ref().map(|(_, pairs)| {
            let missing: HashSet<_> = lost.iter().map(|&n| &tracks[n].id).collect();
            let mut wanted = missing.clone();
            for (a, b) in pairs {
                if missing.contains(a) || missing.contains(b) {
                    wanted.extend([a, b]);
                }
            }
            wanted.into_iter().cloned().collect::<HashSet<_>>()
        });
        let open: Vec<Mutex<Option<Track>>> = tracks.into_iter().map(|t| Mutex::new(Some(t))).collect();
        let Some(all) = job.each(&open, |slot| {
            let mut track = slot.lock().unwrap().take().unwrap();
            if needed.as_ref().is_none_or(|ids| ids.contains(&track.id)) {
                track.draw();
            }
            track
        }) else { return Ok(None) };
        tracks = all;
    }
    let mut missing = Vec::new();
    if !lost.is_empty() {
        job.enter(SEARCH, 0);
        let used: BTreeSet<String> = tracks.iter().zip(&stamps).filter(|t| t.1.is_some()).map(|t| plain(&t.0.path)).collect();
        let homes = homes(tracks.iter().map(|t| t.path.as_str()));
        let Some(files) = walk(&homes, &used, |_| job.on()) else { return Ok(None) };
        let gone: Vec<&Track> = lost.iter().map(|&n| &tracks[n]).collect();
        job.enter(SEARCH, gone.len());
        let Some(found) = missing::find(job, &gone, &files, memory) else { return Ok(None) };
        missing = found;
    }
    let gone: HashSet<usize> = lost.into_iter().collect();
    let kept: Vec<Kept> = tracks
        .iter()
        .zip(&stamps)
        .enumerate()
        .filter(|(n, t)| !t.0.guest && (t.1.is_some() || gone.contains(n)))
        .map(|(_, (track, stamp))| Kept { track, stamp: *stamp, mark: stamp.map_or(0, |s| mark(&track.path, s)) })
        .collect();
    let place: HashMap<&str, usize> = kept.iter().enumerate().map(|(n, k)| (k.track.id.as_str(), n)).collect();
    let pairs = match &known {
        Some((_, pairs)) => pairs.iter().filter_map(|(a, b)| Some((*place.get(&**a)?, *place.get(&**b)?))).collect(),
        None => {
            job.enter(SHAPES, tracks.len().div_ceil(64));
            let Some(pairs) = twins::near(job, &kept) else { return Ok(None) };
            pairs
        }
    };
    {
        let mut memory = memory.lock().unwrap();
        memory.fresh |= known.is_none();
        memory.near = Some((print, pairs.iter().map(|&(a, b)| (kept[a].track.id.clone(), kept[b].track.id.clone())).collect()));
    }
    job.enter(SOUND, pairs.len());
    let Some(mut groups) = twins::group(job, &kept, &pairs, memory) else { return Ok(None) };
    let count = groups.len();
    groups.retain(|g| !request.apart.contains(&joined(g.tracks.iter().map(|t| t.id.clone()))));
    Ok(Some(Report {
        checked: tracks.len(),
        volumes: volumes.into_iter().map(|(name, count)| Volume { name, count }).collect(),
        unreadable,
        missing,
        apart: count - groups.len(),
        groups,
    }))
}
