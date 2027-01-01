use super::files::{number, Paths};
use super::look::short;
use crate::journal::{exclusive, settled, BARRIER};
use crate::tags::aside;
use crate::removal::{Cut, Gone};
use crate::turns::{self, Ways};
use crate::unsaved;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::os::unix::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE: &str = "added.json";
pub const ROOM: &str = "added";
const VERSION: u64 = 1;
const STEPS: usize = 64;
const PART: &str = "added";
const NEWER: &str = "A newer NU CRATE saved the list of added tracks. Update NU CRATE to change it.";
const SENT: &str = "Rekordbox already has these tracks. Restore the backup in Publish to take them back.";

type Mark = (u64, u64, i64, i64);
type Lists = HashMap<String, Vec<String>>;

fn no(value: &bool) -> bool {
    !value
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scan {
    #[default]
    Waiting,
    Done,
    Failed,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Record {
    pub song: Value,
    #[serde(default)]
    pub facts: Value,
    #[serde(default)]
    pub extra: Value,
    #[serde(default)]
    pub scan: Scan,
    #[serde(default, skip_serializing_if = "no")]
    pub doubt: bool,
    #[serde(default, skip_serializing_if = "no")]
    pub sent: bool,
    #[serde(default, skip_serializing_if = "no")]
    pub back: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "no")]
    pub twice: bool,
}

impl Record {
    fn text(&self, field: &str) -> &str {
        self.song[field].as_str().unwrap_or("")
    }
    pub fn id(&self) -> &str {
        self.text("id")
    }
    pub fn uuid(&self) -> &str {
        self.text("uuid")
    }
    pub fn path(&self) -> &str {
        self.text("path")
    }
    fn sound(&self) -> bool {
        self.song.is_object() && !self.id().is_empty() && !self.uuid().is_empty() && self.path().starts_with('/')
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Put {
    pub list: String,
    pub track: String,
    pub at: usize,
    pub of: usize,
    pub before: Option<String>,
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "no")]
    pub sent: bool,
    #[serde(default, skip_serializing_if = "no")]
    pub back: bool,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Own {
    pub list: String,
    pub tracks: Vec<String>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
struct Step {
    id: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    songs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    puts: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    own: Vec<Own>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    made: Vec<String>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
struct Saved {
    version: u64,
    songs: Vec<Record>,
    #[serde(default)]
    puts: Vec<Put>,
    #[serde(default)]
    steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last: Option<(Vec<Record>, Vec<Put>)>,
    #[serde(default, skip_serializing_if = "none")]
    passed: u64,
}

fn none(passed: &u64) -> bool {
    *passed == 0
}

#[derive(Deserialize)]
struct Taken {
    songs: Vec<Gone>,
    cuts: Vec<Cut>,
}

#[derive(Default)]
struct Left {
    songs: HashSet<String>,
    cuts: Vec<Cut>,
}

impl Left {
    fn take(&mut self, found: Option<(Vec<Gone>, Vec<Cut>)>) {
        let (songs, cuts) = found.unwrap_or_default();
        self.songs.extend(songs.into_iter().map(|song| song.uuid));
        self.cuts.extend(cuts);
    }

    fn cut(&mut self, put: &Put) -> bool {
        let found = self.cuts.iter().position(|cut| cut.list == put.list && cut.track == put.track);
        found.map(|at| self.cuts.remove(at)).is_some()
    }
}

#[derive(Default)]
pub struct Added {
    folder: Option<PathBuf>,
    saves: bool,
    now: Saved,
    mark: Option<Mark>,
    blocked: bool,
    note: Option<String>,
    turn: u64,
    reply: Vec<u8>,
}

#[derive(Deserialize)]
struct Fresh {
    song: Value,
    #[serde(default)]
    facts: Value,
    #[serde(default)]
    extra: Value,
    #[serde(default)]
    twice: bool,
}

#[derive(Deserialize)]
struct Place {
    list: String,
    ids: Vec<String>,
    at: usize,
    tracks: Vec<String>,
}

#[derive(Deserialize)]
struct Sound {
    id: String,
    #[serde(default)]
    bpm: Option<f64>,
    #[serde(default)]
    first: Option<f64>,
    #[serde(default)]
    sure: Option<bool>,
    #[serde(default)]
    anlz: Option<String>,
    #[serde(default)]
    failed: bool,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Ask {
    State,
    Place {
        #[serde(default)] fresh: bool,
        #[serde(default)] known: HashMap<String, String>,
        #[serde(default)] paths: HashMap<String, (String, String)>,
        #[serde(default)] candidates: Vec<(String, String, String)>,
        #[serde(default)] lists: Lists,
        #[serde(default)] hidden: HashSet<String>,
        #[serde(default)] kept: HashSet<String>,
    },
    Drop {
        #[serde(default)] songs: Vec<Fresh>,
        #[serde(default)] puts: Vec<Place>,
        #[serde(default)] own: Vec<Own>,
        #[serde(default)] made: Vec<String>,
        #[serde(default)] into: Option<u64>,
    },
    Undo { #[serde(default)] step: Option<u64>, #[serde(default)] own: HashSet<String>, #[serde(default)] hidden: HashSet<String> },
    Scans { found: Vec<Sound> },
    Source { id: String, #[serde(default)] sum: Option<String> },
    Path { id: String, path: String, #[serde(default)] force: bool },
    Step { #[serde(default)] step: Option<u64>, #[serde(default)] own: HashSet<String>, #[serde(default)] hidden: HashSet<String> },
    Moved { from: String, to: String, #[serde(default)] own: bool },
    Rows,
    Plan { #[serde(default)] songs: bool, #[serde(default)] puts: bool, #[serde(default)] hidden: HashSet<String>, #[serde(default)] lists: Lists },
    Sent { #[serde(default)] songs: HashSet<String>, #[serde(default)] lists: HashSet<String>, #[serde(default)] turn: Option<String> },
    Restored,
    Rewind(Ways),
}

fn mark(path: &Path) -> Option<Mark> {
    let info = std::fs::metadata(path).ok()?;
    Some((info.ino(), info.len(), info.mtime(), info.mtime_nsec()))
}

fn count(ids: &[String], track: &str) -> usize {
    ids.iter().filter(|id| *id == track).count()
}

#[test]
fn batch_puts_match_sequential_insertion_with_existing_and_returned_tracks() {
    for n in [1, 8, 9, 75] {
        for at in [0, 2, 5, 99] {
            let mut all = Added::open(None, false);
            let mut ids: Vec<_> = ["x", "x", "y", "z", "x"].map(String::from).to_vec();
            all.put(Place { list: "p".into(), ids: vec![], at: 0, tracks: vec!["x".into(), "x".into(), "q".into()] });
            all.now.puts[0].back = true;
            all.now.puts[1].sent = true;
            let mut expected = all.now.puts.clone();
            let tracks: Vec<_> = (0..n).map(|i| ["q", "x", "y", "x"][i % 4].to_owned()).collect();
            all.put(Place { list: "p".into(), ids: ids.clone(), at, tracks: tracks.clone() });
            for (i, track) in tracks.into_iter().enumerate() {
                let pos = (at + i).min(ids.len());
                let mine = expected.iter().filter(|p| p.list == "p" && p.track == track && !p.back).count();
                expected.push(Put {
                    list: "p".into(), track: track.clone(), at: pos, of: count(&ids, &track).saturating_sub(mine),
                    before: pos.checked_sub(1).map(|j| ids[j].clone()), after: ids.get(pos).cloned(), sent: false, back: false,
                });
                ids.insert(pos, track);
            }
            assert_eq!(all.now.puts, expected);
            for base in [vec![], vec!["z".to_owned()], ["x", "x", "y", "z", "x"].map(String::from).to_vec()] {
                let mut old = base.clone();
                for p in &expected[3..] { old.insert(spot(p, &old), p.track.clone()); }
                assert_eq!(placed(all.now.puts[3..].iter(), &base), old);
            }
        }
    }
}

#[test]
fn replay_rechecks_anchors_and_settles_each_list_independently() {
    let mut all = Added::open(None, false);
    let base = ["a", "b", "c"].map(String::from).to_vec();
    let add = |list: &str, at, ids, tracks| Place { list: list.to_owned(), ids, at, tracks };
    all.put(add("A", 1, base.clone(), vec!["x".to_owned(); 9]));
    let first = placed(all.now.puts.iter(), &base);
    all.put(add("A", 0, first, vec!["y".to_owned(); 2]));
    let mut moved = base.clone();
    moved.insert(0, "m".into());
    let mut expected = moved.clone();
    for p in &all.now.puts { expected.insert(spot(p, &expected), p.track.clone()); }
    all.put(add("B", 1, base.clone(), vec!["z".to_owned()]));
    all.now.puts.last_mut().unwrap().back = true;
    all.put(add("missing", 0, vec![], vec!["q".to_owned()]));
    let lists = HashMap::from([("A".into(), moved), ("B".into(), vec!["z".into()])]);
    let reply = all.place(true, &HashMap::new(), &HashMap::new(), &lists, &HashSet::new(), &HashSet::new());
    assert_eq!(reply["lists"], json!({"A":expected}));
    assert_eq!(all.now.puts.len(), 12);
    assert!(all.now.puts.last().unwrap().back);
}

fn spot(put: &Put, ids: &[String]) -> usize {
    let before = |at: usize| at.checked_sub(1).and_then(|n| ids.get(n));
    let near = |found: Vec<usize>| found.into_iter().min_by_key(|at| at.abs_diff(put.at));
    let (left, right) = (put.before.as_ref(), put.after.as_ref());
    if put.at <= ids.len() && before(put.at) == left && ids.get(put.at) == right {
        return put.at;
    }
    let all = 0..=ids.len();
    near(all.clone().filter(|&at| before(at) == left && ids.get(at) == right).collect())
        .or_else(|| left.and_then(|_| near(all.clone().filter(|&at| before(at) == left).collect())))
        .or_else(|| right.and_then(|_| near(all.filter(|&at| ids.get(at) == right).collect())))
        .unwrap_or(put.at.min(ids.len()))
}

fn placed<'a>(puts: impl Iterator<Item = &'a Put>, ids: &[String]) -> Vec<String> {
    let mut ids = ids.to_vec();
    let mut puts = puts.peekable();
    while let Some(put) = puts.next() {
        let at = spot(put, &ids);
        if puts.peek().is_none() || at != put.at || at.checked_sub(1).and_then(|i| ids.get(i)) != put.before.as_ref()
            || ids.get(at) != put.after.as_ref() {
            ids.insert(at, put.track.clone());
            continue;
        }
        let mut run = vec![put.track.clone()];
        while let Some(next) = puts.next_if(|next| {
            next.at == at + run.len() && next.before.as_ref() == run.last() && next.after == put.after
        }) {
            run.push(next.track.clone());
        }
        ids.splice(at..at, run);
    }
    ids
}

fn stamp() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs())
}

impl Added {
    pub fn open(folder: Option<PathBuf>, saves: bool) -> Self {
        let mut all = Self { saves: saves && folder.is_some(), folder, ..Self::default() };
        all.now.version = VERSION;
        all.refresh();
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
            self.note = Some(unsaved::shut("The list of added tracks"));
            return;
        };
        let version = serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| v["version"].as_u64());
        match serde_json::from_slice::<Saved>(&bytes) {
            _ if version.is_some_and(|n| n > VERSION) => {
                self.blocked = true;
                self.note = Some(NEWER.into());
            }
            Ok(saved) if saved.version == VERSION && saved.songs.iter().all(Record::sound) => {
                self.now = saved;
                self.mark = there;
                self.turn += 1;
            }
            _ if !self.saves => self.note = Some("The list of added tracks is damaged.".into()),
            _ => match aside(&path) {
                Ok(()) => {
                    self.mark = None;
                    self.note = Some("The list of added tracks was damaged. Add the tracks that Rekordbox does not have yet once more. The old file is kept in the data folder.".into());
                }
                Err(_) => {
                    self.blocked = true;
                    self.note = Some(unsaved::broken("added tracks"));
                }
            },
        }
    }

    fn save(&mut self) -> io::Result<()> {
        let Some(path) = self.path().filter(|_| self.saves) else { return Ok(()) };
        if self.blocked {
            return Err(ErrorKind::PermissionDenied.into());
        }
        write(&path, &serde_json::to_vec(&self.now)?)?;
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
                return Err(unsaved::failed("The list of added tracks", self.note.as_deref().filter(|_| self.blocked), &error));
            }
            self.turn += 1;
        }
        Ok(answer)
    }

    fn record(&mut self, id: &str) -> Option<&mut Record> {
        self.now.songs.iter_mut().find(|r| r.id() == id)
    }

    fn sweep(&self) {
        let Some(room) = self.folder.as_ref().filter(|_| self.saves && !self.blocked).map(|f| f.join(ROOM)) else { return };
        let last = self.now.last.iter().flat_map(|l| &l.0);
        let known: HashSet<&str> = self.now.songs.iter().chain(last).map(Record::uuid).collect();
        for entry in std::fs::read_dir(room).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.len() == 36 && !known.contains(name.as_str()) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }

    fn undoable(&self, step: &Step, own: &HashSet<String>, hidden: &HashSet<String>) -> bool {
        step.songs.iter().any(|id| !hidden.contains(id) && self.now.songs.iter().any(|r| r.id() == id && !r.sent))
            || step.puts.iter().any(|(list, track)| self.now.puts.iter().any(|p| p.list == *list && p.track == *track && !p.sent))
            || step.own.iter().any(|o| own.contains(&o.list))
            || step.made.iter().any(|id| own.contains(id))
    }

    fn undo(&mut self, wanted: Option<u64>, own: &HashSet<String>, hidden: &HashSet<String>) -> Result<Value, String> {
        let found = self.now.steps.iter().rposition(|step| wanted.map_or_else(|| self.undoable(step, own, hidden), |id| step.id == id));
        let Some(at) = found else { return Ok(json!({"done": false})) };
        if !self.undoable(&self.now.steps[at], own, hidden) {
            return if self.now.steps[at].songs.iter().any(|id| self.now.songs.iter().any(|r| r.id() == id && r.sent)) { Err(SENT.into()) } else { Ok(json!({"done": false})) };
        }
        let step = self.now.steps.remove(at);
        let gone: HashSet<String> = step.songs.iter().filter(|id| self.now.songs.iter().any(|r| r.id() == id.as_str() && !r.sent)).cloned().collect();
        self.now.songs.retain(|r| !gone.contains(r.id()));
        let mut lists: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (list, track) in step.puts.iter().rev() {
            if let Some(n) = self.now.puts.iter().rposition(|p| p.list == *list && p.track == *track && !p.sent) {
                self.now.puts.remove(n);
                lists.entry(list.clone()).or_default().push(track.clone());
            }
        }
        self.now.puts.retain(|p| !gone.contains(&p.track));
        let songs: Vec<&String> = step.songs.iter().filter(|id| gone.contains(*id)).collect();
        Ok(json!({"done": true, "songs": songs, "lists": lists, "own": step.own, "made": step.made}))
    }

    fn place(&mut self, fresh: bool, known: &HashMap<String, String>, paths: &HashMap<String, (String, String)>, lists: &Lists, hidden: &HashSet<String>, kept: &HashSet<String>) -> Value {
        let there = |r: &Record| known.get(r.id()).is_some_and(|uuid| uuid == r.uuid());
        if fresh && !self.blocked {
            let before = self.now.songs.len();
            let _ = self.change(|all| {
                all.now.songs.retain_mut(|r| {
                    let there = there(r);
                    if r.back {
                        r.back = there;
                        return true;
                    }
                    r.sent = false;
                    !there && !(hidden.contains(r.id()) && (!kept.contains(r.id()) || paths.contains_key(r.id())))
                });
                let mut demand = HashMap::new();
                if all.now.puts.len() > 8 {
                    for p in &all.now.puts {
                        if let Some((list, _)) = lists.get_key_value(&p.list) {
                            *demand.entry(list).or_insert(0usize) += 1;
                        }
                    }
                }
                let mut counts = HashMap::new();
                all.now.puts.retain_mut(|p| {
                    let more = lists.get_key_value(&p.list).map(|(list, ids)| {
                        if demand.get(list).copied().unwrap_or(0) <= 8 {
                            return count(ids, &p.track) > p.of;
                        }
                        let occurrences = counts.entry(list).or_insert_with(|| {
                            let mut by_id = HashMap::new();
                            for id in ids { *by_id.entry(id).or_insert(0usize) += 1; }
                            by_id
                        });
                        occurrences.get(&p.track).copied().unwrap_or(0) > p.of
                    });
                    if p.back {
                        p.back = more == Some(true);
                        return more.is_some();
                    }
                    more == Some(false) && !p.sent
                });
                for r in all.now.songs.iter_mut().filter(|r| !r.back && r.next.is_none()) {
                    if known.get(r.id()).is_some_and(|uuid| uuid != r.uuid()) && !paths.contains_key(r.id()) {
                        r.next = Some(number(|id| known.contains_key(id)));
                    }
                }
                Ok(())
            });
            if self.now.songs.len() != before {
                self.sweep();
            }
        }
        let mut moves = Vec::new();
        let mut songs = Vec::new();
        for r in &self.now.songs {
            if there(r) {
                continue;
            }
            let shown = hidden.contains(r.id());
            match (paths.get(r.id()), known.get(r.id())) {
                (Some((to, uuid)), _) if !shown => moves.push(json!({"from": r.id(), "was": r.uuid(), "to": to, "uuid": uuid, "own": false, "song": r.song})),
                (None, Some(_)) if !shown => {
                    if let Some(to) = &r.next {
                        moves.push(json!({"from": r.id(), "was": r.uuid(), "to": to, "uuid": r.uuid(), "own": true, "song": r.song}));
                    }
                }
                (_, Some(_)) => {}
                _ => songs.push(json!({"song": r.song, "facts": r.facts})),
            }
        }
        let mut next: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (list, ids) in lists {
            let puts: Vec<&Put> = self.now.puts.iter().filter(|p| p.list == *list && !p.back).collect();
            if !puts.is_empty() {
                next.insert(list, placed(puts.into_iter(), ids));
            }
        }
        json!({"songs": songs, "lists": next, "moves": moves, "turn": self.turn, "note": self.note.take()})
    }

    fn state(&mut self) -> Value {
        let songs: Vec<Value> = self.now.songs.iter().map(|r| json!({"id": r.id(), "uuid": r.uuid(), "path": r.path(), "sent": r.sent, "back": r.back, "scan": r.scan, "doubt": r.doubt.then(|| r.song["bpm"].clone()), "seconds": r.song["duration"], "source": r.source, "twice": r.twice, "title": r.song["title"]})).collect();
        let mut lists: Vec<&str> = self.now.puts.iter().filter(|p| !p.sent && !p.back).map(|p| p.list.as_str()).collect();
        lists.dedup();
        let every: HashSet<&str> = self.now.puts.iter().map(|p| p.list.as_str()).collect();
        json!({"songs": songs, "lists": every, "open": lists, "turn": self.turn, "note": self.note.take()})
    }

    fn put(&mut self, place: Place) -> Vec<(String, String)> {
        let Place { list, ids, at, tracks } = place;
        let mut done = Vec::with_capacity(tracks.len());
        let mut counts = HashMap::new();
        if tracks.len() > 8 {
            for track in &tracks { counts.insert(track, 0usize); }
            for id in &ids {
                if let Some(n) = counts.get_mut(id) { *n += 1; }
            }
            for p in &self.now.puts {
                if !p.back && p.list == list {
                    if let Some(n) = counts.get_mut(&p.track) { *n = n.saturating_sub(1); }
                }
            }
        }
        let start = at.min(ids.len());
        let mut before = start.checked_sub(1).map(|i| ids[i].clone());
        let after = ids.get(start).cloned();
        let old = self.now.puts.len();
        for (n, track) in tracks.iter().enumerate() {
            let of = counts.get(track).copied().unwrap_or_else(|| {
                let mine = self.now.puts[..old].iter().filter(|p| p.list == list && p.track == *track && !p.back).count();
                count(&ids, track).saturating_sub(mine)
            });
            self.now.puts.push(Put { list: list.clone(), track: track.clone(), at: start + n, of, before, after: after.clone(), sent: false, back: false });
            before = Some(track.clone());
            done.push((list.clone(), track.clone()));
        }
        done
    }

    fn drop(&mut self, songs: Vec<Fresh>, puts: Vec<Place>, own: Vec<Own>, made: Vec<String>, into: Option<u64>) -> Result<Value, String> {
        let known: HashSet<String> = self.now.songs.iter().map(|r| r.id().to_owned()).collect();
        let mut fresh: Vec<Record> = songs.into_iter().map(|s| Record { song: s.song, facts: s.facts, extra: s.extra, twice: s.twice, ..Record::default() }).collect();
        let held: Vec<String> = fresh.iter().map(|r| r.id().to_owned()).filter(|id| into.is_some() && known.contains(id)).collect();
        fresh.retain(|r| !held.iter().any(|id| id == r.id()));
        if fresh.iter().any(|r| !r.sound() || known.contains(r.id())) {
            return Err("These tracks could not be added. Try again.".into());
        }
        let ids: Vec<String> = fresh.iter().map(|r| r.id().to_owned()).collect();
        if !fresh.is_empty() {
            fresh.append(&mut self.now.songs);
            self.now.songs = fresh;
        }
        let puts: Vec<(String, String)> = puts.into_iter().flat_map(|place| self.put(place)).collect();
        let joined = into.and_then(|id| self.now.steps.iter().position(|s| s.id == id).or_else(|| self.now.steps.iter().rposition(|s| s.songs.iter().any(|id| held.contains(id)))));
        if let Some(at) = joined {
            let step = &mut self.now.steps[at];
            step.songs.extend(ids);
            step.puts.extend(puts);
            step.own.extend(own);
            step.made.extend(made);
            return Ok(json!(step.id));
        }
        let id = self.now.steps.iter().map(|s| s.id).max().unwrap_or(0).max(stamp()) + 1;
        if self.now.steps.len() >= STEPS {
            self.now.steps.remove(0);
        }
        self.now.steps.push(Step { id, songs: ids, puts, own, made });
        Ok(json!(id))
    }

    fn sent(&mut self, songs: &HashSet<String>, lists: &HashSet<String>) -> Result<(), String> {
        let (mut gone, mut puts) = (Vec::new(), Vec::new());
        let held: HashSet<String> = self.now.songs.iter().map(|r| r.id().to_owned()).filter(|id| !songs.contains(id)).collect();
        for r in self.now.songs.iter_mut().filter(|r| songs.contains(r.id())) {
            gone.push(r.clone());
            r.sent = true;
        }
        for p in self.now.puts.iter_mut().filter(|p| lists.contains(&p.list) && !held.contains(&p.track)) {
            puts.push(p.clone());
            p.sent = true;
        }
        self.now.last = (!gone.is_empty() || !puts.is_empty()).then_some((gone, puts));
        Ok(())
    }

    fn out(&mut self, (songs, puts): (Vec<Record>, Vec<Put>)) {
        let ids: HashSet<String> = songs.iter().map(|r| r.id().to_owned()).collect();
        self.now.songs.retain(|r| !ids.contains(r.id()));
        let mut songs: Vec<Record> = songs.into_iter().map(|r| Record { back: true, sent: false, ..r }).collect();
        for r in &mut songs {
            if r.text("anlz").starts_with('/') && !Path::new(r.text("anlz")).is_file() {
                (r.scan, r.doubt, r.song["anlz"]) = (Scan::Waiting, false, json!(""));
            }
        }
        songs.append(&mut self.now.songs);
        self.now.songs = songs;
        let same = |a: &Put, b: &Put| (&a.list, &a.track, a.at, a.of) == (&b.list, &b.track, b.at, b.of);
        self.now.puts.retain(|p| !puts.iter().any(|old| same(old, p) || old.list == p.list && old.track == p.track && p.sent));
        let mut puts: Vec<Put> = puts.into_iter().map(|p| Put { back: true, sent: false, ..p }).collect();
        puts.append(&mut self.now.puts);
        self.now.puts = puts;
    }

    fn again(&mut self, (songs, puts): &(Vec<Record>, Vec<Put>)) {
        let uuids: HashSet<&str> = songs.iter().map(Record::uuid).collect();
        for r in self.now.songs.iter_mut().filter(|r| uuids.contains(r.uuid())) {
            (r.sent, r.back) = (true, false);
        }
        for old in puts {
            if let Some(p) = self.now.puts.iter_mut().find(|p| p.list == old.list && p.track == old.track && p.of == old.of) {
                (p.sent, p.back) = (true, false);
            }
        }
    }

    fn answer(&mut self, ask: Ask) -> Result<Value, String> {
        match ask {
            Ask::State => {
                self.refresh();
                Ok(self.state())
            }
            Ask::Place { fresh, known, mut paths, candidates, lists, hidden, kept } => {
                self.refresh();
                if !candidates.is_empty() {
                    let mut places = Paths::default();
                    for (at, (_, _, path)) in candidates.iter().enumerate() {
                        places.put(path, at);
                    }
                    for song in &self.now.songs {
                        if let Some(at) = places.get(song.path(), |i| &candidates[i].2) {
                            let (id, uuid, _) = &candidates[at];
                            paths.insert(song.id().to_owned(), (id.clone(), uuid.clone()));
                        }
                    }
                }
                Ok(self.place(fresh, &known, &paths, &lists, &hidden, &kept))
            }
            Ask::Drop { songs, puts, own, made, into } => self.change(|all| all.drop(songs, puts, own, made, into)),
            Ask::Undo { step, own, hidden } => {
                let answer = self.change(|all| all.undo(step, &own, &hidden));
                self.sweep();
                answer
            }
            Ask::Scans { found } => self.change(|all| {
                let mut songs = Vec::new();
                for sound in found {
                    let Some(r) = all.record(&sound.id) else { continue };
                    if sound.failed {
                        r.scan = Scan::Failed;
                    }
                    if let Some(anlz) = sound.anlz {
                        (r.scan, r.doubt, r.song["anlz"]) = (Scan::Done, sound.sure == Some(false), json!(anlz));
                        if let (Some(bpm), Some(first)) = (sound.bpm.filter(|b| *b > 0.0), sound.first) {
                            (r.song["bpm"], r.song["first"]) = (json!(bpm), json!(first));
                        }
                    }
                    songs.push(json!({"song": r.song, "facts": r.facts}));
                }
                Ok(json!(songs))
            }),
            Ask::Source { id, sum } => self.change(|all| {
                if let Some(r) = all.record(&id) {
                    r.source = sum;
                }
                Ok(Value::Null)
            }),
            Ask::Step { step, own, hidden } => {
                let found = self.now.steps.iter().rfind(|s| step.map_or_else(|| self.undoable(s, &own, &hidden), |id| s.id == id));
                Ok(found.map_or(Value::Null, |s| {
                    let songs: Vec<&String> = s.songs.iter().filter(|id| self.now.songs.iter().any(|r| r.id() == id.as_str() && !r.sent)).collect();
                    json!({"id": s.id, "songs": songs})
                }))
            }
            Ask::Path { id, path, force } => {
                let tags = match crate::tagfile::read(&path) {
                    Err(why) if !force => return Err(why),
                    found => found.ok(),
                };
                self.change(|all| {
                    let r = all.record(&id).ok_or("This track is gone.")?;
                    (r.song["path"], r.source) = (json!(path), None);
                    if tags.is_some() {
                        r.scan = Scan::Waiting;
                    }
                    if let (Some(facts), Some(tags)) = (r.facts.as_object_mut(), &tags) {
                        let size = std::fs::metadata(&path).map_or(tags.size, |i| i.len());
                        for (name, number) in [("b", u64::from(tags.bitrate)), ("r", u64::from(tags.sample_rate)), ("t", u64::from(tags.bits.max(16))), ("s", size)] {
                            facts.insert(name.into(), json!(number));
                        }
                    }
                    if r.extra.is_object() {
                        r.extra["kind"] = json!(short(&path));
                    }
                    Ok(json!([{"song": r.song, "facts": r.facts}]))
                })
            }
            Ask::Moved { from, to, own } => {
                let answer = self.change(|all| {
                    if own {
                        if let Some(r) = all.record(&from) {
                            (r.song["id"], r.next) = (json!(to), None);
                        }
                    } else {
                        all.now.songs.retain(|r| r.id() != from);
                    }
                    let swap = |id: &mut String| if *id == from { id.clone_from(&to) };
                    for put in &mut all.now.puts {
                        swap(&mut put.track);
                        put.before.iter_mut().for_each(swap);
                        put.after.iter_mut().for_each(swap);
                    }
                    for step in &mut all.now.steps {
                        step.songs.iter_mut().for_each(swap);
                        step.puts.iter_mut().for_each(|p| swap(&mut p.1));
                        step.own.iter_mut().flat_map(|o| &mut o.tracks).for_each(swap);
                        if !own {
                            step.songs.retain(|id| *id != to);
                        }
                    }
                    Ok(Value::Null)
                });
                self.sweep();
                answer
            }
            Ask::Rows => Ok(Value::Array(self.now.songs.iter().filter(|r| !r.back).map(row).collect())),
            Ask::Plan { songs, puts, hidden, lists } => {
                let ready = |r: &&Record| !hidden.contains(r.id()) && !r.sent && !r.back && r.next.is_none();
                let all = self.now.songs.iter().filter(ready).count();
                let done: Vec<&Record> = self.now.songs.iter().filter(ready).filter(|r| r.scan != Scan::Waiting && r.source.is_none()).collect();
                let sent: Vec<&Record> = done.iter().copied().filter(|r| songs && Path::new(r.path()).is_file()).collect();
                let (left, lost) = (all - done.len(), if songs { done.len() - sent.len() } else { 0 });
                let ids: HashSet<&str> = sent.iter().map(|r| r.id()).collect();
                let held: HashSet<&str> = self.now.songs.iter().map(|r| r.id()).filter(|id| !ids.contains(id)).collect();
                let mut plan = Vec::new();
                for (list, was) in lists {
                    let mine: Vec<&Put> = self.now.puts.iter().filter(|p| puts && p.list == list && !p.sent && !p.back && !held.contains(p.track.as_str())).collect();
                    if !mine.is_empty() {
                        plan.push(json!({"id": list, "now": placed(mine.into_iter(), &was), "was": was}));
                    }
                }
                let songs: Vec<Value> = sent.iter().map(|r| json!({"song": r.song, "facts": r.facts, "extra": r.extra})).collect();
                Ok(json!({"version": 1, "songs": songs, "lists": plan, "left": left, "lost": lost}))
            }
            Ask::Sent { songs, lists, turn } => {
                self.change(|all| all.sent(&songs, &lists))?;
                if let Some(last) = &self.now.last {
                    turns::keep(self.folder.as_deref().filter(|_| self.saves), turn.as_deref(), PART, last);
                }
                Ok(Value::Null)
            }
            Ask::Restored => self.change(|all| {
                if let Some(last) = all.now.last.take() {
                    all.out(last);
                }
                Ok(Value::Null)
            }),
            Ask::Rewind(ways) => {
                let folder = self.folder.clone().filter(|_| self.saves);
                self.change(|all| {
                    all.now.last = None;
                    if !ways.fresh(&mut all.now.passed) {
                        return Ok(Value::Null);
                    }
                    let mut left = Left::default();
                    if let Some(folder) = &folder {
                        left.take(std::fs::read(folder.join(crate::removal::FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).map(|now: Taken| (now.songs, now.cuts)));
                    }
                    for turn in &ways.out {
                        if let Some((mut songs, mut puts)) = turns::read::<(Vec<Record>, Vec<Put>)>(folder.as_deref(), turn, PART) {
                            songs.retain(|r| !left.songs.contains(r.uuid()));
                            puts.retain(|p| !left.cut(p));
                            all.out((songs, puts));
                        }
                        left.take(turns::read(folder.as_deref(), turn, crate::removal::PART));
                    }
                    for turn in &ways.again {
                        if let Some(turn) = turns::read(folder.as_deref(), turn, PART) {
                            all.again(&turn);
                        }
                    }
                    Ok(Value::Null)
                })
            }
        }
    }

    pub fn ask(&mut self, bytes: &[u8]) -> &[u8] {
        let answer = serde_json::from_slice::<Ask>(bytes).map_err(|e| e.to_string()).and_then(|ask| self.answer(ask));
        let answer = match answer {
            Ok(value) => json!({"ok": value, "turn": self.turn}),
            Err(why) => json!({"error": why, "turn": self.turn}),
        };
        self.reply = serde_json::to_vec(&answer).unwrap_or_default();
        &self.reply
    }
}

pub fn ids(folder: &Path) -> Vec<String> {
    let saved = std::fs::read(folder.join(FILE)).ok().and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok());
    saved.map_or(vec![], |saved| saved.songs.iter().map(|song| song.id().to_owned()).collect())
}

fn row(r: &Record) -> Value {
    let (song, facts) = (&r.song, &r.facts);
    let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
    let number = |v: &Value| v.as_f64().unwrap_or(0.0).round() as i64;
    let name = Path::new(r.path()).file_name().unwrap_or_default().to_string_lossy().into_owned();
    json!([r.id(),
        [text(&song["title"]), text(&song["artist"]), text(&song["album"]), text(&r.extra["albumArtist"]), text(&facts["w"]), text(&facts["x"]),
         text(&song["genre"]), text(&song["label"]), text(&song["key"]), text(&song["comment"]), name, text(&facts["u"]), text(&facts["o"])],
        [(song["bpm"].as_f64().unwrap_or(0.0) * 100.0).round() as i64, number(&song["duration"]), number(&song["rating"]), number(&song["color"]), number(&facts["p"]), number(&facts["e"])],
        [text(&facts["a"]), text(&facts["c"]), text(&song["released"])],
        []])
}

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let draft = path.with_file_name(format!(".{name}-{}", std::process::id()));
    let written = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&draft)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            settled(&file, BARRIER)
        })
        .and_then(|()| std::fs::rename(&draft, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&draft);
    }
    written
}

const PLACES: [&str; 14] = ["playlists.json", "tag-list.json", "removed.json", "orders.json", "covers/covers.json", "history-names.json", "history-sent.json", "recordings.json",
    "library-check.json", "analysis/results.json", "analysis/lessons.json", "my-tags.json", "history-sticks.json", "filetags/pending.json"];

fn swapped(text: &str, pairs: &[(String, String)]) -> Option<String> {
    let mut out: Option<String> = None;
    for (from, to) in pairs.iter().filter(|(a, b)| a != b && !a.is_empty()) {
        let now = out.as_deref().unwrap_or(text);
        let from = format!("\"{from}\"");
        if now.contains(&from) {
            out = Some(now.replace(&from, &format!("\"{to}\"")));
        }
    }
    out
}

pub fn rewrite(folder: &Path, pairs: &[(String, String)]) -> io::Result<usize> {
    let mut changed = 0;
    let mut one = |path: PathBuf, swap: &dyn Fn(&str) -> Option<String>| -> io::Result<()> {
        if !path.is_file() {
            return Ok(());
        }
        let _lock = exclusive(&path)?;
        let bytes = std::fs::read(&path)?;
        let Ok(text) = std::str::from_utf8(&bytes) else { return Ok(()) };
        if let Some(next) = swap(text) {
            write(&path, next.as_bytes())?;
            changed += 1;
        }
        Ok(())
    };
    for place in PLACES {
        one(folder.join(place), &|text| swapped(text, pairs))?;
    }
    crate::turns::files(folder, |path| {
        let text = std::fs::read_to_string(&path)?;
        swapped(&text, pairs).map_or(Ok(()), |next| write(&path, next.as_bytes()))
    })?;
    let names: HashMap<&str, &str> = pairs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    one(folder.join("plays.log"), &|text| {
        let mut hit = false;
        let lines: String = text.split_inclusive('\n').map(|line| {
            let (body, end) = line.strip_suffix('\n').map_or((line, ""), |body| (body, "\n"));
            match body.rsplit_once(' ').and_then(|(left, id)| names.get(id).map(|to| format!("{left} {to}{end}"))) {
                Some(next) => {
                    hit = true;
                    next
                }
                None => line.to_owned(),
            }
        }).collect();
        hit.then_some(lines)
    })?;
    Ok(changed)
}

unsafe fn text<'a>(from: *const u8, length: usize) -> &'a [u8] {
    if from.is_null() || length == 0 { &[] } else { std::slice::from_raw_parts(from, length) }
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_added_open(folder: *const u8, length: usize, saves: bool) -> *mut Added {
    let folder = (!folder.is_null()).then(|| PathBuf::from(OsStr::from_bytes(text(folder, length))));
    Box::into_raw(Box::new(Added::open(folder, saves)))
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_added_ask(all: *mut Added, ask: *const u8, length: usize, size: *mut usize) -> *const u8 {
    let (Some(all), false) = (all.as_mut(), size.is_null()) else { return std::ptr::null() };
    let reply = all.ask(text(ask, length));
    *size = reply.len();
    reply.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_added_rewrite(folder: *const u8, length: usize, pairs: *const u8, count: usize) -> i32 {
    let folder = PathBuf::from(OsStr::from_bytes(text(folder, length)));
    let Ok(pairs) = serde_json::from_slice::<Vec<(String, String)>>(text(pairs, count)) else { return -1 };
    rewrite(&folder, &pairs).map_or(-1, |n| n as i32)
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_added_close(all: *mut Added) {
    if !all.is_null() {
        drop(Box::from_raw(all));
    }
}
