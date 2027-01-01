use crate::journal::{exclusive, hand};
use crate::upkeep::store;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[cfg(test)]
pub mod tests;

const ROOM: &str = "published";
const FILE: &str = "log.json";
const VERSION: u64 = 1;
const KEPT: usize = 40;
const MOST: u64 = 32_000_000;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Turn {
    at: u64,
    backup: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    moves: Vec<u64>,
}

impl Turn {
    fn there(&self, when: u64) -> bool {
        self.at < when && self.moves.iter().filter(|at| **at < when).count() % 2 == 0
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
struct Log {
    version: u64,
    from: u64,
    #[serde(default)]
    odd: String,
    #[serde(default)]
    turns: Vec<Turn>,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Ask {
    Look { #[serde(default)] last: String, now: f64 },
    Begin { backup: String, now: f64 },
    Plan { since: f64, at: f64, #[serde(default)] last: String },
    Done { since: f64, at: f64 },
    Undone { backup: String, at: f64 },
}

#[derive(Deserialize, Default, Debug)]
#[serde(default)]
pub struct Ways {
    pub out: Vec<String>,
    pub again: Vec<String>,
    pub at: f64,
}

fn thousandths(seconds: f64) -> u64 {
    (seconds.max(0.0) * 1000.0).round() as u64
}

fn file(folder: &Path, turn: &str, part: &str) -> PathBuf {
    folder.join(ROOM).join(format!("{turn}-{part}.json"))
}

pub fn keep<T: Serialize>(folder: Option<&Path>, turn: Option<&str>, part: &str, what: &T) {
    if let (Some(folder), Some(turn)) = (folder, turn.filter(|turn| !turn.is_empty() && turn.bytes().all(|b| b.is_ascii_digit()))) {
        let _ = store::save(&file(folder, turn, part), what);
    }
}

pub fn read<T: DeserializeOwned>(folder: Option<&Path>, turn: &str, part: &str) -> Option<T> {
    std::fs::read(file(folder?, turn, part)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

impl Ways {
    pub fn fresh(&self, passed: &mut u64) -> bool {
        let at = thousandths(self.at);
        at == 0 || std::mem::replace(passed, at) != at
    }

    pub fn walk<T: DeserializeOwned>(&self, folder: Option<&Path>, part: &str, mut each: impl FnMut(T, bool)) {
        for (turn, out) in self.out.iter().map(|turn| (turn, true)).chain(self.again.iter().map(|turn| (turn, false))) {
            if let Some(found) = read(folder, turn, part) {
                each(found, out);
            }
        }
    }
}

fn ways(log: &Log, since: u64, at: u64) -> (Vec<&Turn>, Vec<&Turn>) {
    let now = |turn: &Turn| turn.there(at);
    let out = log.turns.iter().rev().filter(|turn| now(turn) && !turn.there(since)).collect();
    (out, log.turns.iter().filter(|turn| !now(turn) && turn.at < at && turn.there(since)).collect())
}

fn trim(room: &Path, log: &mut Log) {
    let mut sizes: HashMap<String, u64> = HashMap::new();
    let files: Vec<(String, PathBuf)> = std::fs::read_dir(room).into_iter().flatten().flatten().filter_map(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        let turn = name.split_once('-').filter(|(turn, _)| !turn.is_empty() && turn.bytes().all(|b| b.is_ascii_digit()))?.0.to_owned();
        *sizes.entry(turn.clone()).or_default() += entry.metadata().map_or(0, |info| info.len());
        Some((turn, entry.path()))
    }).collect();
    let size = |turn: &Turn| sizes.get(&turn.at.to_string()).copied().unwrap_or(0);
    while log.turns.len() > KEPT || log.turns.len() > 1 && log.turns.iter().map(size).sum::<u64>() > MOST {
        log.from = log.from.max(log.turns.remove(0).at);
    }
    for (turn, path) in files {
        if !log.turns.iter().any(|own| own.at.to_string() == turn) {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn answer(folder: &Path, ask: Ask) -> io::Result<Value> {
    let room = folder.join(ROOM);
    let path = room.join(FILE);
    let started = |log: &mut Log, now: u64| {
        if log.version == 0 {
            (log.version, log.from) = (VERSION, now);
        }
    };
    match ask {
        Ask::Look { last, now } => {
            std::fs::create_dir_all(&room)?;
            let log = store::change(&path, VERSION, |log: &mut Log| {
                let before = log.clone();
                started(log, thousandths(now));
                if !last.is_empty() && last != log.odd && !log.turns.iter().any(|turn| turn.backup == last) {
                    (log.from, log.odd) = (thousandths(now), last);
                }
                *log != before
            })?;
            Ok(json!({"from": log.from as f64 / 1000.0}))
        }
        Ask::Begin { backup, now } => {
            std::fs::create_dir_all(&room)?;
            let mut at = thousandths(now);
            store::change(&path, VERSION, |log: &mut Log| {
                started(log, at);
                at = at.max(log.turns.last().map_or(0, |turn| turn.at + 1));
                log.turns.push(Turn { at, backup, moves: vec![] });
                trim(&room, log);
                true
            })?;
            Ok(json!({"turn": at.to_string()}))
        }
        Ask::Plan { since, at, last } => {
            let log: Log = store::load(&path, VERSION)?.unwrap_or_default();
            let (out, again) = ways(&log, thousandths(since), thousandths(at));
            let names = |turns: Vec<&Turn>| turns.iter().map(|turn| turn.at.to_string()).collect::<Vec<_>>();
            Ok(json!({"out": names(out), "again": names(again), "old": !last.is_empty() && !log.turns.iter().any(|turn| turn.backup == last)}))
        }
        Ask::Undone { backup, at } => {
            store::change(&path, VERSION, |log: &mut Log| {
                let found = log.turns.iter_mut().rfind(|turn| turn.backup == backup && turn.moves.len() % 2 == 0);
                found.map(|turn| turn.moves.push(thousandths(at).max(turn.at + 1))).is_some()
            })?;
            Ok(Value::Null)
        }
        Ask::Done { since, at } => {
            let (since, at) = (thousandths(since), thousandths(at));
            store::change(&path, VERSION, |log: &mut Log| {
                let (out, again) = ways(log, since, at);
                let moved: Vec<u64> = out.into_iter().chain(again).map(|turn| turn.at).collect();
                let mut changed = false;
                for turn in log.turns.iter_mut().filter(|turn| moved.contains(&turn.at) && !turn.moves.contains(&at)) {
                    turn.moves.push(at);
                    changed = true;
                }
                changed
            })?;
            Ok(Value::Null)
        }
    }
}

pub fn files(folder: &Path, mut each: impl FnMut(PathBuf) -> io::Result<()>) -> io::Result<()> {
    let room = folder.join(ROOM);
    if !room.is_dir() {
        return Ok(());
    }
    let _lock = exclusive(&room.join(FILE))?;
    for entry in std::fs::read_dir(room)?.flatten() {
        let name = entry.file_name();
        if name != FILE && !name.to_string_lossy().starts_with('.') && name.to_string_lossy().ends_with(".json") {
            each(entry.path())?;
        }
    }
    Ok(())
}

unsafe fn text<'a>(from: *const u8, length: usize) -> &'a [u8] {
    if from.is_null() || length == 0 { &[] } else { std::slice::from_raw_parts(from, length) }
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_turns(folder: *const u8, count: usize, ask: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if size.is_null() {
        return std::ptr::null_mut();
    }
    let folder = Path::new(OsStr::from_bytes(text(folder, count)));
    let reply = std::panic::catch_unwind(|| serde_json::from_slice::<Ask>(text(ask, length)).ok().filter(|_| folder.is_absolute()).and_then(|ask| answer(folder, ask).ok()));
    reply.ok().flatten().map_or(std::ptr::null_mut(), |reply| hand(reply.to_string().into_bytes(), size))
}
