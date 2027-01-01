use crate::journal::{exclusive, settled, BARRIER};
use crate::tags::aside;
use crate::turns::{self, Ways};
use crate::unsaved;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::os::unix::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE: &str = "orders.json";
const VERSION: u64 = 1;
const STEPS: usize = 32;
const PART: &str = "orders";

type Mark = (u64, u64, i64, i64);
type Lists = HashMap<String, Vec<String>>;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Order {
    list: String,
    was: Vec<String>,
    now: Vec<String>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Step {
    id: u64,
    list: String,
    own: bool,
    before: Vec<String>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
struct Saved {
    version: u64,
    lists: Vec<Order>,
    steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    last: Vec<Order>,
}

#[derive(Default)]
pub struct Orders {
    path: Option<PathBuf>,
    saves: bool,
    now: Saved,
    mark: Option<Mark>,
    blocked: bool,
    note: Option<String>,
    reply: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Ask {
    State,
    Place { lists: Lists, #[serde(default)] fresh: bool },
    Move { ids: Vec<String>, visible: Vec<usize>, rows: Vec<usize>, gap: usize },
    Set { list: String, ids: Vec<String>, order: Vec<usize>, #[serde(default)] own: bool },
    Join { list: String, ids: Vec<String>, at: usize, #[serde(default)] after: Option<usize>, tracks: Vec<String> },
    Undo { #[serde(default)] step: Option<u64>, #[serde(default)] own: Lists, #[serde(default)] lists: Lists },
    Last { #[serde(default)] own: Vec<String> },
    Plan { lists: Lists },
    Lay { ids: Vec<String>, wanted: Vec<String> },
    Sent { #[serde(default)] turn: Option<String> },
    Restored,
    Rewind(Ways),
}

fn named(ids: &[String]) -> Vec<(&str, usize)> {
    let mut seen = HashMap::new();
    ids.iter().map(|id| { let n = seen.entry(id.as_str()).or_insert(0); *n += 1; (id.as_str(), *n) }).collect()
}

pub fn laid(ids: &[String], wanted: &[String]) -> Vec<usize> {
    let (here, there) = (named(ids), named(wanted));
    let place: HashMap<_, _> = here.iter().enumerate().map(|(at, name)| (*name, at)).collect();
    let mut order: Vec<usize> = there.iter().filter_map(|name| place.get(name).copied()).collect();
    let mut known = vec![false; ids.len()];
    order.iter().for_each(|at| known[*at] = true);
    let end = known.iter().rposition(|k| *k).map_or(0, |last| last + 1);
    let mut after: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
    let mut last = None;
    for at in 0..end {
        if known[at] { last = Some(at) } else { after.entry(last).or_default().push(at) }
    }
    if !after.is_empty() {
        let first = after.remove(&None).unwrap_or_default();
        order = first.into_iter().chain(order.into_iter().flat_map(|at| std::iter::once(at).chain(after.remove(&Some(at)).unwrap_or_default()))).collect();
    }
    order.extend(end..ids.len());
    order
}

fn agrees(a: &[String], b: &[String]) -> bool {
    let (a, b) = (named(a), named(b));
    let (in_a, in_b): (BTreeSet<_>, BTreeSet<_>) = (a.iter().collect(), b.iter().collect());
    a.iter().filter(|x| in_b.contains(x)).eq(b.iter().filter(|x| in_a.contains(x)))
}

fn same(order: &[usize]) -> bool {
    order.iter().enumerate().all(|(n, at)| n == *at)
}

// The gap is in the original view. Move occurrences, including repeated
// tracks, and leave filtered-out memberships in their original slots.
fn move_rows(ids: &[String], visible: &[usize], rows: &[usize], gap: usize) -> Result<Vec<usize>, String> {
    let valid = |a: &[usize], limit: usize| {
        a.last().is_some_and(|&i| i < limit) && a.windows(2).all(|p| p[0] < p[1])
    };
    if !valid(visible, ids.len()) || !valid(rows, visible.len()) || gap > visible.len() {
        return Err("The playlist changed. Try again.".into());
    }
    let mut picked = vec![false; visible.len()];
    for &i in rows { picked[i] = true; }
    let keep = |i: &usize| !picked[*i];
    let moved = (0..gap).filter(keep).chain(rows.iter().copied()).chain((gap..visible.len()).filter(keep));
    let mut order: Vec<_> = (0..ids.len()).collect();
    for (&slot, from) in visible.iter().zip(moved) { order[slot] = visible[from]; }
    // A drop between identical copies must not consume an undo step.
    if order.iter().enumerate().all(|(to, &from)| to == from || ids[to] == ids[from]) {
        order.clear();
    }
    Ok(order)
}

fn turned(ids: &[String], order: &[usize]) -> Vec<String> {
    order.iter().map(|at| ids[*at].clone()).collect()
}

fn mark(path: &Path) -> Option<Mark> {
    let info = std::fs::metadata(path).ok()?;
    Some((info.ino(), info.len(), info.mtime(), info.mtime_nsec()))
}

impl Order {
    fn place(&self, lists: &Lists) -> Option<Vec<usize>> {
        let ids = lists.get(&self.list)?;
        let order = agrees(ids, &self.was).then(|| laid(ids, &self.now))?;
        (!same(&order)).then_some(order)
    }
}

impl Saved {
    fn out(&mut self, turn: Vec<Order>) {
        for old in turn {
            match self.lists.iter_mut().find(|open| open.list == old.list) {
                Some(open) => open.was = old.was,
                None => self.lists.push(old),
            }
        }
        self.lists.retain(|open| open.was != open.now);
    }

    fn again(&mut self, turn: Vec<Order>) {
        for old in turn {
            if let Some(open) = self.lists.iter_mut().find(|open| open.list == old.list) {
                open.was = old.now;
            }
        }
        self.lists.retain(|open| open.was != open.now);
    }
}

impl Orders {
    fn room(&self) -> Option<&Path> {
        self.path.as_deref().filter(|_| self.saves).and_then(Path::parent)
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
            self.note = Some(unsaved::shut("Your playlist orders"));
            return;
        };
        let version = serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| v["version"].as_u64());
        match serde_json::from_slice::<Saved>(&bytes) {
            _ if version.is_some_and(|n| n > VERSION) => {
                self.blocked = true;
                self.note = Some("A newer NU CRATE saved the playlist orders. Update NU CRATE to change them.".into());
            }
            Ok(saved) if saved.version == VERSION => {
                self.now = saved;
                self.mark = there;
            }
            _ if !self.saves => self.note = Some("Your playlist orders are damaged.".into()),
            _ => match aside(&path) {
                Ok(()) => {
                    self.mark = None;
                    self.note = Some("The playlist orders were damaged. Playlists show the order Rekordbox has. The old file is kept in the data folder.".into());
                }
                Err(_) => {
                    self.blocked = true;
                    self.note = Some(unsaved::broken("playlist orders"));
                }
            },
        }
    }

    fn save(&mut self) -> io::Result<()> {
        let Some(path) = self.path.clone().filter(|_| self.saves) else { return Ok(()) };
        if self.blocked {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let bytes = serde_json::to_vec(&self.now)?;
        let draft = path.with_file_name(format!(".orders-{}", std::process::id()));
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

    fn change<T>(&mut self, edit: impl FnOnce(&mut Saved) -> Result<T, String>) -> Result<T, String> {
        let _lock = self.path.as_deref().filter(|_| self.saves).map(exclusive).transpose()
            .map_err(|error| unsaved::failed("The change", None, &error))?;
        self.refresh();
        let before = self.now.clone();
        let answer = edit(&mut self.now);
        if answer.is_err() {
            self.now = before;
        } else if self.now != before {
            if let Err(error) = self.save() {
                self.now = before;
                return Err(unsaved::failed("The order", self.note.as_deref().filter(|_| self.blocked), &error));
            }
        }
        answer
    }

    fn answer(&mut self, ask: Ask) -> Result<Value, String> {
        match ask {
            Ask::State => {
                self.refresh();
                let lists: BTreeSet<&str> = self.now.lists.iter().map(|o| o.list.as_str()).chain(self.now.steps.iter().filter(|s| !s.own).map(|s| s.list.as_str())).collect();
                Ok(json!({"lists": lists, "note": self.note.take()}))
            }
            Ask::Place { lists, fresh } => {
                self.refresh();
                let placed: BTreeMap<String, Vec<usize>> = self.now.lists.iter().filter_map(|o| Some((o.list.clone(), o.place(&lists)?))).collect();
                if fresh && !self.blocked {
                    let _ = self.change(|now| {
                        now.lists = placed.iter().map(|(list, order)| Order { list: list.clone(), was: lists[list].clone(), now: turned(&lists[list], order) }).collect();
                        Ok(())
                    });
                }
                Ok(json!(placed))
            }
            Ask::Move { ids, visible, rows, gap } => Ok(json!(move_rows(&ids, &visible, &rows, gap)?)),
            Ask::Set { list, ids, order, own } => {
                let mut all = order.clone();
                all.sort_unstable();
                if all.len() != ids.len() || !same(&all) {
                    return Err("The playlist changed. Try again.".into());
                }
                self.change(|now| {
                    let old = now.lists.iter().position(|o| !own && o.list == list).map(|at| now.lists.remove(at));
                    let before = old.and_then(|o| o.place(&HashMap::from([(list.clone(), ids.clone())]))).map_or_else(|| ids.clone(), |order| turned(&ids, &order));
                    let next = turned(&ids, &order);
                    if !own && next != ids {
                        now.lists.push(Order { list: list.clone(), was: ids, now: next });
                    }
                    let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
                    let id = now.steps.iter().map(|s| s.id).max().unwrap_or(0).max(at) + 1;
                    if now.steps.len() >= STEPS {
                        now.steps.remove(0);
                    }
                    now.steps.push(Step { id, list, own, before });
                    Ok(json!(id))
                })
            }
            Ask::Join { list, mut ids, at, after, tracks } => self.change(|now| {
                let Some(held) = now.lists.iter_mut().find(|o| o.list == list) else { return Ok(json!(false)) };
                let Some(order) = held.place(&HashMap::from([(list, ids.clone())])) else { return Ok(json!(false)) };
                let next = after.map_or(0, |spot| order.iter().position(|n| *n == spot).map_or(order.len(), |n| n + 1));
                held.now = turned(&ids, &order);
                held.now.splice(next..next, tracks.iter().cloned());
                let at = at.min(ids.len());
                ids.splice(at..at, tracks);
                held.was = ids;
                Ok(json!(true))
            }),
            Ask::Undo { step, own, lists } => self.change(|now| {
                let ids = |s: &Step| if s.own { own.get(&s.list) } else { lists.get(&s.list) };
                let Some(at) = now.steps.iter().rposition(|s| step.is_none_or(|id| id == s.id) && ids(s).is_some()) else { return Ok(json!({"done": false})) };
                let step = now.steps[at].clone();
                if !step.own && now.last.iter().any(|l| l.list == step.list && now.lists.contains(l) && lists.get(&l.list) == Some(&l.was)) {
                    return Err("Rekordbox already has this change. Restore the backup in Publish to take it back.".into());
                }
                now.steps.remove(at);
                let ids = ids(&step).unwrap();
                let order = laid(ids, &step.before);
                if !step.own {
                    now.lists.retain(|o| o.list != step.list);
                    if !same(&order) {
                        now.lists.push(Order { list: step.list.clone(), was: ids.clone(), now: turned(ids, &order) });
                    }
                }
                Ok(json!({"done": true, "list": step.list, "own": step.own, "order": order}))
            }),
            Ask::Last { own } => {
                self.refresh();
                Ok(json!(self.now.steps.iter().rev().find(|s| !s.own || own.contains(&s.list)).map_or(0, |s| s.id)))
            }
            Ask::Plan { lists } => {
                let plan: Vec<Value> = self.now.lists.iter().filter_map(|o| Some((o, o.place(&lists)?)))
                    .map(|(o, order)| json!({"id": o.list, "was": lists[&o.list], "now": turned(&lists[&o.list], &order)})).collect();
                Ok(json!({"version": VERSION, "lists": plan}))
            }
            Ask::Lay { ids, wanted } => Ok(json!(laid(&ids, &wanted))),
            Ask::Sent { turn } => {
                self.change(|now| {
                    now.last = now.lists.clone();
                    Ok(())
                })?;
                if !self.now.last.is_empty() {
                    turns::keep(self.room(), turn.as_deref(), PART, &self.now.last);
                }
                Ok(Value::Null)
            }
            Ask::Restored => self.change(|now| {
                let last = std::mem::take(&mut now.last);
                now.out(last);
                Ok(Value::Null)
            }),
            Ask::Rewind(ways) => {
                let room = self.room().map(Path::to_path_buf);
                self.change(|now| {
                    now.last.clear();
                    ways.walk(room.as_deref(), PART, |turn, out| if out { now.out(turn) } else { now.again(turn) });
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
pub unsafe extern "C" fn nu_studio_orders_open(folder: *const u8, length: usize, saves: bool) -> *mut Orders {
    let folder = (!folder.is_null()).then(|| PathBuf::from(OsStr::from_bytes(text(folder, length))));
    Box::into_raw(Box::new(Orders::open(folder, saves)))
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_orders_ask(all: *mut Orders, ask: *const u8, length: usize, size: *mut usize) -> *const u8 {
    let (Some(all), false) = (all.as_mut(), size.is_null()) else { return std::ptr::null() };
    let reply = all.ask(text(ask, length));
    *size = reply.len();
    reply.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_orders_close(all: *mut Orders) {
    if !all.is_null() {
        drop(Box::from_raw(all));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(text: &str) -> Vec<String> {
        text.chars().map(String::from).collect()
    }
    fn lay(ids_: &str, wanted: &str) -> String {
        turned(&ids(ids_), &laid(&ids(ids_), &ids(wanted))).concat()
    }
    fn send(all: &mut Orders, ask: Value) -> Value {
        serde_json::from_slice(all.ask(&serde_json::to_vec(&ask).unwrap())).unwrap()
    }
    fn set(all: &mut Orders, list: &str, from: &str, to: &str) -> u64 {
        send(all, json!({"do": "set", "list": list, "ids": ids(from), "order": laid(&ids(from), &ids(to))}))["ok"].as_u64().unwrap()
    }
    fn shown(all: &mut Orders, list: &str, raw: &str, fresh: bool) -> String {
        let found = send(all, json!({"do": "place", "lists": {list: ids(raw)}, "fresh": fresh}));
        let order: Option<Vec<usize>> = serde_json::from_value(found["ok"][list].clone()).unwrap();
        order.map_or(raw.into(), |o| turned(&ids(raw), &o).concat())
    }
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("nu-orders-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn drag_uses_original_gaps_and_preserves_memberships() {
        let all = [0, 1, 2, 3];
        let songs = ids("abcd");
        assert_eq!(move_rows(&songs, &all, &[3], 0).unwrap(), [3, 0, 1, 2]);
        assert_eq!(move_rows(&songs, &all, &[0], 4).unwrap(), [1, 2, 3, 0]);
        assert_eq!(move_rows(&songs, &all, &[0, 2], 3).unwrap(), [1, 0, 2, 3]);
        assert_eq!(move_rows(&ids("abac"), &all, &[2], 4).unwrap(), [0, 1, 3, 2]);
        assert_eq!(move_rows(&songs, &[0, 2, 3], &[2], 0).unwrap(), [3, 1, 0, 2]);
        for gap in 1..=3 { assert!(move_rows(&songs, &all, &[1, 2], gap).unwrap().is_empty()); }
        assert!(move_rows(&ids("aabc"), &all, &[1], 0).unwrap().is_empty());
        assert!(move_rows(&songs, &all, &[0], 5).is_err());
        assert!(move_rows(&songs, &all, &[1, 1], 0).is_err());
        assert!(move_rows(&songs, &all, &[4], 0).is_err());
        assert!(move_rows(&songs, &[1, 0], &[0], 0).is_err());
        assert!(move_rows(&songs, &[1, 4], &[0], 0).is_err());
    }

    #[test]
    fn songs_that_came_or_left_find_their_place() {
        assert_eq!(lay("abcd", "dbca"), "dbca");
        assert_eq!(lay("abd", "dbca"), "dba");
        assert_eq!(lay("abxcd", "dbca"), "dbxca");
        assert_eq!(lay("abcdxy", "dbca"), "dbcaxy");
        assert_eq!(lay("xabcd", "dbca"), "xdbca");
        assert_eq!(lay("abab", "bbaa"), "bbaa");
        assert_eq!(lay("aba", "aab"), "aab");
        assert_eq!(lay("", "ab"), "");
        assert_eq!(lay("ab", ""), "ab");
        assert_eq!(lay("aaxb", "ba"), "baax");
    }

    #[test]
    fn an_order_stays_until_rekordbox_has_it_or_has_a_newer_one() {
        let mut all = Orders::open(None, false);
        set(&mut all, "7", "abcd", "dbca");
        assert_eq!(shown(&mut all, "7", "abcd", false), "dbca");
        assert_eq!(shown(&mut all, "8", "abcd", false), "abcd");
        assert_eq!(shown(&mut all, "7", "abcde", true), "dbcae");
        assert_eq!(shown(&mut all, "7", "abce", true), "bcae");
        assert_eq!(shown(&mut all, "7", "bcae", true), "bcae");
        assert!(all.now.lists.is_empty());
        set(&mut all, "7", "abcd", "dbca");
        assert_eq!(shown(&mut all, "7", "badc", false), "badc");
        assert_eq!(all.now.lists.len(), 1);
        assert_eq!(shown(&mut all, "7", "badc", true), "badc");
        assert!(all.now.lists.is_empty());
    }

    #[test]
    fn every_order_can_be_taken_back() {
        let mut all = Orders::open(None, false);
        let first = set(&mut all, "7", "abcd", "dbca");
        let second = set(&mut all, "7", "abcd", "cdab");
        assert!(second > first);
        let undo = |all: &mut Orders, step: Option<u64>, raw: &str| send(all, json!({"do": "undo", "step": step, "lists": {"7": ids(raw)}, "own": {"mine": ids("xyz")}}))["ok"].clone();
        assert_eq!(undo(&mut all, Some(second), "abcd")["list"], "7");
        assert_eq!(shown(&mut all, "7", "abcd", false), "dbca");
        assert_eq!(undo(&mut all, None, "abcd")["done"], true);
        assert_eq!(shown(&mut all, "7", "abcd", false), "abcd");
        assert_eq!(undo(&mut all, None, "abcd")["done"], false);
        set(&mut all, "7", "abcd", "dbca");
        assert_eq!(shown(&mut all, "7", "dbca", true), "dbca");
        undo(&mut all, None, "dbca");
        assert_eq!(shown(&mut all, "7", "dbca", false), "abcd");
        send(&mut all, json!({"do": "set", "list": "mine", "own": true, "ids": ids("xyz"), "order": [2, 1, 0]}));
        assert_eq!(all.now.lists.len(), 1);
        assert_eq!(send(&mut all, json!({"do": "last", "own": []}))["ok"], 0);
        assert!(send(&mut all, json!({"do": "last", "own": ["mine"]}))["ok"].as_u64() > Some(0));
        let own = send(&mut all, json!({"do": "undo", "own": {"mine": ids("zyxw")}}))["ok"].clone();
        assert_eq!((own["own"].clone(), own["order"].clone()), (json!(true), json!([2, 1, 0, 3])));
    }

    #[test]
    fn a_restored_backup_brings_the_order_back() {
        let mut all = Orders::open(None, false);
        set(&mut all, "7", "abcd", "dbca");
        let plan = send(&mut all, json!({"do": "plan", "lists": {"7": ids("abcd")}}));
        assert_eq!(plan["ok"], json!({"version": 1, "lists": [{"id": "7", "was": ids("abcd"), "now": ids("dbca")}]}));
        send(&mut all, json!({"do": "sent"}));
        assert_eq!(shown(&mut all, "7", "dbca", true), "dbca");
        send(&mut all, json!({"do": "restored"}));
        assert_eq!(shown(&mut all, "7", "abcd", true), "dbca");
        assert!(all.now.last.is_empty());
    }

    #[test]
    fn a_sent_order_waits_for_the_next_reading() {
        let mut all = Orders::default();
        let step = set(&mut all, "7", "abc", "cab");
        send(&mut all, json!({"do": "sent"}));
        let undo = |raw: &str| json!({"do": "undo", "step": step, "lists": {"7": ids(raw)}});
        assert!(serde_json::from_slice::<Value>(all.ask(undo("abc").to_string().as_bytes())).unwrap()["error"].is_string());
        assert_eq!(shown(&mut all, "7", "abc", false), "cab");
        assert_eq!(shown(&mut all, "7", "cab", true), "cab");
        assert_eq!(send(&mut all, undo("cab"))["ok"]["done"], true);
        assert_eq!(shown(&mut all, "7", "cab", false), "abc");
    }

    #[test]
    fn songs_dropped_on_a_row_stay_there() {
        let join = |at: usize, after: Option<usize>, raw: &str| {
            let mut all = Orders::open(None, false);
            set(&mut all, "7", "abcd", "dbca");
            assert_eq!(send(&mut all, json!({"do": "join", "list": "7", "ids": ids("abcd"), "at": at, "after": after, "tracks": ids("xy")}))["ok"], true);
            let now = shown(&mut all, "7", raw, true);
            assert_eq!(shown(&mut all, "7", "abcd", false), "dbca");
            now
        };
        assert_eq!(join(1, Some(3), "axybcd"), "dxybca");
        assert_eq!(join(3, None, "abcxyd"), "xydbca");
        assert_eq!(join(0, Some(2), "xyabcd"), "dbcxya");
        assert_eq!(join(4, Some(0), "abcdxy"), "dbcaxy");
        let mut all = Orders::open(None, false);
        assert_eq!(send(&mut all, json!({"do": "join", "list": "7", "ids": ids("abcd"), "at": 1, "tracks": ids("x")}))["ok"], false);
        assert!(all.now.lists.is_empty());
    }

    #[test]
    fn a_wrong_order_is_refused() {
        let mut all = Orders::open(None, false);
        for order in [vec![0, 1], vec![0, 1, 1], vec![0, 1, 9], vec![0, 1, 2, 3]] {
            assert!(send(&mut all, json!({"do": "set", "list": "7", "ids": ids("abc"), "order": order}))["error"].is_string());
        }
        assert!(all.now.steps.is_empty());
    }

    #[test]
    fn the_file_survives_a_restart_and_a_damaged_one_is_kept() {
        let folder = folder("file");
        let path = folder.join(FILE);
        {
            let mut all = Orders::open(Some(folder.clone()), true);
            assert!(!path.exists());
            set(&mut all, "7", "abcd", "dbca");
        }
        let mut all = Orders::open(Some(folder.clone()), true);
        assert_eq!(shown(&mut all, "7", "abcd", true), "dbca");
        std::fs::write(&path, "{\"version\":1,").unwrap();
        let mut all = Orders::open(Some(folder.clone()), true);
        assert!(send(&mut all, json!({"do": "state"}))["ok"]["note"].as_str().unwrap().contains("damaged"));
        assert_eq!(std::fs::read_dir(&folder).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().contains(".damaged-")).count(), 1);
        set(&mut all, "7", "abcd", "dbca");
        std::fs::write(&path, "{\"version\":2}").unwrap();
        let mut all = Orders::open(Some(folder.clone()), true);
        assert!(send(&mut all, json!({"do": "set", "list": "7", "ids": ids("ab"), "order": [1, 0]}))["error"].is_string());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"version\":2}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn orders_of_several_publishes_become_one() {
        let room = crate::turns::tests::Room::new("orders");
        let mut all = Orders::open(Some(room.0.clone()), true);
        for (now, from, to) in [(10, "abcd", "dbca"), (20, "dbca", "bdca")] {
            set(&mut all, "7", from, to);
            send(&mut all, json!({"do": "sent", "turn": crate::turns::tests::begin(&room.0, now)}));
            assert_eq!(shown(&mut all, "7", to, true), to);
            assert!(all.now.lists.is_empty());
        }
        set(&mut all, "8", "xyz", "zyx");
        send(&mut all, crate::turns::tests::back(&room.0, 5, 30));
        let mut all = Orders::open(Some(room.0.clone()), true);
        assert_eq!((shown(&mut all, "7", "abcd", false), shown(&mut all, "8", "xyz", false)), ("bdca".into(), "zyx".into()));
        send(&mut all, crate::turns::tests::back(&room.0, 15, 40));
        assert_eq!(shown(&mut all, "7", "dbca", false), "bdca");
        send(&mut all, crate::turns::tests::back(&room.0, 29, 50));
        assert_eq!(all.now.lists.iter().map(|o| o.list.as_str()).collect::<Vec<_>>(), ["8"]);
    }
}
