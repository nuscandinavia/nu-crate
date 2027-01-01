use super::disk::{self, back, seen, spare, still, Ground, Piece, Plan, Stay};
use crate::journal::{exclusive, hand, settled, BARRIER};
use crate::tags::aside;
use crate::turns::{self, Ways};
use crate::unsaved;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::os::unix::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const FILE: &str = "removed.json";
const VERSION: u64 = 1;
const STEPS: usize = 64;
pub const PART: &str = "removed";
const PAUSE: Duration = Duration::from_millis(100);
const NEWER: &str = "A newer NU CRATE saved the list of removed tracks. Update NU CRATE to change it.";
const SENT: &str = "Rekordbox already has this change. Restore the backup in Publish to take it back.";

type Mark = (u64, u64, i64, i64);
type Lists = HashMap<String, Vec<String>>;

fn no(value: &bool) -> bool {
    !value
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Gone {
    pub id: String,
    pub uuid: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "no")]
    pub sent: bool,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Cut {
    pub list: String,
    pub track: String,
    pub at: usize,
    pub nth: usize,
    pub of: usize,
    pub before: Option<String>,
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "no")]
    pub sent: bool,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Own {
    list: String,
    items: Vec<(usize, String)>,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Waiting,
    Moved,
    Kept,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Item {
    #[serde(flatten)]
    piece: Piece,
    state: State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trash: Option<Piece>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
struct Step {
    id: u64,
    at: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    songs: Vec<Gone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cuts: Vec<Cut>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    own: Option<Own>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    items: Vec<Item>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
struct Saved {
    version: u64,
    songs: Vec<Gone>,
    cuts: Vec<Cut>,
    steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last: Option<(Vec<Gone>, Vec<Cut>)>,
    #[serde(default, skip_serializing_if = "none")]
    passed: u64,
}

fn none(passed: &u64) -> bool {
    *passed == 0
}

#[derive(Default)]
pub struct Removals {
    path: Option<PathBuf>,
    saves: bool,
    now: Saved,
    mark: Option<Mark>,
    blocked: bool,
    note: Option<String>,
    late: Option<Instant>,
    reply: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Ask {
    State,
    Place { #[serde(default)] known: HashMap<String, String>, #[serde(default)] lists: Lists, #[serde(default)] fresh: bool },
    Songs { songs: Vec<Gone>, #[serde(default)] disk: Option<Plan> },
    Cut { list: String, spots: Vec<usize>, ids: Vec<String> },
    Own { list: String, items: Vec<(usize, String)> },
    Next { step: u64, #[serde(default)] ground: Ground },
    Moved { step: u64, path: String, #[serde(default)] to: Option<String> },
    Undo { #[serde(default)] step: Option<u64>, #[serde(default)] own: Vec<String> },
    Last { #[serde(default)] own: Vec<String> },
    Back { ids: Vec<String> },
    Plan { songs: bool, cuts: bool, #[serde(default)] known: HashMap<String, String>, #[serde(default)] lists: Lists },
    Sent { songs: Vec<String>, lists: Vec<String>, #[serde(default)] turn: Option<String> },
    Restored,
    Rewind(Ways),
}

fn mark(path: &Path) -> Option<Mark> {
    let info = std::fs::metadata(path).ok()?;
    Some((info.ino(), info.len(), info.mtime(), info.mtime_nsec()))
}

fn shut(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|error| error.kind() == ErrorKind::PermissionDenied)
}

fn copies(ids: &[String], track: &str) -> Vec<usize> {
    ids.iter().enumerate().filter(|(_, id)| *id == track).map(|(at, _)| at).collect()
}

fn beside(ids: &[String], at: usize) -> (Option<String>, Option<String>) {
    (at.checked_sub(1).and_then(|n| ids.get(n)).cloned(), ids.get(at + 1).cloned())
}

fn cut(list: &str, ids: &[String], at: usize) -> Cut {
    let found = copies(ids, &ids[at]);
    let (before, after) = beside(ids, at);
    Cut { list: list.to_owned(), track: ids[at].clone(), at, nth: found.iter().position(|&n| n == at).unwrap_or(0), of: found.len(), before, after, sent: false }
}

fn locate(cut: &Cut, ids: &[String], taken: &HashSet<usize>) -> Option<usize> {
    let found = copies(ids, &cut.track);
    let near = |at: &usize| beside(ids, *at) == (cut.before.clone(), cut.after.clone());
    let at = if found.contains(&cut.at) && found.len() == cut.of && near(&cut.at) {
        cut.at
    } else if found.len() == 1 && cut.of == 1 {
        found[0]
    } else {
        let mut near = found.iter().filter(|at| near(at));
        let at = *near.next()?;
        if near.next().is_some() {
            return None;
        }
        at
    };
    (!taken.contains(&at)).then_some(at)
}

fn placed(cuts: &[Cut], lists: &Lists) -> (Vec<Cut>, BTreeMap<String, BTreeSet<usize>>) {
    let mut taken: HashMap<&str, HashSet<usize>> = HashMap::new();
    let mut left = Vec::new();
    let mut spots: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for old in cuts {
        let Some(ids) = lists.get(&old.list) else { continue };
        let taken = taken.entry(&old.list).or_default();
        let Some(at) = locate(old, ids, taken) else { continue };
        taken.insert(at);
        spots.entry(old.list.clone()).or_default().insert(at);
        left.push(Cut { sent: old.sent, ..cut(&old.list, ids, at) });
    }
    (left, spots)
}

fn lift(held: &mut [Cut], old: &[Cut]) {
    let mut old: Vec<&Cut> = old.iter().collect();
    old.sort_by_key(|cut| cut.at);
    for back in old {
        for cut in held.iter_mut().filter(|cut| cut.list == back.list) {
            let same = cut.track == back.track;
            if cut.at + 1 == back.at {
                cut.after = Some(back.track.clone());
            }
            if cut.at == back.at {
                cut.before = Some(back.track.clone());
            }
            if cut.at >= back.at {
                cut.at += 1;
                cut.nth += usize::from(same);
            }
            cut.of += usize::from(same);
        }
    }
}

fn lower(held: &mut Vec<Cut>, mut gone: Vec<Cut>) {
    gone.sort_by_key(|cut| cut.at);
    while let Some(out) = gone.pop() {
        held.retain(|cut| (&cut.list, &cut.track, cut.at) != (&out.list, &out.track, out.at));
        for cut in held.iter_mut().chain(&mut gone).filter(|cut| cut.list == out.list) {
            let same = cut.track == out.track;
            if cut.at + 1 == out.at {
                cut.after.clone_from(&out.after);
            }
            if cut.at == out.at + 1 {
                cut.before.clone_from(&out.before);
            }
            if cut.at > out.at {
                cut.at -= 1;
                cut.nth -= usize::from(same && cut.nth > 0);
            }
            cut.of -= usize::from(same && cut.of > 0);
        }
    }
}

impl Saved {
    fn out(&mut self, (songs, cuts): (Vec<Gone>, Vec<Cut>)) {
        self.songs.retain(|s| !songs.iter().any(|old| old.id == s.id));
        self.songs.extend(songs);
        let settled = |list: &str| !self.cuts.iter().any(|c| c.sent && c.list == list);
        let moved: Vec<Cut> = cuts.iter().filter(|old| settled(&old.list)).cloned().collect();
        self.cuts.retain(|c| !(c.sent && cuts.iter().any(|old| old.list == c.list && old.track == c.track)));
        lift(&mut self.cuts, &moved);
        self.cuts.extend(cuts);
    }

    fn again(&mut self, (songs, cuts): (Vec<Gone>, Vec<Cut>)) {
        self.songs.retain(|s| !songs.iter().any(|old| old.id == s.id && old.uuid == s.uuid));
        lower(&mut self.cuts, cuts);
    }
}

impl Removals {
    fn room(&self) -> Option<PathBuf> {
        self.path.as_deref().filter(|_| self.saves).and_then(Path::parent).map(Path::to_path_buf)
    }

    pub fn open(folder: Option<PathBuf>, saves: bool) -> Self {
        let mut all = Self { saves: saves && folder.is_some(), path: folder.map(|f| f.join(FILE)), ..Self::default() };
        all.now.version = VERSION;
        all.refresh();
        all
    }

    fn refresh(&mut self) {
        let Some(path) = self.path.clone() else { return };
        let there = mark(&path);
        if there.is_none() || there == self.mark || self.blocked {
            return;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            self.blocked = true;
            self.note = Some(unsaved::shut("The list of removed tracks"));
            return;
        };
        let version = serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| v["version"].as_u64());
        match serde_json::from_slice::<Saved>(&bytes) {
            _ if version.is_some_and(|n| n > VERSION) => {
                self.blocked = true;
                self.note = Some(NEWER.into());
            }
            Ok(mut saved) if saved.version == VERSION => {
                if self.late.is_some() {
                    for step in &mut saved.steps {
                        let Some(local) = self.now.steps.iter().find(|s| s.id == step.id && s.songs == step.songs) else { continue };
                        for (item, done) in step.items.iter_mut().zip(&local.items) {
                            if item.state == State::Waiting && item.piece == done.piece {
                                *item = done.clone();
                            }
                        }
                    }
                }
                self.now = saved;
                self.mark = there;
            }
            _ if !self.saves => self.note = Some("The list of removed tracks is damaged.".into()),
            _ => match aside(&path) {
                Ok(()) => {
                    self.mark = None;
                    self.note = Some("The list of removed tracks was damaged. Removed tracks that Rekordbox still has are back. The old file is kept in the data folder.".into());
                }
                Err(_) => {
                    self.blocked = true;
                    self.note = Some(unsaved::broken("removed tracks"));
                }
            },
        }
    }

    fn progress(&mut self) -> io::Result<()> {
        let _lock = self.path.as_deref().filter(|_| self.saves).map(exclusive).transpose()?;
        self.refresh();
        self.save()?;
        self.late = None;
        Ok(())
    }

    fn save(&mut self) -> io::Result<()> {
        let Some(path) = self.path.clone().filter(|_| self.saves) else { return Ok(()) };
        if self.blocked {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let bytes = serde_json::to_vec(&self.now)?;
        let draft = path.with_file_name(format!(".removed-{}", std::process::id()));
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
        let _lock = self.path.as_deref().filter(|_| self.saves).map(exclusive).transpose()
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
                return Err(unsaved::failed("The change", self.note.as_deref().filter(|_| self.blocked), &error));
            }
        }
        Ok(answer)
    }

    fn push(&mut self, step: Step) -> u64 {
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
        let id = self.now.steps.iter().map(|s| s.id).max().unwrap_or(0).max(at) + 1;
        if self.now.steps.len() >= STEPS {
            self.now.steps.remove(0);
        }
        self.now.steps.push(Step { id, at, ..step });
        id
    }

    fn undoable(&self, step: &Step, own: &[String]) -> bool {
        step.songs.iter().any(|s| self.now.songs.iter().any(|g| g.id == s.id && g.uuid == s.uuid && !g.sent))
            || step.cuts.iter().any(|c| self.now.cuts.iter().any(|g| g.list == c.list && g.track == c.track && !g.sent))
            || step.own.as_ref().is_some_and(|o| own.contains(&o.list))
    }

    fn undo(&mut self, wanted: Option<u64>, own: &[String]) -> Result<Value, String> {
        let found = self.now.steps.iter().rposition(|step| wanted.map_or_else(|| self.undoable(step, own), |id| step.id == id));
        let Some(at) = found else { return Ok(json!({"done": false})) };
        if !self.undoable(&self.now.steps[at], own) {
            return if self.now.steps[at].own.is_none() { Err(SENT.into()) } else { Ok(json!({"done": false})) };
        }
        let step = self.now.steps.remove(at);
        let ids: Vec<&str> = step.songs.iter().filter(|s| self.now.songs.iter().any(|g| g.id == s.id && g.uuid == s.uuid && !g.sent)).map(|s| s.id.as_str()).collect();
        self.now.songs.retain(|g| !ids.contains(&g.id.as_str()));
        let mut spots: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for cut in &step.cuts {
            let same = |g: &&Cut| g.list == cut.list && g.track == cut.track && !g.sent;
            let left: Vec<&Cut> = self.now.cuts.iter().filter(same).collect();
            let Some(found) = left.iter().find(|g| g.at == cut.at).or_else(|| left.iter().find(|g| g.nth == cut.nth)).or(left.first()) else { continue };
            let found = (*found).clone();
            spots.entry(&cut.list).or_default().push(found.at);
            self.now.cuts.retain(|g| *g != found);
        }
        let (mut files, mut lost, mut taken, mut refused) = (0, 0, 0, 0);
        for item in step.items.iter().rev().filter(|item| item.state != State::Kept) {
            let file = usize::from(!item.piece.folder);
            let there = item.trash.as_ref().filter(|trash| match seen(&trash.path) {
                Some(now) => now == **trash,
                None => shut(Path::new(&trash.path)),
            });
            let Some(trash) = there else {
                match (item.state, still(&item.piece)) {
                    (State::Moved, true) => files += file,
                    (_, false) if file == 1 => lost += 1,
                    _ => {}
                }
                continue;
            };
            let (from, to) = (Path::new(&trash.path), Path::new(&item.piece.path));
            let made = to.parent().filter(|folder| std::fs::create_dir(folder).is_ok());
            match back(from, to) {
                Ok(()) => files += file,
                Err(error) => {
                    if let Some(folder) = made {
                        let _ = std::fs::remove_dir(folder);
                    }
                    let count = match error.kind() {
                        ErrorKind::AlreadyExists => &mut taken,
                        ErrorKind::NotFound => &mut lost,
                        _ => &mut refused,
                    };
                    *count += file;
                }
            }
        }
        let own = step.own.as_ref().map(|own| json!({"list": own.list, "items": own.items}));
        Ok(json!({"done": true, "songs": ids, "spots": spots, "own": own, "files": files, "lost": lost, "taken": taken, "refused": refused}))
    }

    fn next(&mut self, id: u64, ground: &Ground) -> Result<Value, String> {
        self.refresh();
        let Some(step) = self.now.steps.iter_mut().find(|s| s.id == id) else { return Ok(json!({"end": {"files": 0, "folders": 0, "kept": 0}})) };
        for item in step.items.iter_mut().filter(|i| i.state == State::Waiting) {
            let ready = still(&item.piece) && (!item.piece.folder || spare(Path::new(&item.piece.path), &HashSet::new(), &item.piece.covers, ground).is_some());
            if ready {
                return Ok(json!({"path": item.piece.path, "folder": item.piece.folder}));
            }
            item.state = State::Kept;
        }
        let count = |folder: bool, state: State| step.items.iter().filter(|i| i.piece.folder == folder && i.state == state).count();
        let end = json!({"end": {"files": count(false, State::Moved), "folders": count(true, State::Moved), "kept": count(false, State::Kept)}});
        self.progress().map_err(|_| "The list of removed files could not be saved.".to_owned())?;
        Ok(end)
    }

    fn moved(&mut self, id: u64, path: &str, to: Option<&str>) -> Value {
        if let Some(item) = self.now.steps.iter_mut().find(|s| s.id == id).and_then(|s| s.items.iter_mut().find(|i| i.piece.path == path && i.state == State::Waiting)) {
            let left = seen(&item.piece.path).is_none();
            let trash = to.filter(|to| *to != item.piece.path).and_then(|to| {
                seen(to).filter(|there| there.folder == item.piece.folder).or_else(|| left.then(|| Piece { path: to.to_owned(), ..item.piece.clone() }))
            });
            item.state = if trash.is_some() { State::Moved } else { State::Kept };
            item.trash = trash;
        }
        let since = *self.late.get_or_insert_with(Instant::now);
        if since.elapsed() > PAUSE {
            let _ = self.progress();
        }
        Value::Null
    }

    fn sent(&mut self, songs: &[String], lists: &[String]) -> Result<(), String> {
        let (mut gone, mut cuts) = (Vec::new(), Vec::new());
        for song in self.now.songs.iter_mut().filter(|s| songs.contains(&s.id)) {
            gone.push(song.clone());
            song.sent = true;
        }
        for cut in self.now.cuts.iter_mut().filter(|c| lists.contains(&c.list)) {
            cuts.push(cut.clone());
            cut.sent = true;
        }
        self.now.last = Some((gone, cuts));
        Ok(())
    }

    fn state(&mut self) -> Value {
        let songs: Vec<&str> = self.now.songs.iter().map(|s| s.id.as_str()).collect();
        let lists: BTreeSet<&str> = self.now.cuts.iter().map(|c| c.list.as_str()).collect();
        let kept: BTreeSet<&str> = self.now.steps.iter().flat_map(|s| &s.songs).map(|s| s.id.as_str()).collect();
        json!({"songs": songs, "lists": lists, "kept": kept, "note": self.note.take()})
    }

    fn answer(&mut self, ask: Ask) -> Result<Value, String> {
        match ask {
            Ask::State => {
                if self.late.is_none() {
                    self.refresh();
                }
                Ok(self.state())
            }
            Ask::Place { known, lists, fresh } => {
                if self.late.is_none() {
                    self.refresh();
                }
                let here = |s: &Gone| known.get(&s.id) == Some(&s.uuid);
                if fresh && !self.blocked {
                    let _ = self.change(|all| {
                        all.now.songs.retain(|s| here(s));
                        all.now.songs.iter_mut().for_each(|s| s.sent = false);
                        all.now.cuts = placed(&all.now.cuts, &lists).0;
                        all.now.cuts.iter_mut().for_each(|c| c.sent = false);
                        Ok(())
                    });
                }
                let spots = placed(&self.now.cuts, &lists).1;
                let ids: Vec<&str> = self.now.songs.iter().filter(|s| here(s)).map(|s| s.id.as_str()).collect();
                Ok(json!({"songs": ids, "spots": spots}))
            }
            Ask::Songs { songs, disk } => self.change(|all| {
                let known: HashSet<&str> = all.now.songs.iter().map(|s| s.id.as_str()).collect();
                let fresh: Vec<Gone> = songs.into_iter().filter(|s| !known.contains(s.id.as_str())).map(|s| Gone { sent: false, ..s }).collect();
                if fresh.is_empty() {
                    return Err("These tracks are already removed.".into());
                }
                let items = disk.into_iter().flat_map(|plan| plan.files.into_iter().chain(plan.folders))
                    .map(|piece| Item { piece, state: State::Waiting, trash: None }).collect();
                all.now.songs.extend(fresh.iter().cloned());
                Ok(json!(all.push(Step { songs: fresh, items, ..Step::default() })))
            }),
            Ask::Cut { list, spots, ids } => self.change(|all| {
                let held: HashSet<usize> = placed(&all.now.cuts, &HashMap::from([(list.clone(), ids.clone())])).1.remove(&list).unwrap_or_default().into_iter().collect();
                let fresh: Vec<Cut> = spots.into_iter().filter(|at| *at < ids.len() && !held.contains(at)).map(|at| cut(&list, &ids, at)).collect();
                if fresh.is_empty() {
                    return Err("These entries are already removed.".into());
                }
                all.now.cuts.extend(fresh.iter().cloned());
                Ok(json!(all.push(Step { cuts: fresh, ..Step::default() })))
            }),
            Ask::Own { list, items } => self.change(|all| Ok(json!(all.push(Step { own: Some(Own { list, items }), ..Step::default() })))),
            Ask::Next { step, ground } => self.next(step, &ground),
            Ask::Moved { step, path, to } => Ok(self.moved(step, &path, to.as_deref())),
            Ask::Back { ids } => self.change(|all| {
                all.now.songs.retain(|s| s.sent || !ids.contains(&s.id));
                Ok(Value::Null)
            }),
            Ask::Undo { step, own } => self.change(|all| all.undo(step, &own)),
            Ask::Last { own } => {
                if self.late.is_none() {
                    self.refresh();
                }
                Ok(json!(self.now.steps.iter().rev().find(|step| self.undoable(step, &own)).map_or(0, |step| step.id)))
            }
            Ask::Plan { songs, cuts, known, lists } => {
                let songs: Vec<&Gone> = self.now.songs.iter().filter(|s| songs && known.get(&s.id) == Some(&s.uuid)).collect();
                let spots = if cuts { placed(&self.now.cuts, &lists).1 } else { BTreeMap::new() };
                let songs: Vec<Value> = songs.into_iter().map(|s| json!({"id": s.id, "uuid": s.uuid})).collect();
                let lists: Vec<Value> = spots.iter().map(|(id, spots)| json!({"id": id, "was": lists[id], "drop": spots})).collect();
                Ok(json!({"version": 1, "songs": songs, "lists": lists}))
            }
            Ask::Sent { songs, lists, turn } => {
                self.change(|all| all.sent(&songs, &lists))?;
                if let Some(last) = self.now.last.as_ref().filter(|last| !last.0.is_empty() || !last.1.is_empty()) {
                    turns::keep(self.room().as_deref(), turn.as_deref(), PART, last);
                }
                Ok(Value::Null)
            }
            Ask::Restored => self.change(|all| {
                if let Some(last) = all.now.last.take() {
                    all.now.out(last);
                }
                Ok(Value::Null)
            }),
            Ask::Rewind(ways) => {
                let room = self.room();
                self.change(|all| {
                    all.now.last = None;
                    if ways.fresh(&mut all.now.passed) {
                        ways.walk(room.as_deref(), PART, |turn, out| if out { all.now.out(turn) } else { all.now.again(turn) });
                    }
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
}

unsafe fn text<'a>(from: *const u8, length: usize) -> &'a [u8] {
    if from.is_null() || length == 0 { &[] } else { std::slice::from_raw_parts(from, length) }
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_removal_open(folder: *const u8, length: usize, saves: bool) -> *mut Removals {
    let folder = (!folder.is_null()).then(|| PathBuf::from(OsStr::from_bytes(text(folder, length))));
    Box::into_raw(Box::new(Removals::open(folder, saves)))
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_removal_ask(all: *mut Removals, ask: *const u8, length: usize, size: *mut usize) -> *const u8 {
    let (Some(all), false) = (all.as_mut(), size.is_null()) else { return std::ptr::null() };
    let reply = all.ask(text(ask, length));
    *size = reply.len();
    reply.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_removal_plan(ask: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if size.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(ask) = serde_json::from_slice::<disk::Ask>(text(ask, length)) else { return std::ptr::null_mut() };
    let plan = disk::plan(&ask);
    let count = |stay: Stay| plan.stays.iter().filter(|(_, why)| *why == stay).count();
    let stays = json!({"shared": count(Stay::Shared), "missing": count(Stay::Missing), "locked": count(Stay::Locked) + count(Stay::Other), "volume": count(Stay::Volume)});
    hand(serde_json::to_vec(&json!({"files": plan.files.len(), "folders": plan.folders.len(), "stays": stays, "plan": plan})).unwrap_or_default(), size)
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_removal_close(all: *mut Removals) {
    if !all.is_null() {
        drop(Box::from_raw(all));
    }
}
