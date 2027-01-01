use super::sent;
use super::Rekordbox;
use crate::smart::fold;
use crate::upkeep::{book::Book, store};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

const VERSION: u64 = 1;
const NEAR: i64 = 120;
const APART: i64 = 43_200;
const SURE: usize = 3;
pub const LINE: &str = "line:";

#[derive(Deserialize, Clone)]
struct Raw(u64, u64, String, String, String, u64, u64);

#[derive(Deserialize, Clone)]
struct Found {
    number: i64,
    name: String,
    at: i64,
    timed: bool,
    #[serde(default)]
    mark: Option<i64>,
    plays: Vec<(usize, Option<i64>)>,
}

#[derive(Deserialize, Clone)]
pub struct Scan {
    #[serde(default)]
    root: String,
    name: String,
    #[serde(default)]
    volume: String,
    #[serde(default)]
    paired: bool,
    #[serde(default)]
    counted: bool,
    songs: Vec<Raw>,
    sessions: Vec<Found>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
struct Song {
    id: u64,
    db: u64,
    path: String,
    title: String,
    artist: String,
    size: u64,
    seconds: u64,
    #[serde(default)]
    own: String,
}

impl Song {
    fn key(&self) -> String {
        if self.path.is_empty() { format!("{}/{}/{}", self.db, self.id, fold(&self.title)) } else { self.path.to_lowercase() }
    }

    fn file(&self) -> String {
        fold(self.path.rsplit('/').next().unwrap_or_default())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Kept {
    pub id: String,
    pub stick: String,
    #[serde(default)]
    volume: String,
    pub name: String,
    #[serde(default)]
    pub number: i64,
    pub at: i64,
    #[serde(default)]
    pub timed: bool,
    #[serde(default)]
    pub mark: Option<i64>,
    #[serde(default)]
    pub counted: bool,
    #[serde(default)]
    pub paired: bool,
    #[serde(default)]
    brought: i64,
    songs: Vec<Song>,
    pub plays: Vec<(usize, Option<i64>)>,
}

impl Kept {
    fn keys(&self) -> Vec<String> {
        let songs: Vec<_> = self.songs.iter().map(Song::key).collect();
        self.plays.iter().map(|p| songs[p.0].clone()).collect()
    }

    fn print(&self) -> String {
        let home = if self.volume.is_empty() { &self.stick } else { &self.volume };
        let text = format!("{home}\n{}\n{}", self.name, self.keys().join("\n"));
        let hash = |seed: u64| text.bytes().fold(seed, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
        format!("{:016x}", hash(0xcbf2_9ce4_8422_2325) ^ hash(0x9e37_79b9_7f4a_7c15).rotate_left(31))
    }

    fn whole(&self) -> bool {
        !self.plays.is_empty() && self.plays.iter().all(|p| p.0 < self.songs.len())
    }

    fn same(&self, other: &Self) -> bool {
        if self.name != other.name || self.timed && other.timed && (self.at - other.at).abs() > APART {
            return false;
        }
        let (a, b) = (self.keys(), other.keys());
        let least = a.len().min(b.len());
        a[..least] == b[..least] && (self.volume == other.volume && (!self.volume.is_empty() || self.stick == other.stick) || least >= SURE)
    }

    pub fn label(&self) -> String {
        format!("{} (USB {})", self.name, &self.print()[..6])
    }

    pub fn songs(&self) -> Vec<Heard> {
        let heard = |song: &Song| Heard { id: song.own.clone(), title: song.title.clone(), artist: song.artist.clone(), seconds: song.seconds as f64 };
        self.plays.iter().map(|p| heard(&self.songs[p.0])).collect()
    }
}

#[derive(Clone)]
pub struct Heard {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub seconds: f64,
}

#[derive(Serialize, Deserialize, Default)]
struct Shelf {
    version: u64,
    sets: Vec<Kept>,
    #[serde(default)]
    left: Vec<String>,
}

#[derive(Deserialize)]
struct Track {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    artist: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    duration: f64,
}

#[derive(Deserialize)]
struct Catalog {
    tracks: Vec<Track>,
}

struct Index {
    tracks: Vec<Track>,
    ids: HashMap<String, usize>,
    paths: HashMap<String, usize>,
    files: HashMap<String, Vec<usize>>,
    words: HashMap<(String, String), Vec<usize>>,
}

type Seen = Option<(PathBuf, SystemTime, u64, Arc<Index>)>;
static INDEX: Mutex<Seen> = Mutex::new(None);

impl Index {
    fn new(tracks: Vec<Track>) -> Self {
        let mut index = Self { ids: HashMap::new(), paths: HashMap::new(), files: HashMap::new(), words: HashMap::new(), tracks: vec![] };
        for (n, track) in tracks.iter().enumerate() {
            index.ids.insert(track.id.clone(), n);
            index.paths.insert(track.path.to_lowercase(), n);
            index.files.entry(fold(track.path.rsplit('/').next().unwrap_or_default())).or_default().push(n);
            index.words.entry((fold(&track.title), fold(&track.artist))).or_default().push(n);
        }
        index.tracks = tracks;
        index
    }

    fn load(path: &Path) -> Option<Arc<Self>> {
        let info = std::fs::metadata(path).ok()?;
        let (time, size) = (info.modified().ok()?, info.len());
        let mut seen = INDEX.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((from, at, length, index)) = &*seen {
            if (from.as_path(), *at, *length) == (path, time, size) {
                return Some(index.clone());
            }
        }
        let read: Catalog = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let index = Arc::new(Self::new(read.tracks));
        *seen = Some((path.into(), time, size, index.clone()));
        Some(index)
    }

    fn forget() {
        *INDEX.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn long(&self, n: usize, song: &Song) -> bool {
        let own = self.tracks[n].duration;
        own <= 0. || song.seconds == 0 || (own - song.seconds as f64).abs() <= 2.
    }

    fn backed(&self, n: usize, song: &Song) -> bool {
        let track = &self.tracks[n];
        let title = !song.title.is_empty() && fold(&track.title) == fold(&song.title);
        !song.file().is_empty() && fold(track.path.rsplit('/').next().unwrap_or_default()) == song.file() || title && (fold(&track.artist) == fold(&song.artist) || self.long(n, song))
    }

    fn numbered(&self, song: &Song, book: &Book) -> Option<usize> {
        self.ids.get(book.now(&song.id.to_string())).copied().filter(|_| song.id != 0)
    }

    fn trusted(&self, songs: &[Song], book: &Book) -> HashSet<u64> {
        let mut seen: HashMap<u64, (usize, usize)> = HashMap::new();
        for song in songs {
            if let Some(n) = self.numbered(song, book) {
                let row = seen.entry(song.db).or_default();
                row.0 += 1;
                row.1 += usize::from(self.backed(n, song));
            }
        }
        seen.into_iter().filter(|(_, (all, good))| *good >= 2 && good * 2 >= *all).map(|(db, _)| db).collect()
    }

    fn find(&self, song: &Song, root: &str, trusted: &HashSet<u64>, book: &Book) -> String {
        let only = |list: Vec<usize>| if let [one] = list[..] { Some(one) } else { None };
        let numbered = self.numbered(song, book).filter(|n| trusted.contains(&song.db) || self.backed(*n, song));
        let there = || self.paths.get(&format!("{root}{}", song.path).to_lowercase()).copied().filter(|_| !root.is_empty() && !song.path.is_empty());
        let named = || {
            let list = self.files.get(&song.file()).filter(|_| !song.path.is_empty())?;
            let sized = list.iter().copied().filter(|n| song.size > 0 && std::fs::metadata(&self.tracks[*n].path).is_ok_and(|m| m.len() == song.size)).collect();
            only(sized).or_else(|| only(list.iter().copied().filter(|n| song.seconds > 0 && self.tracks[*n].duration > 0. && self.long(*n, song)).collect()))
        };
        let worded = || {
            let list = self.words.get(&(fold(&song.title), fold(&song.artist))).filter(|_| !song.title.is_empty() && !song.artist.is_empty())?;
            only(list.iter().copied().filter(|n| self.long(*n, song)).collect())
        };
        numbered.or_else(there).or_else(named).or_else(worded).map(|n| self.tracks[n].id.clone()).unwrap_or_default()
    }

    fn match_all(&self, songs: &mut [Song], root: &str, book: &Book) {
        let trusted = self.trusted(songs, book);
        for song in songs {
            if song.own.is_empty() {
                song.own = self.find(song, root, &trusted, book);
            }
        }
    }
}

impl Scan {
    fn sessions(&self, index: Option<&Index>, book: &Book) -> Vec<Kept> {
        let song = |r: &Raw| Song { id: r.0, db: r.1, path: r.2.clone(), title: r.3.clone(), artist: r.4.clone(), size: r.5, seconds: r.6, own: String::new() };
        let mut songs: Vec<Song> = self.songs.iter().map(song).collect();
        if let Some(index) = index {
            index.match_all(&mut songs, &self.root, book);
        }
        let kept = |found: &Found| {
            let mut places = HashMap::new();
            let mut own = Vec::new();
            let plays = found.plays.iter().filter(|p| p.0 < songs.len()).map(|p| {
                let place = *places.entry(p.0).or_insert_with(|| {
                    own.push(songs[p.0].clone());
                    own.len() - 1
                });
                (place, p.1)
            });
            let plays = plays.collect();
            Kept {
                id: String::new(),
                stick: self.name.clone(),
                volume: self.volume.clone(),
                name: found.name.clone(),
                number: found.number,
                at: found.at,
                timed: found.timed,
                mark: found.mark,
                counted: self.counted,
                paired: self.paired,
                brought: 0,
                songs: own,
                plays,
            }
        };
        self.sessions.iter().map(kept).filter(Kept::whole).collect()
    }
}

fn grown(old: &Kept, new: &Kept) -> Kept {
    let mut all = Kept { id: old.id.clone(), brought: old.brought, counted: old.counted, ..new.clone() };
    if old.timed || !new.timed {
        (all.at, all.timed, all.mark) = (old.at, old.timed, old.mark);
    }
    for (play, was) in all.plays.iter_mut().zip(&old.plays) {
        play.1 = was.1.or(play.1);
    }
    let owns: HashMap<String, &String> = old.songs.iter().filter(|s| !s.own.is_empty()).map(|s| (s.key(), &s.own)).collect();
    for song in &mut all.songs {
        if let Some(own) = owns.get(&song.key()) {
            song.own = (*own).clone();
        }
    }
    all
}

pub struct Item {
    pub set: Kept,
    pub root: String,
    pub fresh: bool,
    pub grows: usize,
    pub covered: usize,
    pub history: String,
    pub state: u8,
}

pub struct Look<'a> {
    pub book: &'a Book,
    pub sent: &'a sent::Book,
    pub read: i64,
    pub here: &'a dyn Fn(&str) -> bool,
}

fn plain(name: &str) -> &str {
    let bare = |name: &str, open: &str, ok: fn(char) -> bool| name.strip_suffix(')').and_then(|s| s.rsplit_once(open)).filter(|(_, n)| !n.is_empty() && n.chars().all(ok)).map(|s| s.0.len());
    let name = bare(name, " (USB ", |c| c.is_ascii_hexdigit()).map_or(name, |n| &name[..n]);
    bare(name, " (", |c| c.is_ascii_digit()).map_or(name, |n| &name[..n])
}

fn covered(set: &[String], list: &[&str], here: &dyn Fn(&str) -> bool) -> Option<usize> {
    let gone = |id: &String| id.is_empty() || !here(id);
    let (mut next, mut skipped, mut end) = (0, 0, 0);
    for (n, id) in set.iter().enumerate() {
        if next < list.len() && list[next] == id {
            next += 1;
            end = n + 1;
        } else if next < list.len() && !gone(id) {
            skipped += 1;
        }
    }
    if next == 0 || skipped > list.len() / 10 {
        return None;
    }
    if next < list.len() {
        return (skipped == 0 && set.iter().filter(|id| !gone(id)).count() == next).then_some(set.len());
    }
    Some(if set[end..].iter().all(gone) { set.len() } else { end })
}

fn copy(set: &Kept, ids: &[String], list: &Rekordbox, look: &Look) -> Option<(usize, u32, usize, i64)> {
    let plays: Vec<&str> = list.plays.iter().map(|p| p.0.as_str()).collect();
    let end = covered(ids, &plays, look.here)?;
    let clock = set.mark.into_iter().chain(set.timed.then_some(set.at)).map(|t| (t - list.at).abs()).min();
    let named = plain(&list.name) == set.name;
    let close = clock.is_some_and(|t| t <= NEAR);
    let spread = list.plays.last().and_then(|p| p.1).zip(list.plays.first().and_then(|p| p.1)).map_or(0, |(b, a)| b - a);
    let bulk = !list.timed || spread <= 2 * list.plays.len() as i64;
    let early = set.timed && list.at + APART < set.at;
    if early || !(named || close) && (!bulk || plays.len() < SURE) || !close && !bulk {
        return None;
    }
    Some((end, u32::from(close) * 4 + u32::from(named) * 2 + u32::from(end == ids.len()), ids.len().abs_diff(plays.len()), clock.unwrap_or(i64::MAX)))
}

pub struct Shown {
    pub items: Vec<Item>,
    pub twins: HashMap<String, String>,
}

pub struct Files<'a> {
    pub shelf: &'a Path,
    pub catalog: &'a Path,
    pub scans: &'a [Scan],
}

fn items(shelf: &Shelf, scans: &[Scan], index: Option<&Index>, book: &Book) -> Vec<Item> {
    let item = |set: Kept, root: Option<&str>, grows: usize| Item { set, root: root.unwrap_or_default().into(), fresh: root.is_some(), grows, covered: 0, history: String::new(), state: sent::NEW };
    let mut all: Vec<Item> = shelf.sets.iter().filter(|s| s.whole()).cloned().map(|s| item(s, None, 0)).collect();
    for set in &mut all {
        if let Some(index) = index {
            index.match_all(&mut set.set.songs, "", book);
        }
    }
    let kept = all.len();
    let mut used = HashSet::new();
    for scan in scans {
        let mut taken = HashSet::new();
        for mut set in scan.sessions(index, book) {
            if all[kept..].iter().any(|i| i.fresh && i.set.volume != set.volume && i.set.same(&set)) {
                continue;
            }
            let known = (0..kept).filter(|n| !taken.contains(n) && all[*n].set.same(&set)).max_by_key(|n| (all[*n].set.keys() == set.keys(), all[*n].set.plays.len()));
            if let Some(n) = known {
                taken.insert(n);
                let old = all[n].set.plays.len();
                if set.plays.len() > old {
                    let mut set = grown(&all[n].set, &set);
                    set.id = format!("{}+", set.id);
                    all.push(item(set, Some(&scan.root), old));
                }
                continue;
            }
            let print = set.print();
            let id = |n: usize| if n == 0 { format!("usb-{print}") } else { format!("usb-{print}-{n}") };
            set.id = (0..).map(id).find(|id| !used.contains(id) && !shelf.sets.iter().any(|s| s.id == *id)).unwrap_or_default();
            used.insert(set.id.clone());
            all.push(item(set, Some(&scan.root), 0));
        }
    }
    all
}

pub fn show(files: &Files, sets: &[Rekordbox], look: &Look) -> Shown {
    let shelf: Shelf = store::load(files.shelf, VERSION).ok().flatten().unwrap_or_default();
    let missing = !files.scans.is_empty() || shelf.sets.iter().any(|s| s.songs.iter().any(|s| s.own.is_empty()));
    let index = if missing { Index::load(files.catalog) } else { None };
    if !missing {
        Index::forget();
    }
    let mut items = items(&shelf, files.scans, index.as_deref(), look.book);
    let base: Vec<Option<usize>> = items.iter().map(|i| i.set.id.strip_suffix('+').and_then(|id| items.iter().position(|o| o.set.id == id))).collect();
    let ids: Vec<Vec<String>> = items.iter().map(|i| i.set.songs().iter().map(|h| look.book.now(&h.id).to_owned()).collect()).collect();
    let mut twins = HashMap::new();
    let mut free = vec![true; sets.len()];
    let mut there = vec![false; items.len()];
    for (n, item) in items.iter_mut().enumerate() {
        let Some(sent) = look.sent.named(item.set.id.trim_end_matches('+')) else { continue };
        let place = sets.iter().position(|r| r.id == sent.history);
        let late = look.read > sent.when;
        if let Some(place) = place.filter(|_| !(sent.undone && late)) {
            free[place] = false;
            twins.insert(format!("rb-{}", sets[place].id), item.set.id.trim_end_matches('+').to_owned());
        }
        if !sent.undone && (place.is_some() || !late) {
            (item.covered, item.history, there[n]) = (sent.plays.min(item.set.plays.len()), sent.history.clone(), true);
        }
    }
    let mut heads: HashMap<&str, Vec<usize>> = HashMap::new();
    for (r, list) in sets.iter().enumerate().filter(|(r, _)| free[*r]) {
        if let Some((id, _)) = list.plays.first() {
            heads.entry(id).or_default().push(r);
        }
    }
    let mut seen = vec![usize::MAX; sets.len()];
    let mut pairs = Vec::new();
    for (n, item) in items.iter().enumerate() {
        for &r in ids[n].iter().filter_map(|id| heads.get(id.as_str())).flatten() {
            if seen[r] == n { continue; }
            seen[r] = n;
            if let Some((end, strong, gap, clock)) = copy(&item.set, &ids[n], &sets[r], look) {
                pairs.push((Reverse(strong), gap, clock, n, r, end));
            }
        }
    }
    pairs.sort();
    for again in [false, true] {
        for &(_, _, _, n, r, end) in pairs.iter() {
            if free[r] && there[n] == again {
                (free[r], there[n]) = (false, true);
                for n in [Some(n), base[n]].into_iter().flatten() {
                    there[n] = true;
                    items[n].covered = items[n].covered.max(end.min(items[n].set.plays.len()));
                }
                let home = base[n].unwrap_or(n);
                if !items[home].fresh {
                    twins.insert(format!("rb-{}", sets[r].id), items[home].set.id.clone());
                }
            }
        }
    }
    for n in 0..items.len() {
        if let Some(home) = base[n].filter(|home| items[*home].covered > items[n].covered) {
            (items[n].covered, items[n].history) = (items[home].covered, items[home].history.clone());
        }
        let known = look.sent.named(&items[n].set.id);
        items[n].state = match there[n] {
            true if items[n].covered >= items[n].set.plays.len() => sent::THERE,
            true => sent::NEW,
            false => sent::state(known, false, look.read),
        };
    }
    items.retain(|i| !i.fresh || i.grows > 0 || i.covered < i.set.plays.len());
    Shown { items, twins }
}

pub type Token = Vec<(String, Option<Kept>)>;

pub fn bring(files: &Files, sets: &[Rekordbox], look: &Look, wanted: &[String], auto: bool, now: i64) -> io::Result<(Vec<(String, String)>, Token)> {
    let left = store::load::<Shelf>(files.shelf, VERSION)?.unwrap_or_default().left;
    let ready = show(files, sets, look).items.into_iter().filter(|i| i.fresh && (wanted.is_empty() || wanted.contains(&i.set.id)));
    let ready: Vec<Kept> = ready.map(|i| i.set).filter(|s| !auto || !left.contains(&s.print())).collect();
    let mut names = Vec::new();
    let mut before = Vec::new();
    if ready.is_empty() {
        return Ok((names, before));
    }
    store::change(files.shelf, VERSION, |shelf: &mut Shelf| {
        shelf.version = VERSION;
        for mut set in ready {
            let id = set.id.trim_end_matches('+').to_owned();
            names.push((std::mem::replace(&mut set.id, id.clone()), id.clone()));
            set.brought = now;
            let print = set.print();
            shelf.left.retain(|p| *p != print);
            let place = shelf.sets.iter().position(|s| s.id == id);
            before.push((id, place.map(|n| shelf.sets[n].clone())));
            match place {
                Some(n) => shelf.sets[n] = set,
                None => shelf.sets.push(set),
            }
        }
        true
    })?;
    Ok((names, before))
}

pub fn put(path: &Path, token: Token) -> io::Result<Token> {
    let mut before = Vec::new();
    store::change(path, VERSION, |shelf: &mut Shelf| {
        shelf.version = VERSION;
        for (id, set) in token {
            let place = shelf.sets.iter().position(|s| s.id == id);
            let was = place.map(|n| shelf.sets.remove(n));
            if let Some(was) = &was {
                let print = was.print();
                if !shelf.left.contains(&print) {
                    shelf.left.push(print);
                }
            }
            if let Some(set) = set.filter(Kept::whole) {
                let print = set.print();
                shelf.left.retain(|p| *p != print);
                shelf.sets.insert(place.unwrap_or(shelf.sets.len()), set);
            }
            before.push((id, was));
        }
        true
    })?;
    Ok(before)
}
