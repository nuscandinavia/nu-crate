use super::Set;
use crate::upkeep::{book::Book, sound, store};
use crate::watch::plain;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const VERSION: u64 = 1;
const CLOSE: f64 = 1.5;
const MIN_SPAN: f64 = 30.;
const DRIFT: f64 = 30.;

fn marker(path: &Path) -> io::Result<PathBuf> {
    let info = path.metadata()?;
    let born = info.created()?.duration_since(UNIX_EPOCH).unwrap_or_default();
    Ok(path.with_file_name(format!(".nu-recording-{}-{}.pending", info.ino(), born.as_nanos())))
}

pub(crate) fn pending(path: &Path) -> io::Result<File> {
    let marker = marker(path)?;
    let file = File::create_new(&marker)?;
    file.try_lock().inspect_err(|_| { let _ = std::fs::remove_file(marker); })?;
    Ok(file)
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Part {
    path: String,
    seconds: f64,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Tape {
    id: String,
    parts: Vec<Part>,
    #[serde(default)]
    at: Option<f64>,
    #[serde(default)]
    songs: Vec<(String, f64)>,
    #[serde(default)]
    set: Option<String>,
    #[serde(default)]
    gone: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    away: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    recovered: bool,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Tapes {
    version: u64,
    recordings: Vec<Tape>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Piece {
    pub path: String,
    pub seconds: f64,
    pub here: bool,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Shown {
    pub id: String,
    pub at: Option<i64>,
    pub seconds: f64,
    pub parts: Vec<Piece>,
    pub starts: Vec<Option<f64>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edit {
    Keep { parts: Vec<String>, at: f64, seconds: f64, #[serde(default)] songs: Vec<(String, f64)>, #[serde(default)] away: bool },
    Add { path: String, set: String, tracks: Vec<String>, catalog: PathBuf },
    Rename { from: String, to: String },
    Find { id: String, path: String },
    Remove { id: String },
    Back { id: String },
    Drop { path: String, #[serde(default)] back: bool },
}

#[derive(Debug, PartialEq)]
pub enum Fault {
    Sound,
    Other,
    Failed,
}

impl From<io::Error> for Fault {
    fn from(_: io::Error) -> Self {
        Fault::Failed
    }
}

impl Tape {
    fn seconds(&self) -> f64 {
        self.parts.iter().map(|p| p.seconds).sum()
    }

    fn holds(&self, path: &str) -> bool {
        self.parts.iter().any(|p| p.path == path)
    }

    fn missing(&self) -> bool {
        self.parts.iter().any(|p| !Path::new(&p.path).is_file())
    }
}

pub fn seconds(path: &Path) -> Option<f64> {
    let mut head = [0u8; 38];
    let long = |b: &[u8]| u32::from_be_bytes(b.try_into().unwrap());
    if File::open(path).ok()?.read_exact_at(&mut head, 0).is_ok() && &head[..4] == b"FORM" && &head[8..20] == b"AIFFCOMM\0\0\0\x12" {
        let power = i32::from(u16::from_be_bytes([head[28], head[29]])) - 16383;
        let rate = u64::from_be_bytes(head[30..38].try_into().unwrap()) as f64 * 2f64.powi(power - 63);
        if (8000. ..=384_000.).contains(&rate) {
            return Some(f64::from(long(&head[22..26])) / rate).filter(|s| *s > 0.);
        }
    }
    sound::facts(path).map(|f| f.seconds)
}

fn family(path: &Path) -> Vec<PathBuf> {
    let ending = path.extension().unwrap_or_default().to_string_lossy().into_owned();
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let named = |stem: &str, n: usize| path.with_file_name(if n == 1 { format!("{stem}.{ending}") } else { format!("{stem} part {n}.{ending}") });
    let first = stem.rsplit_once(" part ").filter(|(own, n)| n.parse::<usize>().is_ok_and(|n| n > 1) && named(own, 1).is_file()).map_or(&*stem, |s| s.0);
    let all: Vec<PathBuf> = (1..100).map(|n| named(first, n)).take_while(|p| p.is_file()).collect();
    if all.iter().any(|p| p == path) { all } else { vec![path.to_owned()] }
}

fn began(path: &Path, seconds: f64, pending: bool) -> Option<f64> {
    let info = std::fs::metadata(path).ok()?;
    let epoch = |time: io::Result<SystemTime>| time.ok()?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs_f64());
    let made = epoch(info.created())?;
    (pending || (epoch(info.modified())? - made - seconds).abs() < DRIFT).then_some(made)
}

type Name = (String, String);

fn quoted(line: &str) -> Option<&str> {
    line.split_once('"')?.1.rsplit_once('"').map(|t| t.0)
}

fn sheet(path: &Path) -> Vec<(Name, f64)> {
    let mut bytes = Vec::new();
    if File::open(path).and_then(|f| f.take(1 << 20).read_to_end(&mut bytes)).is_err() {
        return vec![];
    }
    let mut all: Vec<(Name, Option<f64>)> = Vec::new();
    for line in String::from_utf8_lossy(&bytes).lines().map(str::trim) {
        if line.starts_with("TRACK ") {
            all.push(Default::default());
            continue;
        }
        let Some((name, at)) = all.last_mut() else { continue };
        if line.starts_with("TITLE ") {
            name.1 = quoted(line).unwrap_or_default().to_owned();
        } else if line.starts_with("PERFORMER ") {
            name.0 = quoted(line).unwrap_or_default().to_owned();
        } else if let Some(clock) = line.strip_prefix("INDEX 01 ") {
            let part: Vec<f64> = clock.split(':').filter_map(|n| n.trim().parse().ok()).collect();
            *at = (part.len() == 3).then(|| part[0] * 60. + part[1] + part[2] / 75.);
        }
    }
    all.into_iter().filter_map(|(name, at)| Some((name, at?))).collect()
}

fn listed(parts: &[Part]) -> Vec<(Name, f64)> {
    let (mut all, mut from): (Vec<(Name, f64)>, f64) = (Vec::new(), 0.);
    for part in parts {
        for (name, at) in sheet(&Path::new(&part.path).with_extension("cue")) {
            if from == 0. || at > 0. || all.last().is_none_or(|l| l.0 != name) {
                all.push((name, from + at));
            }
        }
        from += part.seconds;
    }
    all
}

#[derive(Deserialize)]
struct Catalog {
    tracks: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    id: String,
    title: String,
    artist: String,
}

fn face(artist: &str, title: &str) -> Name {
    let own = |text: &str| plain(text.replace('"', "'").replace(['\n', '\r'], " ").trim());
    (own(artist), own(title))
}

fn known(names: Vec<(Name, f64)>, catalog: &Path, prefer: &HashSet<&str>) -> Vec<(String, f64)> {
    let wanted: HashSet<Name> = names.iter().map(|(n, _)| face(&n.0, &n.1)).collect();
    let rows = if wanted.is_empty() { None } else { std::fs::read(catalog).ok().and_then(|b| serde_json::from_slice::<Catalog>(&b).ok()) };
    let mut ids: HashMap<Name, String> = HashMap::new();
    for row in rows.map(|c| c.tracks).unwrap_or_default() {
        let name = face(&row.artist, &row.title);
        if wanted.contains(&name) && (prefer.contains(row.id.as_str()) || !ids.contains_key(&name)) {
            ids.insert(name, row.id);
        }
    }
    names.into_iter().filter_map(|(n, at)| Some((ids.get(&face(&n.0, &n.1))?.clone(), at))).collect()
}

impl Tapes {
    fn fresh(&self, at: Option<f64>) -> String {
        let own = at.map_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs()), |t| t as u64);
        (1..).map(|n| if n == 1 { own.to_string() } else { format!("{own}-{n}") }).find(|id| self.recordings.iter().all(|r| r.id != *id)).unwrap()
    }

    fn own(&mut self, id: &str) -> Result<&mut Tape, Fault> {
        self.recordings.iter_mut().find(|r| r.id == id).ok_or(Fault::Failed)
    }

    fn put(&mut self, mut tape: Tape) -> String {
        match self.recordings.iter_mut().find(|r| tape.parts.iter().any(|p| r.holds(&p.path))) {
            Some(old) => {
                tape.id = old.id.clone();
                tape.at = tape.at.or(old.at);
                tape.set = tape.set.or(old.set.take());
                if tape.songs.is_empty() {
                    tape.songs = std::mem::take(&mut old.songs);
                }
                *old = tape;
                old.id.clone()
            }
            None => {
                tape.id = self.fresh(tape.at);
                self.recordings.push(tape);
                self.recordings[self.recordings.len() - 1].id.clone()
            }
        }
    }

    fn found(&mut self, id: &str, path: &str) -> Result<(), Fault> {
        let length = seconds(Path::new(path)).ok_or(Fault::Sound)?;
        let tape = self.own(id)?;
        let fits = |p: &Part| (p.seconds - length).abs() < CLOSE;
        let spot = tape.parts.iter().position(|p| fits(p) && !Path::new(&p.path).is_file()).or_else(|| tape.parts.iter().position(fits)).ok_or(Fault::Other)?;
        let old = std::mem::replace(&mut tape.parts[spot].path, path.to_owned());
        let stem = |path: &str| Path::new(path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let (was, now) = (stem(&old), stem(path));
        for part in tape.parts.iter_mut().filter(|p| !Path::new(&p.path).is_file()) {
            let name = Path::new(&part.path).file_name().unwrap_or_default().to_string_lossy().into_owned();
            let near = [Some(name.clone()), name.strip_prefix(&*was).map(|rest| format!("{now}{rest}"))];
            let near = near.into_iter().flatten().map(|name| Path::new(path).with_file_name(name));
            if let Some(next) = near.into_iter().find(|p| p.is_file() && seconds(p).is_some_and(|s| (s - part.seconds).abs() < CLOSE)) {
                part.path = next.to_string_lossy().into_owned();
            }
        }
        self.recordings.retain(|r| r.id == id || !r.holds(path));
        Ok(())
    }

    fn apply(&mut self, edit: Edit) -> Result<String, Fault> {
        self.version = VERSION;
        match edit {
            Edit::Keep { parts, at, seconds: total, songs, away } => {
                let count = parts.len();
                let parts: Vec<Part> = parts.into_iter().map(|path| Part { seconds: seconds(Path::new(&path)).unwrap_or(if count == 1 { total } else { 0. }), path }).collect();
                if parts.is_empty() || total <= 0. {
                    return Err(Fault::Failed);
                }
                Ok(self.put(Tape { parts, at: Some(at), songs, away, ..Tape::default() }))
            }
            Edit::Add { path, set, tracks, catalog } => {
                if let Some(tape) = self.recordings.iter_mut().find(|r| r.holds(&path)) {
                    (tape.set, tape.gone) = (Some(set), false);
                    return Ok(tape.id.clone());
                }
                let parts: Option<Vec<Part>> = family(Path::new(&path)).iter().map(|p| Some(Part { path: p.to_str()?.to_owned(), seconds: seconds(p)? })).collect();
                let parts = parts.ok_or(Fault::Sound)?;
                let prefer = tracks.iter().map(String::as_str).collect();
                let songs = known(listed(&parts), &catalog, &prefer);
                let at = began(Path::new(&parts[0].path), parts[0].seconds, false);
                Ok(self.put(Tape { parts, at, songs, set: Some(set), ..Tape::default() }))
            }
            Edit::Rename { from, to } => {
                let stem = |path: &str| Path::new(path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let (was, now) = (stem(&from), stem(&to));
                let tape = self.recordings.iter_mut().find(|r| r.parts.first().is_some_and(|p| p.path == from)).ok_or(Fault::Failed)?;
                for part in &mut tape.parts {
                    let name = Path::new(&part.path).file_name().unwrap_or_default().to_string_lossy().into_owned();
                    if let Some(rest) = name.strip_prefix(&*was) {
                        part.path = Path::new(&to).with_file_name(format!("{now}{rest}")).to_string_lossy().into_owned();
                    }
                }
                Ok(tape.id.clone())
            }
            Edit::Find { id, path } => self.found(&id, &path).map(|()| id),
            Edit::Remove { id } => self.own(&id).map(|t| t.gone = true).map(|()| id),
            Edit::Back { id } => self.own(&id).map(|t| t.gone = false).map(|()| id),
            Edit::Drop { path, back } => {
                self.recordings.iter_mut().filter(|r| r.holds(&path)).for_each(|r| r.gone = !back);
                Ok(path)
            }
        }
    }

    pub fn change(path: &Path, edit: Edit) -> Result<String, Fault> {
        let pending = match &edit {
            Edit::Keep { parts, .. } => parts.first().and_then(|p| marker(Path::new(p)).ok()),
            _ => None,
        };
        let mut answer = Err(Fault::Failed);
        store::change(path, VERSION, |all: &mut Self| {
            answer = all.apply(edit);
            answer.is_ok()
        })?;
        if let Some(marker) = pending.filter(|_| answer.is_ok()) {
            let _ = std::fs::remove_file(marker);
        }
        answer
    }

    pub fn load(path: &Path) -> Self {
        store::load(path, VERSION).ok().flatten().unwrap_or_default()
    }

    fn unknown(&self, folder: &Path) -> Vec<String> {
        let all = std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|f| f.file_type().is_ok_and(|k| k.is_file()));
        let mut all: Vec<String> = all.filter_map(|f| f.path().to_str().map(str::to_owned))
            .filter(|p| p.ends_with(".aiff") && !Path::new(p).file_name().unwrap_or_default().to_string_lossy().starts_with('.'))
            .filter(|p| !self.recordings.iter().any(|r| r.holds(p))).collect();
        all.sort();
        all
    }

    pub fn look(path: &Path, folder: &Path, catalog: &Path, played: &HashSet<&str>) -> Self {
        let all = Self::load(path);
        if all.unknown(folder).is_empty() {
            return all;
        }
        let mut recovered = vec![];
        let found = store::change(path, VERSION, |all: &mut Self| {
            all.version = VERSION;
            let mut fresh = false;
            for file in all.unknown(folder) {
                let own = family(Path::new(&file));
                if own[0] != Path::new(&file) || all.recordings.iter().any(|r| r.holds(&file)) {
                    continue;
                }
                let pending = marker(&own[0]).ok().filter(|path| path.is_file());
                if let Some(path) = &pending {
                    let Ok(lock) = File::open(path) else { continue };
                    if lock.try_lock().is_err() { continue; }
                }
                let parts: Option<Vec<Part>> = own.iter().map(|p| Some(Part { path: p.to_str()?.to_owned(), seconds: seconds(p)? })).collect();
                let Some(parts) = parts else { continue };
                let Some(at) = began(&own[0], parts[0].seconds, pending.is_some()) else { continue };
                let moved = all.recordings.iter_mut().find(|r| {
                    pending.is_none() && r.at.is_some_and(|t| (t - at).abs() < DRIFT) && r.missing() && r.parts.len() == parts.len() && r.parts.iter().zip(&parts).all(|(a, b)| (a.seconds - b.seconds).abs() < 0.05)
                });
                if let Some(tape) = moved {
                    tape.parts = parts;
                } else {
                    let names = listed(&parts);
                    if names.is_empty() && pending.is_none() {
                        continue;
                    }
                    let songs = known(names, catalog, played);
                    all.put(Tape { parts, at: Some(at), songs, recovered: pending.is_some(), ..Tape::default() });
                }
                recovered.extend(pending);
                fresh = true;
            }
            fresh
        });
        if found.is_ok() {
            for marker in recovered { let _ = std::fs::remove_file(marker); }
        }
        found.unwrap_or(all)
    }
}

fn starts(tape: &Tape, set: &Set, book: &Book) -> Vec<Option<f64>> {
    let total = tape.seconds();
    let timed = |n: usize| Some(set.starts.get(n).copied().unwrap_or(set.times[n]? as f64) - tape.at?);
    let mut all = vec![None; set.tracks.len()];
    for (id, at) in &tape.songs {
        let id = book.now(id);
        let far = |n: &usize| timed(*n).map_or(*n as f64, |t| (t - at).abs());
        let spot = (0..all.len()).filter(|n| all[*n].is_none() && set.tracks[*n] == id).min_by(|a, b| far(a).total_cmp(&far(b)));
        if let Some(n) = spot.filter(|_| (0. ..total).contains(at)) {
            all[n] = Some(*at);
        }
    }
    for n in 0..all.len() {
        if all[n].is_none() {
            all[n] = timed(n).filter(|t| (0. ..total).contains(t));
        }
    }
    all
}

pub fn bind(tapes: &Tapes, sets: &mut Vec<Set>, twins: &HashMap<String, String>, lengths: &HashMap<String, f64>, book: &Book) {
    let long = |id: &String| lengths.get(id).copied().unwrap_or(0.);
    let spans: Vec<Option<(f64, f64)>> = sets
        .iter()
        .map(|set| {
            let (first, last) = (set.times.first().copied()??, set.times.last().copied()??);
            Some((first as f64 - long(&set.tracks[0]).max(MIN_SPAN), last as f64 + set.tracks.last().map_or(0., long)))
        })
        .collect();
    for tape in tapes.recordings.iter().filter(|t| !t.gone && !t.parts.is_empty()) {
        let wanted = tape.set.as_ref().map(|id| twins.get(id).unwrap_or(id));
        let named = wanted.and_then(|id| sets.iter().position(|s| s.id == *id));
        let near = || {
            let (from, to) = (tape.at?, tape.at? + tape.seconds());
            let shared = spans.iter().enumerate().filter(|(n, _)| sets[*n].own != tape.away).filter_map(|(n, s)| s.map(|s| (n, to.min(s.1) - from.max(s.0)))).filter(|s| s.1 > 0.);
            shared.max_by(|a, b| a.1.total_cmp(&b.1)).map(|s| s.0)
        };
        let set = if let Some(n) = named.or_else(near) {
            &mut sets[n]
        } else if tape.recovered {
            sets.push(Set {
                id: format!("tape-{}", tape.id), name: "Recovered recording".into(), at: tape.at.unwrap_or_default() as i64,
                timed: true, own: true, seconds: tape.seconds(), exact: true, tracks: vec![], times: vec![], starts: vec![], lost: 0,
                sent: 0, tapes: vec![], stick: None, gone: vec![],
            });
            sets.last_mut().unwrap()
        } else {
            continue;
        };
        let shown = Shown {
            id: tape.id.clone(),
            at: tape.at.map(|t| t as i64),
            seconds: tape.seconds(),
            parts: tape.parts.iter().map(|p| Piece { path: p.path.clone(), seconds: p.seconds, here: Path::new(&p.path).is_file() }).collect(),
            starts: starts(tape, set, book),
        };
        set.tapes.push(shown);
    }
    for set in sets {
        set.tapes.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
    }
}
