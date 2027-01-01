use crate::journal::{exclusive, settled, BARRIER};
use crate::tags::aside;
use crate::turns::{self, Ways};
use crate::unsaved;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{self, ErrorKind, Write};
use std::os::unix::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub mod block;
mod said;
use said::{Names, Said};

const FILE: &str = "my-tags.json";
const BASE: &str = "tags.json";
const VERSION: u64 = 1;
const STEPS: usize = 64;
const PART: &str = "tags";
const ROOM: usize = 50;
const LONGEST: usize = 255;
const NEW: &str = "My Comment";
const SAID: Id = Id::MAX;
const HEARD: &str = "In comments";
const NEWER: &str = "A newer NU CRATE saved the My Tags. Update NU CRATE to change them.";
const SENT: &str = "Rekordbox already has this change. Restore the backup in Publish to take it back.";
const GONE: &str = "This tag is no longer there.";
const TAKEN: &str = "An item with the same name already exists.";

type Id = u32;
type Mark = (u64, u64, i64, i64);

fn no(value: &bool) -> bool {
    !value
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Face {
    name: String,
    group: Id,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Own {
    id: Id,
    #[serde(flatten)]
    face: Face,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uuid: Option<String>,
    #[serde(default, skip_serializing_if = "no")]
    gone: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<Face>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sent: Option<Face>,
    #[serde(default, skip_serializing_if = "no")]
    left: bool,
}

impl Own {
    fn there(&self) -> Option<&Face> {
        if self.left { None } else { self.sent.as_ref().or(self.base.as_ref()) }
    }
    fn mine(&self) -> Option<&Face> {
        (!self.gone).then_some(&self.face)
    }
    fn waits(&self) -> bool {
        self.mine() != self.there()
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Tick(Id, String, bool, Option<bool>);

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Order {
    group: Id,
    ids: Vec<Id>,
    #[serde(default, skip_serializing_if = "no")]
    sent: bool,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Note {
    track: String,
    field: String,
    was: String,
    now: String,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "lowercase")]
enum Act {
    Tick { tag: Id, on: bool, tracks: Vec<String>, #[serde(default, skip_serializing_if = "no")] said: bool },
    Make { id: Id },
    Name { id: Id, was: String, now: String },
    Drop { own: Own, ticks: Vec<Tick>, order: Vec<Id> },
    Shift { id: Id, was: Id, now: Id, orders: Vec<(Id, Vec<Id>)> },
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
struct Step {
    id: u64,
    acts: Vec<Act>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    notes: Vec<Note>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    written: Option<bool>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
struct Layer {
    #[serde(default)]
    tags: Vec<Own>,
    #[serde(default)]
    ticks: Vec<Tick>,
    #[serde(default)]
    orders: Vec<Order>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
struct Saved {
    version: u64,
    #[serde(flatten)]
    now: Layer,
    #[serde(default)]
    steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last: Option<Layer>,
}

#[derive(Deserialize)]
struct File {
    version: u64,
    groups: Vec<(Id, String)>,
    tags: Vec<(Id, Id, String)>,
    taken: Vec<Id>,
    tracks: Vec<(String, Vec<Id>)>,
}

#[derive(Default)]
struct Base {
    groups: Vec<(Id, String)>,
    tags: Vec<(Id, Face)>,
    taken: HashSet<Id>,
    ids: Vec<String>,
    links: Vec<Vec<Id>>,
    places: HashMap<String, usize>,
    guests: usize,
}

impl Base {
    fn read(bytes: &[u8]) -> Option<Self> {
        let file: File = serde_json::from_slice(bytes).ok().filter(|file: &File| file.version == 1)?;
        let known: HashSet<Id> = file.groups.iter().map(|g| g.0).collect();
        let tags: Vec<(Id, Face)> = file.tags.into_iter().filter(|t| known.contains(&t.1)).map(|(id, group, name)| (id, Face { name, group })).collect();
        let live: HashSet<Id> = tags.iter().map(|t| t.0).collect();
        let mut base = Self { groups: file.groups, taken: file.taken.into_iter().chain(known).chain(live.iter().copied()).collect(), tags, ..Self::default() };
        for (id, mut tags) in file.tracks {
            tags.retain(|tag| live.contains(tag));
            base.places.insert(id.clone(), base.ids.len());
            base.ids.push(id);
            base.links.push(tags);
        }
        Some(base)
    }

    fn guests(&self) -> &[String] {
        &self.ids[self.ids.len() - self.guests..]
    }

    fn host(&mut self, ids: &[String]) -> bool {
        let start = self.ids.len() - self.guests;
        let mut seen = HashSet::new();
        let now: Vec<String> = ids.iter().filter(|id| self.places.get(*id).is_none_or(|&at| at >= start) && seen.insert(*id)).cloned().collect();
        if self.ids[start..] == now {
            return false;
        }
        for id in self.ids.drain(start..) {
            self.places.remove(&id);
        }
        self.links.truncate(start);
        self.guests = now.len();
        for id in now {
            self.places.insert(id.clone(), self.ids.len());
            self.ids.push(id);
            self.links.push(vec![]);
        }
        true
    }

    fn face(&self, id: Id) -> Option<Face> {
        self.tags.iter().find(|t| t.0 == id).map(|t| t.1.clone())
            .or_else(|| self.groups.iter().find(|g| g.0 == id).map(|g| Face { name: g.1.clone(), group: 0 }))
    }

    fn has(&self, track: &str, tag: Id) -> bool {
        self.places.get(track).is_some_and(|&at| self.links[at].contains(&tag))
    }
}

struct View<'a> {
    base: &'a Base,
    tree: Vec<(Id, String, Vec<(Id, String)>)>,
    rank: HashMap<Id, (usize, &'a str)>,
    own: HashMap<&'a str, Vec<(Id, bool)>>,
    said: &'a HashMap<String, Vec<Id>>,
}

impl View<'_> {
    fn tags(&self, track: &str) -> Vec<Id> {
        let own = self.own.get(track).map_or(&[][..], Vec::as_slice);
        let mine = |tag: Id| own.iter().rev().find(|t| t.0 == tag).map(|t| t.1);
        let base: &[Id] = self.base.places.get(track).map_or(&[], |&at| &self.base.links[at]);
        let mut found: Vec<Id> = base.iter().copied().filter(|&tag| self.rank.contains_key(&tag) && mine(tag) != Some(false)).collect();
        for &(tag, _) in own {
            if mine(tag) == Some(true) && self.rank.contains_key(&tag) && !found.contains(&tag) {
                found.push(tag);
            }
        }
        for &tag in self.said.get(track).map_or(&[][..], Vec::as_slice) {
            if mine(tag) != Some(false) && self.rank.contains_key(&tag) && !found.contains(&tag) {
                found.push(tag);
            }
        }
        found
    }

    fn ranked(&self, track: &str) -> Vec<Id> {
        let mut found = self.tags(track);
        found.sort_by_key(|tag| self.rank[tag].0);
        found
    }
}

#[derive(Default)]
pub struct MyTags {
    folder: Option<PathBuf>,
    saves: bool,
    base: Base,
    now: Saved,
    hidden: HashSet<String>,
    said: Said,
    out: Option<Layer>,
    mark: Option<Mark>,
    blocked: bool,
    note: Option<String>,
    reply: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Ask {
    State,
    Tick { tag: Id, on: bool, tracks: Vec<String> },
    Create { group: Id, #[serde(default)] name: Option<String> },
    Rename { id: Id, name: String },
    Delete { id: Id },
    Move { id: Id, group: Id, at: usize },
    Without { ids: HashSet<String> },
    Host { ids: Vec<String> },
    Marks { tracks: Vec<String> },
    Fits { tags: Vec<Id>, all: bool },
    Comments { tracks: Vec<(String, String)>, on: bool, #[serde(default)] panel: bool },
    Hear { tracks: Vec<(String, String)>, #[serde(default)] whole: bool, #[serde(default)] edited: bool },
    Keep { tracks: Vec<(String, String, String)> },
    Adopt { #[serde(default)] tracks: Option<Vec<String>> },
    Match { #[serde(default)] step: Option<u64> },
    Tagged,
    Noted { #[serde(default)] step: Option<u64>, notes: Vec<Note>, #[serde(default)] written: Option<bool> },
    Undo { #[serde(default)] step: Option<u64> },
    Last,
    Plan { #[serde(default)] without: HashSet<String>, #[serde(default)] said: bool, #[serde(default)] only: bool },
    Sent {
        #[serde(default)]
        without: HashSet<String>,
        #[serde(default)]
        turn: Option<String>,
    },
    Restored,
    Rewind(Ways),
}

fn mark(path: &Path) -> Option<Mark> {
    let info = std::fs::metadata(path).ok()?;
    Some((info.ino(), info.len(), info.mtime(), info.mtime_nsec()))
}

fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

fn uuid() -> String {
    let (a, b) = (random(), random());
    format!("{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}", a >> 32, a >> 16 & 0xffff, a & 0xfff, b >> 48 & 0x3fff | 0x8000, b & 0xffff_ffff_ffff)
}

fn free(name: &str, taken: &[String]) -> String {
    let taken = |name: &String| taken.contains(name);
    let own = name.to_owned();
    if !taken(&own) {
        return own;
    }
    (1..).map(|n| format!("{name} ({n})")).find(|name| !taken(name)).unwrap_or(own)
}

fn plain(name: &str) -> Option<String> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(LONGEST).collect();
    (!name.is_empty()).then_some(name)
}

impl MyTags {
    pub fn open(folder: Option<PathBuf>, saves: bool) -> Self {
        let mut all = Self { saves: saves && folder.is_some(), folder, ..Self::default() };
        all.now.version = VERSION;
        if let Some(base) = all.folder.as_ref().and_then(|f| std::fs::read(f.join(BASE)).ok()).and_then(|bytes| Base::read(&bytes)) {
            all.base = base;
        }
        if let Some(folder) = &all.folder {
            all.base.host(&crate::added::ids(folder));
        }
        all.refresh();
        if !all.blocked && !all.base.groups.is_empty() {
            let _ = all.change(|all| {
                all.settle();
                Ok(())
            });
        }
        all
    }

    fn path(&self) -> Option<PathBuf> {
        self.folder.as_ref().map(|f| f.join(FILE))
    }

    fn refresh(&mut self) {
        let Some(path) = self.path() else { return };
        let there = mark(&path);
        if there.is_none() || there == self.mark || self.blocked {
            return;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            self.blocked = true;
            self.note = Some(unsaved::shut("Your My Tag changes"));
            return;
        };
        let version = serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| v["version"].as_u64());
        match serde_json::from_slice::<Saved>(&bytes) {
            _ if version.is_some_and(|n| n > VERSION) => {
                self.blocked = true;
                self.note = Some(NEWER.into());
            }
            Ok(saved) if saved.version == VERSION => {
                self.now = saved;
                self.mark = there;
            }
            _ if !self.saves => self.note = Some("Your My Tag changes are damaged.".into()),
            _ => match aside(&path) {
                Ok(()) => {
                    self.mark = None;
                    self.note = Some("The list of My Tag changes was damaged. My Tag changes that are not in Rekordbox are gone. The old file is kept in the data folder.".into());
                }
                Err(_) => {
                    self.blocked = true;
                    self.note = Some(unsaved::broken("My Tag changes"));
                }
            },
        }
    }

    fn save(&mut self) -> io::Result<()> {
        let Some(path) = self.path().filter(|_| self.saves) else { return Ok(()) };
        if self.blocked {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let bytes = serde_json::to_vec(&self.now)?;
        let draft = path.with_file_name(format!(".my-tags-{}", std::process::id()));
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

    fn change<T>(&mut self, edit: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        let _lock = self.path().as_deref().filter(|_| self.saves).map(exclusive).transpose()
            .map_err(|error| unsaved::failed("The change", None, &error))?;
        self.refresh();
        let before = self.now.clone();
        let answer = match edit(self) {
            Ok(answer) => answer,
            Err(why) => {
                self.now = before;
                return Err(why);
            }
        };
        if self.now != before {
            if let Err(error) = self.save() {
                self.now = before;
                return Err(unsaved::failed("The My Tag change", self.note.as_deref().filter(|_| self.blocked), &error));
            }
        }
        Ok(answer)
    }

    fn own(&self, id: Id) -> Option<&Own> {
        self.now.now.tags.iter().find(|own| own.id == id)
    }

    fn face(&self, id: Id) -> Option<Face> {
        match self.own(id) {
            Some(own) => own.mine().cloned(),
            None => self.base.face(id),
        }
    }

    fn is_group(&self, id: Id) -> bool {
        self.base.groups.iter().any(|g| g.0 == id)
    }

    fn live(&self, id: Id) -> Option<Face> {
        self.face(id).filter(|face| face.group != 0)
    }

    fn name(&self, id: Id) -> String {
        self.face(id).map(|face| face.name).unwrap_or_default()
    }

    fn standard(&self, group: Id) -> Vec<Id> {
        let home = |id: Id| self.live(id).is_some_and(|face| face.group == group);
        let native = self.base.tags.iter().filter(|(id, face)| face.group == group && home(*id)).map(|(id, _)| *id);
        let own = self.now.now.tags.iter().filter(|own| home(own.id) && self.base.tags.iter().all(|(id, face)| *id != own.id || face.group != group)).map(|own| own.id);
        native.chain(own).collect()
    }

    fn order(&self, group: Id) -> Vec<Id> {
        let standard = self.standard(group);
        let Some(order) = self.now.now.orders.iter().find(|o| o.group == group) else { return standard };
        let known = order.ids.iter().copied().filter(|id| standard.contains(id));
        known.chain(standard.iter().copied().filter(|id| !order.ids.contains(id))).collect()
    }

    fn view(&self) -> View<'_> {
        let mut tree: Vec<(Id, String, Vec<(Id, String)>)> = self.base.groups.iter().map(|(id, _)| (*id, self.name(*id), self.order(*id).into_iter().map(|tag| (tag, self.name(tag))).collect())).collect();
        let mut rank = HashMap::new();
        for (n, (id, _)) in tree.iter().flat_map(|group| &group.2).enumerate() {
            let name = self.own(*id).map(|own| own.face.name.as_str()).or_else(|| self.base.tags.iter().find(|t| t.0 == *id).map(|t| t.1.name.as_str())).unwrap_or_default();
            rank.insert(*id, (n, name));
        }
        if !tree.is_empty() && !self.said.loose.is_empty() {
            let mut loose: Vec<(Id, &str)> = self.said.loose.iter().map(|(id, word)| (*id, word.as_str())).collect();
            loose.sort_by_key(|(_, word)| *word);
            for (id, word) in &loose {
                rank.insert(*id, (rank.len(), *word));
            }
            tree.push((SAID, HEARD.into(), loose.into_iter().map(|(id, word)| (id, word.to_owned())).collect()));
        }
        let mut own: HashMap<&str, Vec<(Id, bool)>> = HashMap::new();
        for Tick(tag, track, on, _) in &self.now.now.ticks {
            own.entry(track).or_default().push((*tag, *on));
        }
        View { base: &self.base, tree, rank, own, said: &self.said.tags }
    }

    fn put(&mut self, tag: Id, on: bool, tracks: &[String]) {
        let wanted: HashSet<&str> = tracks.iter().map(String::as_str).collect();
        let mut known: HashMap<String, Option<bool>> = HashMap::new();
        self.now.now.ticks.retain(|tick| {
            let hit = tick.0 == tag && wanted.contains(tick.1.as_str());
            if hit {
                known.insert(tick.1.clone(), tick.3);
            }
            !hit
        });
        for track in tracks {
            let there = known.get(track).copied().flatten();
            if there.is_some() || self.base.has(track, tag) != on {
                self.now.now.ticks.push(Tick(tag, track.clone(), on, there));
            }
        }
    }

    fn set(&mut self, id: Id, face: Face) {
        if let Some(own) = self.now.now.tags.iter_mut().find(|own| own.id == id) {
            own.face = face;
            own.gone = false;
        } else {
            let base = self.base.face(id);
            self.now.now.tags.push(Own { id, face, uuid: None, gone: false, base, sent: None, left: false });
        }
        self.tidy();
    }

    fn arrange(&mut self, group: Id, ids: Vec<Id>) {
        self.now.now.orders.retain(|order| order.group != group);
        if self.standard(group) != ids {
            self.now.now.orders.push(Order { group, ids, sent: false });
        }
    }

    fn tidy(&mut self) {
        self.now.now.tags.retain(|own| own.uuid.is_some() && own.base.is_none() || own.sent.is_some() || own.left || own.waits());
    }

    fn push(&mut self, step: Step) -> u64 {
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64);
        let id = self.now.steps.iter().map(|s| s.id + 1).max().unwrap_or(0).max(at);
        if self.now.steps.len() >= STEPS {
            self.now.steps.remove(0);
        }
        self.now.steps.push(Step { id, ..step });
        id
    }

    fn act(&mut self, act: Act) -> u64 {
        self.push(Step { acts: vec![act], ..Step::default() })
    }

    fn names(&self) -> Names {
        Names::new(self.base.groups.iter().flat_map(|group| self.order(group.0)).map(|id| (id, self.name(id))).collect())
    }

    fn unsent(&self, among: impl Fn(&str) -> bool) -> BTreeMap<Id, Vec<String>> {
        let own: HashSet<(Id, &str)> = self.now.now.ticks.iter().map(|tick| (tick.0, tick.1.as_str())).collect();
        let mut found: BTreeMap<Id, Vec<String>> = BTreeMap::new();
        for (track, tags) in &self.said.tags {
            if !self.base.places.contains_key(track) || !among(track) {
                continue;
            }
            for &tag in tags {
                if !self.said.loose.contains_key(&tag) && !own.contains(&(tag, track.as_str())) && !self.base.has(track, tag) && self.live(tag).is_some() {
                    found.entry(tag).or_default().push(track.clone());
                }
            }
        }
        found.values_mut().for_each(|tracks| tracks.sort_by_key(|track| self.base.places[track]));
        found
    }

    fn adopt(&mut self, tracks: Option<&[String]>) -> Vec<Act> {
        let wanted: Option<HashSet<&str>> = tracks.map(|tracks| tracks.iter().map(String::as_str).collect());
        let found = self.unsent(|track| wanted.as_ref().map_or(!self.hidden.contains(track), |wanted| wanted.contains(track)));
        found.into_iter().map(|(tag, tracks)| {
            self.put(tag, true, &tracks);
            Act::Tick { tag, on: true, tracks, said: true }
        }).collect()
    }

    fn waiting(&self, tag: Id, track: &str) -> bool {
        self.now.now.ticks.iter().any(|Tick(id, own, on, there)| *id == tag && own == track && *on && *there != Some(true))
    }

    fn hear(&mut self, tracks: Vec<(String, String)>, whole: bool, edited: bool) -> Result<bool, String> {
        let names = self.names();
        let touched: Vec<String> = if edited { tracks.iter().map(|track| track.0.clone()).collect() } else { vec![] };
        let before = self.said.tags.clone();
        let mut said = std::mem::take(&mut self.said);
        said.hear(tracks, whole, names, |id| self.base.taken.contains(&id) || self.own(id).is_some(), |id, track| self.base.has(track, id) || self.waiting(id, track));
        self.said = said;
        let mut edits: BTreeMap<(Id, bool), Vec<String>> = BTreeMap::new();
        for track in touched.into_iter().filter(|track| self.base.places.contains_key(track)) {
            let (old, new) = (before.get(&track).map_or(&[][..], Vec::as_slice), self.said.tags.get(&track).map_or(&[][..], Vec::as_slice));
            let gone = old.iter().filter(|tag| !new.contains(tag)).map(|tag| (*tag, false));
            for edit in new.iter().filter(|tag| !old.contains(tag)).map(|tag| (*tag, true)).chain(gone) {
                if self.live(edit.0).is_some() {
                    edits.entry(edit).or_default().push(track.clone());
                }
            }
        }
        let changed = self.said.tags != before || !edits.is_empty();
        if !edits.is_empty() {
            self.change(|all| {
                edits.iter().for_each(|((tag, on), tracks)| all.put(*tag, *on, tracks));
                Ok(())
            })?;
        }
        Ok(changed)
    }

    fn free(&self, _: Id, track: &str) -> bool {
        self.base.places.contains_key(track)
    }

    fn holders(&self, tag: Id) -> Vec<String> {
        let view = self.view();
        self.base.ids.iter().filter(|track| view.tags(track).contains(&tag)).cloned().collect()
    }

    fn settle(&mut self) {
        let mut notes = Vec::new();
        for own in std::mem::take(&mut self.now.now.tags) {
            let known: Vec<Face> = own.base.iter().chain(&own.sent).cloned().collect();
            let fresh = own.uuid.is_some() && known.is_empty();
            let Some(there) = self.base.face(own.id) else {
                if own.uuid.is_some() && !own.gone && !self.base.taken.contains(&own.id) {
                    self.now.now.tags.push(Own { base: None, sent: None, left: false, ..own });
                } else if own.waits() && !own.gone {
                    notes.push(format!("“{}” was deleted in Rekordbox.", own.face.name));
                }
                continue;
            };
            if own.gone {
                if fresh || known.contains(&there) {
                    self.now.now.tags.push(Own { id: own.id, face: there.clone(), uuid: None, gone: true, base: Some(there), sent: None, left: false });
                } else {
                    notes.push(format!("“{}” was changed in Rekordbox, so it stays.", there.name));
                }
                continue;
            }
            let mine = own.face.clone();
            let name = if fresh || known.iter().any(|face| face.name == there.name) { mine.name.clone() } else { there.name.clone() };
            let group = if fresh || known.iter().any(|face| face.group == there.group) { mine.group } else { there.group };
            if name != mine.name && known.last().is_some_and(|old| old.name != mine.name) {
                notes.push(format!("“{}” has a new name in Rekordbox too. That one is used.", there.name));
            }
            let face = Face { name, group };
            if face != there {
                self.now.now.tags.push(Own { id: own.id, face, uuid: None, gone: false, base: Some(there), sent: None, left: false });
            }
        }
        for at in 0..self.now.now.tags.len() {
            let own = self.now.now.tags[at].clone();
            if own.gone || own.face.group == 0 {
                continue;
            }
            let beside: Vec<String> = self.standard(own.face.group).into_iter().filter(|id| *id != own.id).map(|id| self.name(id)).collect();
            if beside.contains(&own.face.name) {
                let name = free(&own.face.name, &beside);
                notes.push(format!("Rekordbox has “{}” now. Yours is called “{name}”.", own.face.name));
                self.now.now.tags[at].face.name = name;
            }
        }
        let live: HashSet<Id> = self.base.groups.iter().flat_map(|g| self.standard(g.0)).collect();
        let base = &self.base;
        self.now.now.ticks.retain_mut(|Tick(tag, track, on, there)| {
            *there = None;
            live.contains(tag) && base.places.contains_key(track) && base.has(track, *tag) != *on
        });
        self.now.now.orders.iter_mut().for_each(|order| order.sent = false);
        let idle: Vec<Id> = self.now.now.orders.iter().map(|o| o.group).filter(|&g| !self.is_group(g) || self.order(g) == self.standard(g)).collect();
        self.now.now.orders.retain(|order| !idle.contains(&order.group));
        if !notes.is_empty() {
            self.note = Some(notes.join(" "));
        }
    }

    fn drop_tag(&mut self, id: Id) -> Result<Act, String> {
        let face = self.live(id).ok_or(GONE)?;
        let order = self.order(face.group);
        let own = self.own(id).cloned().unwrap_or_else(|| Own { id, base: self.base.face(id), face, uuid: None, gone: false, sent: None, left: false });
        let ticks: Vec<Tick> = self.now.now.ticks.iter().filter(|tick| tick.0 == id).cloned().collect();
        self.now.now.ticks.retain(|tick| tick.0 != id);
        self.now.now.tags.retain(|own| own.id != id);
        if own.there().is_some() {
            self.now.now.tags.push(Own { gone: true, ..own.clone() });
        }
        Ok(Act::Drop { own, ticks, order })
    }

    fn can(&self, act: &Act) -> bool {
        match act {
            Act::Tick { tag, tracks, said: true, .. } => tracks.iter().any(|track| self.waiting(*tag, track)),
            Act::Tick { tag, on, tracks, .. } => {
                let view = self.view();
                view.rank.contains_key(tag) && tracks.iter().any(|track| self.free(*tag, track) && view.tags(track).contains(tag) == *on)
            }
            Act::Make { id } => self.live(*id).is_some(),
            Act::Name { id, now, .. } => self.face(*id).is_some_and(|face| face.name == *now),
            Act::Drop { own, .. } => self.face(own.id).is_none() && self.is_group(own.face.group) && match self.own(own.id) {
                Some(now) => !now.left,
                None => own.there().is_none(),
            },
            Act::Shift { id, now, .. } => self.live(*id).is_some_and(|face| face.group == *now),
        }
    }

    fn undoable(&self, step: &Step) -> bool {
        step.acts.iter().any(|act| self.can(act)) || !step.notes.is_empty()
    }

    fn back(&mut self, act: Act) -> Vec<String> {
        if !self.can(&act) {
            return Vec::new();
        }
        match act {
            Act::Tick { tag, tracks, said: true, .. } => {
                let tracks: Vec<String> = tracks.into_iter().filter(|track| self.waiting(tag, track)).collect();
                self.put(tag, false, &tracks);
                tracks
            }
            Act::Tick { tag, on, tracks, .. } => {
                let view = self.view();
                let tracks: Vec<String> = tracks.into_iter().filter(|track| self.free(tag, track) && view.tags(track).contains(&tag) == on).collect();
                self.put(tag, !on, &tracks);
                if on {
                    self.said.put(tag, false, &tracks);
                }
                tracks
            }
            Act::Make { id } => {
                let touched = self.now.now.ticks.iter().filter(|tick| tick.0 == id && tick.2).map(|tick| tick.1.clone()).collect();
                let _ = self.drop_tag(id);
                self.said.forget(id);
                touched
            }
            Act::Name { id, was, .. } => {
                if let Some(face) = self.face(id).filter(|face| !self.clash(id, &was, face.group)) {
                    self.set(id, Face { name: was, ..face });
                }
                self.holders(id)
            }
            Act::Drop { own, ticks, order } => {
                let (id, mut group) = (own.id, own.face.group);
                let name = if self.clash(id, &own.face.name, group) { free(&own.face.name, &self.beside(id, group)) } else { own.face.name.clone() };
                if let Some(now) = self.now.now.tags.iter_mut().find(|now| now.id == id) {
                    now.gone = false;
                    now.face.name = name;
                    group = now.face.group;
                } else {
                    self.now.now.tags.push(Own { face: Face { name, group }, ..own });
                }
                self.tidy();
                self.now.now.ticks.extend(ticks);
                self.arrange(group, order);
                self.holders(id)
            }
            Act::Shift { id, was, orders, .. } => {
                if let Some(face) = self.face(id).filter(|_| self.is_group(was)) {
                    let name = if self.clash(id, &face.name, was) { free(&face.name, &self.beside(id, was)) } else { face.name };
                    self.set(id, Face { name, group: was });
                    for (group, ids) in orders {
                        self.arrange(group, ids);
                    }
                }
                self.holders(id)
            }
        }
    }

    fn beside(&self, id: Id, group: Id) -> Vec<String> {
        self.standard(group).into_iter().filter(|other| *other != id).map(|id| self.name(id)).collect()
    }

    fn clash(&self, id: Id, name: &str, group: Id) -> bool {
        if group == 0 {
            return self.base.groups.iter().any(|g| g.0 != id && self.name(g.0) == name);
        }
        self.beside(id, group).iter().any(|other| other == name)
    }

    fn undo(&mut self, wanted: Option<u64>) -> Result<Value, String> {
        let found = self.now.steps.iter().rposition(|step| wanted.map_or_else(|| self.undoable(step), |id| step.id == id));
        let Some(at) = found else { return Ok(json!({"done": false})) };
        if !self.undoable(&self.now.steps[at]) {
            return if self.now.steps[at].acts.iter().any(|act| matches!(act, Act::Drop { .. })) { Err(SENT.into()) } else { Ok(json!({"done": false})) };
        }
        let step = self.now.steps.remove(at);
        let mut tracks = BTreeSet::new();
        for act in step.acts.into_iter().rev() {
            tracks.extend(self.back(act));
        }
        Ok(json!({"done": true, "tracks": tracks, "notes": step.notes, "written": step.written}))
    }

    fn pending(&self) -> Layer {
        let ticks = self.now.now.ticks.iter().filter(|Tick(tag, track, on, there)| {
            there.unwrap_or_else(|| self.base.has(track, *tag)) != *on && !self.hidden.contains(track) && self.free(*tag, track)
        });
        let orders = self.now.now.orders.iter().filter(|o| !o.sent && self.order(o.group) != self.standard(o.group));
        let guests: HashSet<&str> = self.base.guests().iter().map(String::as_str).filter(|track| !self.hidden.contains(*track)).collect();
        let heard = if guests.is_empty() { BTreeMap::new() } else { self.unsent(|track| guests.contains(track)) };
        let ticks = ticks.cloned().chain(heard.into_iter().flat_map(|(tag, tracks)| tracks.into_iter().map(move |track| Tick(tag, track, true, None))));
        Layer { tags: self.now.now.tags.iter().filter(|own| own.waits()).cloned().collect(), ticks: ticks.collect(), orders: orders.cloned().collect() }
    }

    fn counts(&self) -> Value {
        let wait = self.pending();
        let tags: BTreeSet<Id> = wait.tags.iter().map(|own| own.id).chain(wait.ticks.iter().map(|tick| tick.0)).collect();
        let songs: HashSet<&str> = wait.ticks.iter().map(|tick| tick.1.as_str()).collect();
        let (mut new, mut named, mut groups, mut moved, mut deleted) = (0, 0, 0, 0, 0);
        for own in &wait.tags {
            match (own.there(), own.mine()) {
                (None, _) => new += 1,
                (_, None) => deleted += 1,
                (Some(there), Some(mine)) => {
                    if there.name != mine.name { if mine.group == 0 { groups += 1 } else { named += 1 } }
                    moved += usize::from(there.group != mine.group);
                }
            }
        }
        json!({"tags": tags.len(), "songs": songs.len(), "new": new, "renamed": named, "categories": groups, "moved": moved, "deleted": deleted, "ordered": wait.orders.len()})
    }

    fn state(&mut self) -> Value {
        let note = self.note.take();
        let view = self.view();
        let mut count: HashMap<Id, usize> = HashMap::new();
        let mut texts = BTreeMap::new();
        let mut links = Vec::new();
        let first: HashMap<Id, (usize, &str)> = self.base.groups.iter()
            .flat_map(|g| self.base.tags.iter().filter(move |t| t.1.group == g.0)).enumerate().map(|(n, t)| (t.0, (n, t.1.name.as_str()))).collect();
        let text = |tags: &mut Vec<Id>, rank: &HashMap<Id, (usize, &str)>| {
            tags.sort_by_key(|tag| rank.get(tag).map(|r| r.0));
            tags.iter().filter_map(|tag| rank.get(tag)).map(|r| r.1).filter(|name| !name.is_empty()).collect::<Vec<_>>().join(", ")
        };
        for (track, base) in self.base.ids.iter().zip(&self.base.links) {
            if base.is_empty() && !view.own.contains_key(track.as_str()) && !self.said.tags.contains_key(track) {
                continue;
            }
            let mut now = view.tags(track);
            if !self.hidden.contains(track) {
                now.iter().for_each(|tag| *count.entry(*tag).or_default() += 1);
            }
            let on: Vec<Id> = now.iter().copied().filter(|tag| !base.contains(tag) && !self.said.loose.contains_key(tag)).collect();
            let off: Vec<Id> = base.iter().copied().filter(|tag| !now.contains(tag)).collect();
            if !on.is_empty() || !off.is_empty() {
                links.push(json!([track, on, off]));
            }
            let now = text(&mut now, &view.rank);
            if now != text(&mut base.clone(), &first) {
                texts.insert(track, now);
            }
        }
        let groups: Vec<Value> = view.tree.iter().map(|(id, name, tags)| {
            let tags: Vec<Value> = tags.iter().map(|(id, name)| json!({"id": id, "name": name, "count": count.get(id).copied().unwrap_or(0)})).collect();
            json!({"id": id, "name": name, "tags": tags, "said": *id == SAID})
        }).collect();
        let guests: HashSet<&str> = self.base.guests().iter().map(String::as_str).collect();
        let heard = self.unsent(|track| !guests.contains(track) && !self.hidden.contains(track));
        let songs: HashSet<&str> = heard.values().flatten().map(String::as_str).collect();
        let gone: Vec<Id> = self.now.now.tags.iter().filter(|own| own.gone).map(|own| own.id).collect();
        json!({"heard": {"tags": heard.len(), "songs": songs.len()}, "groups": groups, "gone": gone, "texts": texts, "links": links, "pending": self.counts(), "note": note, "ready": !self.base.groups.is_empty()})
    }

    fn plan(&mut self, without: &HashSet<String>, said: bool, only: bool) -> Value {
        let mut wait = if only { Layer::default() } else { self.pending() };
        wait.ticks.retain(|tick| !without.contains(&tick.1));
        self.out = Some(wait.clone());
        if said {
            let guests: HashSet<&str> = self.base.guests().iter().map(String::as_str).collect();
            let mut heard = self.unsent(|track| !guests.contains(track) && !self.hidden.contains(track) && !without.contains(track));
            heard.retain(|tag, _| !only || self.base.tags.iter().any(|own| own.0 == *tag));
            wait.ticks.extend(heard.into_iter().flat_map(|(tag, tracks)| tracks.into_iter().map(move |track| Tick(tag, track, true, None))));
        }
        let (mut create, mut rename, mut shift, mut delete) = (vec![], vec![], vec![], vec![]);
        for own in &wait.tags {
            match (own.there(), own.mine()) {
                (None, Some(mine)) => create.push(json!({"id": own.id.to_string(), "uuid": own.uuid, "name": mine.name, "group": mine.group.to_string()})),
                (Some(there), None) => delete.push(json!({"id": own.id.to_string(), "name": there.name, "group": there.group.to_string()})),
                (Some(there), Some(mine)) => {
                    if there.name != mine.name {
                        rename.push(json!({"id": own.id.to_string(), "was": there.name, "name": mine.name}));
                    }
                    if there.group != mine.group {
                        shift.push(json!({"id": own.id.to_string(), "was": there.group.to_string(), "group": mine.group.to_string()}));
                    }
                }
                (None, None) => {}
            }
        }
        let moved: BTreeSet<Id> = wait.tags.iter().filter_map(|own| own.mine().zip(own.there()).filter(|(a, b)| a.group != b.group).map(|(a, _)| a.group)).collect();
        let groups: BTreeSet<Id> = wait.orders.iter().map(|o| o.group).chain(moved).collect();
        let orders: Vec<Value> = groups.into_iter().map(|group| json!({"group": group.to_string(), "ids": self.order(group).iter().map(Id::to_string).collect::<Vec<_>>()})).collect();
        let ticks = |on: bool| wait.ticks.iter().filter(|tick| tick.2 == on).map(|tick| json!([tick.0.to_string(), tick.1])).collect::<Vec<_>>();
        json!({"version": 1, "create": create, "rename": rename, "move": shift, "delete": delete, "orders": orders, "on": ticks(true), "off": ticks(false)})
    }

    fn sent(&mut self, without: &HashSet<String>) {
        let mut wait = self.out.take().unwrap_or_else(|| self.pending());
        wait.ticks.retain(|tick| !without.contains(&tick.1));
        for old in &wait.tags {
            if let Some(own) = self.now.now.tags.iter_mut().find(|own| own.id == old.id) {
                (own.sent, own.left) = (old.mine().cloned(), old.gone);
            }
        }
        let pairs: HashMap<(Id, &str), bool> = wait.ticks.iter().map(|tick| ((tick.0, tick.1.as_str()), tick.2)).collect();
        for Tick(tag, track, _, there) in &mut self.now.now.ticks {
            *there = pairs.get(&(*tag, track.as_str())).copied().or(*there);
        }
        for order in &mut self.now.now.orders {
            order.sent = wait.orders.contains(order) || order.sent;
        }
        self.now.last = Some(wait);
    }

    fn again(&mut self, turn: Layer) {
        for old in turn.tags {
            if let Some(own) = self.now.now.tags.iter_mut().find(|own| own.id == old.id) {
                (own.sent, own.left) = (old.mine().cloned(), old.gone);
            }
        }
    }

    fn gone(&mut self, last: Layer) {
        for old in last.tags {
            match self.now.now.tags.iter_mut().find(|own| own.id == old.id) {
                Some(own) => (own.base, own.sent, own.left, own.uuid) = (old.base, None, false, old.uuid),
                None => self.now.now.tags.push(Own { sent: None, left: false, ..old }),
            }
        }
        let known: HashSet<(Id, String)> = self.now.now.ticks.iter().map(|tick| (tick.0, tick.1.clone())).collect();
        self.now.now.ticks.iter_mut().for_each(|tick| tick.3 = None);
        self.now.now.ticks.extend(last.ticks.into_iter().filter(|tick| !known.contains(&(tick.0, tick.1.clone()))).map(|tick| Tick(tick.0, tick.1, tick.2, None)));
        for order in last.orders {
            if self.now.now.orders.iter().all(|now| now.group != order.group) {
                self.now.now.orders.push(order);
            }
        }
        self.now.now.orders.iter_mut().for_each(|order| order.sent = false);
    }

    fn answer(&mut self, ask: Ask) -> Result<Value, String> {
        match ask {
            Ask::State => {
                self.refresh();
                Ok(self.state())
            }
            Ask::Tick { tag, on, tracks } => {
                let (mut touched, before) = (vec![], self.said.tags.clone());
                let done = self.change(|all| {
                    let loose = all.said.loose.contains_key(&tag);
                    if !loose {
                        all.live(tag).ok_or(GONE)?;
                    }
                    touched = {
                        let (view, mut seen) = (all.view(), HashSet::new());
                        tracks.into_iter().filter(|track| seen.insert(track.clone()) && all.free(tag, track) && view.tags(track).contains(&tag) != on).collect()
                    };
                    if touched.is_empty() {
                        return Ok(json!({"step": null, "tracks": []}));
                    }
                    let ticked: HashSet<&str> = all.now.now.ticks.iter().filter(|tick| tick.0 == tag && tick.2).map(|tick| tick.1.as_str()).collect();
                    let real: Vec<String> = touched.iter().filter(|track| !loose && (on || all.base.has(track, tag) || ticked.contains(track.as_str()))).cloned().collect();
                    let mut acts = vec![];
                    if !real.is_empty() {
                        all.put(tag, on, &real);
                        acts.push(Act::Tick { tag, on, tracks: real, said: false });
                    }
                    all.said.put(tag, false, if on { &[] } else { &touched });
                    acts.extend(all.adopt(Some(&touched)));
                    let step = all.push(Step { acts, ..Step::default() });
                    Ok(json!({"step": step, "tracks": touched}))
                });
                let Ok(done) = done else {
                    self.said.tags = before;
                    return done;
                };
                if on && self.said.loose.contains_key(&tag) {
                    self.said.put(tag, true, &touched);
                }
                Ok(done)
            }
            Ask::Create { group, name } => self.change(|all| {
                if !all.is_group(group) {
                    return Err("This category is no longer there.".into());
                }
                let beside = all.beside(0, group);
                if beside.len() >= ROOM {
                    return Err(format!("A category holds up to {ROOM} tags."));
                }
                let name = match name {
                    Some(name) => plain(&name).ok_or("A tag needs a name.")?,
                    None => free(NEW, &beside),
                };
                if beside.contains(&name) {
                    return Err(TAKEN.into());
                }
                let id = loop {
                    let id = (random() >> 32) as Id;
                    if id > 4 && id != Id::MAX && !all.base.taken.contains(&id) && all.own(id).is_none() {
                        break id;
                    }
                };
                all.now.now.tags.push(Own { id, face: Face { name, group }, uuid: Some(uuid()), gone: false, base: None, sent: None, left: false });
                let step = all.act(Act::Make { id });
                Ok(json!({"step": step, "id": id, "tracks": []}))
            }),
            Ask::Rename { id, name } => self.change(|all| {
                let face = all.face(id).ok_or(GONE)?;
                let Some(name) = plain(&name).filter(|name| *name != face.name) else { return Ok(json!({"step": null, "tracks": []})) };
                if all.clash(id, &name, face.group) {
                    return Err(TAKEN.into());
                }
                all.set(id, Face { name: name.clone(), group: face.group });
                let step = all.act(Act::Name { id, was: face.name, now: name });
                Ok(json!({"step": step, "tracks": if face.group == 0 { vec![] } else { all.holders(id) }}))
            }),
            Ask::Delete { id } => {
                let before = self.said.tags.clone();
                let done = self.change(|all| {
                    let touched: Vec<String> = {
                        let view = all.view();
                        all.base.ids.iter().filter(|track| view.tags(track).contains(&id) || all.said.has(track, id)).cloned().collect()
                    };
                    let acts = if all.said.loose.contains_key(&id) {
                        if touched.is_empty() {
                            return Ok(json!({"step": null, "tracks": []}));
                        }
                        all.said.put(id, false, &touched);
                        vec![]
                    } else {
                        vec![all.drop_tag(id)?]
                    };
                    Ok(json!({"step": all.push(Step { acts, ..Step::default() }), "tracks": touched}))
                });
                if done.is_err() {
                    self.said.tags = before;
                }
                done
            }
            Ask::Move { id, group, at } => self.change(|all| {
                let face = all.live(id).ok_or(GONE)?;
                if !all.is_group(group) {
                    return Err("This category is no longer there.".into());
                }
                let (from, mut to) = (all.order(face.group), all.order(group));
                if face.group != group {
                    if to.len() >= ROOM {
                        return Err(format!("A category holds up to {ROOM} tags."));
                    }
                    if all.clash(id, &face.name, group) {
                        return Err(TAKEN.into());
                    }
                }
                let mut orders = vec![(face.group, from.clone())];
                if face.group != group {
                    orders.push((group, to.clone()));
                }
                to.retain(|other| *other != id);
                to.insert(at.min(to.len()), id);
                if face.group == group && to == from {
                    return Ok(json!({"step": null, "tracks": []}));
                }
                if face.group != group {
                    let left = from.into_iter().filter(|other| *other != id).collect();
                    all.set(id, Face { name: face.name, group });
                    all.arrange(face.group, left);
                }
                all.arrange(group, to);
                let step = all.act(Act::Shift { id, was: face.group, now: group, orders });
                Ok(json!({"step": step, "tracks": all.holders(id)}))
            }),
            Ask::Without { ids } => {
                let changed = self.hidden != ids;
                self.hidden = ids;
                Ok(json!(changed))
            }
            Ask::Host { ids } => Ok(json!(self.base.host(&ids))),
            Ask::Marks { tracks } => {
                let view = self.view();
                let mut count: BTreeMap<Id, usize> = BTreeMap::new();
                tracks.iter().flat_map(|track| view.tags(track)).for_each(|tag| *count.entry(tag).or_default() += 1);
                Ok(json!(count))
            }
            Ask::Fits { tags, all } => {
                let view = self.view();
                let wanted: Vec<Id> = tags.into_iter().filter(|tag| view.rank.contains_key(tag)).collect();
                let fits = |track: &&String| {
                    let has = view.tags(track);
                    if all { wanted.iter().all(|tag| has.contains(tag)) } else { wanted.iter().any(|tag| has.contains(tag)) }
                };
                Ok(json!(if wanted.is_empty() { vec![] } else { self.base.ids.iter().filter(fits).collect() }))
            }
            Ask::Tagged => {
                let view = self.view();
                Ok(json!(self.base.ids.iter().filter(|track| !view.tags(track).is_empty()).collect::<Vec<_>>()))
            }
            Ask::Comments { tracks, on, panel } => {
                let view = self.view();
                let names = self.names();
                let next = tracks.into_iter().filter_map(|(track, text)| {
                    let mut tags = if panel { view.ranked(&track) } else { view.tags(&track) };
                    if panel && !on {
                        tags.retain(|tag| self.said.loose.contains_key(tag));
                    }
                    self.said.rewrite(&text, &tags, &names, |tag| view.rank.get(&tag).map_or("", |rank| rank.1), on, panel).map(|new| (track, new))
                });
                Ok(json!(next.collect::<Vec<_>>()))
            }
            Ask::Hear { tracks, whole, edited } => Ok(json!(self.hear(tracks, whole, edited)?)),
            Ask::Keep { tracks } => {
                let names = self.names();
                Ok(json!(tracks.into_iter().map(|(track, old, new)| (track, said::keep(&old, &new, &names))).collect::<Vec<_>>()))
            }
            Ask::Adopt { tracks } => self.change(|all| {
                let acts = all.adopt(tracks.as_deref());
                Ok(json!(if acts.is_empty() { None } else { Some(all.push(Step { acts, ..Step::default() })) }))
            }),
            Ask::Match { step } => self.change(|all| {
                let acts = all.adopt(None);
                if let Some(step) = all.now.steps.iter_mut().find(|own| Some(own.id) == step) {
                    step.acts.extend(acts);
                }
                let view = all.view();
                let bare = all.base.ids.iter().filter(|track| !all.hidden.contains(*track) && view.tags(track).iter().any(|tag| !all.said.has(track, *tag)));
                Ok(json!(bare.collect::<Vec<_>>()))
            }),
            Ask::Noted { step, notes, written } => self.change(|all| {
                match all.now.steps.iter_mut().find(|s| Some(s.id) == step) {
                    Some(step) => {
                        step.notes.extend(notes);
                        step.written = written.or(step.written);
                        Ok(json!(step.id))
                    }
                    None => Ok(json!(all.push(Step { notes, written, ..Step::default() }))),
                }
            }),
            Ask::Undo { step } => self.change(|all| all.undo(step)),
            Ask::Last => {
                self.refresh();
                Ok(json!(self.now.steps.iter().rev().find(|step| self.undoable(step)).map_or(0, |step| step.id)))
            }
            Ask::Plan { without, said, only } => Ok(self.plan(&without, said, only)),
            Ask::Sent { without, turn } => {
                self.change(|all| {
                    all.sent(&without);
                    Ok(())
                })?;
                if let Some(last) = &self.now.last {
                    turns::keep(self.folder.as_deref().filter(|_| self.saves), turn.as_deref(), PART, last);
                }
                Ok(Value::Null)
            }
            Ask::Restored => self.change(|all| {
                if let Some(last) = all.now.last.take() {
                    all.gone(last);
                }
                Ok(Value::Null)
            }),
            Ask::Rewind(ways) => {
                let folder = self.folder.clone().filter(|_| self.saves);
                self.change(|all| {
                    all.now.last = None;
                    ways.walk(folder.as_deref(), PART, |turn, out| if out { all.gone(turn) } else { all.again(turn) });
                    Ok(Value::Null)
                })
            }
        }
    }

    pub fn ask(&mut self, bytes: &[u8]) -> &[u8] {
        let answer = serde_json::from_slice::<Ask>(bytes).map_err(|e| e.to_string()).and_then(|ask| self.answer(ask));
        let answer = match answer {
            Ok(value) => json!({"ok": value}),
            Err(why) => json!({"error": why}),
        };
        self.reply = serde_json::to_vec(&answer).unwrap_or_default();
        &self.reply
    }

    fn take(&mut self, old: &mut Self) {
        self.hidden = std::mem::take(&mut old.hidden);
        self.said = std::mem::take(&mut old.said);
        if self.saves {
            self.refresh();
        } else {
            self.now = std::mem::take(&mut old.now);
            self.base.host(old.base.guests());
        }
        if !self.base.groups.is_empty() {
            let _ = self.change(|all| {
                all.settle();
                Ok(())
            });
        }
    }
}

unsafe fn text<'a>(from: *const u8, length: usize) -> &'a [u8] {
    if from.is_null() || length == 0 { &[] } else { std::slice::from_raw_parts(from, length) }
}

/// # Safety
/// folder is null or points to length readable bytes. nu_mytags_close releases the result.
#[no_mangle]
pub unsafe extern "C" fn nu_mytags_open(folder: *const u8, length: usize, saves: bool) -> *mut MyTags {
    let folder = (!folder.is_null()).then(|| PathBuf::from(OsStr::from_bytes(text(folder, length))));
    Box::into_raw(Box::new(MyTags::open(folder, saves)))
}

/// # Safety
/// all comes from nu_mytags_open, ask points to length readable bytes and size is writable.
/// The result belongs to all and is valid until the next call.
#[no_mangle]
pub unsafe extern "C" fn nu_mytags_ask(all: *mut MyTags, ask: *const u8, length: usize, size: *mut usize) -> *const u8 {
    let (Some(all), false) = (all.as_mut(), size.is_null()) else { return std::ptr::null() };
    let reply = all.ask(text(ask, length));
    *size = reply.len();
    reply.as_ptr()
}

/// # Safety
/// Both come from nu_mytags_open and are not the same.
#[no_mangle]
pub unsafe extern "C" fn nu_mytags_take(new: *mut MyTags, old: *mut MyTags) {
    if let (Some(new), Some(old)) = (new.as_mut(), old.as_mut()) {
        new.take(old);
    }
}

/// # Safety
/// all is null or comes from nu_mytags_open and is not used again.
#[no_mangle]
pub unsafe extern "C" fn nu_mytags_close(all: *mut MyTags) {
    if !all.is_null() {
        drop(Box::from_raw(all));
    }
}

#[cfg(test)]
#[path = "mytags_tests.rs"]
mod tests;
