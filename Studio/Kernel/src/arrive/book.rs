use super::files::{safe, Mark};
use super::names::Names;
use super::rules::Rules;
use super::twins::Twin;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub const FILE: &str = "arrivals.log";
const VERSION: u32 = 1;
const KEPT: usize = 48;
const LEFT: usize = 400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Found,
    Read,
    Fit,
    Named,
    Going,
    Placed,
    Ready,
    In,
    Left,
    Double,
    Stuck,
    Backing,
    Undone,
    Gone,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    #[default]
    Stay,
    Move,
    Copy,
    Turn,
}

fn no(value: &bool) -> bool {
    !value
}
fn zero<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub key: u64,
    pub batch: u64,
    pub state: State,
    pub path: String,
    pub from: String,
    pub mark: Mark,
    #[serde(skip_serializing_if = "zero")]
    pub size: u64,
    #[serde(skip_serializing_if = "zero")]
    pub changed: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(skip_serializing_if = "zero")]
    pub zip: u64,
    #[serde(skip_serializing_if = "no")]
    pub pack: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
    #[serde(skip_serializing_if = "zero")]
    pub seconds: f64,
    #[serde(skip_serializing_if = "zero")]
    pub kind: u32,
    #[serde(skip_serializing_if = "zero")]
    pub kbps: u32,
    #[serde(skip_serializing_if = "zero")]
    pub names: Names,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cover: String,
    #[serde(skip_serializing_if = "zero")]
    pub low: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub twin: Option<Twin>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub uuid: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub to: String,
    #[serde(skip_serializing_if = "zero")]
    pub how: How,
    #[serde(skip_serializing_if = "zero")]
    pub made: Mark,
    #[serde(skip_serializing_if = "zero")]
    pub step: u64,
    #[serde(skip_serializing_if = "no")]
    pub force: bool,
    #[serde(skip_serializing_if = "no")]
    pub swap: bool,
    #[serde(skip_serializing_if = "no")]
    pub fresh: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bin: String,
    #[serde(skip_serializing_if = "zero")]
    pub at: f64,
}

impl Item {
    pub fn open(&self) -> bool {
        matches!(self.state, State::Found | State::Read | State::Fit | State::Named | State::Going | State::Placed | State::Ready | State::Backing)
    }
    pub fn told(&self) -> bool {
        matches!(self.state, State::Left | State::Double | State::Stuck)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Line {
    V(u32),
    Item(Box<Item>),
    Gone(u64),
    Rules(Rules),
    Seen(Vec<Mark>),
    Wait(Vec<Mark>),
    Closed(u64),
}

#[derive(Default)]
pub struct Book {
    path: Option<PathBuf>,
    file: Option<File>,
    pub rules: Rules,
    pub items: BTreeMap<u64, Item>,
    pub seen: HashSet<Mark>,
    pub expected: HashSet<Mark>,
    pub closed: u64,
    lines: usize,
    pub note: Option<String>,
    pub blocked: bool,
}

impl Book {
    pub fn open(folder: Option<&Path>) -> Self {
        let mut book = Self { path: folder.map(|f| f.join(FILE)), ..Self::default() };
        book.load();
        book
    }

    fn load(&mut self) {
        let Some(path) = self.path.clone() else { return };
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return,
            Err(_) => {
                self.blocked = true;
                return;
            }
        };
        let (mut bad, mut last) = (0, false);
        for line in BufReader::new(file).split(b'\n') {
            let Ok(line) = line else {
                self.blocked = true;
                return;
            };
            if line.is_empty() {
                continue;
            }
            self.lines += 1;
            last = false;
            match serde_json::from_slice::<Line>(&line) {
                Ok(Line::V(n)) if n > VERSION => {
                    self.blocked = true;
                    self.note = Some("newer".into());
                    return;
                }
                Ok(Line::V(_)) => {}
                Ok(Line::Item(item)) => {
                    self.seen.insert(item.mark);
                    self.items.insert(item.key, *item);
                }
                Ok(Line::Gone(key)) => {
                    self.items.remove(&key);
                }
                Ok(Line::Rules(rules)) => self.rules = rules,
                Ok(Line::Seen(marks)) => self.seen.extend(marks),
                Ok(Line::Wait(marks)) => self.expected.extend(marks),
                Ok(Line::Closed(batch)) => self.closed = batch,
                Err(_) => {
                    bad += 1;
                    last = true;
                }
            }
        }
        if bad > usize::from(last) {
            let aside = path.with_file_name(format!("{FILE}.damaged"));
            let _ = std::fs::copy(&path, aside);
        }
        if bad > 0 || self.lines > 200 + self.items.len() * 3 {
            let _ = self.pack();
        }
    }

    fn put(&mut self, line: &Line) -> io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        if self.blocked {
            return Err(ErrorKind::PermissionDenied.into());
        }
        if self.file.is_none() {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            let new = !path.exists();
            let mut file = OpenOptions::new().append(true).create(true).mode(0o600).open(path)?;
            if new {
                file.write_all(&row(&Line::V(VERSION))?)?;
            }
            self.file = Some(file);
        }
        if let Some(file) = &mut self.file {
            file.write_all(&row(line)?)?;
            safe(file)?;
        }
        self.lines += 1;
        Ok(())
    }

    pub fn keep(&mut self, item: Item) -> io::Result<()> {
        let line = Line::Item(Box::new(item));
        self.put(&line)?;
        if let Line::Item(item) = line {
            self.seen.insert(item.mark);
            self.items.insert(item.key, *item);
        }
        Ok(())
    }

    pub fn change(&mut self, key: u64, edit: impl FnOnce(&mut Item)) -> io::Result<()> {
        let Some(mut item) = self.items.get(&key).cloned() else { return Ok(()) };
        edit(&mut item);
        if self.items.get(&key) == Some(&item) { Ok(()) } else { self.keep(item) }
    }

    pub fn see(&mut self, marks: Vec<Mark>) -> io::Result<()> {
        let new: Vec<Mark> = marks.into_iter().filter(|m| !self.seen.contains(m)).collect();
        if new.is_empty() {
            return Ok(());
        }
        self.seen.extend(new.iter().copied());
        self.put(&Line::Seen(new))
    }

    pub fn expect(&mut self, marks: Vec<Mark>) -> io::Result<()> {
        let new: Vec<Mark> = marks.into_iter().filter(|m| !self.expected.contains(m)).collect();
        if new.is_empty() {
            return Ok(());
        }
        self.expected.extend(new.iter().copied());
        self.put(&Line::Wait(new))
    }

    pub fn rule(&mut self, rules: Rules) -> io::Result<()> {
        self.put(&Line::Rules(rules.clone()))?;
        self.rules = rules;
        Ok(())
    }

    pub fn close(&mut self, batch: u64) -> io::Result<()> {
        self.put(&Line::Closed(batch))?;
        self.closed = self.closed.max(batch);
        Ok(())
    }

    pub fn next(&self) -> u64 {
        self.items.keys().next_back().map_or(1, |k| k + 1)
    }

    pub fn trim(&mut self) {
        let mut batches: Vec<u64> = self.items.values().filter(|i| i.state == State::In).map(|i| i.batch).collect();
        batches.dedup();
        let oldest = batches.iter().rev().nth(KEPT).copied().unwrap_or(0);
        let told: Vec<u64> = self.items.values().filter(|i| i.told()).map(|i| i.key).collect();
        let late = told.iter().rev().nth(LEFT).copied().unwrap_or(0);
        let gone: Vec<u64> = self
            .items
            .values()
            .filter(|i| i.batch <= self.closed && !i.open() && !i.fresh && (i.state == State::In && i.batch <= oldest || matches!(i.state, State::Gone | State::Undone) || i.told() && i.key <= late))
            .map(|i| i.key)
            .collect();
        for key in gone {
            self.items.remove(&key);
        }
    }

    pub fn settle(&mut self, at: f64, parts: &[Mark]) -> io::Result<()> {
        for folder in &mut self.rules.folders {
            folder.since = folder.since.max(at);
        }
        self.seen = self.items.values().flat_map(|i| [i.mark, i.made]).filter(|m| *m != Mark::default()).collect();
        self.expected.retain(|m| parts.contains(m));
        self.pack()
    }

    pub fn pack(&mut self) -> io::Result<()> {
        let Some(path) = self.path.clone().filter(|_| !self.blocked) else { return Ok(()) };
        let draft = path.with_file_name(format!(".{FILE}-{}", std::process::id()));
        let mut out = row(&Line::V(VERSION))?;
        out.extend(row(&Line::Rules(self.rules.clone()))?);
        out.extend(row(&Line::Closed(self.closed))?);
        let own: HashMap<Mark, ()> = self.items.values().map(|i| (i.mark, ())).collect();
        out.extend(row(&Line::Seen(self.seen.iter().filter(|m| !own.contains_key(m)).copied().collect()))?);
        out.extend(row(&Line::Wait(self.expected.iter().copied().collect()))?);
        for item in self.items.values() {
            out.extend(row(&Line::Item(Box::new(item.clone())))?);
        }
        let written = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&draft).and_then(|mut file| {
            file.write_all(&out)?;
            safe(&file)
        });
        if let Err(error) = written.and_then(|()| std::fs::rename(&draft, &path)) {
            let _ = std::fs::remove_file(&draft);
            return Err(error);
        }
        self.lines = self.items.len() + 5;
        self.file = None;
        Ok(())
    }

    pub fn heavy(&self) -> bool {
        self.lines > 400 + self.items.len() * 4 || self.seen.len() > 4000
    }
}

fn row(line: &Line) -> io::Result<Vec<u8>> {
    let mut out = serde_json::to_vec(line)?;
    out.push(b'\n');
    Ok(out)
}
