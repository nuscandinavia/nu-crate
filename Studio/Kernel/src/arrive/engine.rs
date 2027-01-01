use super::book::{Book, How, Item, State};
use super::files::{away, copy, drop_hidden, free, full, hidden, mark, room, shift, strict, together, Mark};
use super::judge::{evidence, first, parted, sampled, silent, spoken, Head};
use super::names::{read as understand, About};
use super::place::{choices, path as placed, shelf, Facts as Shape};
use super::ready::{look, Asked, Look};
use super::rules::{List, Rules, Turn};
use super::twins::{better, small, Known, Shelf, Twin, DRIFT};
use super::{cutoff, picture, unpack};
use crate::added::files::{day, ending, key as folded, number, stem, unique};
use crate::added::look::dress;
use crate::tagfile::{read as tagged, Tags};
use crate::upkeep::files::lossless;
use crate::upkeep::pair::{compare, Verdict};
use crate::upkeep::shape::{alike, drawn};
use crate::upkeep::sound::{facts, Facts, Sound};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const GATHER: f64 = 10.0;
const HEADS: usize = 48;
const EARS: usize = 6;
const HANDS: usize = 2;
const SETS: usize = 12;
const GIVEN: usize = 48;
const APART: Duration = Duration::from_secs(8);
const IDLE: f64 = 300.0;
const DOUBT: f64 = 7.0 * 86_400.0;

pub struct Engine {
    folder: Option<PathBuf>,
    tool: Option<PathBuf>,
    pub book: Book,
    shelf: Option<Shelf>,
    calm: HashMap<Mark, (u64, f64, Instant)>,
    drawn: HashMap<u64, (f64, Vec<f32>)>,
    pub quiet: f64,
    tags: bool,
    started: bool,
    hold: Option<(String, String)>,
    asked: HashSet<u64>,
    last: Look,
    given: Option<Instant>,
    turn: u64,
}

extern "C" {
    fn qos_class_self() -> u32;
    fn pthread_set_qos_class_self_np(class: u32, below: i32) -> i32;
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Ask {
    State,
    Rules { rules: Rules },
    Turn {
        #[serde(default = "yes")]
        tags: bool,
    },
    Library { songs: Vec<Known> },
    In { keys: Vec<u64>, #[serde(default)] step: u64 },
    Refused { keys: Vec<u64> },
    Binned { list: Vec<(u64, String)> },
    Back { step: u64, #[serde(default)] songs: Option<HashSet<String>> },
    Again { keys: Vec<u64> },
    Swap { key: u64 },
    Swapped { key: u64, #[serde(default)] done: bool },
    Hide { keys: Vec<u64> },
    Seen,
    Home { paths: Vec<String> },
}

fn yes() -> bool {
    true
}

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |t| t.as_secs_f64())
}

#[cfg(test)]
pub fn stop(name: &str) {
    if std::env::var("NU_ARRIVE_STOP").is_ok_and(|stop| stop.split_once(':').map_or(stop == name, |(want, n)| want == name && super::tests::count(n.parse().unwrap_or(1)))) {
        std::process::exit(9);
    }
}
#[cfg(not(test))]
pub fn stop(_: &str) {}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn pool<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<Option<R>> {
    let next = AtomicUsize::new(0);
    let class = unsafe { qos_class_self() };
    let found = Mutex::new((0..items.len()).map(|_| None).collect::<Vec<Option<R>>>());
    std::thread::scope(|scope| {
        for _ in 0..HANDS.min(items.len()) {
            scope.spawn(|| {
                if class != 0 {
                    unsafe { pthread_set_qos_class_self_np(class, 0) };
                }
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(n) else { break };
                    let one = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(item))).ok();
                    found.lock().unwrap_or_else(|e| e.into_inner())[n] = one;
                }
            });
        }
    });
    found.into_inner().unwrap_or_else(|e| e.into_inner())
}

struct Heard {
    names: super::names::Names,
    cover: String,
    low: u32,
    why: Option<&'static str>,
    twin: Option<Twin>,
    drawn: Option<Vec<f32>>,
}

impl Engine {
    pub fn open(folder: Option<PathBuf>, tool: Option<PathBuf>) -> Self {
        Self {
            book: Book::open(folder.as_deref()),
            folder,
            tool,
            shelf: None,
            calm: HashMap::new(),
            drawn: HashMap::new(),
            quiet: 2.0,
            tags: true,
            started: false,
            hold: None,
            asked: HashSet::new(),
            last: Look::default(),
            given: None,
            turn: 0,
        }
    }

    fn open_items(&self, state: State) -> Vec<Item> {
        self.book.items.values().filter(|i| i.state == state).cloned().collect()
    }

    fn working(&self) -> bool {
        self.book.items.values().any(Item::open)
    }

    fn change(&mut self, key: u64, edit: impl FnOnce(&mut Item)) -> Result<(), String> {
        self.book.change(key, edit).map_err(|e| e.to_string())
    }

    pub fn scan(&mut self) -> Result<Look, String> {
        let at = now();
        let live: HashMap<String, State> = self.book.items.values().filter(|i| !matches!(i.state, State::Gone | State::Undone)).map(|i| (folded(&i.path), i.state)).collect();
        let found = {
            let book = &self.book;
            let known = |path: &Path, mark: Mark| book.seen.contains(&mark) || live.get(&folded(&text(path))).is_some_and(|s| !matches!(s, State::Left | State::Double | State::Stuck));
            let mut skip = vec![];
            if book.rules.tidy {
                skip.push(folded(&book.rules.home));
            }
            look(&Asked { rules: &book.rules, known: &known, expected: &book.expected, skip: &skip, quiet: self.quiet, now: at }, &mut self.calm)
        };
        self.book.expect(found.parts.clone()).map_err(|e| e.to_string())?;
        let batch = self.batch();
        let mut told: HashMap<String, Vec<u64>> = HashMap::new();
        if !found.fresh.is_empty() {
            for item in self.book.items.values().filter(|i| i.told()) {
                told.entry(folded(&item.path)).or_default().push(item.key);
            }
        }
        for fresh in &found.fresh {
            let path = text(&fresh.path);
            if !told.is_empty() {
                for key in told.remove(&folded(&path)).unwrap_or_default() {
                    self.change(key, |i| i.state = State::Gone)?;
                }
            }
            let item = Item { key: self.book.next(), batch, path: path.clone(), from: path, mark: fresh.mark, size: fresh.size, changed: fresh.changed, group: fresh.group.clone(), pack: fresh.zip, at, ..Item::default() };
            self.book.keep(item).map_err(|e| e.to_string())?;
        }
        stop("found");
        let calm = found.pending == 0 && found.fresh.is_empty() && found.cloud.is_empty() && found.away.is_empty() && found.shut.is_empty();
        if calm && !self.working() {
            let batch = self.book.items.values().map(|i| i.batch).max().unwrap_or(0);
            if batch > self.book.closed {
                self.book.close(batch).map_err(|e| e.to_string())?;
                self.book.trim();
                self.shelf = None;
                self.drawn.clear();
            }
            if self.book.heavy() || batch > 0 && !self.book.seen.is_empty() && self.calm.len() > 64 {
                self.book.settle(at, &found.parts).map_err(|e| e.to_string())?;
                self.calm.clear();
            }
        }
        Ok(found)
    }

    fn recover(&mut self) -> Result<(), String> {
        for item in self.open_items(State::Going) {
            if item.pack {
                if let Some(folder) = Path::new(&item.to).parent() {
                    drop_hidden(&hidden(folder, item.key, ""));
                }
                if item.made != Mark::default() && folder_mark(Path::new(&item.to)) == Some(item.made) {
                    self.spread(&item)?;
                } else {
                    drop_hidden(Path::new(&item.to));
                    self.change(item.key, |i| (i.state, i.to, i.made) = (State::Found, String::new(), Mark::default()))?;
                }
                continue;
            }
            let (from, to) = (Path::new(&item.path), Path::new(&item.to));
            if let Some(folder) = to.parent() {
                drop_hidden(&hidden(folder, item.key, &ending(to)));
            }
            let there = mark(to);
            let done = match item.how {
                How::Stay => true,
                How::Move => free(from) && there.is_some() || there == Some(item.mark),
                How::Copy | How::Turn => item.made != Mark::default() && there == Some(item.made),
            };
            if done {
                self.arrived(&item)?;
            } else {
                self.change(item.key, |i| (i.state, i.to, i.made) = (State::Named, String::new(), Mark::default()))?;
            }
        }
        for item in self.open_items(State::Backing) {
            self.back(&item)?;
        }
        Ok(())
    }

    fn arrived(&mut self, item: &Item) -> Result<(), String> {
        let to = item.to.clone();
        let fresh = mark(Path::new(&to));
        self.change(item.key, |i| {
            i.state = State::Placed;
            i.path = to;
            if let Some(fresh) = fresh {
                i.made = fresh;
            }
        })?;
        if let Some(fresh) = fresh {
            self.book.see(vec![fresh]).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn heads(&mut self) -> Result<bool, String> {
        let all: Vec<Item> = self.open_items(State::Found).into_iter().filter(|i| !i.pack).take(HEADS).collect();
        if all.is_empty() {
            return Ok(false);
        }
        let found = pool(&all, |item| {
            let path = Path::new(&item.path);
            (free(path), facts(path), tagged(path).unwrap_or_default())
        });
        for (item, found) in all.into_iter().zip(found) {
            let force = item.force;
            let (state, why, facts) = match found {
                Some((true, ..)) => (State::Gone, "", None),
                Some((_, Some(facts), tags)) => match first(&Head { path: &item.path, tags: &tags, facts: &facts }).filter(|_| !force) {
                    Some(why) => (State::Read, why, Some(facts)),
                    None => (State::Read, "", Some(facts)),
                },
                _ => (State::Stuck, "unreadable", None),
            };
            self.change(item.key, |i| {
                (i.state, i.why) = (state, why.into());
                if let Some(facts) = facts {
                    (i.seconds, i.kind, i.kbps) = (facts.seconds, facts.kind, facts.kbps);
                }
            })?;
        }
        stop("read");
        Ok(true)
    }

    fn sort(&mut self) -> Result<bool, String> {
        let all = self.open_items(State::Read);
        if all.is_empty() {
            return Ok(false);
        }
        let mut groups: BTreeMap<String, Vec<&Item>> = BTreeMap::new();
        for item in &all {
            groups.entry(item.group.clone()).or_default().push(item);
        }
        let mut verdict: HashMap<u64, &'static str> = HashMap::new();
        for (group, items) in groups.iter().filter(|g| !g.0.is_empty()) {
            let names: Vec<String> = items.iter().map(|i| stem(Path::new(&i.path))).collect();
            let sizes: Vec<(&str, f64)> = names.iter().zip(items).map(|(n, i)| (n.as_str(), i.seconds)).collect();
            let bare: Vec<&str> = names.iter().map(String::as_str).collect();
            let low = group.to_lowercase();
            let pack = sampled(&sizes) || ["sample pack", "samplepack", "one shots", "drum kit", "loop pack"].iter().any(|w| low.contains(w)) && items.len() > 1;
            let why = if pack { "samples" } else if parted(&bare) { "stems" } else { continue };
            for item in items.iter().filter(|i| !i.force) {
                verdict.insert(item.key, why);
            }
        }
        for item in &all {
            let why = verdict.get(&item.key).map_or(item.why.as_str(), |w| w).to_owned();
            self.change(item.key, |i| (i.state, i.why) = (if why.is_empty() { State::Fit } else { State::Left }, why.clone()))?;
        }
        stop("sorted");
        Ok(true)
    }

    fn hear(&mut self) -> Result<bool, String> {
        let mut all = self.open_items(State::Fit);
        if all.is_empty() {
            return Ok(false);
        }
        all.sort_by_key(|i| (!lossless(i.kind), std::cmp::Reverse(i.kbps), i.key));
        all.truncate(EARS);
        let Some(shelf) = &self.shelf else { return Ok(false) };
        let plain = self.book.rules.plain.unwrap_or(shelf.plain);
        let heard = pool(&all, |item| hear(item, shelf, plain));
        let mut done: Vec<(Item, Heard)> = Vec::new();
        for (item, heard) in all.into_iter().zip(heard) {
            let Some(heard) = heard.flatten() else {
                self.change(item.key, |i| (i.state, i.why) = (if free(Path::new(&item.path)) { State::Gone } else { State::Stuck }, "unreadable".into()))?;
                continue;
            };
            done.push((item, heard));
        }
        for (item, mut heard) in done {
            if heard.why.is_none() && heard.twin.is_none() && !item.force {
                heard.twin = self.beside(&item, heard.drawn.as_deref(), heard.low > 0);
            }
            if let Some(shape) = heard.drawn.take() {
                self.drawn.insert(item.key, (item.seconds, shape));
            }
            self.change(item.key, |i| {
                (i.names, i.cover, i.low) = (heard.names, heard.cover, heard.low);
                (i.state, i.why) = match (heard.why, &heard.twin) {
                    (Some("same"), _) => (State::Gone, String::new()),
                    (Some(why), _) => (State::Left, why.into()),
                    (None, Some(_)) => (State::Double, "double".into()),
                    _ => (State::Named, String::new()),
                };
                i.twin = heard.twin;
            })?;
        }
        stop("heard");
        Ok(true)
    }

    fn beside(&self, item: &Item, shape: Option<&[f32]>, low: bool) -> Option<Twin> {
        let shape = shape?;
        let little = small(shape);
        let own = |i: &&Item| i.key != item.key && !i.pack && matches!(i.state, State::Named | State::Going | State::Placed | State::Ready | State::In) && (i.seconds - item.seconds).abs() < 4.0;
        for other in self.book.items.values().filter(own) {
            let held = self.drawn.get(&other.key).map(|d| d.1.clone());
            let Some(held) = held.or_else(|| (other.batch == item.batch).then(|| Sound::read(Path::new(&other.path)).and_then(|s| drawn(&s))).flatten()) else { continue };
            if super::twins::close(&small(&held), &little) < 0.6 || alike(&held, shape) < 0.8 {
                continue;
            }
            let pair = Sound::read(Path::new(&other.path)).zip(Sound::read(Path::new(&item.path))).and_then(|(a, b)| compare(&a, &b));
            if pair.is_some_and(|p| p.verdict() == Verdict::Same) {
                let good = facts(Path::new(&item.path)).is_some_and(|f| better(&f, low, &other.path)) && pair.is_some_and(|p| p.offset.abs() <= DRIFT);
                return Some(Twin { id: other.id.clone(), of: Some(other.key), better: good, gone: false, was: other.path.clone() });
            }
        }
        None
    }

    fn open_zip(&mut self) -> Result<bool, String> {
        let Some(item) = self.open_items(State::Found).into_iter().find(|i| i.pack) else { return Ok(false) };
        let from = PathBuf::from(&item.path);
        if free(&from) {
            self.change(item.key, |i| i.state = State::Gone)?;
            return Ok(true);
        }
        let folder = from.parent().unwrap_or(Path::new("/")).to_owned();
        let tidy = self.book.rules.tidy;
        if tidy && !self.home_ready() {
            return Ok(false);
        }
        let home = if tidy { PathBuf::from(&self.book.rules.home) } else { folder.clone() };
        let draft = hidden(&home, item.key, "");
        let name = super::place::clean(&stem(&from), false);
        let name = if name.is_empty() { "Music".to_owned() } else { name };
        let to = if tidy {
            draft.clone()
        } else {
            [name.clone(), format!("{name} unpacked"), format!("{name} {}", day(now() as i64))].into_iter().map(|n| folder.join(n)).find(|p| free(p)).unwrap_or_else(|| draft.clone())
        };
        self.change(item.key, |i| (i.state, i.to, i.made) = (State::Going, text(&to), Mark::default()))?;
        stop("opening");
        drop_hidden(&draft);
        let done = std::fs::create_dir_all(&home).map_err(unpack::Stop::from).and_then(|()| unpack::open(&from, &draft));
        if let Err(why) = done {
            drop_hidden(&draft);
            let state = match why {
                unpack::Stop::Empty => State::Gone,
                _ => State::Stuck,
            };
            self.change(item.key, |i| (i.state, i.why, i.to) = (state, why.why().into(), String::new()))?;
            return Ok(true);
        }
        stop("unpacked");
        let made = folder_mark(&draft).unwrap_or_default();
        self.change(item.key, |i| i.made = made)?;
        stop("measured");
        if to != draft && shift(&draft, &to).is_err() {
            drop_hidden(&draft);
            self.change(item.key, |i| (i.state, i.why) = (State::Stuck, "disk".into()))?;
            return Ok(true);
        }
        stop("shown");
        let Some(item) = self.book.items.get(&item.key).cloned() else { return Ok(true) };
        self.spread(&item)?;
        Ok(true)
    }

    fn spread(&mut self, zip: &Item) -> Result<(), String> {
        let have: HashSet<String> = self.book.items.values().filter(|i| i.zip == zip.key).map(|i| folded(&i.from)).collect();
        for path in unpack::songs(Path::new(&zip.to)) {
            let (path, mark) = (text(&path), mark(&path).unwrap_or_default());
            if have.contains(&folded(&path)) {
                continue;
            }
            let item = Item { key: self.book.next(), batch: zip.batch, path: path.clone(), from: path, mark, group: zip.path.clone(), zip: zip.key, at: zip.at, ..Item::default() };
            self.book.keep(item).map_err(|e| e.to_string())?;
            stop("spread");
        }
        self.change(zip.key, |i| i.state = State::In)
    }

    fn home_ready(&mut self) -> bool {
        let home = PathBuf::from(&self.book.rules.home);
        if let Some(name) = away(&home) {
            self.hold = Some(("away".into(), name));
            return false;
        }
        if home.is_dir() || std::fs::create_dir_all(&home).is_ok() {
            return true;
        }
        self.hold = Some(("home".into(), text(&home)));
        false
    }

    fn put(&mut self) -> Result<bool, String> {
        let all: Vec<Item> = self.open_items(State::Named).into_iter().take(SETS).collect();
        if all.is_empty() {
            return Ok(false);
        }
        let tidy = self.book.rules.tidy;
        if tidy && !self.home_ready() {
            return Ok(false);
        }
        let mut taken: HashSet<String> = self.shelf.as_ref().map(|s| s.ids().into_iter().map(str::to_owned).collect()).unwrap_or_default();
        taken.extend(self.book.items.values().map(|i| i.id.clone()));
        for item in all {
            let from = PathBuf::from(&item.path);
            if free(&from) {
                self.change(item.key, |i| i.state = State::Gone)?;
                continue;
            }
            let rules = self.book.rules.clone();
            let turn = if rules.turn != Turn::Off && rules.turn.fits(item.kind) { rules.turn } else { Turn::Off };
            let end = if turn == Turn::Off { ending(&from) } else { turn.ending().to_owned() };
            let base = if tidy { PathBuf::from(&rules.home) } else { from.parent().unwrap_or(Path::new("/")).to_owned() };
            let today = day(item.at as i64);
            let name = stem(&from);
            let shape = Shape { names: &item.names, stem: &name, ending: &end, day: &today, seconds: item.seconds };
            let hard = strict(&base);
            let parts = placed(if tidy { &rules.template } else { super::rules::TEMPLATE }, &shape, hard);
            let how = match (turn, tidy) {
                (Turn::Off, false) => How::Stay,
                (Turn::Off, true) if together(&from, &base) => How::Move,
                (Turn::Off, true) => How::Copy,
                _ => How::Turn,
            };
            let to = if how == How::Stay || how == How::Move && from.starts_with(&base) && !from.starts_with(hidden(&base, item.zip, "")) {
                Some(from.clone())
            } else if tidy {
                choices(&parts, &shape, hard).into_iter().map(|c| base.join(c)).find(|p| free(p) || mark(p) == Some(item.mark))
            } else {
                [name.clone(), parts.last().cloned().unwrap_or_default()].into_iter().map(|n| base.join(format!("{n}.{end}"))).find(|p| free(p))
            };
            let how = if to.as_ref() == Some(&from) { How::Stay } else { how };
            let Some(to) = to else {
                self.change(item.key, |i| (i.state, i.why) = (State::Stuck, "taken".into()))?;
                continue;
            };
            let id = if item.id.is_empty() { number(|id| taken.contains(id)) } else { item.id.clone() };
            taken.insert(id.clone());
            let uuid = if item.uuid.is_empty() { unique() } else { item.uuid.clone() };
            self.change(item.key, |i| (i.state, i.how, i.to, i.id, i.uuid, i.made) = (State::Going, how, text(&to), id, uuid, Mark::default()))?;
            stop("going");
            let Some(item) = self.book.items.get(&item.key).cloned() else { continue };
            match self.carry(&item, &from, &to, turn) {
                Ok(()) => {
                    stop("moved");
                    self.arrived(&item)?;
                    stop("placed");
                }
                Err(error) => {
                    if let Some(folder) = to.parent() {
                        drop_hidden(&hidden(folder, item.key, &ending(&to)));
                    }
                    let why = if full(&error) { "full" } else if free(&from) { "gone" } else if error.kind() == std::io::ErrorKind::PermissionDenied { "denied" } else if how == How::Turn { "turn" } else { "disk" };
                    self.change(item.key, |i| (i.state, i.why, i.to) = (if why == "gone" { State::Gone } else { State::Stuck }, why.into(), String::new()))?;
                }
            }
        }
        Ok(true)
    }

    fn carry(&mut self, item: &Item, from: &Path, to: &Path, turn: Turn) -> std::io::Result<()> {
        match item.how {
            How::Stay => Ok(()),
            How::Move => shift(from, to),
            How::Copy | How::Turn => {
                let size = std::fs::metadata(from)?.len();
                let need = if item.how == How::Turn { (item.seconds * 48_000.0 * 6.0) as u64 } else { size };
                if !room(to, need) {
                    return Err(std::io::Error::from_raw_os_error(28));
                }
                let draft = hidden(to.parent().unwrap_or(Path::new("/")), item.key, &ending(to));
                drop_hidden(&draft);
                if item.how == How::Copy {
                    copy(from, &draft)?;
                } else {
                    super::turned::run(self.tool.as_deref().unwrap_or(Path::new("")), from, &draft, turn)?;
                }
                stop("copied");
                let made = mark(&draft).unwrap_or_default();
                self.book.change(item.key, |i| i.made = made)?;
                stop("noted");
                shift(&draft, to)
            }
        }
    }

    fn dress(&mut self) -> Result<bool, String> {
        let all: Vec<Item> = self.open_items(State::Placed).into_iter().take(SETS).collect();
        if all.is_empty() {
            return Ok(false);
        }
        for item in all {
            let path = Path::new(&item.path);
            let bare = item.how == How::Turn;
            let tags = tagged(path).unwrap_or_default();
            if self.tags || bare {
                let origin = if bare { tagged(Path::new(&item.from)).unwrap_or_default() } else { Tags::default() };
                self.write(&item, &tags, &origin, bare);
            }
            stop("tagged");
            if (self.tags || bare) && !tags.cover {
                self.picture(&item, bare);
            }
            stop("covered");
            if let Some(mark) = mark(path) {
                self.change(item.key, |i| i.made = mark)?;
                self.book.see(vec![mark]).map_err(|e| e.to_string())?;
            }
            self.change(item.key, |i| i.state = State::Ready)?;
            stop("ready");
        }
        Ok(true)
    }

    fn write(&self, item: &Item, tags: &Tags, origin: &Tags, bare: bool) {
        let Some(folder) = &self.folder else { return };
        let names = &item.names;
        let track = if names.track > 0 { names.track.to_string() } else { String::new() };
        let had = if tags.track > 0 { tags.track.to_string() } else { String::new() };
        let mut rows = vec![("title", &tags.title, &names.title), ("artist", &tags.artist, &names.artist), ("album", &tags.album, &names.album), ("label", &tags.label, &names.label), ("genre", &tags.genre, &names.genre), ("track", &had, &track)];
        let (none, disc, bpm) = (String::new(), origin.disc.to_string(), format!("{:.2}", origin.bpm));
        if bare {
            rows.extend([
                ("albumartist", &none, &origin.album_artist), ("released", &none, &origin.released), ("comment", &none, &origin.comment), ("key", &none, &origin.key), ("remixer", &none, &origin.remixer),
                ("composer", &none, &origin.composer), ("isrc", &none, &origin.isrc),
            ]);
            if origin.disc > 0 {
                rows.push(("disc", &none, &disc));
            }
            if origin.bpm > 0.0 {
                rows.push(("bpm", &none, &bpm));
            }
        }
        let (mut was, mut now) = (Map::new(), Map::new());
        for (name, old, new) in rows {
            if old != new && !new.is_empty() {
                was.insert(name.into(), json!(old));
                now.insert(name.into(), json!(new));
            }
        }
        if !now.is_empty() {
            let _ = crate::tagfile::write(&folder.join("filetags"), "write", &step(item), &item.uuid, &item.path, Value::Object(was), Value::Object(now));
        }
    }

    fn picture(&self, item: &Item, bare: bool) {
        let Some(folder) = &self.folder else { return };
        let own = if bare { crate::art::embedded(Path::new(&item.from)) } else { None };
        let given = own.or_else(|| if item.cover.is_empty() { None } else { std::fs::read(&item.cover).ok() });
        if let Some(data) = given.and_then(|data| picture::jpeg(&data)) {
            let _ = crate::cover::give(&folder.join("covers"), &item.uuid, &item.path, Some(&data));
        }
    }

    fn list(&self, item: &Item) -> Value {
        match self.book.rules.list {
            List::Off => Value::Null,
            List::New => json!({"new": true}),
            List::Month => json!({"month": day(item.at as i64).get(..7)}),
            List::Genre if item.names.genre.is_empty() => Value::Null,
            List::Genre => json!({"genre": item.names.genre.split([',', '/', ';']).next().unwrap_or("").trim()}),
        }
    }

    fn ready(&self) -> Vec<Value> {
        let today = day(now() as i64);
        let batch = self.book.items.values().find(|i| i.state == State::Ready).map(|i| i.batch);
        self.book
            .items
            .values()
            .filter(|i| i.state == State::Ready && Some(i.batch) == batch)
            .take(GIVEN)
            .map(|item| {
                let mut tags = tagged(Path::new(&item.path)).unwrap_or_default();
                let names = &item.names;
                (tags.title, tags.artist, tags.album, tags.label) = (names.title.clone(), names.artist.clone(), names.album.clone(), names.label.clone());
                if !names.genre.is_empty() {
                    tags.genre.clone_from(&names.genre);
                }
                if tags.seconds <= 0.0 {
                    tags.seconds = item.seconds;
                }
                let (song, facts, extra) = dress(&item.path, &tags, &item.id, &item.uuid, &today);
                json!({"key": item.key, "batch": item.batch, "id": item.id, "path": item.path, "step": self.step(item.batch), "swap": item.swap.then(|| item.twin.as_ref().map(|t| &t.id)), "fresh": {"song": song, "facts": facts, "extra": extra}, "list": self.list(item)})
            })
            .collect()
    }

    fn step(&self, batch: u64) -> u64 {
        self.book.items.values().filter(|i| i.batch == batch && i.state == State::In).map(|i| i.step).max().unwrap_or(0)
    }

    fn sweep(&mut self) -> Result<Vec<Value>, String> {
        let mut bin = Vec::new();
        let packs: Vec<Item> = self.book.items.values().filter(|i| i.pack && i.state == State::In).cloned().collect();
        for zip in packs {
            let songs: Vec<&Item> = self.book.items.values().filter(|i| i.zip == zip.key).collect();
            if songs.iter().any(|i| i.open()) {
                continue;
            }
            let used = songs.iter().any(|i| i.state == State::In);
            let left = songs.iter().any(|i| i.told());
            let to = PathBuf::from(&zip.to);
            if super::ready::hidden(&to) && to.is_dir() && !left {
                if free(Path::new(&zip.path)) && zip.bin.is_empty() && !unpack::songs(&to).is_empty() {
                    let shown = to.with_file_name(stem(Path::new(&zip.path)));
                    let _ = shift(&to, &shown);
                } else {
                    drop_hidden(&to);
                }
            }
            if self.book.rules.clear && used && !left && zip.bin.is_empty() && mark(Path::new(&zip.path)) == Some(zip.mark) && self.asked.insert(zip.key) {
                bin.push(json!({"key": zip.key, "path": zip.path}));
            }
        }
        Ok(bin)
    }

    fn back(&mut self, item: &Item) -> Result<Option<String>, String> {
        let (path, from) = (PathBuf::from(&item.path), PathBuf::from(&item.from));
        let mut spare = None;
        if same(&path, item.seconds) {
            if let Some(folder) = &self.folder {
                let _ = crate::cover::give(&folder.join("covers"), &item.uuid, &item.path, None);
                stop("back cover");
                let _ = crate::tagfile::write(&folder.join("filetags"), "undo", &step(item), &item.uuid, &item.path, json!({}), json!({}));
            }
            stop("back tags");
            let zip = self.book.items.get(&item.zip);
            let whole = zip.is_some_and(|z| !z.bin.is_empty() || !free(Path::new(&z.path)));
            match item.how {
                How::Stay => {}
                How::Move if zip.is_some_and(|z| super::ready::hidden(Path::new(&z.to))) => spare = whole.then(|| item.path.clone()),
                How::Move => {
                    if shift(&path, &from).is_ok() {
                        self.tidy_up(&path);
                    }
                }
                How::Copy | How::Turn => spare = (whole || !free(&from)).then(|| item.path.clone()),
            }
            stop("back moved");
        }
        let marks: Vec<Mark> = [&from, &path].into_iter().filter_map(|p| mark(p)).collect();
        self.book.see(marks).map_err(|e| e.to_string())?;
        self.change(item.key, |i| (i.state, i.fresh) = (State::Undone, false))?;
        stop("back done");
        Ok(spare)
    }

    fn tidy_up(&self, path: &Path) {
        let home = Path::new(&self.book.rules.home);
        let mut folder = path.parent();
        while let Some(at) = folder.filter(|f| f.starts_with(home) && *f != home) {
            if std::fs::remove_dir(at).is_err() {
                break;
            }
            folder = at.parent();
        }
    }

    fn undo(&mut self, step: u64, songs: Option<&HashSet<String>>) -> Result<Value, String> {
        let mut all: Vec<Item> = self.book.items.values().filter(|i| i.step == step && step > 0 && i.state == State::In && !i.pack && !i.swap && songs.is_none_or(|s| s.contains(&i.id))).cloned().collect();
        let batches: HashSet<u64> = all.iter().map(|i| i.batch).filter(|b| *b > self.book.closed).collect();
        let late: Vec<Item> = self.book.items.values().filter(|i| batches.contains(&i.batch) && i.open() && !i.swap).cloned().collect();
        for item in late {
            if matches!(item.state, State::Placed | State::Ready) {
                all.push(item);
            } else {
                self.change(item.key, |i| i.state = State::Undone)?;
            }
        }
        for item in &all {
            self.change(item.key, |i| i.state = State::Backing)?;
        }
        stop("backing");
        let zips: HashSet<u64> = all.iter().map(|i| i.zip).filter(|z| *z > 0).collect();
        for key in &zips {
            let Some(zip) = self.book.items.get(key).cloned().filter(|z| !z.bin.is_empty()) else { continue };
            if free(Path::new(&zip.path)) && shift(Path::new(&zip.bin), Path::new(&zip.path)).is_ok() {
                self.change(*key, |i| i.bin.clear())?;
            }
        }
        let mut bin = Vec::new();
        for item in &all {
            if let Some(path) = self.back(item)? {
                bin.push(json!({"key": item.key, "path": path}));
            }
        }
        for key in zips {
            let left = self.book.items.values().any(|i| i.zip == key && (i.open() || i.state == State::In || i.told()));
            let Some(zip) = self.book.items.get(&key).filter(|_| !left) else { continue };
            if !super::ready::hidden(Path::new(&zip.to)) && !free(Path::new(&zip.path)) && folder_mark(Path::new(&zip.to)) == Some(zip.made) {
                bin.push(json!({"key": key, "path": zip.to}));
            }
        }
        Ok(json!({"files": all.len(), "bin": bin}))
    }

    pub fn work(&mut self) -> Result<Value, String> {
        if self.book.blocked {
            return Ok(json!({"wait": Value::Null, "blocked": true}));
        }
        if !self.started {
            self.started = true;
            self.recover()?;
        }
        self.hold = None;
        self.asked.retain(|k| self.book.items.contains_key(k));
        let mut wait = None;
        let mut young = false;
        if self.book.rules.on {
            self.unstick()?;
            let found = self.scan()?;
            if found.pending > 0 {
                wait = Some(1.5);
            }
            if !found.cloud.is_empty() || !found.away.is_empty() {
                wait = Some(wait.unwrap_or(30.0f64).min(30.0));
            }
            let first = self.book.items.values().filter(|i| i.open()).map(|i| i.at).fold(f64::MAX, f64::min);
            let begun = self.book.items.values().any(|i| i.open() && i.state != State::Found);
            young = found.pending > 0 && !begun && now() - first < GATHER;
            self.last = found;
        }
        let waits = self.book.items.values().filter(|i| i.state == State::Ready).count();
        let more = self.book.items.values().any(|i| i.open() && i.state != State::Ready);
        if waits > 0 && (waits >= GIVEN || !more || young || self.given.is_none_or(|t| t.elapsed() > APART)) {
            self.given = Some(Instant::now());
            let ready = self.ready();
            return Ok(json!({"wait": 0, "ready": ready, "busy": self.busy()}));
        }
        if self.working() && !young {
            let moved = self.open_zip()? || self.heads()? || self.sort()?;
            if !moved && self.shelf.is_none() && self.book.items.values().any(|i| matches!(i.state, State::Fit)) {
                return Ok(json!({"wait": 0, "needs": "library", "busy": self.busy()}));
            }
            let moved = moved || self.hear()? || self.put()? || self.dress()?;
            if moved {
                return Ok(json!({"wait": 0, "busy": self.busy()}));
            }
            if self.hold.is_some() {
                wait = Some(wait.unwrap_or(15.0).min(15.0));
            }
        }
        if !self.working() {
            self.shelf = None;
        }
        let bin = self.sweep()?;
        if self.working() || !bin.is_empty() || self.book.items.values().any(|i| i.batch > self.book.closed) {
            wait = Some(wait.unwrap_or(1.0));
        }
        Ok(json!({"wait": wait.unwrap_or(IDLE), "idle": wait.is_none(), "bin": bin, "busy": self.busy()}))
    }

    fn unstick(&mut self) -> Result<(), String> {
        let all: Vec<Item> = self.book.items.values().filter(|i| i.told()).cloned().collect();
        for item in all {
            let path = Path::new(&item.path);
            if free(path) {
                if away(path).is_none() {
                    self.change(item.key, |i| i.state = State::Gone)?;
                }
                continue;
            }
            let again = match (item.state, item.why.as_str()) {
                (State::Stuck, "full") => room(if self.book.rules.tidy { Path::new(&self.book.rules.home) } else { path }, item.size.saturating_mul(if item.pack { 4 } else if self.book.rules.turn == Turn::Off { 1 } else { 8 })),
                (State::Stuck, "unreadable" | "broken" | "locked") => super::files::seen(path).is_ok_and(|s| s.size != item.size || (s.changed - item.changed).abs() > 0.01),
                _ => false,
            };
            if again {
                let batch = self.batch();
                self.change(item.key, |i| (i.state, i.why, i.batch) = (State::Found, String::new(), batch))?;
            }
        }
        Ok(())
    }

    fn batch(&self) -> u64 {
        let batch = self.book.items.values().map(|i| i.batch).max().unwrap_or(0).max(self.book.closed);
        if batch > self.book.closed { batch } else { batch + 1 }
    }

    fn busy(&self) -> Value {
        let batch: Vec<&Item> = self.book.items.values().filter(|i| i.batch > self.book.closed && !i.pack && !matches!(i.state, State::Gone)).collect();
        let done = batch.iter().filter(|i| !i.open()).count();
        json!({"done": done, "total": batch.len(), "pending": self.last.pending})
    }

    fn state(&mut self) -> Value {
        let row = |i: &Item| {
            json!({"key": i.key, "batch": i.batch, "id": i.id, "why": i.why, "name": Path::new(&i.path).file_name().unwrap_or_default().to_string_lossy(), "path": i.path, "group": Path::new(&i.group).file_name().unwrap_or_default().to_string_lossy(),
                "title": i.names.title, "artist": i.names.artist, "seconds": i.seconds, "low": i.low, "kind": i.kind, "kbps": i.kbps, "sure": i.names.sure, "twin": i.twin, "pack": i.pack, "swap": i.swap})
        };
        let items = &self.book.items;
        let told: Vec<Value> = items.values().rev().filter(|i| i.told()).take(200).map(row).collect();
        let fresh: Vec<Value> = items.values().rev().filter(|i| i.fresh && i.state == State::In).map(row).collect();
        let doubt: Vec<&str> = items.values().filter(|i| i.state == State::In && !i.pack && !i.names.sure && now() - i.at < DOUBT).map(|i| i.id.as_str()).collect();
        let low: Vec<Value> = items.values().rev().filter(|i| i.state == State::In && i.low > 0).map(row).collect();
        let cloud: Vec<String> = self.last.cloud.iter().map(|p| text(p)).collect();
        json!({"rules": self.book.rules, "waiting": told, "fresh": fresh, "doubt": doubt, "low": low, "cloud": cloud, "away": self.last.away, "shut": self.last.shut,
            "hold": self.hold, "note": self.book.note, "blocked": self.book.blocked, "busy": self.busy()})
    }

    fn answer(&mut self, ask: Ask) -> Result<Value, String> {
        match ask {
            Ask::State => Ok(self.state()),
            Ask::Turn { tags } => {
                self.tags = tags;
                self.work()
            }
            Ask::Rules { mut rules } => {
                rules.follow(&self.book.rules, now());
                let parts = std::mem::take(&mut self.calm);
                drop(parts);
                self.book.rule(rules).map_err(|e| e.to_string())?;
                self.asked.clear();
                Ok(self.state())
            }
            Ask::Library { songs } => {
                self.shelf = Some(Shelf::new(songs));
                Ok(Value::Null)
            }
            Ask::In { keys, step } => {
                for key in keys {
                    self.change(key, |i| {
                        if i.state == State::Ready {
                            (i.state, i.step, i.fresh) = (State::In, step, true);
                        }
                    })?;
                }
                stop("in");
                Ok(Value::Null)
            }
            Ask::Refused { keys } => {
                for key in keys {
                    self.change(key, |i| {
                        if i.state == State::Ready {
                            (i.state, i.why) = (State::Stuck, "refused".into());
                        }
                    })?;
                }
                Ok(Value::Null)
            }
            Ask::Binned { list } => {
                for (key, to) in list {
                    self.change(key, |i| i.bin = to)?;
                }
                Ok(Value::Null)
            }
            Ask::Back { step, songs } => self.undo(step, songs.as_ref()),
            Ask::Again { keys } => {
                let batch = self.batch();
                for key in keys {
                    self.change(key, |i| {
                        if i.told() {
                            let force = i.state != State::Stuck || i.force;
                            (i.state, i.why, i.twin, i.batch, i.force, i.to) = (State::Found, String::new(), None, batch, force, String::new());
                        }
                    })?;
                }
                Ok(Value::Null)
            }
            Ask::Swap { key } => {
                let batch = self.batch();
                self.change(key, |i| {
                    if i.state == State::Double && i.twin.as_ref().is_some_and(|t| t.better) {
                        (i.state, i.why, i.swap, i.batch) = (State::Named, String::new(), true, batch);
                    }
                })?;
                Ok(Value::Null)
            }
            Ask::Swapped { key, done } => {
                self.change(key, |i| {
                    if done {
                        (i.state, i.fresh) = (State::In, false);
                    } else {
                        (i.state, i.swap, i.why) = (State::Double, false, "double".into());
                    }
                })?;
                let item = self.book.items.get(&key).cloned();
                if let Some(item) = item.filter(|_| !done) {
                    let spare = self.back(&item)?;
                    let from = item.from.clone();
                    self.change(key, |i| (i.state, i.path, i.to) = (State::Double, from, String::new()))?;
                    return Ok(json!({"bin": spare.map(|path| vec![json!({"key": key, "path": path})]).unwrap_or_default()}));
                }
                Ok(Value::Null)
            }
            Ask::Hide { keys } => {
                for key in keys {
                    self.change(key, |i| {
                        if i.told() {
                            i.state = State::Gone;
                        } else if i.state == State::In {
                            i.low = 0;
                        }
                    })?;
                }
                Ok(Value::Null)
            }
            Ask::Seen => {
                let fresh: Vec<u64> = self.book.items.values().filter(|i| i.fresh).map(|i| i.key).collect();
                for key in fresh {
                    self.change(key, |i| i.fresh = false)?;
                }
                Ok(Value::Null)
            }
            Ask::Home { paths } => Ok(json!({"path": shelf(&paths, |at| at.starts_with("/Volumes/") || Path::new(at).is_dir())})),
        }
    }

    pub fn ask(&mut self, bytes: &[u8]) -> Vec<u8> {
        let answer = serde_json::from_slice::<Ask>(bytes).map_err(|e| e.to_string()).and_then(|ask| self.answer(ask));
        self.turn += 1;
        let answer = match answer {
            Ok(value) => json!({"ok": value}),
            Err(why) => json!({"error": why}),
        };
        serde_json::to_vec(&answer).unwrap_or_default()
    }

    pub fn pause(&self) -> Duration {
        Duration::from_secs_f64(self.quiet)
    }
}

fn step(item: &Item) -> String {
    format!("arrival-{}", item.key)
}

fn same(path: &Path, seconds: f64) -> bool {
    !free(path) && tagged(path).is_ok_and(|tags| seconds <= 0.0 || tags.seconds <= 0.0 || (tags.seconds - seconds).abs() < 1.0 + seconds / 50.0)
}

fn folder_mark(path: &Path) -> Option<Mark> {
    use std::os::macos::fs::MetadataExt as _;
    use std::os::unix::fs::MetadataExt;
    let info = std::fs::symlink_metadata(path).ok().filter(std::fs::Metadata::is_dir)?;
    Some(Mark(info.ino(), info.st_birthtime() * 1000 + info.st_birthtime_nsec() / 1_000_000))
}

fn hear(item: &Item, shelf: &Shelf, plain: bool) -> Option<Heard> {
    let path = Path::new(&item.path);
    let tags = tagged(path).unwrap_or_default();
    let folder = path.parent().map(stem).unwrap_or_default();
    let folder = if item.group.is_empty() || folder.starts_with('.') { stem(Path::new(&item.group)) } else { folder };
    let names = understand(&tags, &About { stem: &stem(path), folder: &folder, people: &shelf.people, plain });
    let cover = if tags.cover { String::new() } else { picture::beside(path, !item.group.is_empty()).map(|p| text(&p)).unwrap_or_default() };
    let mut out = Heard { names, cover, low: 0, why: None, twin: None, drawn: None };
    if let Some(&at) = shelf.paths.get(&folded(&item.path)) {
        if !item.swap && Path::new(&shelf.songs[at].1).exists() {
            out.why = Some("same");
            return Some(out);
        }
    }
    let sound = Sound::read(path)?;
    let facts = Facts { seconds: item.seconds, rate: 44_100, bits: 16, kbps: item.kbps, kind: item.kind, size: 0 };
    if !item.force {
        if silent(&sound) {
            out.why = Some("silent");
            return Some(out);
        }
        if evidence(&tags) < 2 && spoken(&sound) {
            out.why = Some("speech");
            return Some(out);
        }
    }
    let wall = cutoff::upscaled(facts.kind, facts.kbps, cutoff::measure(&sound));
    out.low = wall.map_or(0, |w| w.hz as u32);
    let shape = drawn(&sound);
    if !item.force {
        if let Some((at, offset, gone)) = shelf.like(&sound, shape.as_deref(), item.seconds, &out.names.title) {
            let song = &shelf.songs[at];
            let good = gone || offset.abs() <= DRIFT && better(&facts, out.low > 0, &song.1);
            out.twin = Some(Twin { id: song.0.clone(), of: None, better: good, gone, was: song.1.clone() });
        }
    }
    out.drawn = shape;
    Some(out)
}

#[cfg(test)]
mod scan_tests {
    use super::*;
    use crate::arrive::rules::Folder;
    use std::fs;

    struct Room(PathBuf);

    impl Room {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("scan-{}-{}", std::process::id(),
                SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }

        fn files(&self, count: usize) -> PathBuf {
            let folder = self.0.join("inbox");
            fs::create_dir(&folder).unwrap();
            for n in 0..count {
                fs::write(folder.join(format!("Track {n:05} Café.mp3")), b"ID3.............").unwrap();
            }
            folder
        }
    }

    impl Drop for Room {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    fn engine(folder: &Path, disk: Option<PathBuf>, old: usize, told: usize) -> Engine {
        let mut e = Engine::open(disk, None);
        e.quiet = 0.;
        e.book.rules.on = true;
        e.book.rules.folders.push(Folder { path: text(folder), since: 0. });
        for i in 0..old + told {
            let (state, file) = if i < old {
                (State::In, format!("Previous {i:05}.mp3"))
            } else {
                let n = i - old;
                let file = match n {
                    0 | 2 => "TRACK 00000 CAFE\u{301}.MP3".to_owned(),
                    1 => "Track 00000 Café.mp3".to_owned(),
                    3 => "Track 00002 Café.mp3".to_owned(),
                    _ => format!("Earlier {i:05} Café.mp3"),
                };
                ([State::Left, State::Double, State::Stuck][n % 3], file)
            };
            let key = i as u64 + 1;
            e.book.keep(Item { key, batch: 7, state, path: text(&folder.join(file)),
                mark: Mark(key, -1), ..Item::default() }).unwrap();
        }
        e
    }

    #[test]
    fn keep_replacement_order_on_disk() {
        let room = Room::new();
        let folder = room.files(4);
        let log = room.0.join("log");
        let mut e = engine(&folder, Some(log.clone()), 2, 5);
        e.book.keep(Item { key: 8, batch: 7, state: State::In,
            path: text(&folder.join("Track 00001 Café.mp3")), mark: Mark(8, -1), ..Item::default() }).unwrap();
        let mut expected = e.book.items.clone();
        let mut seen = e.book.seen.clone();
        let found = e.scan().unwrap();
        assert_eq!(found.fresh.len(), 3);
        let mut order = vec![];
        for (n, fresh) in found.fresh.iter().enumerate() {
            let path = text(&fresh.path);
            for i in expected.values_mut().filter(|i| i.told() && folded(&i.path) == folded(&path)) {
                order.push(i.key);
                i.state = State::Gone;
            }
            let key = 9 + n as u64;
            order.push(key);
            seen.insert(fresh.mark);
            expected.insert(key, Item { key, batch: 7, path: path.clone(), from: path,
                mark: fresh.mark, size: fresh.size, changed: fresh.changed, group: fresh.group.clone(),
                pack: fresh.zip, at: e.book.items[&9].at, ..Item::default() });
        }
        assert_eq!(order, [3, 4, 5, 9, 6, 10, 11]);
        assert_eq!(e.book.items, expected);
        assert_eq!(e.book.seen, seen);
        assert!(e.scan().unwrap().fresh.is_empty());
        assert_eq!(e.book.items, expected);
        drop(e);
        let lines = fs::read_to_string(log.join(crate::arrive::book::FILE)).unwrap();
        let writes: Vec<_> = lines.lines().map(|s| serde_json::from_str::<Value>(s).unwrap())
            .filter_map(|v| v["item"]["key"].as_u64()).skip(8).collect();
        assert_eq!(writes, order);
        let reopened = Engine::open(Some(log), None);
        assert_eq!(reopened.book.items.len(), expected.len());
        for (k, item) in expected {
            assert_eq!(reopened.book.items[&k].state, item.state);
        }
    }
}
