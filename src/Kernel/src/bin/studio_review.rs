use cue_kernel::{
    guide::{self, Drops, Grid, Guide, Step},
    letters::{listed, spoken, turned, Letters},
    second::{account::Account, find, level::Level, run::{self as runner, explain, issue, Count, Issue}, wire},
    section::follow,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as V};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::{self, DirBuilder, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};

#[path = "studio_analyse/layout.rs"]
#[allow(dead_code)]
mod layout;
#[path = "studio_analyse/profile.rs"]
#[allow(dead_code)]
mod profile;
#[path = "studio_review/quiet.rs"]
mod quiet;
#[path = "studio_review/talk.rs"]
mod talk;
#[path = "studio_review/depth.rs"]
mod depth;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const USUAL: Level = Level::Manual;
const GENRES: [&str; 73] = cue_kernel::second::genres::NAMES;
const KEYS: [&str; 25] = [
    "", "1A", "2A", "3A", "4A", "5A", "6A", "7A", "8A", "9A", "10A", "11A", "12A", "1B", "2B",
    "3B", "4B", "5B", "6B", "7B", "8B", "9B", "10B", "11B", "12B",
];
const BASES: [&str; 8] = [
    "agree", "review", "regional tie break", "stable independent estimate", "stem confirmation",
    "stem conflict", "weak pitch", "",
];
const CHECKS: [&str; 5] = ["", "supported", "check", "insufficient", "unavailable"];
const FIELDS: [&str; 5] = ["bpm", "grid", "cues", "key", "genre"];
const TIMING: [&str; 3] = ["bpm", "grid", "cues"];
const BATCH: usize = 25;
const PLAIN: [&str; 24] = ["bar", "bars", "bass", "beat", "break", "build", "club", "cue", "drop", "dub", "edit", "extended", "first", "grid", "intro", "kick", "mix",
    "original", "original mix", "outro", "remix", "second", "vip", "vocal"];
const MISSING: &str = "No local evidence.";
const CHANGED: &str = "The file changed after its local analysis.";
const MODEL: &str = "gpt-6.3-astra";

extern "C" {
    fn nu_studio_camelot(input: *const u8, len: usize, shift: isize) -> u8;
    fn nu_studio_key_relation(key: u8, master: u8) -> u8;
}

fn round(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale + 0.0
}

fn known(list: &[&'static str], text: &str, other: &'static str) -> &'static str {
    let text = if text == "DUB" { "140" } else { text };
    list.iter().find(|name| **name == text).copied().unwrap_or(other)
}

fn camelot(text: &str) -> &'static str {
    let code = if text.is_empty() { 0 } else { unsafe { nu_studio_camelot(text.as_ptr(), text.len(), 0) } };
    KEYS[code as usize]
}

fn related(a: &str, b: &str) -> bool {
    let code = |key: &str| KEYS.iter().position(|k| *k == key).unwrap_or(0) as u8;
    unsafe { nu_studio_key_relation(code(a), code(b)) > 1 }
}

fn number(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn count(n: f64, unit: &str) -> String {
    format!("{} {unit}{}", number(n), if n == 1. { "" } else { "s" })
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Song {
    id: String,
    uuid: String,
    stamp: String,
    path: String,
    genre: String,
    key: String,
    bpm: f64,
    first: f64,
    hot: BTreeMap<String, f64>,
    memory: Vec<f64>,
    pink_hot: Vec<String>,
    pink_memory: Vec<f64>,
    protected: bool,
    #[serde(default)]
    title: String,
    #[serde(default)]
    artist: String,
    #[serde(default)]
    duration: f64,
}
#[derive(Deserialize)]
struct Change {
    #[serde(default)]
    date: f64,
    action: String,
    original: Song,
    proposed: Song,
}
#[derive(Deserialize, Clone, PartialEq)]
struct Identity {
    id: String,
    uuid: String,
    stamp: String,
    #[serde(default)]
    auto: Option<bool>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    reply: Option<String>,
    #[serde(default)]
    hold: Option<String>,
}
#[derive(Deserialize)]
struct Proposal {
    original: Song,
    proposed: Song,
    quiet: Option<bool>,
    #[serde(default)]
    notes: Vec<String>,
}
#[derive(Deserialize)]
struct Proposals {
    schema: u32,
    results: Vec<Proposal>,
}
impl Proposals {
    fn load(data: &Path) -> Vec<Proposal> {
        fs::read(data.join("analysis/results.json")).ok()
            .and_then(|bytes| serde_json::from_slice::<V>(&bytes).ok())
            .and_then(|mut saved| {
                for row in saved["results"].as_array_mut().into_iter().flatten().filter(|row| row.is_object()) {
                    for side in ["original", "proposed"] {
                        follow(&mut row[side]);
                    }
                }
                serde_json::from_value::<Proposals>(saved).ok()
            })
            .filter(|saved| saved.schema == 1).map(|saved| saved.results).unwrap_or_default()
    }
}
#[derive(Deserialize)]
struct Catalog<T> {
    tracks: Vec<T>,
}
#[derive(Deserialize)]
struct Queue {
    version: u32,
    tracks: Vec<Identity>,
}

impl Queue {
    fn load(data: &Path) -> Vec<Identity> {
        fs::read(data.join("review-queue.json")).ok()
            .and_then(|bytes| serde_json::from_slice::<Queue>(&bytes).ok())
            .filter(|queue| queue.version == 1).map(|queue| queue.tracks).unwrap_or_default()
            .into_iter().filter(|item| item.reply.is_none() && item.hold.is_none()).collect()
    }
}

#[derive(Serialize, Clone)]
struct Cues {
    hot: BTreeMap<char, f64>,
    memory: Vec<f64>,
    vocal_hot: Vec<char>,
    vocal_memory: Vec<f64>,
}
#[derive(Serialize)]
struct Layout {
    bpm: f64,
    first_ms: f64,
    key: &'static str,
    genre: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cues: Option<Cues>,
}
#[derive(Serialize, Clone)]
struct Measured {
    bpm: f64,
    tempo_fit: u64,
    tempo_options: Vec<[f64; 2]>,
    tempo_check: &'static str,
    downbeat_shift: Option<i64>,
    offset_ms: Option<f64>,
    old_offset_ms: Option<f64>,
    attacks: u64,
    attacks_per_beat: f64,
    spread_ms: f64,
    accent: f64,
    key: &'static str,
    key_basis: &'static str,
    key_options: Vec<(&'static str, f64)>,
    genres: Vec<(&'static str, f64)>,
    plan_ready: bool,
    #[serde(skip)]
    downbeat: f64,
    #[serde(skip)]
    beats: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    cues: Option<Cues>,
    #[serde(skip_serializing_if = "Option::is_none")]
    count_range: Option<[f64; 2]>,
}
#[derive(Serialize)]
struct Sheet<'a> {
    n: usize,
    edited: &'a [&'static str],
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    asked: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    proposed: bool,
    before: Option<&'a Layout>,
    after: &'a Layout,
    local: &'a Option<Measured>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hand: Option<V>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bars: Option<f64>,
}

fn swapped(text: &str, name: &str) -> String {
    let fold = |text: &str| text.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect::<Vec<char>>();
    let (from, low, name) = (text.chars().collect::<Vec<char>>(), fold(text), fold(name.trim()));
    if name.len() < 3 || PLAIN.contains(&&*name.iter().collect::<String>()) {
        return text.into();
    }
    let word = |at: Option<&char>| at.is_some_and(|c| c.is_alphanumeric());
    let (mut out, mut at) = (String::new(), 0);
    while at < from.len() {
        let end = at + name.len();
        if low[at..].starts_with(&name) && !(at > 0 && word(low.get(at - 1))) && !word(low.get(end)) {
            out.push_str("the track");
            at = end;
        } else {
            out.push(from[at]);
            at += 1;
        }
    }
    out
}

impl Song {
    fn spoken(&self, note: &str) -> Option<String> {
        let file = Path::new(&self.path).file_stem().and_then(|name| name.to_str()).unwrap_or_default();
        let mut names: Vec<&str> = vec![file, &self.title, &self.artist];
        names.extend(self.artist.split([',', '&']));
        names.extend(self.title.split(['(', ')', '[', ']']));
        names.sort_by_key(|name| std::cmp::Reverse(name.chars().count()));
        let text = names.into_iter().fold(note.to_string(), |text, name| swapped(&text, name));
        let kept: Vec<&str> = text.split(|c: char| c.is_whitespace() || c.is_control())
            .filter(|word| !word.is_empty() && !word.contains('@') && !word.contains("://") && !word.starts_with(['/', '~'])).collect();
        let text: String = kept.join(" ").chars().take(600).collect();
        (!text.is_empty()).then_some(text)
    }
}

fn slot(name: &str) -> Option<char> {
    let mut chars = name.chars();
    chars.next().filter(|c| ('A'..='H').contains(c) && chars.next().is_none())
}

impl Song {
    fn bar(&self, seconds: f64) -> f64 {
        round((seconds - self.first) * self.bpm / 240. + 1., 3)
    }
    fn hot(&self) -> BTreeMap<char, f64> {
        self.hot.iter().filter_map(|(name, at)| Some((slot(name)?, *at))).collect()
    }
    fn vocal(&self, at: f64) -> bool {
        self.pink_memory.contains(&at)
    }
    fn pink(&self) -> BTreeSet<char> {
        self.pink_hot.iter().filter_map(|name| slot(name)).collect()
    }
    fn grid(&self) -> Grid {
        Grid { bpm: self.bpm, first: self.first, hot: self.hot() }
    }
    fn same_source(&self, other: &Song) -> bool {
        self.id == other.id && self.uuid == other.uuid
    }
    fn written(mut self, from: Letters, to: Letters) -> Self {
        self.hot = turned(self.hot, from, to);
        self.pink_hot = listed(self.pink_hot, from, to);
        self
    }
    /// The same edit on the track as the library has it now.
    fn placed(self, last: &Song, now: &Song) -> (Song, Song) {
        let timing = |s: &Song| (s.bpm, s.first, s.hot.clone(), s.memory.clone(), s.pink_hot.clone(), s.pink_memory.clone());
        let mut before = now.clone();
        if timing(last) == timing(now) {
            (before.bpm, before.first, before.hot, before.memory, before.pink_hot, before.pink_memory) = timing(&self);
        }
        if last.key == now.key { before.key = self.key }
        if last.genre == now.genre { before.genre = self.genre }
        (before, now.clone())
    }
    fn layout(&self, cues: bool) -> Layout {
        self.counted(cues, 1.)
    }
    fn counted(&self, cues: bool, from: f64) -> Layout {
        let bar = |at: f64| round(self.bar(at) - 1. + from, 3);
        Layout {
            bpm: round(self.bpm, 2),
            first_ms: round(self.first * 1000., 1),
            key: camelot(&self.key),
            genre: known(&GENRES, &self.genre, "other"),
            cues: cues.then(|| Cues {
                hot: self.hot().into_iter().map(|(name, at)| (name, bar(at))).collect(),
                memory: self.memory.iter().map(|at| bar(*at)).collect(),
                vocal_hot: self.pink().into_iter().collect(),
                vocal_memory: self.memory.iter().filter(|at| self.vocal(**at)).map(|at| bar(*at)).collect(),
            }),
        }
    }
}

impl Cues {
    fn written(self, from: Letters, to: Letters) -> Self {
        Self { hot: turned(self.hot, from, to), vocal_hot: listed(self.vocal_hot, from, to), ..self }
    }
}

struct Job {
    before: Song,
    after: Song,
    edited: Vec<&'static str>,
    hot: Vec<char>,
    memory: bool,
    asked: bool,
    auto: bool,
    changed: bool,
    fresh: bool,
    guide: Guide,
    letters: Letters,
    note: Option<String>,
    date: f64,
    apart: bool,
}

impl Job {
    fn automatic(before: Song, after: Song) -> Self {
        // A vocal edit may still have a key or genre correction. Compare those
        // against the same timing so a mixed edit cannot teach a grid change.
        let before = if guide::acapella(&after.title, &after.path) {
            Song { key: before.key, genre: before.genre, ..after.clone() }
        } else {
            before
        };
        Self::new(before, after)
    }

    fn new(before: Song, after: Song) -> Self {
        let moved = |a: f64, b: f64| (a - b).abs() > 0.002 && (before.bar(a) - after.bar(b)).abs() > 0.01;
        let (old, new) = (before.hot(), after.hot());
        let (dim, lit) = (before.pink(), after.pink());
        let hot: Vec<char> = "CEBADFGH".chars()
            .filter(|name| match (old.get(name), new.get(name)) {
                (Some(a), Some(b)) => moved(*a, *b) || dim.contains(name) != lit.contains(name),
                (a, b) => a.is_some() != b.is_some(),
            })
            .collect();
        let memory = before.memory.len() != after.memory.len()
            || before.memory.iter().zip(&after.memory)
                .any(|(a, b)| moved(*a, *b) || before.vocal(*a) != after.vocal(*b));
        let mut edited = vec![];
        if (before.bpm - after.bpm).abs() >= 0.005 {
            edited.push("bpm")
        }
        if (before.first - after.first).abs() >= 0.00005 {
            edited.push("grid")
        }
        if !hot.is_empty() || memory {
            edited.push("cues")
        }
        if before.key != after.key {
            edited.push("key")
        }
        if before.genre != after.genre {
            edited.push("genre")
        }
        let changed = !edited.is_empty();
        Self { before, after, edited, hot, memory, asked: false, auto: false, changed, fresh: false, guide: Guide::default(), letters: Letters::ZK, note: None, date: 0., apart: false }
    }
    fn asked(before: Song, after: Song) -> Self {
        let job = Self::new(before, after);
        let edited = FIELDS.into_iter().filter(|name| TIMING.contains(name) || job.edited.contains(name)).collect();
        Self { edited, hot: "ABCDEFH".chars().collect(), memory: true, asked: true, ..job }
    }
    fn fresh(found: Proposal) -> Self {
        Self { auto: !found.notes.is_empty(), fresh: true, ..Self::asked(found.original, found.proposed) }
    }
    fn roles(&self) -> Self {
        let own = self.letters;
        let order = if self.asked { "ABCDEFH" } else { "CEBADFGH" };
        let song = |song: &Song| song.clone().written(own, Letters::ZK);
        Self {
            before: song(&self.before), after: song(&self.after), hot: order.chars().filter(|role| self.hot.contains(&own.letter(*role))).collect(),
            letters: Letters::ZK, edited: self.edited.clone(), guide: self.guide.clone(), note: self.note.clone(), ..*self
        }
    }
    fn cues(&self) -> bool {
        self.edited.iter().any(|name| TIMING.contains(name))
    }
    fn sheets(&self) -> (Layout, Layout) {
        (self.before.layout(self.edited.contains(&"cues")), self.after.layout(self.cues()))
    }
    fn state(&self) -> Result<V> {
        if !self.asked && guide::acapella(&self.after.title, &self.after.path) {
            // Further nudges must not reopen a completed key or genre review.
            let metadata = |song: &Song| {
                let fields = song.layout(false);
                [fields.key, fields.genre]
            };
            return Ok(json!([self.edited, metadata(&self.before), metadata(&self.after)]));
        }
        let (before, after) = (self.before.counted(true, 0.), self.after.counted(true, 0.));
        let state = match (self.hand(), &self.note) {
            (hand, Some(note)) => json!([self.edited, before, after, hand, note]),
            (Some(hand), None) => json!([self.edited, before, after, hand]),
            (None, None) => json!([self.edited, before, after]),
        };
        Ok(serde_json::from_str(&serde_json::to_string(&state)?)?)
    }
    fn hand(&self) -> Option<V> {
        let list = |live: bool| -> Vec<V> {
            self.guide.sets.iter().filter(|set| set.live == live).map(|set| json!([self.letters.letter(set.slot), self.after.bar(set.at)])).collect()
        };
        (self.guide.any() && self.cues()).then(|| json!({"grid": self.guide.grid, "cues": list(true), "replaced": list(false)}))
    }
}

struct Plan {
    jobs: Vec<Job>,
    other: usize,
}

fn plan(data: &Path, chosen: Letters) -> Result<Plan> {
    let (journal, queue, proposals) = (data.join("changes.json"), Queue::load(data), Proposals::load(data));
    let edited = journal.try_exists()?;
    if !edited && queue.is_empty() && proposals.is_empty() {
        return Ok(Plan { jobs: vec![], other: 0 });
    }
    let saved: Vec<V> = if edited { cue_kernel::journal::read(&journal)? } else { vec![] };
    let rows = saved.iter().map(Change::deserialize).collect::<std::result::Result<Vec<_>, _>>()?;
    let catalog = fs::read(data.join("catalog.json"))?;
    let source: Catalog<Identity> = serde_json::from_slice(&catalog)?;
    let mut latest: Vec<(Song, Song)> = vec![];
    let mut positions: HashMap<String, usize> = HashMap::new();
    let mut dates: HashMap<String, f64> = HashMap::new();
    let mut stories: HashMap<(String, String), Vec<Step>> = HashMap::new();
    for row in rows {
        if !row.original.same_source(&row.proposed) {
            return Err("Changed source identity in the journal".into());
        }
        dates.insert(row.original.id.clone(), row.date);
        let (from, to) = (row.original.grid(), row.proposed.grid());
        if from.bpm != to.bpm || from.first != to.first || from.hot != to.hot {
            stories.entry((row.original.id.clone(), row.original.uuid.clone())).or_default()
                .push(Step { action: row.action.clone(), before: from, after: to });
        }
        let analyzed = ["Analyze", "Analyse"].iter().any(|word| row.action.starts_with(word));
        let heard = row.action.starts_with(cue_kernel::keyfind::lessons::FOUND);
        let mut before = if analyzed { row.proposed.clone() } else { row.original.clone() };
        if heard {
            before.key.clone_from(&row.proposed.key);
        }
        match positions.get(&row.original.id).map(|&i| &mut latest[i]) {
            Some(pair) if pair.0.same_source(&row.original) => {
                if analyzed || row.action == "Undo" && Job::new(pair.0.clone(), before).edited.is_empty() {
                    pair.0 = row.proposed.clone();
                } else if heard {
                    pair.0.key.clone_from(&row.proposed.key);
                }
                pair.1 = row.proposed
            }
            Some(pair) => *pair = (before, row.proposed),
            None => {
                positions.insert(row.original.id, latest.len());
                latest.push((before, row.proposed));
            }
        }
    }
    let current: HashMap<_, _> = source.tracks.into_iter().map(|t| (t.id, t.uuid)).collect();
    let live = |id: &str, uuid: &str| current.get(id).is_some_and(|now| now == uuid);
    let tracks: Vec<V> = if latest.is_empty() { vec![] } else { serde_json::from_slice::<Catalog<V>>(&catalog)?.tracks }
        .into_iter().filter(|track| track["id"].as_str().is_some_and(|id| positions.contains_key(id))).collect();
    let now = cue_kernel::journal::current(&saved, &tracks).into_iter()
        .map(|(_, now)| serde_json::from_value(now)).collect::<std::result::Result<Vec<Song>, _>>()?;
    let by_source: HashMap<_, _> = now.iter().map(|s| ((&s.id, &s.uuid), s)).collect();
    let latest: Vec<(Song, Song)> = latest.into_iter()
        .filter_map(|(first, last)| Some(first.placed(&last, by_source.get(&(&last.id, &last.uuid))?))).collect();
    let edited_ids: HashSet<_> = latest.iter().map(|(first, _)| first.id.as_str()).collect();
    let mut wanted: Vec<Identity> = vec![];
    positions.clear();
    for item in queue {
        if live(&item.id, &item.uuid) && !positions.contains_key(&item.id) {
            positions.insert(item.id.clone(), wanted.len());
            wanted.push(item);
        }
    }
    let asked = |song: &Song| positions.contains_key(&song.id);
    let missing: HashSet<&str> = wanted.iter().map(|item| item.id.as_str())
        .filter(|id| !edited_ids.contains(id)).collect();
    let mut found: HashMap<String, Song> = HashMap::new();
    if !missing.is_empty() {
        let source: Catalog<Song> = serde_json::from_slice(&catalog)?;
        found.extend(source.tracks.into_iter().filter(|song| missing.contains(song.id.as_str())).map(|song| (song.id.clone(), song)));
    }
    let lettered = |before: Song, now: &Song| {
        let (mut steps, mut grid) = (stories.get(&(now.id.clone(), now.uuid.clone())).cloned().unwrap_or_default(), now.grid());
        let own = Letters::story(&mut steps, &mut grid, chosen);
        let from = Letters::read(&before.grid().hot, before.bpm, own);
        (before.written(from, own), own, Guide::read(&steps, &grid))
    };
    let mut jobs = vec![];
    let mut other = 0;
    for (a, b) in latest {
        let (a, letters, guide) = lettered(a, &b);
        let job = if asked(&b) { Job::asked(a, b) } else { Job::automatic(a, b) };
        if job.edited.is_empty() { other += 1 } else { jobs.push(Job { letters, guide, ..job }) }
    }
    jobs.extend(wanted.iter().filter_map(|item| found.remove(&item.id)).map(|song| {
        let (before, letters, guide) = lettered(song.clone(), &song);
        Job { letters, guide, ..Job::asked(before, song) }
    }));
    for job in &mut jobs {
        let item = positions.get(&job.after.id).map(|&i| &wanted[i]);
        job.date = dates.get(&job.after.id).copied().unwrap_or_default();
        job.auto = !job.changed && item.is_some_and(|item| item.auto == Some(true));
        job.note = item.and_then(|item| item.note.as_ref()).and_then(|note| job.after.spoken(note));
    }
    jobs.extend(proposals.into_iter().filter(|found| {
        let song = &found.original;
        live(&song.id, &song.uuid) && song.same_source(&found.proposed) && !song.protected
            && !(found.quiet == Some(true) && guide::acapella(&song.title, &song.path))
    }).map(|found| {
        let (original, letters, guide) = lettered(found.original, &found.proposed);
        Job { letters, guide, ..Job::fresh(Proposal { original, ..found }) }
    }));
    Ok(Plan { jobs, other })
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, PartialOrd, Eq, Ord)]
#[serde(rename_all = "lowercase")]
enum Verdict {
    None,
    Agrees,
    Unsure,
    Disagrees,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Note {
    field: String,
    verdict: Verdict,
    reason: String,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Opinion {
    verdict: Verdict,
    reason: String,
    fields: Vec<Note>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pattern: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reply: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    steps: Vec<Turn>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Turn {
    action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

impl Opinion {
    fn new(verdict: Verdict, fields: Vec<Note>, pattern: String) -> Self {
        let reason = fields.iter().find(|note| note.verdict == verdict).unwrap_or(&fields[0]).reason.clone();
        Self { verdict, reason, fields, pattern, reply: None, steps: vec![] }
    }
}

struct Evidence {
    plan: V,
    key: V,
    ranks: V,
}

struct Library<'a> {
    data: &'a Path,
}

impl<'a> Library<'a> {
    fn of(place: &'a Place) -> Self {
        Self {
            data: &place.data,
        }
    }
    fn read(path: &Path) -> Option<V> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }
    fn find(&mut self, song: &Song) -> std::result::Result<Evidence, &'static str> {
        if song.id.is_empty() || !song.id.bytes().all(|b| b.is_ascii_digit()) {
            return Err(MISSING);
        }
        let found = self.analyzed(song);
        found
    }
    fn analyzed(&self, song: &Song) -> std::result::Result<Evidence, &'static str> {
        let mut found = Self::read(&self.data.join("analysis/proof").join(format!("{}.json", song.id))).ok_or(MISSING)?;
        let file = fs::metadata(&song.path).map(|m| json!([m.len(), m.mtime(), m.mtime_nsec()]));
        if found["uuid"] != song.uuid.as_str() || !file.is_ok_and(|file| found["file"] == file) {
            return Err(CHANGED);
        }
        Ok(Evidence { plan: found["plan"].take(), key: V::Null, ranks: V::Null })
    }
    fn tempo_check(&self, song: &Song) -> &'static str {
        Self::read(&self.data.join("tempo-review.json"))
            .and_then(|report| {
                report["reviews"].as_array()?.iter()
                    .find(|row| {
                        row["id"] == song.id.as_str() && row["uuid"] == song.uuid.as_str() && row["stamp"] == song.stamp.as_str()
                            && row["bpm"].as_f64().is_some_and(|bpm| (bpm - song.bpm).abs() < 0.0001)
                            && row["first"].as_f64().is_some_and(|first| (first - song.first).abs() < 0.0001)
                    })
                    .map(|row| known(&CHECKS, row["status"].as_str().unwrap_or_default(), ""))
            })
            .unwrap_or("")
    }
}

fn pairs(rows: &V, list: &[&'static str]) -> Vec<(&'static str, f64)> {
    let row = |name: &str, share: &V| {
        let name = known(list, name, "");
        (!name.is_empty()).then_some((name, round(share.as_f64()?, 3)))
    };
    let mut found: Vec<_> = match rows {
        V::Object(map) => map.iter().filter_map(|(name, share)| row(name, share)).collect(),
        V::Array(rows) => rows.iter().filter_map(|pair| row(pair[0].as_str()?, &pair[1])).collect(),
        _ => vec![],
    };
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    found.truncate(4);
    found
}

fn ranged(plan: &V) -> Option<[f64; 2]> {
    let range = &plan["tempo_decision"]["range"];
    Some([range[0].as_f64()?, range[1].as_f64()?])
}

fn measure(job: &Job, evidence: &Evidence, tempo_check: &'static str) -> Option<Measured> {
    let (plan, song) = (&evidence.plan, &job.after);
    let bpm = plan["first"][1].as_f64()? / 100.;
    let beat = plan["first"][0].as_i64()?;
    let start = plan["first"][2].as_f64()?;
    if !(20.0..=400.0).contains(&bpm) || !(1..=4).contains(&beat) {
        return None;
    }
    let period = 60000. / bpm;
    let drift = (plan["mode"]["ms"].as_f64().unwrap_or(start) - start) / period;
    let downbeat = start + ((drift - drift.round()) + ((5 - beat) % 4) as f64) * period;
    let apart = |song: &Song| {
        ((bpm - song.bpm).abs() < 0.011).then(|| {
            let beats = (song.first * 1000. - downbeat) / period;
            (beats.round() as i64, round((beats - beats.round()) * period, 1))
        })
    };
    let turn = apart(song).map(|(beats, _)| if beats.rem_euclid(4) == 3 { -1 } else { beats.rem_euclid(4) });
    let attacks = plan["mode"]["hits"].as_u64().unwrap_or(0);
    let beats = plan["beats"].as_f64().filter(|n| *n > 0.).unwrap_or(f64::MAX);
    let marks: Vec<(&str, f64, bool)> = plan["cues"].as_array().into_iter().flatten()
        .filter_map(|cue| Some((cue["slot"].as_str()?, song.bar(cue["ms"].as_f64()? / 1000.), cue["pink"] == true)))
        .collect();
    let own = plan["letters"].as_str().and_then(Letters::parse).unwrap_or_default().turn(job.letters);
    let hot = || marks.iter().filter_map(|(name, bar, pink)| Some((own(slot(name)?), *bar, *pink)));
    let memory = || marks.iter().filter(|mark| mark.0 == "M");
    Some(Measured {
        bpm,
        count_range: ranged(plan),
        tempo_fit: plan["tempo_decision"]["fit"].as_u64().unwrap_or(0),
        tempo_options: plan["tempo_decision"]["alternatives"].as_array().into_iter().flatten()
            .filter_map(|pair| Some([round(pair[0].as_f64()?, 2), round(pair[1].as_f64()?, 2)])).take(3).collect(),
        tempo_check,
        downbeat_shift: turn,
        offset_ms: apart(song).map(|gap| gap.1),
        old_offset_ms: apart(&job.before).map(|gap| gap.1).filter(|_| job.changed),
        attacks,
        attacks_per_beat: round(attacks as f64 / beats, 2),
        spread_ms: plan["mode"]["mad"].as_f64().unwrap_or(0.),
        accent: plan["accent"]["margin"].as_f64().unwrap_or(0.),
        key: known(&KEYS, evidence.key["camelot"].as_str().unwrap_or_default(), ""),
        key_basis: known(&BASES, evidence.key["decision"].as_str().unwrap_or_default(), ""),
        key_options: pairs(&evidence.key["top"], &KEYS),
        genres: pairs(&evidence.ranks, &GENRES),
        plan_ready: plan["eligible"] == true && plan["review"] == "",
        downbeat: downbeat / 1000.,
        beats: plan["beats"].as_f64().unwrap_or(0.) * song.bpm / bpm,
        cues: (job.cues() && !marks.is_empty()).then(|| Cues {
            hot: hot().map(|(name, bar, _)| (name, bar)).collect(),
            memory: memory().map(|mark| mark.1).collect(),
            vocal_hot: hot().filter(|mark| mark.2).map(|mark| mark.0).collect(),
            vocal_memory: memory().filter(|mark| mark.2).map(|mark| mark.1).collect(),
        }),
    })
}

fn judge_bpm(job: &Job, m: &Measured) -> (Verdict, String) {
    let (bpm, local) = (job.after.bpm, number(m.bpm));
    match m.tempo_check {
        "supported" => return (Verdict::Agrees, "Attacks match this tempo in all four quarters.".into()),
        "check" => return (Verdict::Disagrees, "More attacks match the previous or rounded tempo.".into()),
        _ => {}
    }
    if (bpm - m.bpm).abs() < 0.011 {
        return (Verdict::Agrees, format!("The local pulse is {local} BPM too."));
    }
    if [0.5, 2.].iter().any(|scale| (bpm * scale - m.bpm).abs() < 0.15) {
        if job.guide.grid {
            return (Verdict::Agrees, format!("Your count is {} time of the local {local} BPM.", if bpm < m.bpm { "half" } else { "double" }));
        }
        return (Verdict::Unsure, format!("Same pulse as {local} BPM, counted at {} time.", if bpm < m.bpm { "half" } else { "double" }));
    }
    let share = m.tempo_options.iter().find(|option| (option[0] - bpm).abs() < 0.15).map_or(0., |option| option[1]);
    if share >= 0.2 || m.tempo_fit < 3 {
        return (Verdict::Unsure, format!("The local pulse is {local} BPM."));
    }
    (Verdict::Disagrees, format!("All three parts of the track measure {local} BPM."))
}

fn judge_grid(job: &Job, m: &Measured) -> (Verdict, String) {
    let hand = job.guide.grid || !job.guide.sets.is_empty();
    let song = &job.after;
    if let Some((part, ms)) = guide::offset((song.bpm, song.first), (m.bpm, m.downbeat)).filter(|_| hand) {
        let firm = m.attacks >= 24 && m.attacks_per_beat >= 0.12 && m.spread_ms <= 1.2;
        let off = number(round(ms.abs().max(0.1), 1));
        if ms.abs() > guide::LOOSE {
            let side = if ms > 0. { "late" } else { "early" };
            return (if firm { Verdict::Disagrees } else { Verdict::Unsure }, format!("Your grid is {off} ms {side} against the attacks."));
        }
        let apart = ["", "a quarter beat after", "half a beat from", "a quarter beat before"][part as usize];
        return (Verdict::Agrees, match apart {
            "" => format!("Your grid is within {off} ms of the attacks."),
            _ => format!("Your beats are {apart} the local ones, within {off} ms."),
        });
    }
    let (Some(turn), Some(offset)) = (m.downbeat_shift, m.offset_ms) else {
        return (Verdict::Unsure, format!("The local grid runs at {} BPM, so the beats cannot be compared.", number(m.bpm)));
    };
    let firm = m.attacks >= 24 && m.attacks_per_beat >= 0.12 && m.spread_ms <= 1.2;
    let side = |ms: f64| format!("{} ms {}", number(ms.abs()), if ms > 0. { "late" } else { "early" });
    if offset.abs() > 4. {
        let verdict = if firm && offset.abs() > 12. { Verdict::Disagrees } else { Verdict::Unsure };
        let old = m.old_offset_ms.map_or(String::new(), |ms| format!(" It was {}.", side(ms)));
        return (verdict, format!("The grid is {} against the attacks.{old}", side(offset)));
    }
    if turn != 0 {
        let verdict = if m.accent >= 0.25 { Verdict::Disagrees } else { Verdict::Unsure };
        let side = if turn > 0 { "later" } else { "earlier" };
        return (verdict, format!("The downbeat is {} {side} than the local one.", count(turn.abs() as f64, "beat")));
    }
    (Verdict::Agrees, format!("The grid is within {} ms of the attacks.", number(offset.abs().max(0.1))))
}

fn expected(job: &Job, m: &Measured, local: &Cues) -> Option<BTreeMap<char, f64>> {
    let song = &job.after;
    let beat = |bar: f64| ((bar - 1.) * 4.).round() as i64;
    let heard = local.hot.get(&'C').map(|c| beat(*c));
    let own = song.hot().get(&'C').map(|at| (song.bar(*at) - 1.) * 4.)
        .is_some_and(|c| (c - c.round()).abs() < 0.05 && c.round() as i64 % 4 == 0 && heard.is_some_and(|k| (k as f64 - c).abs() < 1.5));
    let phase = if own { 0 } else { heard.map_or(0, |k| k.rem_euclid(4)) };
    let bar = |name: char| local.hot.get(&name).map(|at| ((beat(*at) - phase) as f64 / 4.).round() as i64);
    let lead = |build: char, drop: char| {
        bar(drop).zip(bar(build)).map(|(d, b)| d - b - 16).filter(|extra| [1, 2, 4, 8].contains(extra)).unwrap_or(0)
    };
    let drops = bar('C').map(|first| Drops { first, lead: lead('B', 'C'), second: bar('E'), again: lead('D', 'E'), outro: bar('H') });
    let answer = job.guide.reason(&song.grid(), &song.memory, phase, drops, (m.beats / 4.) as i64)?;
    let d = answer.drops;
    let mut at: BTreeMap<char, i64> = answer.fixed.clone();
    at.insert('C', d.first);
    let build = d.first - 16 - d.lead;
    let build = *at.entry('B').or_insert(if build < 0 { build + 8 } else { build });
    at.entry('A').or_insert(build - 16);
    if let Some(second) = d.second {
        at.insert('E', second);
        let build = *at.entry('D').or_insert(second - 16 - d.again);
        if build - 16 > d.first + 16 {
            at.entry('F').or_insert(build - 16);
        }
    }
    at.extend(d.outro.map(|outro| ('H', outro)));
    at.retain(|name, b| *b >= 0 && (!"DF".contains(*name) || *b > d.first));
    Some(at.into_iter().map(|(name, b)| (name, b as f64 + answer.phase as f64 / 4. + 1.)).collect())
}

fn led(job: &Job, plan: &BTreeMap<char, f64>) -> (Verdict, String) {
    let song = &job.after;
    let names: Vec<String> = job.guide.names().iter().map(char::to_string).collect();
    let from = match names.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    };
    let hot = song.hot();
    let mut follow = vec![];
    for name in job.hot.iter().filter(|name| **name != 'G' && !job.guide.holds(**name) && !job.guide.cleared.contains(name)) {
        match (hot.get(name).map(|at| song.bar(*at)), plan.get(name)) {
            (Some(bar), Some(other)) if (bar - other).abs() > 0.0625 =>
                return (Verdict::Unsure, format!("Counted from your {from}, {name} belongs at bar {}.", number(*other))),
            (None, Some(other)) => return (Verdict::Unsure, format!("Counted from your {from}, {name} is missing at bar {}.", number(*other))),
            (Some(_), Some(_)) => follow.push(name.to_string()),
            _ => {}
        }
    }
    follow.sort();
    (Verdict::Agrees, match follow.len() {
        0 => format!("You set {from} by hand."),
        1 => format!("{} follows your {from}.", follow[0]),
        _ => format!("{} follow your {from}.", follow.join(", ")),
    })
}

fn judge_cues(job: &Job, m: &Measured) -> (Verdict, String) {
    let Some(local) = &m.cues else {
        return (Verdict::None, "No local cue plan.".into());
    };
    let laid = if job.guide.any() && !job.after.hot.is_empty() { expected(job, m, local) } else { None };
    if let Some(plan) = laid.as_ref().filter(|_| !job.guide.sets.is_empty()) {
        return led(job, plan);
    }
    let laid = laid.map(|hot| {
        let turn = hot.get(&'C').map_or(0., |c| c.fract());
        let bar = |at: &f64| (at - turn).round() + turn;
        Cues { hot, memory: local.memory.iter().map(bar).collect(), vocal_hot: local.vocal_hot.clone(), vocal_memory: vec![] }
    });
    let local = laid.as_ref().unwrap_or(local);
    let song = &job.after;
    let doubt = if m.plan_ready { Verdict::Disagrees } else { Verdict::Unsure };
    let (hot, pink) = (song.hot(), song.pink());
    let mut same = vec![];
    for name in job.hot.iter().filter(|name| **name != 'G') {
        match (hot.get(name).map(|at| song.bar(*at)), local.hot.get(name)) {
            (Some(bar), Some(other)) if (bar - other).abs() > 0.0625 => {
                let gap = (bar - other).abs();
                let gap = if gap < 1. { count(round(gap * 4., 1), "beat") } else { count(round(gap, 2), "bar") };
                let side = if bar > *other { "later" } else { "earlier" };
                return (doubt, format!("{name} is {gap} {side} than the local cue."));
            }
            (Some(_), Some(_)) if pink.contains(name) != local.vocal_hot.contains(name) => {
                let heard = if pink.contains(name) { "no vocal" } else { "a vocal" };
                return (Verdict::Unsure, format!("The local measurement hears {heard} after {name}."));
            }
            (Some(_), None) => return (Verdict::Unsure, format!("The local plan has no {name}.")),
            (None, Some(bar)) => {
                let verb = if job.asked { "has" } else { "keeps" };
                return (Verdict::Unsure, format!("The local plan {verb} {name} at bar {}.", number(*bar)));
            }
            (None, None) if job.asked => {}
            _ => same.push(name.to_string()),
        }
    }
    if !same.is_empty() {
        let verb = if same.len() == 1 { "matches" } else { "match" };
        return (Verdict::Agrees, format!("{} {verb} the local plan.", same.join(", ")));
    }
    if !job.memory {
        return (Verdict::None, "G is personal and is not reviewed.".into());
    }
    if song.memory.is_empty() && job.asked {
        return (Verdict::None, "The track has no cues to check.".into());
    }
    let hits = song.memory.iter()
        .filter(|at| local.memory.iter().any(|bar| (song.bar(**at) - bar).abs() <= 0.0625)).count();
    let share = hits as f64 / song.memory.len().max(1) as f64;
    let verdict = if share >= 0.8 { Verdict::Agrees } else if share >= 0.4 { Verdict::Unsure } else { doubt };
    (verdict, format!("{hits} of {} memories match the local plan.", song.memory.len()))
}

fn judge_key(job: &Job, m: &Measured) -> (Verdict, String) {
    let key = camelot(&job.after.key);
    if m.key.is_empty() {
        let options: Vec<_> = m.key_options.iter().take(2).map(|option| option.0).collect();
        if options.is_empty() {
            return (Verdict::None, "No local key.".into());
        }
        return (Verdict::Unsure, format!("The local key is open between {}.", options.join(" and ")));
    }
    if key == m.key {
        return (Verdict::Agrees, format!("The local key is {key} too."));
    }
    let close = related(key, m.key);
    let verdict = if key.is_empty() || close || m.key_basis != "agree" { Verdict::Unsure } else { Verdict::Disagrees };
    (verdict, format!("The local key is {}{}.", m.key, if close { ", a close match" } else { "" }))
}

fn judge_genre(job: &Job, m: &Measured) -> (Verdict, String) {
    let genre = known(&GENRES, &job.after.genre, "other");
    let Some(&(top, share)) = m.genres.first() else {
        return (Verdict::None, "No local genre.".into());
    };
    let percent = |share: f64| (share * 100.).round();
    if top == genre {
        let verdict = if share >= 0.5 { Verdict::Agrees } else { Verdict::Unsure };
        return (verdict, format!("The local model gives {genre} {}%.", percent(share)));
    }
    let own = m.genres.iter().find(|row| row.0 == genre).map_or(0., |row| row.1);
    let verdict = if share >= 0.6 && own < 0.2 && !genre.is_empty() { Verdict::Disagrees } else { Verdict::Unsure };
    (verdict, format!("The local model gives {top} {}%.", percent(share)))
}

fn review(job: &Job, measured: &std::result::Result<Measured, &'static str>) -> Opinion {
    let own = job.letters;
    if own.plain() {
        return judge(job, measured);
    }
    let measured = measured.as_ref().map_err(|reason| *reason)
        .map(|m| Measured { cues: m.cues.clone().map(|cues| cues.written(own, Letters::ZK)), ..m.clone() });
    let mut found = judge(&job.roles(), &measured);
    for text in std::iter::once(&mut found.reason).chain(found.fields.iter_mut().map(|note| &mut note.reason)) {
        *text = spoken(text, Letters::ZK.turn(own));
    }
    found
}

fn judge(job: &Job, measured: &std::result::Result<Measured, &'static str>) -> Opinion {
    let fields: Vec<Note> = job.edited.iter()
        .map(|name| {
            let (verdict, reason) = match (measured, *name) {
                (Err(reason), _) => (Verdict::None, reason.to_string()),
                (Ok(m), "bpm") => judge_bpm(job, m),
                (Ok(m), "grid") => judge_grid(job, m),
                (Ok(m), "cues") => judge_cues(job, m),
                (Ok(m), "key") => judge_key(job, m),
                (Ok(m), _) => judge_genre(job, m),
            };
            Note { field: name.to_string(), verdict, reason }
        })
        .collect();
    let worst = fields.iter().map(|note| note.verdict).max().unwrap_or(Verdict::None);
    Opinion::new(worst, fields, String::new())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    tracks: Vec<Answered>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answered {
    n: usize,
    verdict: Verdict,
    fields: Vec<Note>,
    pattern: String,
    #[serde(default)]
    reply: String,
    #[serde(default)]
    wants: Option<Wants>,
}
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Wants {
    set: Vec<Placed>,
    clear: Vec<char>,
    downbeat: i64,
    bpm: f64,
    key: String,
    genre: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Placed {
    slot: char,
    bar: f64,
}

impl Wants {
    fn steps(&self, song: &Song) -> Vec<Turn> {
        let hot = song.hot();
        let mut steps = vec![];
        let mut seen = BTreeSet::new();
        for cue in self.set.iter().filter(|cue| ('A'..='H').contains(&cue.slot)) {
            let at = song.first + ((cue.bar - 1.) * 4.).round() * 60. / song.bpm;
            let there = hot.get(&cue.slot).is_some_and(|now| (now - at).abs() < 0.002);
            if at.is_finite() && at >= 0. && at < song.duration && seen.insert(cue.slot) && !there {
                steps.push(Turn { action: format!("Set {}", cue.slot), at: Some(at), text: None });
            }
        }
        for slot in self.clear.iter().filter(|slot| hot.contains_key(slot)) {
            if seen.insert(*slot) {
                steps.push(Turn { action: format!("Clear {slot}"), at: None, text: None });
            }
        }
        if self.downbeat % 4 != 0 {
            steps.push(Turn { action: "Align bar".into(), at: Some(song.first + self.downbeat.rem_euclid(4) as f64 * 60. / song.bpm), text: None });
        }
        if (20. ..=400.).contains(&self.bpm) && (self.bpm - song.bpm).abs() >= 0.005 {
            steps.push(Turn { action: "Change BPM".into(), at: Some(round(self.bpm, 2)), text: None });
        }
        for (action, text, list, now) in [("Key", &self.key, &KEYS[..], camelot(&song.key)), ("Genre", &self.genre, &GENRES[..], song.genre.as_str())] {
            let text = known(list, text, "");
            if !text.is_empty() && text != now {
                steps.push(Turn { action: action.into(), at: None, text: Some(text.into()) });
            }
        }
        steps
    }
}

fn line(text: &str) -> String {
    let words: Vec<_> = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|word| !word.is_empty()).collect();
    let text = words.join(" ");
    if text.chars().count() <= 240 { text } else { text.chars().take(239).chain(['…']).collect() }
}

fn accept(text: &str, sent: &[(usize, &[&'static str], Option<&Song>)]) -> BTreeMap<usize, Opinion> {
    let noted: Vec<usize> = sent.iter().filter_map(|(n, _, song)| song.map(|_| *n)).collect();
    let Some(answer) = wire::decode(text, &noted).and_then(|v| serde_json::from_value::<Answer>(v).ok()) else {
        return BTreeMap::new();
    };
    let mut seen = BTreeSet::new();
    let mut accepted = BTreeMap::new();
    for row in answer.tracks {
        if !seen.insert(row.n) {
            accepted.remove(&row.n);
            continue;
        }
        let Some((_, edited, noted)) = sent.iter().find(|(n, ..)| *n == row.n) else {
            continue;
        };
        let names: Vec<&str> = row.fields.iter().map(|note| note.field.as_str()).collect();
        let whole = names.len() == edited.len() && edited.iter().all(|name| names.contains(name));
        let fields: Vec<Note> = row.fields.iter().map(|note| Note { reason: line(&note.reason), ..note.clone() }).collect();
        if whole && row.verdict != Verdict::None && fields.iter().all(|note| note.verdict != Verdict::None && !note.reason.is_empty()) {
            let mut opinion = Opinion::new(row.verdict, fields, line(&row.pattern));
            if let Some(song) = noted {
                opinion.reply = Some(line(&row.reply)).filter(|text| !text.is_empty()).or_else(|| Some(opinion.reason.clone()));
                opinion.steps = row.wants.unwrap_or_default().steps(song);
            }
            accepted.insert(row.n, opinion);
        }
    }
    accepted
}

struct Folder(PathBuf);
impl Folder {
    fn new(noted: bool, rules: Option<&str>) -> std::io::Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let path = std::env::temp_dir().join(format!("nu-review-{}-{nanos}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        DirBuilder::new().mode(0o700).create(&path)?;
        let folder = Self(path);
        fs::create_dir(folder.0.join("empty"))?;
        fs::write(folder.0.join("brief.txt"), wire::brief(rules) + if noted { wire::NOTED } else { "" })?;
        fs::write(folder.0.join("schema.json"), wire::schema(noted, &KEYS, &GENRES).to_string())?;
        Ok(folder)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn installed(home: &Path) -> Option<PathBuf> {
    find::installed(home, &[])
}

fn codex(path: Option<&Path>, args: &[String], at: &Path, input: &str, cancel: &AtomicBool, limit: Duration) -> std::result::Result<(bool, String), Issue> {
    wire::submit(&runner::Call { path, args, at, input, limit, quiet: false }, cancel)
}

fn arguments(folder: &Path, model: Option<&str>, effort: &str) -> Vec<String> {
    let mut args: Vec<String> = ["exec", "--ephemeral", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check", "--no-subagents",
        "--sandbox", "read-only", "--color", "never", "--json"]
        .map(String::from).into();
    if let Some(model) = model {
        args.extend(["--model".into(), model.into()]);
    }
    let mut settings = vec![format!("model_reasoning_effort=\"{effort}\""), "approval_policy=\"never\"".into(),
        "web_search=\"disabled\"".into(), "skills.include_instructions=false".into(),
        "history.persistence=\"none\"".into(), "analytics.enabled=false".into(), "check_for_update_on_startup=false".into(),
        "project_doc_max_bytes=0".into(),
        format!("model_instructions_file={}", json!(folder.join("brief.txt")))];
    for name in ["permissions_instructions", "apps_instructions", "collaboration_mode_instructions", "environment_context"] {
        settings.push(format!("include_{name}=false"));
    }
    for setting in settings {
        args.extend(["-c".into(), setting]);
    }
    for feature in ["apps", "plugins", "shell_tool", "unified_exec", "multi_agent", "code_mode_host", "browser_use",
        "computer_use", "image_generation", "view_image", "hooks", "goals", "tool_suggest", "unbounded_connection_retries"] {
        args.extend(["--disable".into(), feature.into()]);
    }
    args.extend(["--cd".into(), folder.join("empty").to_string_lossy().into(),
        "--output-schema".into(), folder.join("schema.json").to_string_lossy().into(), "-".into()]);
    args
}

fn ask(path: Option<&Path>, model: Option<&str>, effort: &str, rules: Option<&str>, sheets: &[Sheet], songs: &[&Song], cancel: &AtomicBool, limit: Duration) -> std::result::Result<(BTreeMap<usize, Opinion>, Count), Issue> {
    let stopped = |_| issue("codex", "The review could not be prepared.");
    let folder = Folder::new(sheets.iter().any(|sheet| sheet.note.is_some()), rules).map_err(stopped)?;
    let payload = wire::edits(sheets);
    let (done, output) = codex(path, &arguments(&folder.0, model, effort), &folder.0.join("empty"), &payload, cancel, limit)?;
    let events = || output.lines().filter_map(|row| serde_json::from_str::<V>(row).ok());
    if !done || events().any(|event| event["type"] == "turn.failed") {
        return Err(explain(&output));
    }
    let text = events().filter(|event| event["type"] == "item.completed" && event["item"]["type"] == "agent_message")
        .filter_map(|event| event["item"]["text"].as_str().map(String::from)).last().unwrap_or_default();
    let sent: Vec<_> = sheets.iter().zip(songs).map(|(sheet, song)| (sheet.n, sheet.edited, sheet.note.map(|_| *song))).collect();
    Ok((accept(&text, &sent), runner::count(&output)))
}

#[derive(Serialize, Deserialize, Clone)]
struct Entry {
    id: String,
    uuid: String,
    stamp: String,
    edit: V,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    asked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    fresh: bool,
    local: Opinion,
    astra: Option<Opinion>,
}
type ReviewKey<'a> = (bool, bool, &'a str, &'a str);
impl Job {
    fn review_key(&self) -> ReviewKey<'_> {
        (self.asked, self.fresh, &self.after.id, &self.after.uuid)
    }
}
fn indexed(reviews: &[Entry]) -> HashMap<ReviewKey<'_>, Vec<&Entry>> {
    let mut index = HashMap::with_capacity(reviews.len());
    for entry in reviews {
        let key = (entry.asked, entry.fresh, entry.id.as_str(), entry.uuid.as_str());
        index.entry(key).or_insert_with(Vec::new).push(entry);
    }
    index
}
#[derive(Serialize, Deserialize)]
struct Store {
    version: u32,
    reviews: Vec<Entry>,
}

impl Store {
    fn load(data: &Path) -> Vec<Entry> {
        fs::read(data.join("reviews.json")).ok()
            .and_then(|bytes| serde_json::from_slice::<Store>(&bytes).ok())
            .filter(|store| store.version == 1).map(|store| store.reviews).unwrap_or_default()
    }
    fn save(data: &Path, reviews: &[Entry]) -> Result<()> {
        let bytes = serde_json::to_vec(&json!({"version": 1, "reviews": reviews}))?;
        let temporary = data.join(format!("reviews.{}.tmp", std::process::id()));
        let mut file = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temporary)?;
        if let Err(error) = file.write_all(&bytes).and_then(|_| fs::rename(&temporary, data.join("reviews.json"))) {
            let _ = fs::remove_file(temporary);
            return Err(error.into());
        }
        Ok(())
    }
}

#[derive(Serialize, Clone)]
struct Row {
    id: String,
    uuid: String,
    stamp: String,
    protected: bool,
    stale: bool,
    waiting: bool,
    queued: bool,
    fresh: bool,
    mark: String,
    local: Option<Opinion>,
    astra: Option<Opinion>,
}
#[derive(Serialize, Clone)]
struct Report {
    stage: &'static str,
    tracks: Vec<Row>,
    send: usize,
    protected: usize,
    other: usize,
    issue: Option<Issue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    share: Option<f64>,
}

fn mark(state: &V) -> String {
    let hash = state.to_string().bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
    format!("{hash:016x}")
}

fn report(plan: &Plan, states: &[V], reviews: &[Entry], stage: &'static str, issue: Option<Issue>) -> Report {
    let reviews = indexed(reviews);
    let tracks: Vec<Row> = plan.jobs.iter().zip(states)
        .map(|(job, state)| {
            let song = &job.after;
            let entry = reviews.get(&job.review_key()).and_then(|entries| entries.first()).copied();
            let stale = entry.is_some_and(|entry| entry.edit != *state);
            let astra = entry.and_then(|entry| entry.astra.clone());
            Row {
                id: song.id.clone(), uuid: song.uuid.clone(), stamp: song.stamp.clone(), protected: song.protected, stale,
                waiting: !song.protected && !job.apart && (stale || astra.is_none()), queued: job.asked && !job.fresh, fresh: job.fresh, mark: mark(state),
                local: entry.map(|entry| entry.local.clone()), astra,
            }
        })
        .collect();
    Report {
        stage, issue, other: plan.other, share: None,
        send: tracks.iter().filter(|row| row.waiting).count(),
        protected: tracks.iter().filter(|row| row.protected).count(),
        tracks,
    }
}

fn billed(place: &Place, cancel: &AtomicBool) -> std::result::Result<Option<Account>, Issue> {
    let Some(path) = place.codex.as_deref().filter(|_| !place.paid || place.meter) else { return Ok(None) };
    match cue_kernel::second::account::read(path, cancel) {
        Ok(account) if account.costs() && !place.paid => Err(self::issue("paid", "Codex bills this account by use, which costs money. Allow it in Settings › Analysis.")),
        Ok(account) => Ok(Some(account)),
        Err(_) if place.paid => Ok(None),
        Err(found) => Err(found),
    }
}

struct Place {
    data: PathBuf,
    codex: Option<PathBuf>,
    limit: Duration,
    rules: Option<String>,
    letters: Letters,
    model: Option<String>,
    paid: bool,
    apart: bool,
    level: Level,
    meter: bool,
}

impl Place {
    fn plan(&self) -> Result<Plan> {
        let mut plan = plan(&self.data, self.letters)?;
        if self.apart {
            talk::part(&self.data, &mut plan.jobs);
        }
        Ok(plan)
    }
    fn rules(&self, own: Letters) -> Option<String> {
        match &self.rules {
            Some(rules) => Some(spoken(rules, self.letters.turn(own))),
            None if own.plain() => None,
            None => Some(spoken(wire::DEFAULT, Letters::ZK.turn(own))),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Reach {
    Local,
    Queued,
    All,
}

#[derive(Serialize, Debug, PartialEq)]
struct Link {
    state: &'static str,
    account: &'static str,
    version: String,
    issue: Option<Issue>,
}

fn link(place: &Place, cancel: &AtomicBool) -> Link {
    let short = Duration::from_secs(20);
    let call = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        codex(place.codex.as_deref(), &args, Path::new("/"), "", cancel, short)
    };
    let (version, status) = thread::scope(|scope| {
        let version = scope.spawn(|| call(&["--version"]));
        let status = call(&["login", "status"]);
        (version.join().unwrap(), status)
    });
    let version = version.ok().filter(|(done, _)| *done).and_then(|(_, text)| {
        text.split_whitespace().find(|word| word.starts_with(|c: char| c.is_ascii_digit()) && word.contains('.')).map(|word| word.chars().take(24).collect())
    }).unwrap_or_default();
    let (state, account, issue) = match status {
        Ok((true, text)) if text.to_lowercase().contains("api key") => ("ready", "API key", None),
        Ok((true, text)) if text.contains("ChatGPT") => ("ready", "ChatGPT account", None),
        Ok((true, _)) => ("ready", "", None),
        Ok((false, _)) => ("signedout", "", None),
        Err(found) if found.kind == "missing" => ("missing", "", None),
        Err(found) => ("signedout", "", Some(found).filter(|found| found.kind != "canceled")),
    };
    Link { state, account, version, issue }
}

fn connect(place: &Place, cancel: &AtomicBool) -> Link {
    let ended = codex(place.codex.as_deref(), &["login".into()], Path::new("/"), "", cancel, place.limit);
    let fresh = AtomicBool::new(false);
    let mut now = link(place, &fresh);
    if now.state == "signedout" && now.issue.is_none() {
        now.issue = match ended {
            Err(found) if found.kind == "canceled" => None,
            Err(found) if found.kind == "timeout" => Some(issue("signin", "Nobody signed in. Try again when you are ready.")),
            _ => Some(issue("signin", "The sign-in did not finish. Try again.")),
        };
    }
    now
}

fn states(plan: &Plan) -> Result<Vec<V>> {
    plan.jobs.iter().map(Job::state).collect()
}

fn status(place: &Place) -> Result<Report> {
    let plan = place.plan()?;
    Ok(report(&plan, &states(&plan)?, &Store::load(&place.data), "idle", None))
}

struct ReviewLock(fs::File);

impl ReviewLock {
    fn take(path: PathBuf) -> Result<Self> {
        let file = OpenOptions::new().create(true).append(true).mode(0o600).open(path)?;
        file.try_lock()?;
        Ok(Self(file))
    }
}

impl Drop for ReviewLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn run(place: &Place, reach: Reach, cancel: &AtomicBool, show: &mut dyn FnMut(Report) -> Result<()>) -> Result<()> {
    let _lock = ReviewLock::take(place.data.join(".review.lock"))?;
    let plan = place.plan()?;
    let states = states(&plan)?;
    let old = Store::load(&place.data);
    let previous = indexed(&old);
    show(report(&plan, &states, &old, "local", None))?;
    let mut library = Library::of(place);
    let mut reviews = vec![];
    let mut measurements = vec![];
    let mut told = Instant::now();
    for (done, (job, state)) in plan.jobs.iter().zip(&states).enumerate() {
        if told.elapsed() >= Duration::from_millis(150) {
            told = Instant::now();
            show(Report { share: Some(done as f64 / states.len() as f64), ..report(&plan, &states, &old, "local", None) })?;
        }
        let song = &job.after;
        let measured = library.find(song).and_then(|evidence| {
            measure(job, &evidence, library.tempo_check(song)).ok_or("The local analysis has no usable grid.")
        });
        let kept = previous.get(&job.review_key()).and_then(|entries| entries.iter().find(|entry| entry.edit == *state));
        reviews.push(Entry {
            id: song.id.clone(), uuid: song.uuid.clone(), stamp: song.stamp.clone(), edit: state.clone(), asked: job.asked, fresh: job.fresh,
            local: review(job, &measured), astra: kept.and_then(|entry| entry.astra.clone()),
        });
        measurements.push(measured.ok());
    }
    let changed: HashSet<_> = plan.jobs.iter().filter(|job| job.asked && !job.fresh && job.changed).map(|job| &job.after.id).collect();
    let held = old.iter().filter(|entry| !entry.asked && !entry.fresh && changed.contains(&entry.id));
    reviews.extend(held.cloned());
    Store::save(&place.data, &reviews)?;
    let sheets: Vec<_> = plan.jobs.iter().map(Job::sheets).collect();
    let open: Vec<usize> = (0..plan.jobs.len())
        .filter(|i| {
            let job = &plan.jobs[*i];
            !job.after.protected && !job.apart && reviews[*i].astra.is_none() && (reach == Reach::All || reach == Reach::Queued && (job.auto || job.note.is_some()))
        })
        .collect();
    let mut issue = None;
    let mut model = Some(place.model.as_deref().unwrap_or(MODEL));
    let mut spent = None;
    depth::saw(place, &plan);
    if !open.is_empty() {
        show(report(&plan, &states, &reviews, "astra", None))?;
        issue = match codex(place.codex.as_deref(), &["login".into(), "status".into()], Path::new("/"), "", cancel, Duration::from_secs(20)) {
            Ok((true, text)) if !place.paid && text.to_lowercase().contains("api key") =>
                Some(self::issue("paid", "Codex uses an API key here, which costs money. Allow it in Settings › Analysis.")),
            Ok((true, _)) => depth::Spent::new(place, cancel).map(|found| spent = Some(found)).err(),
            Ok((false, _)) => Some(explain("not logged in")),
            Err(found) => Some(found),
        };
    }
    let level = place.level;
    let mut groups = depth::groups(&open, &plan, level, false);
    let (mut sent, mut doubted) = (0, vec![]);
    while let Some((own, group, again)) = groups.pop_front() {
        let Some(spent) = spent.as_mut().filter(|_| issue.is_none()) else { break };
        let batch: Vec<Sheet> = group.iter().enumerate()
            .map(|(n, i)| {
                let job = &plan.jobs[*i];
                Sheet { n: n + 1, edited: &job.edited, asked: job.asked, proposed: job.fresh, before: job.changed.then_some(&sheets[*i].0), after: &sheets[*i].1, local: &measurements[*i], hand: job.hand(),
                    note: job.note.as_deref(), bars: job.note.is_some().then(|| job.after.bar(job.after.duration)) }
            })
            .collect();
        let songs: Vec<&Song> = group.iter().map(|i| &plan.jobs[*i].after).collect();
        let rules = place.rules(own);
        let mut answered = ask(place.codex.as_deref(), model, spent.effort(level, model), rules.as_deref(), &batch, &songs, cancel, place.limit);
        if model.is_some() && answered.as_ref().is_err_and(|found| found.kind == "model") {
            model = None;
            answered = ask(place.codex.as_deref(), model, spent.effort(level, model), rules.as_deref(), &batch, &songs, cancel, place.limit);
        }
        match answered {
            Ok((answers, count)) => {
                spent.add(place, if again { 0 } else { group.len() }, count);
                if answers.len() < group.len() && !again {
                    issue = Some(self::issue("answer", "Codex left some tracks unanswered. Retry sends only those."));
                }
                for (n, opinion) in answers {
                    let entry = &mut reviews[group[n - 1]];
                    entry.astra = Some(match &entry.astra {
                        Some(first) if again => depth::both(first, &opinion),
                        _ => opinion,
                    });
                }
                Store::save(&place.data, &reviews)?;
                if !again {
                    sent += group.len();
                    if sent < open.len() {
                        show(report(&plan, &states, &reviews, "astra", None))?;
                    }
                    if level.twice() {
                        doubted.extend(group.into_iter().filter(|at| depth::contested(&reviews[*at])));
                    }
                }
            }
            Err(found) => issue = Some(found).filter(|found| !again || found.kind == "canceled"),
        }
        if groups.is_empty() && !doubted.is_empty() && issue.is_none() && spent.room() {
            doubted.reverse();
            groups = depth::groups(&doubted, &plan, level, true);
            doubted.clear();
        }
    }
    if let Some(spent) = spent {
        spent.close(place, cancel);
    }
    let stage = match &issue {
        Some(found) if found.kind == "canceled" => "canceled",
        Some(_) => "failed",
        None => "done",
    };
    show(report(&plan, &states, &reviews, stage, issue.filter(|found| found.kind != "canceled")))
}

fn main() -> Result<()> {
    let mut words: Vec<String> = std::env::args().skip(1).collect();
    let level = Level::taken(&mut words);
    let word = |n: usize| words.get(n).map(String::as_str).unwrap_or_default();
    let codex = match word(0) {
        "codex" | "run" | "note" | "connect" => std::env::var_os("HOME").and_then(|home| installed(Path::new(&home))),
        _ => None,
    };
    let place = Place {
        data: cue_kernel::place::data(),
        codex,
        limit: Duration::from_secs(240),
        rules: None,
        letters: quiet::letters(Path::new(word(2))),
        model: None,
        paid: true,
        apart: true,
        level: level.unwrap_or(USUAL),
        meter: true,
    };
    fn say(value: &impl Serialize) -> Result<()> {
        println!("{}", serde_json::to_string(value)?);
        Ok(std::io::stdout().flush()?)
    }
    if word(0) == "second" {
        return quiet::main(word(1), &place.data, say);
    }
    if word(0) == "codex" {
        return say(&link(&place, &AtomicBool::new(false)));
    }
    if !["run", "note", "connect"].contains(&word(0)) {
        return say(&status(&place)?);
    }
    static CANCEL: AtomicBool = AtomicBool::new(false);
    thread::spawn(|| {
        let _ = std::io::stdin().read_to_end(&mut vec![]);
        CANCEL.store(true, Ordering::Relaxed);
    });
    if word(0) == "connect" {
        return say(&connect(&Place { limit: Duration::from_secs(600), ..place }, &CANCEL));
    }
    let place = Place { rules: quiet::rules(Path::new(word(2))), model: cue_kernel::second::store::State::load(&place.data).model, paid: word(3) == "paid", ..place };
    if word(0) == "note" {
        let ids: Vec<&str> = word(1).split(',').filter(|id| !id.is_empty()).collect();
        return talk::run(&place, quiet::roles(Path::new(word(2))), &ids, &CANCEL, &mut |told| say(&told));
    }
    let reach = match word(1) {
        "local" => Reach::Local,
        "queued" => Reach::Queued,
        _ => Reach::All,
    };
    run(&place, reach, &CANCEL, &mut |report| say(&report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cue_kernel::second::{find::places, run::search};
    use std::{os::unix::fs::PermissionsExt, sync::atomic::AtomicUsize};

    mod talk_tests {
        include!("studio_review/talk_tests.rs");
    }

    extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }

    const SECRET: &str = "SENTINEL";
    const GARAGE: &str = "UK Garage";
    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Room(PathBuf);
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn song(id: usize) -> V {
        json!({
            "id": id.to_string(), "uuid": format!("{SECRET}-uuid-{id}"), "stamp": "r1", "path": format!("/{SECRET}/{id}.aiff"),
            "title": format!("{SECRET} title"), "artist": format!("{SECRET} artist"), "album": SECRET, "label": SECRET,
            "comment": SECRET, "analysisNote": SECRET, "released": "2026-01-01", "anlz": SECRET, "duration": 240.0,
            "genre": "DNB", "key": "7A", "bpm": 120.0, "first": 0.0, "protected": false, "rating": 0, "color": 0,
            "hot": {"A": 0.0, "B": 32.0, "C": 64.0, "E": 160.0}, "memory": [0.0, 32.0, 64.0, 160.0],
            "pinkHot": ["C"], "pinkMemory": [64.0]
        })
    }

    fn with(song: &V, changes: V) -> V {
        let mut song = song.clone();
        song.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
        song
    }

    fn edit(a: &V, b: &V) -> V {
        json!({"date": 0, "action": SECRET, "original": a, "proposed": b})
    }

    impl Room {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("nu-review-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir_all(root.join("Data")).unwrap();
            fs::create_dir_all(root.join("Data/analysis/proof")).unwrap();
            Self(root)
        }
        fn journal(&self, rows: &[V]) {
            let tracks: BTreeMap<String, V> = rows.iter().map(|row| (row["original"]["id"].to_string(), row["original"].clone())).collect();
            fs::write(self.0.join("Data/changes.json"), json!(rows).to_string()).unwrap();
            fs::write(self.0.join("Data/catalog.json"), json!({"tracks": tracks.values().collect::<Vec<_>>(), "lists": []}).to_string()).unwrap();
        }
        fn analyzed(&self, song: &V) -> V {
            let id = song["id"].as_str().unwrap();
            let file = self.0.join(format!("{id}.aiff"));
            fs::write(&file, "audio").unwrap();
            let meta = fs::metadata(&file).unwrap();
            let song = with(song, json!({"path": file}));
            let cue = |name: &str, bar: f64, pink: bool| json!({"slot": name, "ms": bar * 2000., "pink": pink, "bar": bar});
            let measured = json!({
                "id": id, "uid": song["uuid"], "uuid": song["uuid"], "file": [meta.len(), meta.mtime(), meta.mtime_nsec()], "audio": SECRET,
                "plan": {"path": file, "title": SECRET, "artist": SECRET, "genre": SECRET, "bpm": 120, "first": [1, 12000, 0], "beats": 480,
                    "tempo_decision": {"fit": 3, "alternatives": [[120.0, 0.9], [60.0, 0.1]]},
                    "mode": {"ms": 0.2, "hits": 300, "mad": 0.2}, "accent": {"margin": 0.6}, "eligible": true, "review": "",
                    "cues": [cue("A", 0., false), cue("B", 16., false), cue("C", 32., true), cue("E", 80., false),
                        cue("M", 0., false), cue("M", 16., false), cue("M", 32., true), cue("M", 80., false)]},
                "key": {"camelot": "7A", "decision": "agree", "path": SECRET, "top": [["7A", 0.9], ["8A", 0.6], [SECRET, 0.1]]}
            });
            fs::write(self.0.join(format!("Data/analysis/proof/{id}.json")), measured.to_string()).unwrap();
            song
        }
        fn bare(&self) -> Place {
            Place {
                data: self.0.join("Data"),
                codex: None,
                limit: Duration::from_secs(20),
                rules: None,
                letters: Letters::ZK,
                model: None,
                paid: true,
                apart: false,
                level: Level::Always,
                meter: false,
            }
        }
        fn place(&self, script: &str) -> Place {
            let codex = self.0.join("codex");
            fs::write(&codex, format!("#!/bin/sh\n[ \"$1\" = debug ] && exit 1\ncd '{}'\n{script}\n", self.0.display())).unwrap();
            fs::set_permissions(&codex, fs::Permissions::from_mode(0o700)).unwrap();
            Place { codex: Some(codex), ..self.bare() }
        }
        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.join(name)).unwrap_or_default()
        }
    }

    mod levels {
        use super::*;
        include!("studio_review/levels.rs");
    }

    const LOGIN: &str = "[ \"$1\" = login ] && exit 0; echo call >> calls;";

    fn response(tracks: V) -> String {
        let mut r = vec![];
        let mut notes = vec![];
        let code = |v: &V| v.as_str().unwrap()[..1].to_uppercase();
        for row in tracks.as_array().unwrap() {
            let mut parts = vec![format!("{}{}", row["n"], code(&row["verdict"]))];
            for field in row["fields"].as_array().unwrap() {
                parts.push(format!("{} {} {}", field["field"].as_str().unwrap(), code(&field["verdict"]), field["reason"].as_str().unwrap()));
            }
            parts.push(row["pattern"].as_str().unwrap().to_string());
            r.push(parts);
            if row.get("wants").is_some() {
                notes.push(json!({"n": row["n"], "reply": row["reply"], "wants": row["wants"]}));
            }
        }
        if notes.is_empty() { json!({"r": r}) } else { json!({"r": r, "notes": notes}) }.to_string()
    }

    fn reply(tracks: V) -> String {
        let answer = json!({"type": "item.completed", "item": {"id": "item_0", "type": "agent_message", "text": response(tracks)}});
        format!("{LOGIN} echo \"$@\" > args; cat > sent; cat <<'END'\n{}\n{answer}\n{}\nEND",
            json!({"type": "turn.started"}), json!({"type": "turn.completed", "usage": {}}))
    }

    fn answer(n: usize, fields: &[&str], verdict: &str) -> V {
        json!({"n": n, "verdict": verdict, "pattern": "", "fields": fields.iter()
            .map(|name| json!({"field": name, "verdict": verdict, "reason": format!("Because {name}.")})).collect::<Vec<_>>()})
    }

    #[test]
    fn inherited_descriptors_do_not_hold_a_finished_review() {
        let room = Room::new();
        for name in [".review.lock", ".second.lock"] {
            let path = room.0.join("Data").join(name);
            let first = ReviewLock::take(path.clone()).unwrap();
            let inherited = first.0.try_clone().unwrap();
            assert!(matches!(ReviewLock::take(path.clone()).err().unwrap().downcast_ref::<fs::TryLockError>(), Some(fs::TryLockError::WouldBlock)));
            drop(first);
            let _second = ReviewLock::take(path).unwrap();
            drop(inherited);
        }
    }

    fn runs(place: &Place) -> Vec<Report> {
        let mut seen = vec![];
        run(place, Reach::All, &AtomicBool::new(false), &mut |report| { seen.push(report); Ok(()) }).unwrap();
        seen
    }

    fn job(before: &V, after: &V) -> Job {
        Job::new(serde_json::from_value(before.clone()).unwrap(), serde_json::from_value(after.clone()).unwrap())
    }

    fn judged(room: &Room, before: &V, after: &V) -> Opinion {
        let (job, place) = (job(before, after), room.bare());
        let mut library = Library::of(&place);
        let evidence = library.find(&job.after);
        review(&job, &evidence.and_then(|e| measure(&job, &e, library.tempo_check(&job.after)).ok_or("none")))
    }

    #[test]
    fn nothing_personal_leaves_and_protected_tracks_stay() {
        let room = Room::new();
        let open = room.analyzed(&song(1));
        let moved = with(&open, json!({"genre": format!("/Users/{SECRET}"), "key": format!("{SECRET}@mail.com"), "bpm": 121.0,
            "hot": {"A": 0.0, "B": 32.0, "C": 96.0, "E": 160.0, SECRET: 3.0}, "pinkHot": ["C", SECRET]}));
        let locked = with(&room.analyzed(&song(2)), json!({"protected": true}));
        let held = with(&locked, json!({"bpm": 77.0}));
        room.journal(&[edit(&open, &moved), edit(&locked, &held)]);
        let place = room.place(&reply(json!([answer(1, &["bpm", "cues", "key", "genre"], "unsure")])));
        assert_eq!(status(&place).unwrap().send, 1);
        let last = runs(&place).pop().unwrap();
        let (sent, args) = (room.read("sent"), room.read("args"));
        for text in [&sent, &args] {
            assert!(!text.contains(SECRET) && !text.contains(&*room.0.to_string_lossy()) && !text.contains('@'));
        }
        assert_eq!(sent.lines().count(), 1);
        assert!(sent.split('|').nth(1).unwrap().starts_with("121 0 \"\" other "));
        assert!(!sent.contains("77"));
        assert_eq!((last.stage, last.protected), ("done", 1), "{:?}", last.issue);
        assert_eq!(last.tracks[0].astra.as_ref().unwrap().reason, "Because bpm.");
        assert!(last.tracks[1].astra.is_none() && last.tracks[1].local.as_ref().unwrap().verdict == Verdict::Disagrees);
    }

    #[test]
    fn a_note_reaches_codex_without_names_and_comes_back_as_changes() {
        let room = Room::new();
        let (a, b, c) = (room.analyzed(&song(1)), room.analyzed(&song(2)), with(&room.analyzed(&song(3)), json!({"protected": true})));
        room.journal(&[edit(&a, &with(&a, json!({"key": "8A"}))), edit(&b, &b), edit(&c, &c)]);
        let row = |song: &V, note: &str, reply: V| json!({"id": song["id"], "uuid": song["uuid"], "stamp": song["stamp"], "auto": true, "note": note, "reply": reply});
        let write = |rows: V| fs::write(room.0.join("Data/review-queue.json"), json!({"version": 1, "tracks": rows}).to_string()).unwrap();
        let said = format!("The drop of {SECRET} title is 16 bars later, see /{SECRET}/1.aiff or me@{SECRET}.com.\nNo H.");
        write(json!([row(&a, &said, V::Null), row(&b, "The second drop is right.", json!("Thanks.")), row(&c, "Locked", V::Null)]));
        let mut told = answer(1, &["bpm", "grid", "cues", "key"], "disagrees");
        told["reply"] = json!("C moves to bar 49.");
        told["wants"] = json!({"set": [{"slot": "C", "bar": 49.0}, {"slot": "E", "bar": 81.0}, {"slot": "D", "bar": 900.0}], "clear": ["H", "A"], "downbeat": 0, "bpm": 0, "key": "8A", "genre": GARAGE});
        let place = room.place(&reply(json!([told])));
        let mut seen = vec![];
        run(&place, Reach::Queued, &AtomicBool::new(false), &mut |report| { seen.push(report); Ok(()) }).unwrap();
        let last = seen.pop().unwrap();
        assert_eq!((last.stage, last.tracks.iter().filter(|row| row.queued).count()), ("done", 2), "{:?}", last.issue);
        let sent = room.read("sent");
        assert!(!sent.contains(SECRET) && !sent.contains("Locked") && !sent.contains("second drop"), "{sent}");
        assert!(sent.ends_with(r#"|bars 121 note "The drop of the track is 16 bars later, see or No H.""#));
        let found = last.tracks.iter().find(|row| row.id == "1").unwrap().astra.clone().unwrap();
        assert_eq!(found.reply.as_deref(), Some("C moves to bar 49."));
        assert_eq!(json!(found.steps), json!([{"action": "Set C", "at": 96.0}, {"action": "Clear A"}, {"action": "Genre", "text": GARAGE}]));
        assert!(wire::schema(true, &KEYS, &GENRES)["properties"]["notes"]["items"]["properties"]["wants"].is_object());
        assert!(wire::schema(false, &KEYS, &GENRES)["properties"]["notes"].is_null());
        write(json!([row(&a, "Something new", V::Null)]));
        assert!(status(&place).unwrap().tracks.iter().any(|row| row.queued && row.stale));
        write(json!([row(&a, "Something new", json!("Done."))]));
        assert!(status(&place).unwrap().tracks.iter().all(|row| !row.queued));
    }

    #[test]
    fn a_note_that_waits_for_an_answer_is_never_sent() {
        let room = Room::new();
        let all: Vec<V> = (1..=3).map(|n| room.analyzed(&song(n))).collect();
        room.journal(&all.iter().map(|s| edit(s, s)).collect::<Vec<_>>());
        let row = |song: &V, note: &str, hold: V| json!({"id": song["id"], "uuid": song["uuid"], "stamp": song["stamp"], "auto": true, "note": note, "hold": hold});
        let write = |rows: V| fs::write(room.0.join("Data/review-queue.json"), json!({"version": 1, "tracks": rows}).to_string()).unwrap();
        let place = room.place(&reply(json!([answer(1, &["bpm", "grid", "cues", "key"], "agrees")])));
        write(json!([row(&all[0], "Written while it was off", json!("open")), row(&all[1], "Stays here", json!("kept"))]));
        run(&place, Reach::Queued, &AtomicBool::new(false), &mut |_| Ok(())).unwrap();
        assert!(!room.0.join("sent").exists());
        write(json!([row(&all[0], "Written while it was off", json!("open")), row(&all[1], "Stays here", json!("kept")), row(&all[2], "Goes out", V::Null)]));
        run(&place, Reach::Queued, &AtomicBool::new(false), &mut |_| Ok(())).unwrap();
        let sent = room.read("sent");
        assert!(sent.contains("Goes out") && !sent.contains("Written while") && !sent.contains("Stays here"), "{sent}");
    }

    #[test]
    fn a_grid_wish_becomes_a_shift_and_plain_words_stay() {
        let song: Song = serde_json::from_value(with(&song(1), json!({"title": "Drop (VIP)", "artist": "Ana & Bo"}))).unwrap();
        assert_eq!(song.spoken("the drop comes after ana\u{7} , BO is short").as_deref(), Some("the drop comes after the track , BO is short"));
        assert_eq!(song.spoken(" \n "), None);
        let wants = |text: V| serde_json::from_value::<Wants>(text).unwrap().steps(&song).into_iter().map(|step| (step.action, step.at)).collect::<Vec<_>>();
        let none = json!({"set": [], "clear": [], "downbeat": 0, "bpm": 0, "key": "", "genre": ""});
        assert!(wants(none.clone()).is_empty());
        assert_eq!(wants(with(&none, json!({"downbeat": -1, "bpm": 60.0}))), [("Align bar".to_string(), Some(1.5)), ("Change BPM".to_string(), Some(60.))]);
        assert!(wants(with(&none, json!({"downbeat": 4, "bpm": 900.0, "clear": ["G"], "key": "7A", "genre": "DNB"}))).is_empty());
    }

    #[test]
    fn the_command_is_isolated() {
        let args = arguments(Path::new("/tmp/x"), Some(MODEL), "high").join(" ");
        for part in ["exec --ephemeral --ignore-user-config", "--sandbox read-only", "--model gpt-6.3-astra", "model_reasoning_effort=\"high\"",
            "-c history.persistence=\"none\"", "-c analytics.enabled=false", "-c check_for_update_on_startup=false",
            "approval_policy=\"never\"", "--disable shell_tool", "--disable unified_exec", "--cd /tmp/x/empty", "--output-schema /tmp/x/schema.json"] {
            assert!(args.contains(part), "{part}");
        }
    }

    #[test]
    fn repeated_presses_send_only_new_or_changed_tracks() {
        let room = Room::new();
        let (a, b) = (room.analyzed(&song(1)), room.analyzed(&song(2)));
        let (a1, b1) = (with(&a, json!({"key": "8A"})), with(&b, json!({"key": "2B"})));
        let mut rows = vec![edit(&a, &a1), edit(&b, &b1)];
        room.journal(&rows);
        let place = room.place(&reply(json!([answer(1, &["key"], "agrees"), answer(2, &["key"], "disagrees")])));
        assert_eq!(runs(&place).last().unwrap().send, 0);
        let again = runs(&place);
        assert_eq!((again.last().unwrap().stage, room.read("calls").lines().count()), ("done", 1));
        let rated = with(&a1, json!({"rating": 5, "title": "x"}));
        rows.push(edit(&a1, &rated));
        room.journal(&rows);
        assert_eq!(status(&place).unwrap().send, 0);
        let b2 = with(&b1, json!({"key": "3B"}));
        rows.push(edit(&b1, &b2));
        room.journal(&rows);
        let before = status(&place).unwrap();
        assert!(before.send == 1 && !before.tracks[0].stale && before.tracks[1].stale && before.tracks[1].astra.is_some());
        let place = room.place(&reply(json!([answer(1, &["key"], "unsure")])));
        let last = runs(&place).pop().unwrap();
        assert!(last.send == 0 && last.tracks.iter().all(|row| !row.stale));
        assert_eq!(room.read("sent").lines().count(), 1);
        assert_eq!(last.tracks[0].astra.as_ref().unwrap().verdict, Verdict::Agrees);
        assert_eq!(last.tracks[1].astra.as_ref().unwrap().verdict, Verdict::Unsure);
    }

    #[test]
    fn an_analysis_is_not_an_edit() {
        let room = Room::new();
        let bare = room.analyzed(&song(1));
        let (made, moved) = (with(&bare, json!({"bpm": 87.0})), with(&bare, json!({"bpm": 87.0, "key": "8A"})));
        let row = |action: &str, a: &V, b: &V| { let mut row = edit(a, b); row["action"] = json!(action); row };
        let done = row("Analyze", &bare, &made);
        let jobs = |rows: &[V]| { room.journal(rows); plan(&room.place("").data, Letters::ZK).unwrap().jobs.iter().map(|j| j.edited.clone()).collect::<Vec<_>>() };
        assert!(jobs(&[done.clone()]).is_empty());
        assert!(jobs(&[done.clone(), row("Undo", &made, &bare)]).is_empty());
        assert_eq!(jobs(&[done.clone(), row("Edit key", &made, &moved)]), [["key"]]);
        assert!(jobs(&[done, row("Edit key", &made, &moved), row("Undo", &moved, &made), row("Undo", &made, &bare)]).is_empty());
        let (heard, slower) = (with(&bare, json!({"key": "8A"})), with(&bare, json!({"key": "8A", "bpm": 87.0})));
        let found = row("Key analyzed", &bare, &heard);
        assert!(jobs(&[found.clone()]).is_empty());
        assert!(jobs(&[found.clone(), row("Undo", &heard, &bare)]).is_empty());
        assert_eq!(jobs(&[found.clone(), row("Change BPM", &heard, &slower)]), [["bpm"]]);
        assert_eq!(jobs(&[found.clone(), row("Key", &heard, &with(&bare, json!({"key": "9A"})))]), [["key"]]);
        assert_eq!(jobs(&[row("Change BPM", &bare, &made), row("Key analyzed, unsure", &made, &moved)]), [["bpm"]]);
    }

    #[test]
    fn undone_foreign_and_unrelated_edits_are_left_out() {
        let room = Room::new();
        let (a, b, c, d) = (song(1), song(2), song(3), song(4));
        let moved = with(&a, json!({"bpm": 121.0}));
        let noted = with(&b, json!({"comment": "new", "rating": 4}));
        let revised = with(&c, json!({"stamp": "r2"}));
        room.journal(&[edit(&a, &moved), edit(&moved, &a), edit(&b, &noted),
            edit(&c, &with(&c, json!({"key": "1A"}))), edit(&revised, &with(&revised, json!({"key": "2A"}))), edit(&d, &with(&d, json!({"key": "4A"})))]);
        let mut catalog: V = serde_json::from_str(&room.read("Data/catalog.json")).unwrap();
        catalog["tracks"].as_array_mut().unwrap().iter_mut().filter(|t| t["id"] == "4").for_each(|t| t["stamp"] = json!("r9"));
        fs::write(room.0.join("Data/catalog.json"), catalog.to_string()).unwrap();
        let report = status(&room.place("exit 1")).unwrap();
        assert_eq!(report.tracks.iter().map(|row| (row.id.as_str(), row.stamp.as_str())).collect::<Vec<_>>(), [("3", "r2"), ("4", "r9")]);
        assert_eq!(report.other, 2);
    }

    #[test]
    fn a_failure_keeps_the_local_result_and_names_the_cause() {
        let failed = |message: &str| format!("{LOGIN} cat >/dev/null; cat <<'END'\n{}\nEND\nexit 1", json!({"type": "turn.failed", "error": {"message": message}}));
        let cases = [
            ("exit 1".to_string(), "signin", "signed out"),
            (failed("unexpected status 401 Unauthorized: "), "signin", "Connect it in Settings"),
            (failed("You've hit your usage limit. Upgrade, or try again at 5:12 PM."), "limit", "Retry after 5:12 PM."),
            (failed("stream disconnected before completion: error sending request"), "offline", "connection"),
            (failed("The 'x' model requires a newer version of Codex. Please upgrade."), "old", "Update it"),
            (failed("something else"), "codex", "stopped"),
            (format!("{LOGIN} cat >/dev/null; echo not json"), "answer", "unanswered"),
            (reply(json!([answer(1, &["bpm"], "agrees")])), "answer", "unanswered"),
            (format!("{LOGIN} sleep 30 & echo $! > pid; wait"), "timeout", "in time"),
        ];
        for (script, kind, words) in cases {
            let room = Room::new();
            let a = room.analyzed(&song(1));
            room.journal(&[edit(&a, &with(&a, json!({"key": "8A"})))]);
            let mut place = room.place(&script);
            if kind == "timeout" { place.limit = Duration::from_millis(400) }
            let last = runs(&place).pop().unwrap();
            let issue = last.issue.unwrap();
            assert_eq!((last.stage, issue.kind, last.send), ("failed", kind, 1), "{script}");
            assert!(issue.text.contains(words), "{}", issue.text);
            let verdict = Verdict::None;
            assert_eq!(last.tracks[0].local.as_ref().unwrap().verdict, verdict);
            assert!(Store::load(&place.data)[0].astra.is_none());
            if kind == "timeout" {
                let pid: i32 = room.read("pid").trim().parse().unwrap();
                thread::sleep(Duration::from_millis(100));
                assert_ne!(unsafe { kill(pid, 0) }, 0);
            }
        }
        let room = Room::new();
        room.journal(&[edit(&song(1), &with(&song(1), json!({"key": "8A"})))]);
        let place = Place { codex: Some(room.0.join("absent")), ..room.place("") };
        assert_eq!(runs(&place).pop().unwrap().issue.unwrap().kind, "missing");
    }

    #[test]
    fn an_account_without_the_model_uses_its_own() {
        let room = Room::new();
        let a = room.analyzed(&song(1));
        room.journal(&[edit(&a, &with(&a, json!({"key": "8A"})))]);
        let refused = json!({"type": "turn.failed", "error": {"message": format!("The '{MODEL}' model is not supported when using Codex with a ChatGPT account.")}});
        let good = reply(json!([answer(1, &["key"], "agrees")]));
        let place = room.place(&format!("{LOGIN} case \"$*\" in *--model*) echo x >> tries; cat >/dev/null; echo '{}'; exit 1;; esac\n{good}", refused.to_string().replace('\'', "'\\''")));
        let last = runs(&place).pop().unwrap();
        assert_eq!((last.stage, last.send), ("done", 0), "{:?}", last.issue);
        assert_eq!(room.read("tries").lines().count(), 1);
    }

    #[test]
    fn only_the_chosen_tracks_reach_codex() {
        let room = Room::new();
        let (a, b, c, d) = (room.analyzed(&song(1)), room.analyzed(&song(2)), room.analyzed(&song(3)), room.analyzed(&song(4)));
        room.journal(&[edit(&a, &with(&a, json!({"key": "8A"}))), edit(&b, &b), edit(&d, &with(&d, json!({"key": "8A"})))]);
        fs::write(room.0.join("Data/catalog.json"), json!({"tracks": [&a, &b, &c, &d], "lists": []}).to_string()).unwrap();
        let row = |song: &V, auto: V| json!({"id": song["id"], "uuid": song["uuid"], "stamp": song["stamp"], "auto": auto});
        fs::write(room.0.join("Data/review-queue.json"), json!({"version": 1, "tracks": [row(&b, json!(true)), row(&c, V::Null), row(&d, json!(true))]}).to_string()).unwrap();
        let place = room.place(&format!("{LOGIN} echo x >> tries; {}", reply(json!([answer(1, &["bpm", "grid", "cues"], "agrees")])).replace(LOGIN, "")));
        let go = |reach| {
            let mut seen = vec![];
            while run(&place, reach, &AtomicBool::new(false), &mut |report| { seen.push(report); Ok(()) }).is_err() { thread::sleep(Duration::from_millis(10)) }
            seen.pop().unwrap()
        };
        let last = go(Reach::Local);
        assert!(last.stage == "done" && last.issue.is_none() && last.send == 4 && last.tracks.iter().all(|row| row.local.is_some() && row.astra.is_none()));
        assert_eq!(room.read("tries"), "");
        let last = go(Reach::Queued);
        assert_eq!(room.read("tries").lines().count(), 1);
        assert_eq!(last.tracks.iter().filter(|row| row.astra.is_some()).map(|row| row.id.as_str()).collect::<Vec<_>>(), [b["id"].as_str().unwrap()]);
    }

    #[test]
    fn the_link_reads_what_codex_says() {
        let room = Room::new();
        let say = |status: &str| link(&room.place(&format!("case \"$*\" in --version) echo 'codex-cli 1.20.3';; *) {status};; esac")), &AtomicBool::new(false));
        let ready = say("echo 'Logged in using ChatGPT'");
        assert_eq!((ready.state, ready.account, ready.version.as_str(), &ready.issue), ("ready", "ChatGPT account", "1.20.3", &None));
        assert_eq!(say("echo 'Logged in using an API key - sk-SENTINEL'").account, "API key");
        let text = serde_json::to_string(&say("echo 'Logged in using an API key - sk-SENTINEL'")).unwrap();
        assert!(!text.contains(SECRET));
        let out = say("echo 'Not logged in' >&2; exit 1");
        assert_eq!((out.state, out.version.as_str(), out.issue), ("signedout", "1.20.3", None));
        assert_eq!(link(&Place { codex: None, ..room.place("") }, &AtomicBool::new(false)).state, "missing");
    }

    #[test]
    fn signing_in_ends_with_the_new_state() {
        let room = Room::new();
        let script = |login: &str| format!("case \"$*\" in --version) echo 'codex-cli 1.2.3';; 'login status') test -f in && echo 'Logged in using ChatGPT';; login) {login};; esac");
        let still = AtomicBool::new(false);
        let failed = connect(&room.place(&script("exit 1")), &still);
        assert_eq!((failed.state, failed.issue.unwrap().kind), ("signedout", "signin"));
        let late = connect(&Place { limit: Duration::from_millis(300), ..room.place(&script("sleep 30")) }, &still);
        assert!(late.issue.unwrap().text.contains("Nobody signed in"));
        let stopped = connect(&room.place(&script("sleep 30")), &AtomicBool::new(true));
        assert_eq!((stopped.state, stopped.issue), ("signedout", None));
        assert_eq!(connect(&room.place(&script("touch in")), &still).state, "ready");
    }

    #[test]
    fn codex_is_found_where_people_install_it() {
        let room = Room::new();
        let put = |folder: &str| {
            let at = room.0.join(folder);
            fs::create_dir_all(&at).unwrap();
            fs::write(at.join("codex"), "").unwrap();
            at.join("codex")
        };
        let own = |home: &Path| places(home).into_iter().filter(|path| path.starts_with(home)).find(|path| fs::metadata(path).is_ok_and(|file| file.mode() & 0o111 != 0));
        let run = |path: &Path| fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        let (old, new) = (put(".nvm/versions/node/v9.9.0/bin"), put(".nvm/versions/node/v22.1.0/bin"));
        assert_eq!(own(&room.0), None);
        run(&old);
        run(&new);
        assert_eq!(own(&room.0), Some(new.clone()));
        let local = put(".local/bin");
        run(&local);
        assert_eq!(own(&room.0), Some(local));
        assert!(search(&new).to_string_lossy().starts_with(new.parent().unwrap().to_str().unwrap()));
    }

    #[test]
    fn a_track_analyzed_in_the_app_has_evidence() {
        let room = Room::new();
        let track = song(1);
        let path = room.0.join("one.aiff");
        fs::write(&path, "sound").unwrap();
        let track = with(&track, json!({"path": path}));
        let meta = fs::metadata(&path).unwrap();
        let proof = |size: u64| json!({"id": "1", "uuid": track["uuid"], "file": [size, meta.mtime(), meta.mtime_nsec()],
            "plan": {"first": [1, 12000, 0.0], "beats": 480, "eligible": true, "review": "", "cues": [{"slot": "C", "ms": 64000.0, "pink": false}],
                "tempo_decision": {"fit": 3, "alternatives": []}, "mode": {"ms": 0.0, "hits": 300, "mad": 0.2}, "accent": {"margin": 0.6}}});
        fs::create_dir_all(room.0.join("Data/analysis/proof")).unwrap();
        let write = |size: u64| fs::write(room.0.join("Data/analysis/proof/1.json"), proof(size).to_string()).unwrap();
        write(meta.len());
        let found = judged(&room, &track, &with(&track, json!({"bpm": 126.0})));
        assert!(found.verdict == Verdict::Disagrees && found.fields[0].reason.contains("120"), "{found:?}");
        write(meta.len() + 1);
        assert_eq!(judged(&room, &track, &with(&track, json!({"bpm": 60.0}))).reason, CHANGED);
    }

    #[test]
    fn canceling_ends_codex_and_keeps_the_local_result() {
        let room = Room::new();
        let a = room.analyzed(&song(1));
        room.journal(&[edit(&a, &with(&a, json!({"key": "7A", "bpm": 60.0})))]);
        let place = room.place(&format!("{LOGIN} sleep 30 & echo $! > pid; wait"));
        let cancel = AtomicBool::new(false);
        let mut seen = vec![];
        thread::scope(|scope| {
            scope.spawn(|| {
                while room.read("pid").trim().is_empty() { thread::sleep(Duration::from_millis(10)) }
                cancel.store(true, Ordering::Relaxed);
            });
            run(&place, Reach::All, &cancel, &mut |report| { seen.push(report); Ok(()) }).unwrap();
        });
        assert_eq!(seen.iter().map(|report| report.stage).collect::<Vec<_>>(), ["local", "astra", "canceled"]);
        let last = seen.pop().unwrap();
        assert!(last.issue.is_none() && last.tracks[0].local.is_some());
        thread::sleep(Duration::from_millis(100));
        assert_ne!(unsafe { kill(room.read("pid").trim().parse().unwrap(), 0) }, 0);
        assert!(!room.0.join("Data").read_dir().unwrap().any(|f| f.unwrap().file_name().to_string_lossy().ends_with(".tmp")));
    }

    #[test]
    fn answers_must_cover_exactly_the_edited_fields() {
        let sent: [(usize, &[&'static str], Option<&Song>); 3] = [(1, &["key"], None), (2, &["bpm", "grid"], None), (3, &["key"], None)];
        let ok = |rows: V| accept(&response(rows), &sent).into_keys().collect::<Vec<_>>();
        assert_eq!(ok(json!([answer(1, &["key"], "agrees"), answer(2, &["grid", "bpm"], "unsure"), answer(9, &["key"], "agrees")])), [1, 2]);
        assert_eq!(ok(json!([answer(1, &["key"], "agrees"), answer(1, &["key"], "unsure"), answer(2, &["bpm", "bpm"], "agrees")])), [0usize; 0]);
        assert_eq!(ok(json!([answer(1, &["key"], "none"), answer(3, &["key", "genre"], "agrees")])), [0usize; 0]);
        assert!(accept(r#"{"r":[],"extra":1}"#, &sent).is_empty());
        let mut long = answer(1, &["key"], "agrees");
        long["fields"][0]["reason"] = json!("a\n\u{7}b ".repeat(400));
        let text = accept(&response(json!([long])), &sent)[&1].reason.clone();
        assert!(text.chars().count() == 240 && !text.contains('\n'));
    }

    #[test]
    fn acapella_skips_automatic_timing_review_only() {
        let room = Room::new();
        let data = room.0.join("Data");
        let a = with(&song(1), json!({"title": "Song (Acapella)"}));
        let b = with(&a, json!({"first": 0.003, "bpm": 122.0, "hot": {"C": 31.0}}));
        room.journal(&[edit(&a, &b)]);
        assert!(plan(&data, Letters::ZK).unwrap().jobs.is_empty());
        let save = |quiet: bool| fs::write(data.join("analysis/results.json"),
            json!({"schema": 1, "results": [{"original": a, "proposed": b, "quiet": quiet}]}).to_string()).unwrap();
        save(true);
        assert!(plan(&data, Letters::ZK).unwrap().jobs.is_empty());
        save(false);
        assert!(plan(&data, Letters::ZK).unwrap().jobs[0].fresh);
        fs::remove_file(data.join("analysis/results.json")).unwrap();
        room.journal(&[edit(&a, &with(&a, json!({"key": "8A"})))]);
        let metadata = plan(&data, Letters::ZK).unwrap().jobs.pop().unwrap().state().unwrap();
        room.journal(&[edit(&a, &with(&b, json!({"key": "8A"})))]);
        let job = plan(&data, Letters::ZK).unwrap().jobs.pop().unwrap();
        assert_eq!(job.edited, ["key"]);
        assert_eq!(job.state().unwrap(), metadata);
        assert_eq!(job.before.first, job.after.first);
        assert!(!job.cues() && job.hand().is_none());
        queue(&room, &[&a]);
        let requested = plan(&data, Letters::ZK).unwrap().jobs.pop().unwrap();
        assert!(requested.asked && requested.cues());
    }

    fn queue(room: &Room, songs: &[&V]) {
        let rows: Vec<V> = songs.iter().map(|song| json!({"id": song["id"], "uuid": song["uuid"], "stamp": song["stamp"]})).collect();
        fs::write(room.0.join("Data/review-queue.json"), json!({"version": 1, "tracks": rows}).to_string()).unwrap();
    }

    fn briefed(tracks: V) -> String {
        let keep = "for a in \"$@\"; do case \"$a\" in model_instructions_file=*) f=${a#*=\\\"}; cp \"${f%\\\"}\" brief;; esac; done;";
        reply(tracks).replacen(LOGIN, &format!("{LOGIN} {keep}"), 1)
    }

    #[test]
    fn queue_keeps_the_first_live_request_and_order_across_changed_stamps() {
        let room = Room::new();
        let (a, b) = (song(1), song(2));
        let data = room.0.join("Data");
        fs::write(data.join("catalog.json"), json!({"tracks":[a,b]}).to_string()).unwrap();
        let requests = [with(&b, json!({"uuid":"old"})), with(&b, json!({"auto":true})),
            a, with(&b, json!({"stamp":"later","auto":false}))];
        fs::write(data.join("review-queue.json"), json!({"version":1,"tracks":requests}).to_string()).unwrap();
        let plan = plan(&data, Letters::ZK).unwrap();
        assert_eq!(plan.jobs.iter().map(|job| (job.after.id.as_str(), job.auto)).collect::<Vec<_>>(),
            [("2", true), ("1", false)]);
    }

    #[test]
    fn a_queued_track_is_checked_as_it_stands() {
        let room = Room::new();
        let (a, b) = (room.analyzed(&song(1)), with(&room.analyzed(&song(2)), json!({"protected": true})));
        let late = with(&room.analyzed(&song(3)), json!({"first": 0.03}));
        let bare = with(&room.analyzed(&song(4)), json!({"hot": {}, "memory": [], "pinkHot": [], "pinkMemory": []}));
        room.journal(&[edit(&a, &a), edit(&b, &b), edit(&late, &late), edit(&bare, &bare)]);
        fs::remove_file(room.0.join("Data/changes.json")).unwrap();
        let fields = ["bpm", "grid", "cues"];
        let place = room.place(&briefed(json!([answer(1, &fields, "agrees"), answer(2, &fields, "unsure"), answer(3, &fields, "agrees")])));
        assert!(status(&place).unwrap().tracks.is_empty());
        queue(&room, &[&late, &a, &b, &bare]);
        let before = status(&place).unwrap();
        assert_eq!(before.tracks.iter().map(|row| (row.id.as_str(), row.queued, row.waiting)).collect::<Vec<_>>(),
            [("3", true, true), ("1", true, true), ("2", true, false), ("4", true, true)]);
        let last = runs(&place).pop().unwrap();
        let local = |n: usize| last.tracks[n].local.as_ref().unwrap();
        assert_eq!((last.stage, last.send, last.protected, last.other), ("done", 0, 1, 0));
        assert!(local(0).verdict == Verdict::Disagrees && local(0).reason == "The grid is 29.8 ms late against the attacks.", "{:?}", local(0));
        assert_eq!(local(1).fields.iter().map(|note| (note.field.as_str(), note.verdict)).collect::<Vec<_>>(),
            fields.map(|name| (name, Verdict::Agrees)));
        assert_eq!(local(1).fields[2].reason, "A, B, C, E match the local plan.");
        assert_eq!(local(3).fields[2].reason, "The local plan has A at bar 1.");
        let sent = room.read("sent");
        assert!(!sent.contains(SECRET) && !sent.contains(&*room.0.to_string_lossy()));
        assert_eq!(sent.lines().count(), 3);
        assert!(sent.lines().all(|row| {
            let fields: Vec<_> = row.split('|').collect();
            fields[0].ends_with(" asked") && fields[2] == "-" && (fields[3] == "-" || fields[3].split_whitespace().nth(6) == Some("-"))
        }));
        assert_eq!(room.read("brief"), wire::brief(None));
        assert_eq!((runs(&place).last().unwrap().send, room.read("calls").lines().count()), (0, 1));
        queue(&room, &[&b]);
        let left = runs(&place).pop().unwrap();
        assert!(left.tracks.len() == 1 && left.tracks[0].astra.is_none() && Store::load(&place.data).len() == 1);
    }

    #[test]
    fn a_queued_edit_gets_the_whole_check_and_keeps_its_own_review() {
        let room = Room::new();
        let a = room.analyzed(&song(1));
        room.journal(&[edit(&a, &with(&a, json!({"key": "8A"})))]);
        let place = room.place(&briefed(json!([answer(1, &["key"], "agrees")])));
        assert_eq!(runs(&place).pop().unwrap().tracks[0].astra.as_ref().unwrap().fields.len(), 1);
        assert_eq!(room.read("brief"), wire::brief(None));
        assert!(!room.read("sent").contains("asked"));
        queue(&room, &[&a]);
        let place = room.place(&briefed(json!([answer(1, &["bpm", "grid", "cues", "key"], "unsure")])));
        let asked = status(&place).unwrap();
        assert!(asked.tracks.len() == 1 && asked.tracks[0].queued && asked.tracks[0].local.is_none() && asked.send == 1);
        assert_eq!(runs(&place).pop().unwrap().tracks[0].astra.as_ref().unwrap().fields.len(), 4);
        assert!(room.read("sent").split('|').nth(2).unwrap().starts_with('{'));
        fs::remove_file(room.0.join("Data/review-queue.json")).unwrap();
        let back = status(&place).unwrap();
        assert!(back.send == 0 && !back.tracks[0].stale && back.tracks[0].astra.as_ref().unwrap().fields.len() == 1);
    }

    #[test]
    fn a_count_from_the_range_is_right_by_definition() {
        let room = Room::new();
        let a = room.analyzed(&song(1));
        let b = with(&a, json!({"bpm": 60.0}));
        room.journal(&[edit(&a, &b)]);
        let sent = |place: &Place| {
            runs(place);
            (room.read("brief"), room.read("sent").split('|').nth(3).unwrap().to_string())
        };
        let place = room.place(&briefed(json!([answer(1, &["bpm", "grid", "cues"], "agrees")])));
        let (brief, local) = sent(&place);
        assert!(brief.contains("With range") && !local.contains(" range ") && local.starts_with("120 "));
        let folder = room.0.join("Data/analysis/proof");
        fs::create_dir_all(&folder).unwrap();
        let file = fs::metadata(a["path"].as_str().unwrap()).unwrap();
        fs::write(folder.join("1.json"), json!({"id": "1", "uuid": a["uuid"], "file": [file.len(), file.mtime(), file.mtime_nsec()],
            "plan": {"first": [1, 6000., 0.], "beats": 240, "tempo_decision": {"fit": 3, "alternatives": [[60., 0.1]], "range": [48., 95.]},
                "mode": {"hits": 300, "mad": 0.2}, "accent": {"margin": 0.6}, "eligible": true, "review": "", "cues": []}}).to_string()).unwrap();
        let _ = fs::remove_file(room.0.join("Data/reviews.json"));
        let c = with(&b, json!({"first": 0.01}));
        room.journal(&[edit(&a, &b), edit(&b, &c)]);
        let (brief, local) = sent(&place);
        assert!(brief.contains("With range") && local.ends_with(" range 48,95") && local.starts_with("= "));
    }

    #[test]
    fn new_cues_are_judged_beside_the_edits_of_the_same_track() {
        let room = Room::new();
        let a = room.analyzed(&song(1));
        let locked = with(&room.analyzed(&song(2)), json!({"protected": true}));
        let own = with(&a, json!({"key": "8A"}));
        let new = with(&own, json!({"hot": {"A": 0.0, "B": 32.0, "C": 64.0, "D": 128.0, "E": 160.0}}));
        room.journal(&[edit(&a, &own), edit(&locked, &locked)]);
        fs::create_dir_all(room.0.join("Data/analysis")).unwrap();
        let save = |rows: V| fs::write(room.0.join("Data/analysis/results.json"), json!({"schema": 1, "results": rows}).to_string()).unwrap();
        let gone = song(9);
        save(json!([{"original": own, "proposed": new, "notes": []}, {"original": locked, "proposed": locked}, {"original": gone, "proposed": gone}]));
        let place = room.place(&briefed(json!([answer(1, &["key"], "agrees"), answer(2, &["bpm", "grid", "cues"], "agrees")])));
        let before = status(&place).unwrap();
        assert_eq!(before.tracks.iter().map(|row| (row.id.as_str(), row.fresh, row.queued, row.waiting)).collect::<Vec<_>>(), [("1", false, false, true), ("1", true, false, true)]);
        assert_ne!(before.tracks[0].mark, before.tracks[1].mark);
        let last = runs(&place).pop().unwrap();
        assert_eq!((last.stage, last.send), ("done", 0));
        assert_eq!(last.tracks.iter().map(|row| row.astra.as_ref().unwrap().fields.len()).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(last.tracks.iter().map(|row| &row.mark).collect::<Vec<_>>(), before.tracks.iter().map(|row| &row.mark).collect::<Vec<_>>());
        assert_eq!(room.read("brief"), wire::brief(None));
        let sent = room.read("sent");
        let rows: Vec<_> = sent.lines().collect();
        assert!(!rows[0].contains("proposed") && rows[1].contains(" proposed|"));
        let before: V = serde_json::from_str(rows[1].split('|').nth(2).unwrap()).unwrap();
        assert!(before["cues"]["hot"].is_object() && before["cues"]["hot"]["D"].is_null() && before["cues"]["hot"].get("D").is_some());
        assert_eq!((runs(&place).last().unwrap().send, room.read("calls").lines().count()), (0, 1));
        save(json!([]));
        assert!(runs(&place).pop().unwrap().tracks.len() == 1 && Store::load(&place.data).len() == 1);
        fs::write(room.0.join("Data/analysis/results.json"), "{\"schema\":1,\"resu").unwrap();
        assert_eq!(status(&place).unwrap().tracks.len(), 1);
    }

    #[test]
    fn only_doubtful_new_cues_go_when_asked_for_doubts() {
        let room = Room::new();
        let songs = [room.analyzed(&song(1)), room.analyzed(&song(2))];
        room.journal(&songs.iter().map(|song| edit(song, song)).collect::<Vec<_>>());
        fs::create_dir_all(room.0.join("Data/analysis")).unwrap();
        let rows: Vec<V> = songs.iter().zip([json!([]), json!(["Two methods disagree about the drops."])])
            .map(|(song, notes)| json!({"original": song, "proposed": with(song, json!({"first": 0.001})), "notes": notes})).collect();
        fs::write(room.0.join("Data/analysis/results.json"), json!({"schema": 1, "results": rows}).to_string()).unwrap();
        let place = room.place(&reply(json!([answer(1, &["bpm", "grid", "cues"], "unsure")])));
        let mut last = None;
        run(&place, Reach::Queued, &AtomicBool::new(false), &mut |report| { last = Some(report); Ok(()) }).unwrap();
        assert_eq!(last.unwrap().tracks.iter().map(|row| (row.id.clone(), row.waiting)).collect::<Vec<_>>(), [("1".into(), true), ("2".into(), false)]);
        assert!(!room.read("sent").contains("methods"));
    }

    #[test]
    fn a_damaged_or_foreign_queue_is_ignored() {
        let room = Room::new();
        let a = room.analyzed(&song(1));
        room.journal(&[edit(&a, &with(&a, json!({"rating": 3})))]);
        let place = room.place("exit 1");
        let file = room.0.join("Data/review-queue.json");
        for text in ["", "{\"version\":1,\"tra", "[]", "{\"version\":2,\"tracks\":[{\"id\":\"1\"}]}", "\u{0}\u{1}"] {
            fs::write(&file, text).unwrap();
            let report = status(&place).unwrap();
            assert!(report.tracks.is_empty() && report.other == 1, "{text}");
        }
        queue(&room, &[&with(&a, json!({"stamp": "r0"})), &with(&a, json!({"uuid": "x"})), &song(9), &a, &a]);
        let report = status(&place).unwrap();
        assert_eq!((report.tracks.len(), report.other), (1, 0));
    }

    #[test]
    fn a_grid_nudge_is_not_a_cue_edit() {
        let a = song(1);
        let shift = |v: f64| json!({"first": 0.003, "hot": {"A": v, "B": 32.0 + v, "C": 64.0 + v, "E": 160.0 + v},
            "memory": [v, 32.0 + v, 64.0 + v, 160.0 + v], "pinkMemory": [64.0 + v]});
        assert_eq!(job(&a, &with(&a, shift(0.003))).edited, ["grid"]);
        assert_eq!(job(&a, &with(&a, shift(0.0))).edited, ["grid"]);
        assert_eq!(job(&a, &with(&a, shift(1.0))).edited, ["grid", "cues"]);
    }

    #[test]
    fn hand_set_cues_and_grids_lead_the_check() {
        let room = Room::new();
        let base = room.analyzed(&with(&song(1), json!({"hot": {}, "memory": [], "pinkHot": [], "pinkMemory": []})));
        let step = |action: &str, a: &V, b: &V| { let mut row = edit(a, b); row["action"] = json!(action); row };
        let check = |steps: &[(&str, V)]| {
            let mut rows = vec![];
            let mut now = base.clone();
            for (action, change) in steps {
                let next = with(&now, change.clone());
                rows.push(step(action, &now, &next));
                now = next;
            }
            room.journal(&rows);
            let mut jobs = plan(&room.0.join("Data"), Letters::ZK).unwrap().jobs;
            let job = jobs.remove(0);
            let place = room.bare();
            let mut library = Library::of(&place);
            let evidence = library.find(&job.after).unwrap();
            let found = review(&job, &measure(&job, &evidence, "").ok_or("none"));
            (found, job.hand())
        };
        let hot = |b: f64, c: f64| json!({"hot": {"A": (b - 16.) * 2., "B": b * 2., "C": c * 2., "D": 128.0, "E": 160.0, "F": 96.0}});
        let (found, hand) = check(&[("Set C", hot(32., 48.))]);
        assert_eq!((found.verdict, found.reason.as_str()), (Verdict::Agrees, "A, B, D, E follow your C."));
        assert_eq!(hand.unwrap(), json!({"grid": false, "cues": [["C", 49.0]], "replaced": []}));
        let (found, _) = check(&[("Set C", hot(20., 36.))]);
        assert_eq!((found.verdict, found.reason.as_str()), (Verdict::Unsure, "Counted from your C, B belongs at bar 17."));
        let (found, hand) = check(&[("Set C", hot(0., 16.)), ("Set B", hot(20., 16.)), ("Set C", hot(20., 40.))]);
        assert_eq!((found.verdict, found.reason.as_str()), (Verdict::Unsure, "Counted from your B and C, E belongs at bar 89."));
        assert_eq!(hand.unwrap(), json!({"grid": false, "cues": [["B", 21.0], ["C", 41.0]], "replaced": [["C", 17.0]]}));
        let (found, hand) = check(&[("Align beat", json!({"first": 0.1})), ("Align beat", json!({"first": 0.127}))]);
        assert_eq!((found.verdict, found.reason.as_str()), (Verdict::Agrees, "Your beats are a quarter beat after the local ones, within 1.8 ms."));
        assert_eq!(hand.unwrap(), json!({"grid": true, "cues": [], "replaced": []}));
        let (found, _) = check(&[("Align beat", json!({"first": 0.06}))]);
        assert_eq!((found.verdict, found.reason.as_str()), (Verdict::Disagrees, "Your grid is 59.8 ms late against the attacks."));
        let (found, _) = check(&[("Change BPM", json!({"bpm": 60.0}))]);
        assert_eq!((found.verdict, found.reason.as_str()), (Verdict::Agrees, "Your count is half time of the local 120 BPM."));
    }
    fn relettered(song: &V, own: Letters) -> V {
        let turn = Letters::ZK.turn(own);
        let hot: BTreeMap<String, V> = song["hot"].as_object().unwrap().iter().map(|(name, at)| (spoken(name, turn), at.clone())).collect();
        let pink: Vec<String> = song["pinkHot"].as_array().unwrap().iter().map(|name| spoken(name.as_str().unwrap(), turn)).collect();
        with(song, json!({"hot": hot, "pinkHot": pink}))
    }

    fn both() -> [Letters; 2] {
        [Letters::ZK, quiet::letters(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../Profiles/LINEAR.json"))]
    }

    #[test]
    fn both_letterings_get_the_same_opinions() {
        let room = Room::new();
        let full = json!({"hot": {"A": 0.0, "B": 32.0, "C": 64.0, "F": 192.0, "D": 224.0, "E": 256.0}, "memory": [0.0, 32.0, 64.0, 192.0, 224.0, 256.0], "duration": 400.0});
        let base = room.analyzed(&with(&song(1), full));
        let hot = |changes: V| { let mut hot = base["hot"].clone(); hot.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone()); json!({"hot": hot}) };
        let stories = [("Set D", json!({"D": 216.0})), ("Set E", json!({"E": 260.0, "D": 228.0})), ("Set F", json!({"F": 176.0})), ("Set C", json!({"C": 72.0})), ("Set E", json!({"E": 288.0}))];
        for (action, moved) in &stories {
            let now = with(&base, hot(moved.clone()));
            let mut seen = vec![];
            for own in both() {
                let mut row = edit(&relettered(&base, own), &relettered(&now, own));
                let action = spoken(action, Letters::ZK.turn(own));
                row["action"] = json!(action);
                room.journal(&[row]);
                for chosen in both() {
                    let mut jobs = plan(&room.0.join("Data"), chosen).unwrap().jobs;
                    let job = jobs.remove(0);
                    assert_eq!(job.letters, own, "{action}");
                    let place = room.bare();
                    let mut library = Library::of(&place);
                    let evidence = library.find(&job.after).unwrap();
                    let found = review(&job, &measure(&job, &evidence, "").ok_or("none"));
                    let back = own.turn(Letters::ZK);
                    let hand = spoken(&job.hand().unwrap().to_string(), back);
                    let sheet = serde_json::to_value(&measure(&job, &evidence, "")).unwrap();
                    let cues = sheet["cues"]["hot"].as_object().map(|cues| cues.iter().map(|(name, bar)| (spoken(name, back), bar.clone())).collect::<BTreeMap<_, _>>());
                    seen.push((found.verdict, spoken(&found.reason, back), found.fields.iter().map(|note| spoken(&note.reason, back)).collect::<Vec<_>>(), hand, cues));
                }
            }
            assert!(seen.windows(2).all(|pair| pair[0] == pair[1]), "{seen:?}");
        }
    }

    #[test]
    fn a_new_lettering_is_compared_in_one_lettering() {
        let room = Room::new();
        let [_, linear] = both();
        let old = room.analyzed(&with(&song(1), json!({"hot": {"A": 0.0, "B": 32.0, "C": 64.0, "F": 192.0, "D": 224.0, "E": 256.0}, "duration": 400.0})));
        room.journal(&[edit(&old, &relettered(&old, linear))]);
        assert!(plan(&room.0.join("Data"), linear).unwrap().jobs.iter().all(|job| !job.edited.contains(&"cues")));
        let moved = with(&old, json!({"hot": {"A": 0.0, "B": 32.0, "C": 64.0, "F": 208.0, "D": 240.0, "E": 272.0}}));
        room.journal(&[edit(&old, &relettered(&moved, linear))]);
        let job = plan(&room.0.join("Data"), linear).unwrap().jobs.remove(0);
        assert_eq!((job.letters, json!(job.before.hot), job.edited.contains(&"cues")), (linear, relettered(&old, linear)["hot"].clone(), true));
    }

    #[test]
    fn codex_reads_the_conventions_in_the_letters_of_the_track() {
        let room = Room::new();
        let [zk, linear] = both();
        let full = json!({"hot": {"A": 0.0, "B": 32.0, "C": 64.0, "F": 192.0, "D": 224.0, "E": 256.0}, "duration": 400.0});
        let songs = [room.analyzed(&with(&song(1), full.clone())), room.analyzed(&with(&song(2), full))];
        let rows = |second: Letters| -> Vec<V> {
            [(&songs[0], zk), (&songs[1], second)].map(|(song, own)| {
                let next = with(song, json!({"hot": {"A": 0.0, "B": 32.0, "C": 64.0, "F": 200.0, "D": 232.0, "E": 264.0}}));
                edit(&relettered(song, own), &relettered(&next, own))
            }).into()
        };
        let script = |count: usize| {
            let rows: Vec<V> = (1..=count).map(|n| answer(n, &["cues"], "agrees")).collect();
            briefed(json!(rows)).replace("cat > sent;", "n=$(grep -c . calls); cat > sent$n; cp brief brief$n;")
        };
        room.journal(&rows(zk));
        let place = Place { letters: linear, ..room.place(&script(2)) };
        assert_eq!(runs(&place).pop().unwrap().stage, "done");
        assert_eq!((room.read("calls").lines().count(), place.rules(zk)), (1, None));
        let _ = fs::remove_file(room.0.join("Data/reviews.json"));
        room.journal(&rows(linear));
        let place = Place { letters: linear, ..room.place(&script(1)) };
        assert_eq!(runs(&place).pop().unwrap().stage, "done");
        assert_eq!(room.read("calls").lines().count(), 3);
        let hot = |name: &str| room.read(name).split('|').nth(1).unwrap().split_whitespace().nth(4).unwrap().split(';').next().unwrap().to_string();
        assert_eq!((hot("sent2").as_str(), hot("sent3").as_str()), ("A1,B17,C33,D117,E133,F101", "A1,B17,C33,D101,E117,F133"));
        assert_eq!((room.read("brief2"), room.read("brief3")), (wire::brief(None), wire::brief(place.rules(linear).as_deref())));
        let rules = place.rules(linear).unwrap();
        assert!(rules.contains("C first drop, F last.") && rules.contains("E 16 and D 32 before F") && rules.contains("Ignore personal G."), "{rules}");
        assert_eq!(spoken(&rules, linear.turn(zk)), wire::DEFAULT);
    }
}
