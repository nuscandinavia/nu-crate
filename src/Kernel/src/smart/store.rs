use super::library::{days, Library, Matcher, Shelf, Track, NO_DAY};
use super::rule::*;
use crate::journal::{exclusive, settled, BARRIER};
use crate::turns::{self, Ways};
use crate::unsaved;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{self, ErrorKind, Write};
use std::os::unix::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "smart-lists.json";
const STEPS: usize = 64;
const LIMIT: usize = 128;
const ROOT: &str = "root";
const SMART: i64 = 4;
const PART: &str = "smart";

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Face {
    name: String,
    parent: String,
    rule: String,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Sent {
    face: Option<Face>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Local {
    id: String,
    #[serde(flatten)]
    face: Face,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<usize>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    gone: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<Face>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sent: Option<Sent>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    lists: Vec<Local>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    last: Vec<Local>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    New,
    Changed,
    Deleted,
    Written,
    Both,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            State::New => "new",
            State::Changed => "changed",
            State::Deleted => "deleted",
            State::Written => "written",
            State::Both => "both",
        }
    }
}

type Mark = (u64, u64, i64, i64);
type Step = Vec<(String, Option<Local>)>;

struct Held {
    matcher: Matcher,
    rule: String,
    members: Vec<u32>,
    drawn: bool,
}

#[derive(Default)]
pub struct Smart {
    folder: Option<PathBuf>,
    saves: bool,
    library: Library,
    locals: Vec<Local>,
    last: Vec<Local>,
    past: Vec<Step>,
    future: Vec<Step>,
    held: HashMap<String, Held>,
    today: i32,
    mark: Option<Mark>,
    blocked: bool,
    note: Option<String>,
    reply: Vec<u8>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Edit {
    id: String,
    title: Option<String>,
    artist: Option<String>,
    genre: Option<String>,
    key: Option<String>,
    comment: Option<String>,
    label: Option<String>,
    released: Option<String>,
    rating: Option<i32>,
    color: Option<i32>,
    bpm: Option<f64>,
    album: Option<String>,
    album_artist: Option<String>,
    composer: Option<String>,
    remixer: Option<String>,
    subtitle: Option<String>,
    original_artist: Option<String>,
    year: Option<i32>,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Ask {
    State,
    Tracks,
    Words,
    Day { today: String },
    Edits { tracks: Vec<Edit> },
    Without { ids: Vec<String> },
    Tags { groups: Vec<(String, Vec<(u32, String)>)>, links: Vec<(String, Vec<u32>, Vec<u32>)> },
    Heard { plays: HashMap<String, i32> },
    Host { rows: Value },
    Open { id: String },
    Count { draft: Draft, #[serde(default)] id: Option<String> },
    Save { draft: Draft, #[serde(default)] id: Option<String>, #[serde(default)] parent: Option<String> },
    Rename { id: String, name: String },
    Move { id: String, parent: String },
    Shift { id: String, by: i64 },
    Copy { id: String },
    Delete { id: String },
    Undo,
    Redo,
    Keep { id: String, mine: bool },
    Changes,
    Plan { #[serde(default)] ids: Option<Vec<String>> },
    Sent { ids: Vec<String>, #[serde(default)] turn: Option<String> },
    Restored,
    Rewind(Ways),
}

fn mark(path: &Path) -> Option<Mark> {
    let info = std::fs::metadata(path).ok()?;
    Some((info.ino(), info.len(), info.mtime(), info.mtime_nsec()))
}

fn aside(path: &Path) -> io::Result<()> {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
    let free = (0..1000)
        .map(|n| path.with_file_name(if n == 0 { format!("smart-lists.damaged-{seconds}.json") } else { format!("smart-lists.damaged-{seconds}-{n}.json") }))
        .find(|kept| !kept.exists())
        .ok_or(ErrorKind::AlreadyExists)?;
    std::fs::rename(path, free)
}

fn same_rule(a: &str, b: &str) -> bool {
    a == b || match (Rule::parse(a), Rule::parse(b)) {
        (Some(a), Some(b)) => a.all() == b.all() && a.parts == b.parts,
        _ => false,
    }
}

fn same(a: &Face, b: &Face) -> bool {
    a.name == b.name && a.parent == b.parent && same_rule(&a.rule, &b.rule)
}

fn face(shelf: &Shelf) -> Face {
    Face { name: shelf.name.clone(), parent: shelf.parent.clone(), rule: shelf.rule.clone() }
}

impl Smart {
    fn open(folder: Option<PathBuf>, saves: bool, today: i32) -> Self {
        let mut smart = Self { saves: saves && folder.is_some(), today, ..Self::default() };
        if let Some(folder) = &folder {
            if let Some(library) = std::fs::read(folder.join("smart.json")).ok().and_then(|bytes| Library::read(&bytes)) {
                smart.library = library;
            }
        }
        smart.folder = folder;
        smart.refresh();
        smart.settle(false);
        smart
    }

    fn path(&self) -> Option<PathBuf> {
        self.folder.as_ref().map(|f| f.join(FILE))
    }

    fn refresh(&mut self) {
        let Some(path) = self.path() else { return };
        let now = mark(&path);
        if now.is_none() || now == self.mark || self.blocked {
            return;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            self.blocked = true;
            self.note = Some(unsaved::shut("Your intelligent playlists"));
            return;
        };
        match serde_json::from_slice::<Saved>(&bytes) {
            Ok(saved) if saved.version == 1 => {
                (self.locals, self.last) = (saved.lists, saved.last);
                self.mark = now;
            }
            Ok(_) => {
                self.blocked = true;
                self.note = Some("A newer NU CRATE saved the intelligent playlists. Update NU CRATE to change them.".into());
            }
            Err(_) if serde_json::from_slice::<Value>(&bytes).is_ok_and(|v| v["version"].as_u64().is_some_and(|n| n > 1)) => {
                self.blocked = true;
                self.note = Some("A newer NU CRATE saved the intelligent playlists. Update NU CRATE to change them.".into());
            }
            Err(_) if !self.saves => self.note = Some("Your intelligent playlists are damaged.".into()),
            Err(_) => match aside(&path) {
                Ok(()) => {
                    self.mark = None;
                    self.note = Some("The list of intelligent playlists was damaged. Changes that are not in Rekordbox are gone from the list. The old file is kept in the data folder.".into());
                }
                Err(_) => {
                    self.blocked = true;
                    self.note = Some(unsaved::broken("intelligent playlists"));
                }
            },
        }
    }

    fn save(&mut self) -> io::Result<()> {
        let Some(path) = self.path().filter(|_| self.saves) else { return Ok(()) };
        if self.blocked {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let bytes = serde_json::to_vec(&Saved { version: 1, lists: self.locals.clone(), last: self.last.clone() })?;
        let draft = path.with_file_name(format!(".smart-lists-{}", std::process::id()));
        let written = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&draft)
            .and_then(|mut file| {
                file.write_all(&bytes)?;
                settled(&file, BARRIER)
            })
            .and_then(|()| std::fs::rename(&draft, &path));
        if written.is_err() {
            let _ = std::fs::remove_file(&draft);
        }
        written?;
        self.mark = mark(&path);
        Ok(())
    }

    fn change(&mut self, remember: bool, edit: impl FnOnce(&mut Self) -> Result<Value, String>) -> Result<Value, String> {
        let _lock = self.path().as_deref().filter(|_| self.saves).map(exclusive).transpose()
            .map_err(|error| unsaved::failed("The change", None, &error))?;
        self.refresh();
        let (before, last) = (self.locals.clone(), self.last.clone());
        let answer = match edit(self) {
            Ok(answer) => answer,
            Err(why) => {
                (self.locals, self.last) = (before, last);
                return Err(why);
            }
        };
        if self.locals == before && self.last == last {
            return Ok(answer);
        }
        if let Err(error) = self.save() {
            (self.locals, self.last) = (before, last);
            return Err(unsaved::failed("The intelligent playlist", self.note.as_deref().filter(|_| self.blocked), &error));
        }
        if remember {
            let old: HashMap<&str, &Local> = before.iter().map(|l| (l.id.as_str(), l)).collect();
            let new: HashMap<&str, &Local> = self.locals.iter().map(|l| (l.id.as_str(), l)).collect();
            let ids: BTreeSet<&str> = old.keys().chain(new.keys()).copied().filter(|id| old.get(id) != new.get(id)).collect();
            let step = ids.into_iter().map(|id| (id.to_owned(), old.get(id).map(|l| (*l).clone()))).collect();
            if self.past.len() == STEPS {
                self.past.remove(0);
            }
            self.past.push(step);
            self.future.clear();
        }
        self.evaluate();
        Ok(answer)
    }

    fn shelf(&self, id: &str) -> Option<&Shelf> {
        self.library.shelves.iter().find(|s| s.id == id)
    }

    fn smart_shelf(&self, id: &str) -> Option<&Shelf> {
        self.shelf(id).filter(|s| s.kind == SMART)
    }

    fn local(&self, id: &str) -> Option<&Local> {
        self.locals.iter().find(|l| l.id == id)
    }

    fn current(&self, id: &str) -> Option<Face> {
        match self.local(id) {
            Some(local) if local.gone => None,
            Some(local) => Some(local.face.clone()),
            None => self.smart_shelf(id).map(face),
        }
    }

    fn settle(&mut self, fresh: bool) {
        let mut locals = std::mem::take(&mut self.locals);
        let before = locals.clone();
        locals.retain_mut(|local| {
            let there = self.smart_shelf(&local.id).map(face);
            let matches = |a: &Option<Face>, b: &Option<Face>| match (a, b) {
                (Some(a), Some(b)) => same(a, b),
                (None, None) => true,
                _ => false,
            };
            if self.library.shelves.is_empty() {
                return true;
            }
            if let Some(Sent { face: sent }) = local.sent.clone() {
                if !matches(&there, &local.base) || matches(&sent, &local.base) && fresh {
                    let mine = (!local.gone).then(|| local.face.clone());
                    if matches(&sent, &mine) && matches(&there, &sent) {
                        return false;
                    }
                    local.base = sent;
                    local.sent = None;
                } else if fresh {
                    local.sent = None;
                } else {
                    return true;
                }
            }
            match &there {
                None => !local.gone,
                Some(there) => local.gone || !same(there, &local.face) || local.place.is_some_and(|_| local.base.as_ref().is_some_and(|b| same(b, there))),
            }
        });
        self.locals = locals;
        if self.locals != before && self.saves {
            let _ = self.save();
        }
        self.evaluate();
    }

    fn state(&self, local: &Local) -> State {
        let mine = (!local.gone).then_some(&local.face);
        if let Some(Sent { face: sent }) = &local.sent {
            return match (sent, mine) {
                (a, b) if a.as_ref() == b => State::Written,
                (_, None) => State::Deleted,
                (None, _) => State::New,
                _ => State::Changed,
            };
        }
        let there = self.smart_shelf(&local.id).map(face);
        match (&local.base, &there) {
            (None, None) => State::New,
            (Some(base), Some(there)) if same(base, there) => if local.gone { State::Deleted } else { State::Changed },
            _ => State::Both,
        }
    }

    fn tree(&self) -> Vec<(String, usize)> {
        let folders: HashSet<&str> = self.library.shelves.iter().filter(|s| s.kind == 1).map(|s| s.id.as_str()).collect();
        let locals: HashMap<&str, &Local> = self.locals.iter().map(|l| (l.id.as_str(), l)).collect();
        let home = |parent: &str| if folders.contains(parent) { parent.to_owned() } else { ROOT.to_owned() };
        let mut order = Vec::new();
        let mut inside: HashMap<String, Vec<String>> = HashMap::new();
        for shelf in &self.library.shelves {
            if locals.get(shelf.id.as_str()).is_some_and(|l| l.gone || l.place.is_some()) {
                continue;
            }
            if !inside.contains_key(&shelf.parent) {
                order.push(shelf.parent.clone());
            }
            inside.entry(shelf.parent.clone()).or_default().push(shelf.id.clone());
        }
        let mut placed: Vec<&Local> = self.locals.iter().filter(|l| !l.gone && l.place.is_some()).collect();
        placed.sort_by_key(|l| l.place);
        for local in placed {
            let parent = home(&local.face.parent);
            if !inside.contains_key(&parent) {
                order.push(parent.clone());
            }
            let list = inside.entry(parent).or_default();
            list.insert(local.place.unwrap_or(usize::MAX).min(list.len()), local.id.clone());
        }
        order.into_iter().flat_map(|parent| inside.remove(&parent).unwrap_or_default().into_iter().enumerate().map(|(i, id)| (id, i)).collect::<Vec<_>>()).collect()
    }

    fn parent(&self, id: &str) -> String {
        match self.current(id) {
            Some(face) if face.parent == ROOT || self.shelf(&face.parent).is_some_and(|s| s.kind == 1) => face.parent,
            Some(_) => ROOT.to_owned(),
            None => self.shelf(id).map_or_else(|| ROOT.to_owned(), |s| s.parent.clone()),
        }
    }

    fn resolved_tree(&self) -> impl Iterator<Item = (String, usize, Option<&str>, &str)> {
        let mut shelves = HashMap::with_capacity(self.library.shelves.len());
        for s in &self.library.shelves { shelves.entry(s.id.as_str()).or_insert(s); }
        let mut locals = HashMap::with_capacity(self.locals.len());
        for l in &self.locals { locals.entry(l.id.as_str()).or_insert(l); }
        self.tree().into_iter().map(move |(id, at)| {
            let shelf = shelves.get(id.as_str());
            let smart = match locals.get(id.as_str()) {
                Some(l) => (!l.gone).then_some((l.face.name.as_str(), l.face.parent.as_str())),
                None => shelf.filter(|s| s.kind == SMART).map(|s| (s.name.as_str(), s.parent.as_str())),
            };
            let parent = match smart {
                Some((_, p)) if p == ROOT || shelves.get(p).is_some_and(|s| s.kind == 1) => p,
                Some(_) => ROOT,
                None => shelf.map_or(ROOT, |s| s.parent.as_str()),
            };
            (id, at, smart.map(|(name, _)| name), parent)
        })
    }

    fn siblings(&self, parent: &str) -> Vec<String> {
        self.resolved_tree().filter_map(|(id, _, _, p)| (p == parent).then_some(id)).collect()
    }

    fn place(&mut self, id: &str, parent: &str, at: usize) {
        let mut left = self.siblings(&self.parent(id));
        left.retain(|other| other != id);
        let mut list = self.siblings(parent);
        list.retain(|other| other != id);
        list.insert(at.min(list.len()), id.to_owned());
        if let Some(local) = self.locals.iter_mut().find(|l| l.id == id) {
            parent.clone_into(&mut local.face.parent);
            local.place = Some(at);
        }
        self.number(&left);
        self.number(&list);
    }

    fn number(&mut self, list: &[String]) {
        let places: HashMap<&str, usize> = list.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect();
        for local in self.locals.iter_mut().filter(|l| l.place.is_some() && !l.gone) {
            if let Some(&at) = places.get(local.id.as_str()) {
                local.place = Some(at);
            }
        }
    }

    fn evaluate(&mut self) {
        let mut wanted: HashMap<String, String> = self.library.shelves.iter().filter(|s| s.kind == SMART).map(|s| (s.id.clone(), s.rule.clone())).collect();
        for local in &self.locals {
            if local.gone { wanted.remove(&local.id); } else { wanted.insert(local.id.clone(), local.face.rule.clone()); }
        }
        self.held.retain(|id, held| wanted.get(id) == Some(&held.rule));
        let missing: Vec<(String, String)> = wanted.into_iter().filter(|(id, _)| !self.held.contains_key(id)).collect();
        if missing.is_empty() {
            return;
        }
        let (library, today) = (&self.library, self.today);
        let cores = if missing.len() < 4 { 1 } else { std::thread::available_parallelism().map_or(2, usize::from).min(4) };
        let found: Vec<(String, Held)> = std::thread::scope(|scope| {
            let share = missing.len().div_ceil(cores);
            let work = |part: &[(String, String)]| -> Vec<(String, Held)> {
                part.iter().map(|(id, rule)| {
                    let matcher = Matcher::new(Rule::parse(rule).as_ref(), today);
                    let members = library.members(&matcher);
                    (id.clone(), Held { matcher, rule: rule.clone(), members, drawn: false })
                }).collect()
            };
            if cores == 1 {
                return work(&missing);
            }
            let hands: Vec<_> = missing.chunks(share).map(|part| scope.spawn(move || work(part))).collect();
            hands.into_iter().flat_map(|hand| hand.join().unwrap_or_default()).collect()
        });
        self.held.extend(found);
    }

    fn day(&mut self, today: i32) {
        if self.today != today {
            self.today = today;
            self.held.retain(|_, held| !held.matcher.dated);
            self.evaluate();
        }
    }

    fn edits(&mut self, edits: Vec<Edit>) -> usize {
        let library = &mut self.library;
        let mut touched = Vec::new();
        for edit in edits {
            let Some(&at) = library.places.get(&edit.id) else { continue };
            let base = library.base.get(&at).cloned().unwrap_or_else(|| library.tracks[at as usize].clone());
            let mut next: Track = base.clone();
            for (column, text) in [(NAME, &edit.title), (ARTIST, &edit.artist), (GENRE, &edit.genre), (KEY, &edit.key),
                                   (COMMENTS, &edit.comment), (LABEL, &edit.label), (ALBUM, &edit.album), (ALBUM_ARTIST, &edit.album_artist),
                                   (PRODUCER, &edit.composer), (REMIXED_BY, &edit.remixer), (MIX_NAME, &edit.subtitle),
                                   (ORIGINAL_ARTIST, &edit.original_artist)] {
                if let Some(text) = text {
                    next.texts[column] = library.word(text);
                }
            }
            if let Some(text) = &edit.released { next.dates[RELEASED] = days(text).unwrap_or(NO_DAY); }
            if let Some(stars) = edit.rating { next.numbers[RATING] = stars; }
            if let Some(color) = edit.color { next.numbers[COLOR] = color; }
            if let Some(year) = edit.year { next.numbers[YEAR] = year; }
            if let Some(bpm) = edit.bpm { next.numbers[BPM] = (bpm * 100.0).round() as i32; }
            if next == base { library.base.remove(&at); } else { library.base.insert(at, base); }
            if library.tracks[at as usize] != next {
                library.tracks[at as usize] = next;
                touched.push(at);
            }
        }
        self.weigh(touched)
    }

    fn without(&mut self, ids: &[String]) -> usize {
        let library = &mut self.library;
        let mut gone = vec![false; if ids.is_empty() { 0 } else { library.ids.len() }];
        for at in ids.iter().filter_map(|id| library.places.get(id)) {
            gone[*at as usize] = true;
        }
        let was = std::mem::replace(&mut library.gone, gone);
        let hidden = |list: &[bool], at: usize| list.get(at) == Some(&true);
        let touched = (0..library.ids.len()).filter(|&at| hidden(&was, at) != hidden(&library.gone, at)).map(|at| at as u32).collect();
        self.weigh(touched)
    }

    fn heard(&mut self, plays: HashMap<String, i32>) -> usize {
        let library = &mut self.library;
        let new: HashMap<u32, i32> = plays.iter().filter_map(|(id, n)| Some((*library.places.get(id)?, *n))).collect();
        let old = std::mem::replace(&mut library.extra, new);
        let mut touched = Vec::new();
        for at in old.keys().chain(library.extra.keys()).copied().collect::<HashSet<u32>>() {
            let by = library.extra.get(&at).unwrap_or(&0) - old.get(&at).unwrap_or(&0);
            if by != 0 {
                library.tracks[at as usize].numbers[PLAYS] += by;
                if let Some(base) = library.base.get_mut(&at) {
                    base.numbers[PLAYS] += by;
                }
                touched.push(at);
            }
        }
        self.weigh(touched)
    }

    fn weigh(&mut self, mut touched: Vec<u32>) -> usize {
        touched.sort_unstable();
        touched.dedup();
        let mut changed = 0;
        for held in self.held.values_mut() {
            let now: Vec<bool> = touched.iter().map(|&at| self.library.holds(&held.matcher, at as usize)).collect();
            let was = |at: u32| held.members.binary_search(&at).is_ok();
            if touched.iter().zip(&now).all(|(&at, &now)| was(at) == now) {
                continue;
            }
            held.drawn = false;
            changed += 1;
            let moved: HashSet<u32> = touched.iter().copied().collect();
            held.members.retain(|at| !moved.contains(at));
            held.members.extend(touched.iter().zip(&now).filter(|(_, &now)| now).map(|(&at, _)| at));
            held.members.sort_unstable();
        }
        changed
    }

    fn fresh_id(&self) -> String {
        loop {
            let id = (RandomState::new().build_hasher().finish() >> 32) as u32;
            let text = id.to_string();
            if id > 1_000_000 && self.shelf(&text).is_none() && self.local(&text).is_none() && !self.library.taken.contains(&text) {
                return text;
            }
        }
    }

    fn room(&self) -> Result<(), String> {
        let ours = self.locals.iter().filter(|l| !l.gone && self.smart_shelf(&l.id).is_none()).count();
        let gone = self.locals.iter().filter(|l| l.gone && self.smart_shelf(&l.id).is_some()).count();
        let there = self.library.shelves.iter().filter(|s| s.kind == SMART).count();
        if there + ours - gone >= LIMIT { Err(format!("Rekordbox allows {LIMIT} intelligent playlists.")) } else { Ok(()) }
    }

    fn touch(&mut self, id: &str) -> Result<&mut Local, String> {
        if self.current(id).is_none() {
            return Err("This playlist is no longer there.".into());
        }
        if self.local(id).is_none() {
            let there = self.smart_shelf(id).map(face).ok_or("This playlist is no longer there.")?;
            self.locals.push(Local { id: id.to_owned(), face: there.clone(), place: None, gone: false, base: Some(there), sent: None });
        }
        self.locals.iter_mut().find(|l| l.id == id).ok_or_else(|| "This playlist is no longer there.".into())
    }

    fn tidy(&mut self) {
        let library = &self.library;
        self.locals.retain(|l| {
            l.gone || l.place.is_some() || l.sent.is_some() || match (&l.base, library.shelves.iter().find(|s| s.id == l.id)) {
                (Some(base), Some(there)) => *base != l.face || !same(base, &face(there)),
                _ => true,
            }
        });
    }

    fn add(&mut self, name: &str, parent: &str, at: usize, rule: impl FnOnce(&str) -> String) -> String {
        let id = self.fresh_id();
        let rule = rule(&id);
        self.locals.push(Local { id: id.clone(), face: Face { name: name.to_owned(), parent: parent.to_owned(), rule }, place: Some(usize::MAX), gone: false, base: None, sent: None });
        self.place(&id, parent, at);
        id
    }

    fn lines(&self, rule: &str) -> Vec<String> {
        let Some(rule) = Rule::parse(rule) else { return vec!["This rule cannot be read.".into()] };
        rule.conditions().enumerate().map(|(i, pairs)| {
            let row = Row::shown(pairs, i);
            let Some(property) = named(&row.property) else { return format!("Unknown rule “{}”", row.property) };
            let kind = property.kind;
            let word = |text: &str| match kind {
                Kind::Stars => format!("{text} {}", if text == "1" { "star" } else { "stars" }),
                Kind::Color => self.color(text),
                Kind::Tag => self.library.tags.iter().find(|t| int(&t.id) == int(text)).map_or_else(|| "a tag that is gone".to_owned(), |t| t.name.clone()),
                _ if text.is_empty() => "empty".to_owned(),
                _ => text.to_owned(),
            };
            let says = kind.says(row.operator);
            match row.operator {
                5 => format!("{} {says} {} to {}", property.label, word(&row.left), word(&row.right)),
                6 | 7 => format!("{} {says} {} {}{}", property.label, row.left, row.unit, if row.left == "1" { "" } else { "s" }),
                _ => format!("{} {says} {}", property.label, word(&row.left)),
            }
        }).collect()
    }

    fn color(&self, id: &str) -> String {
        if id == "0" {
            return "No color".into();
        }
        self.library.colors.iter().find(|c| c.0 == int(id)).map_or_else(|| id.to_owned(), |c| c.1.clone())
    }

    fn side(&self, id: &str, face: &Face) -> Value {
        let rule = Rule::parse(&face.rule);
        let members = self.held.get(id).filter(|h| h.rule == face.rule).map_or_else(
            || self.library.members(&Matcher::new(rule.as_ref(), self.today)).len(), |h| h.members.len());
        let parent = if face.parent == ROOT { "Top level".to_owned() } else { self.shelf(&face.parent).map_or_else(|| "Top level".to_owned(), |s| s.name.clone()) };
        json!({"name": face.name, "folder": parent, "all": rule.as_ref().is_none_or(Rule::all), "lines": self.lines(&face.rule), "tracks": members})
    }

    fn changes(&self) -> Value {
        let tree = self.tree();
        let at = |id: &str| tree.iter().position(|(other, _)| other == id).unwrap_or(usize::MAX);
        let mut locals: Vec<&Local> = self.locals.iter().filter(|l| self.state(l) != State::Written).collect();
        locals.sort_by_key(|l| at(&l.id));
        let rows: Vec<Value> = locals.into_iter().map(|local| {
            let there = self.smart_shelf(&local.id).map(face);
            let old = if self.state(local) == State::Both { there } else { local.base.clone() };
            let moved = local.place.is_some() && local.base.as_ref().is_some_and(|b| b.parent == local.face.parent);
            json!({"id": local.id, "state": self.state(local).word(), "moved": moved, "name": local.face.name,
                   "mine": (!local.gone).then(|| self.side(&local.id, &local.face)), "theirs": old.map(|f| self.side(&local.id, &f))})
        }).collect();
        json!({"changes": rows})
    }

    fn plan(&self, ids: Option<&[String]>) -> Result<Value, String> {
        let mut rows = Vec::new();
        for local in self.locals.iter().filter(|l| ids.is_none_or(|ids| ids.contains(&l.id))) {
            let act = match self.state(local) {
                State::Written => continue,
                State::Both => return Err(format!("Choose which version of “{}” to keep first.", local.face.name)),
                State::New => "add",
                State::Changed => "change",
                State::Deleted => "remove",
            };
            let base = local.sent.as_ref().map_or_else(|| local.base.clone(), |s| s.face.clone());
            rows.push(json!({"id": local.id, "act": act, "name": local.face.name, "parent": self.parent_of(local), "rule": local.face.rule,
                             "place": local.place, "base": base}));
        }
        if rows.is_empty() { Err("Rekordbox already has every intelligent playlist.".into()) } else { Ok(json!({"version": 1, "lists": rows})) }
    }

    fn parent_of(&self, local: &Local) -> String {
        if local.gone { local.face.parent.clone() } else { self.parent(&local.id) }
    }

    fn answer(&mut self, ask: Ask) -> Result<Value, String> {
        match ask {
            Ask::State => {
                let states: HashMap<&str, State> = self.locals.iter().map(|l| (l.id.as_str(), self.state(l))).collect();
                let lists: Vec<Value> = self.resolved_tree().map(|(id, at, name, parent)| {
                    json!({"id": id, "order": at, "name": name, "parent": parent, "state": states.get(id.as_str()).map(|s| s.word()),
                           "stale": self.held.get(&id).is_some_and(|h| !h.drawn)})
                }).collect();
                let waiting = states.values().filter(|&&s| s != State::Written).count();
                let gone: Vec<&str> = self.locals.iter().filter(|l| l.gone).map(|l| l.id.as_str()).collect();
                let clash = states.values().filter(|&&s| s == State::Both).count();
                Ok(json!({"lists": lists, "gone": gone, "waiting": waiting, "clash": clash, "note": self.note.take(), "ready": !self.library.shelves.is_empty()}))
            }
            Ask::Tracks => Ok(json!(self.library.ids)),
            Ask::Words => {
                let properties: Vec<Value> = PROPERTIES.iter().map(|p| json!({"name": p.name, "label": p.label, "kind": p.kind.word(),
                    "operators": p.kind.operators().iter().map(|&op| json!({"id": op, "label": p.kind.says(op)})).collect::<Vec<_>>()})).collect();
                let tags: Vec<Value> = self.library.tags.iter().map(|t| json!({"id": t.id, "name": t.name, "group": t.group, "gone": t.gone})).collect();
                let colors: Vec<Value> = std::iter::once((0, "No color".to_owned())).chain(self.library.colors.iter().cloned()).map(|(id, name)| json!({"id": id, "name": name})).collect();
                Ok(json!({"properties": properties, "tags": tags, "colors": colors, "keys": self.library.keys, "genres": self.library.words(GENRE)}))
            }
            Ask::Day { today } => {
                self.day(days(&today).ok_or("That is not a date.")?);
                Ok(Value::Null)
            }
            Ask::Edits { tracks } => {
                Ok(json!(self.edits(tracks)))
            }
            Ask::Without { ids } => Ok(json!(self.without(&ids))),
            Ask::Tags { groups, links } => {
                let touched = self.library.mark(&groups, &links);
                Ok(json!(self.weigh(touched)))
            }
            Ask::Heard { plays } => Ok(json!(self.heard(plays))),
            Ask::Host { rows } => {
                let touched = self.library.host(&rows.to_string());
                Ok(json!(self.weigh(touched)))
            }
            Ask::Open { id } => {
                let face = self.current(&id).ok_or("This playlist is no longer there.")?;
                let rule = Rule::parse(&face.rule).unwrap_or_else(|| Rule::new(&id, true));
                Ok(json!(Draft::of(&face.name, &rule)))
            }
            Ask::Count { draft, id } => {
                let old = id.and_then(|id| self.current(&id)).and_then(|f| Rule::parse(&f.rule));
                let missing = draft.missing(old.as_ref());
                let ready = Draft { rows: draft.rows.iter().enumerate().filter(|(i, _)| !missing.contains(i)).map(|(_, r)| r.clone()).collect(), ..draft };
                let count = self.library.members(&Matcher::new(Some(&ready.rule("0", old.as_ref())), self.today)).len();
                Ok(json!({"tracks": count, "missing": missing}))
            }
            Ask::Save { draft, id, parent } => {
                if draft.name.trim().is_empty() {
                    return Err("Give the playlist a name.".into());
                }
                let old = id.as_ref().and_then(|id| self.current(id)).and_then(|f| Rule::parse(&f.rule));
                if draft.rows.is_empty() || !draft.missing(old.as_ref()).is_empty() {
                    return Err("Fill in every rule first.".into());
                }
                let Some(id) = id else {
                    self.room()?;
                    let parent = parent.filter(|p| self.shelf(p).is_some_and(|s| s.kind == 1)).unwrap_or_else(|| ROOT.into());
                    return self.change(true, |smart| Ok(json!(smart.add(&draft.name, &parent, usize::MAX, |id| draft.rule(id, None).write()))));
                };
                self.change(true, |smart| {
                    let local = smart.touch(&id)?;
                    let old = Rule::parse(&local.face.rule);
                    let next = draft.rule(&id, old.as_ref());
                    if old.as_ref().is_none_or(|old| old.all() != next.all() || old.parts != next.parts) {
                        local.face.rule = next.write();
                    }
                    local.face.name.clone_from(&draft.name);
                    if let Some(base) = local.base.as_ref().filter(|b| same_rule(&b.rule, &local.face.rule)) {
                        local.face.rule.clone_from(&base.rule);
                    }
                    smart.tidy();
                    Ok(json!(id))
                })
            }
            Ask::Rename { id, name } => {
                if name.trim().is_empty() {
                    return Err("Give the playlist a name.".into());
                }
                self.change(true, |smart| {
                    smart.touch(&id)?.face.name = name;
                    smart.tidy();
                    Ok(Value::Null)
                })
            }
            Ask::Move { id, parent } => self.change(true, |smart| {
                smart.touch(&id)?;
                smart.place(&id, &parent, usize::MAX);
                smart.home(&id);
                Ok(Value::Null)
            }),
            Ask::Shift { id, by } => self.change(true, |smart| {
                smart.touch(&id)?;
                let parent = smart.parent(&id);
                let list = smart.siblings(&parent);
                let at = list.iter().position(|other| *other == id).unwrap_or(0) as i64;
                let to = (at + by).clamp(0, list.len() as i64 - 1);
                if to != at {
                    smart.place(&id, &parent, to as usize);
                    smart.home(&id);
                }
                smart.tidy();
                Ok(Value::Null)
            }),
            Ask::Copy { id } => {
                self.room()?;
                self.change(true, |smart| {
                    let face = smart.current(&id).ok_or("This playlist is no longer there.")?;
                    let parent = smart.parent(&id);
                    let at = smart.siblings(&parent).iter().position(|other| *other == id).map_or(usize::MAX, |at| at + 1);
                    let new = smart.add(&format!("{} copy", face.name), &parent, at, |id| {
                        let mut rule = Rule::parse(&face.rule).unwrap_or_else(|| Rule::new(id, true));
                        set(&mut rule.head, "Id", &signed(id));
                        rule.write()
                    });
                    Ok(json!(new))
                })
            }
            Ask::Delete { id } => self.change(true, |smart| {
                let mut left = smart.siblings(&smart.parent(&id));
                left.retain(|other| *other != id);
                let local = smart.touch(&id)?;
                local.gone = true;
                local.place = None;
                if local.base.is_none() && local.sent.is_none() {
                    smart.locals.retain(|l| l.id != id);
                }
                smart.number(&left);
                Ok(Value::Null)
            }),
            Ask::Undo | Ask::Redo => {
                let redo = matches!(ask, Ask::Redo);
                let Some(step) = (if redo { &self.future } else { &self.past }).last().cloned() else { return Ok(json!(false)) };
                let mut back = Step::new();
                self.change(false, |smart| {
                    for (id, old) in step {
                        let now = smart.locals.iter().position(|l| l.id == id).map(|at| smart.locals.remove(at));
                        back.push((id, now));
                        smart.locals.extend(old);
                    }
                    Ok(json!(true))
                })?;
                let (from, to) = if redo { (&mut self.future, &mut self.past) } else { (&mut self.past, &mut self.future) };
                from.pop();
                to.push(back);
                Ok(json!(true))
            }
            Ask::Keep { id, mine } => self.change(true, |smart| {
                let there = smart.smart_shelf(&id).map(face);
                let fresh = smart.fresh_id();
                let Some(local) = smart.locals.iter_mut().find(|l| l.id == id) else { return Ok(Value::Null) };
                match (mine, there) {
                    (false, _) => smart.locals.retain(|l| l.id != id),
                    (true, Some(there)) => (local.base, local.sent) = (Some(there), None),
                    (true, None) if local.gone => smart.locals.retain(|l| l.id != id),
                    (true, None) => {
                        let mut rule = Rule::parse(&local.face.rule).unwrap_or_else(|| Rule::new(&fresh, true));
                        set(&mut rule.head, "Id", &signed(&fresh));
                        local.face.rule = rule.write();
                        local.place = Some(local.place.unwrap_or(usize::MAX));
                        (local.id, local.base, local.sent) = (fresh, None, None);
                    }
                }
                smart.tidy();
                Ok(Value::Null)
            }),
            Ask::Changes => Ok(self.changes()),
            Ask::Plan { ids } => self.plan(ids.as_deref()),
            Ask::Sent { ids, turn } => {
                self.past.clear();
                self.future.clear();
                self.change(false, |smart| {
                    smart.last = smart.locals.iter().filter(|l| ids.contains(&l.id)).cloned().collect();
                    for local in smart.locals.iter_mut().filter(|l| ids.contains(&l.id)) {
                        local.sent = Some(Sent { face: (!local.gone).then(|| local.face.clone()) });
                    }
                    Ok(Value::Null)
                })?;
                if !self.last.is_empty() {
                    turns::keep(self.folder.as_deref().filter(|_| self.saves), turn.as_deref(), PART, &self.last);
                }
                Ok(Value::Null)
            }
            Ask::Restored => {
                self.past.clear();
                self.future.clear();
                self.change(false, |smart| {
                    let last = std::mem::take(&mut smart.last);
                    smart.out(last);
                    Ok(Value::Null)
                })
            }
            Ask::Rewind(ways) => {
                self.past.clear();
                self.future.clear();
                let folder = self.folder.clone().filter(|_| self.saves);
                self.change(false, |smart| {
                    smart.last.clear();
                    ways.walk(folder.as_deref(), PART, |turn, out| if out { smart.out(turn) } else { smart.again(turn) });
                    Ok(Value::Null)
                })
            }
        }
    }

    fn out(&mut self, turn: Vec<Local>) {
        for old in turn {
            match self.locals.iter_mut().find(|l| l.id == old.id) {
                Some(local) => {
                    local.place = local.place.or(old.place);
                    (local.base, local.sent) = (old.base, None);
                }
                None => self.locals.push(Local { sent: None, ..old }),
            }
        }
    }

    fn again(&mut self, turn: Vec<Local>) {
        for old in turn {
            if let Some(local) = self.locals.iter_mut().find(|l| l.id == old.id) {
                local.sent = Some(Sent { face: (!old.gone).then_some(old.face) });
            }
        }
    }

    fn home(&mut self, id: &str) {
        let Some((parent, at)) = self.shelf(id).map(|s| (s.parent.clone(), s.seq)) else { return };
        let Some(local) = self.local(id).filter(|l| l.face.parent == parent) else { return };
        let others: Vec<&Shelf> = self.library.shelves.iter().filter(|s| s.parent == parent && self.local(&s.id).is_none_or(|l| !l.gone && l.place.is_none() || l.id == id)).collect();
        let place = others.iter().filter(|s| s.seq < at && s.id != id).count();
        if self.locals.iter().any(|l| l.id != id && l.place.is_some() && l.face.parent == parent) || local.place != Some(place) {
            return;
        }
        if let Some(local) = self.locals.iter_mut().find(|l| l.id == id) {
            local.place = None;
        }
        self.tidy();
    }

    fn ask(&mut self, bytes: &[u8]) {
        let answer = serde_json::from_slice::<Ask>(bytes).map_err(|e| e.to_string()).and_then(|ask| self.answer(ask));
        let answer = match answer {
            Ok(value) => json!({"ok": value}),
            Err(why) => json!({"error": why}),
        };
        self.reply = serde_json::to_vec(&answer).unwrap_or_default();
    }

    fn take(&mut self, old: &mut Smart) {
        self.past = std::mem::take(&mut old.past);
        self.future = std::mem::take(&mut old.future);
        if !self.saves {
            (self.locals, self.last) = (std::mem::take(&mut old.locals), std::mem::take(&mut old.last));
        }
        self.refresh();
        self.settle(true);
        self.heard(old.library.extra.iter().map(|(at, n)| (old.library.ids[*at as usize].clone(), *n)).collect());
    }
}

unsafe fn text<'a>(from: *const u8, length: usize) -> &'a [u8] {
    if from.is_null() || length == 0 { &[] } else { std::slice::from_raw_parts(from, length) }
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_smart_open(folder: *const u8, length: usize, saves: bool, today: *const u8, size: usize) -> *mut Smart {
    let folder = (!folder.is_null()).then(|| PathBuf::from(OsStr::from_bytes(text(folder, length))));
    let today = std::str::from_utf8(text(today, size)).ok().and_then(days).unwrap_or(0);
    Box::into_raw(Box::new(Smart::open(folder, saves, today)))
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_smart_ask(smart: *mut Smart, ask: *const u8, length: usize, size: *mut usize) -> *const u8 {
    let (Some(smart), false) = (smart.as_mut(), size.is_null()) else { return std::ptr::null() };
    smart.ask(text(ask, length));
    *size = smart.reply.len();
    smart.reply.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_smart_members(smart: *mut Smart, id: *const u8, length: usize, size: *mut usize) -> *const u32 {
    let (Some(smart), false) = (smart.as_mut(), size.is_null()) else { return std::ptr::null() };
    let held = std::str::from_utf8(text(id, length)).ok().and_then(|id| smart.held.get_mut(id));
    let Some(held) = held else {
        *size = 0;
        return std::ptr::null();
    };
    held.drawn = true;
    *size = held.members.len();
    held.members.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_smart_take(new: *mut Smart, old: *mut Smart) {
    if let (Some(new), Some(old)) = (new.as_mut(), old.as_mut()) {
        new.take(old);
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_smart_close(smart: *mut Smart) {
    if !smart.is_null() {
        drop(Box::from_raw(smart));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    include!("store_tests.rs");
}
