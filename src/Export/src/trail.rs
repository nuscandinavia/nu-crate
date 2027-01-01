use crate::{
    grip,
    journal::{self, Journal, NEXT},
    mirror::From,
    proof::{self, Files, Seal},
    stick::{birth, Stick, SECOND},
    Result,
};
use ::stick::{files::Unwatched, hand::{self, Draft, Seen, Who}, model::Fault, work::each};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    collections::HashMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const TRAIL: &str = "trail";
const NOTE: &str = "trail-note";
const FRESH: &str = "nu-crate-fresh-";
const BLOCK: usize = 1024 * 1024;
const PART: usize = 4096;
const WIDE: usize = 16;
const MOST: u64 = 1 << 30;
const PATIENCE: Duration = Duration::from_secs(10);

type Error = Box<dyn std::error::Error>;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Source {
    file: PathBuf,
    at: u64,
    size: Option<u64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    sums: String,
}

#[derive(Serialize, Deserialize)]
pub enum Line {
    #[serde(rename = "of")]
    Update(String),
    #[serde(rename = "in")]
    Begun(String, Source),
    #[serde(rename = "no")]
    Taken(String),
    #[serde(rename = "ok")]
    Done(String, Seal),
    #[serde(rename = "at")]
    Held(String),
    #[serde(rename = "hold")]
    Hold(String, String),
    #[serde(rename = "out")]
    Out(String),
    #[serde(rename = "free")]
    Free(String),
}

pub struct Trail {
    out: File,
    now: Option<(String, Source)>,
}

fn sum(block: &[u8]) -> String {
    blake3::hash(block).to_hex()[..WIDE].to_owned()
}

fn sums(from: &mut dyn Read) -> Result<String> {
    let mut out = String::new();
    loop {
        let mut block = Vec::with_capacity(PART);
        if from.take(PART as u64).read_to_end(&mut block)? == 0 {
            return Ok(out);
        }
        out.push_str(&sum(&block));
    }
}

pub fn written(out: &mut File, line: &Line) -> Result<()> {
    let mut data = serde_json::to_vec(line)?;
    data.push(b'\n');
    Ok(out.write_all(&data)?)
}

pub fn kept_first(out: &mut File, line: &Line) -> Result<()> {
    written(out, line)?;
    Ok(hand::flushed(out)?)
}

fn parsed(data: &[u8]) -> Option<Vec<Line>> {
    let text = std::str::from_utf8(data).ok()?;
    let lines = text.lines().map(serde_json::from_str).collect::<Vec<std::result::Result<Line, _>>>();
    let count = lines.len();
    let torn = !text.ends_with('\n');
    let lines = lines.into_iter().enumerate().filter(|(at, line)| line.is_ok() || !torn || at + 1 < count).map(|(_, line)| line.ok()).collect::<Option<Vec<_>>>()?;
    matches!(lines.first(), Some(Line::Update(_))).then_some(lines)
}

fn trailed(seen: &mut Seen, _: bool) -> std::result::Result<bool, Error> {
    Ok(seen.text(MOST)?.is_some_and(|data| parsed(&data).is_some()))
}

pub fn lines(folder: &Path, update: &str) -> Vec<Line> {
    let found = hand::read(&folder.join(TRAIL)).ok().flatten().and_then(|data| parsed(&data)).unwrap_or_default();
    if matches!(found.first(), Some(Line::Update(own)) if own == update) { found } else { vec![] }
}

fn begin(folder: &Path, update: &str) -> Result<File> {
    hand::home(Who::Trail, folder)?;
    let mut draft = Draft::new(Who::Trail, folder, ".nu-")?;
    written(&mut draft.file, &Line::Update(update.to_owned()))?;
    let out = draft.file.try_clone()?;
    rustix::fs::fcntl_setfl(&out, rustix::fs::OFlags::APPEND)?;
    draft.land(&folder.join(TRAIL), &mut trailed)?;
    hand::flushed(&hand::opened(folder)?)?;
    Ok(out)
}

pub fn again(folder: &Path, update: &str) -> Result<File> {
    if lines(folder, update).is_empty() { begin(folder, update) } else { Ok(hand::append(&folder.join(TRAIL), false)?) }
}

impl Trail {
    pub fn start(folder: &Path, update: &str) -> Result<Self> {
        Ok(Self { out: begin(folder, update)?, now: None })
    }

    pub fn out(&self) -> Result<File> {
        Ok(self.out.try_clone()?)
    }

    pub fn begun(&mut self, slot: &str, from: &From) -> Result<()> {
        let source = match from {
            From::File(file) => Source { file: file.clone(), size: fs::metadata(file).ok().map(|meta| meta.len()), ..Source::default() },
            From::Part { file, at, size } => Source { file: file.clone(), at: *at, size: Some(*size as u64), ..Source::default() },
            From::Bytes(data) => Source { size: Some(data.len() as u64), sums: sums(&mut data.as_slice())?, ..Source::default() },
        };
        self.now = Some((slot.to_owned(), source.clone()));
        kept_first(&mut self.out, &Line::Begun(slot.to_owned(), source))
    }

    pub fn taken(&mut self, slot: &str) -> Result<()> {
        self.now = None;
        written(&mut self.out, &Line::Taken(slot.to_owned()))
    }

    pub fn done(&mut self, slot: &str, seal: Seal) -> Result<()> {
        if seal.sum != 0 {
            self.now = None;
        }
        written(&mut self.out, &Line::Done(slot.to_owned(), seal))
    }

    pub fn rescue(&mut self) -> Result<()> {
        let Some((slot, mut source)) = self.now.take().filter(|(_, source)| source.sums.is_empty()) else { return Ok(()) };
        let mut from = File::open(&source.file)?;
        from.seek(SeekFrom::Start(source.at))?;
        let size = source.size.unwrap_or(from.metadata()?.len());
        (source.sums, source.size) = (sums(&mut std::io::BufReader::with_capacity(BLOCK, from.take(size)))?, Some(size));
        written(&mut self.out, &Line::Begun(slot, source))
    }
}

pub fn note(folder: &Path, data: &[u8]) -> Result<()> {
    hand::store(Who::Note, &folder.join(NOTE), data, false, &mut |seen: &mut Seen, _| -> std::result::Result<bool, Error> {
        Ok(seen.text(journal::BIG)?.is_some_and(|data| journal::whole(&data).is_some()))
    })?;
    Ok(())
}

pub fn kept(folder: &Path) -> Option<Journal> {
    journal::whole(&hand::read(&folder.join(NOTE)).ok()??)
}

pub fn next(folder: &Path, seen: &mut Seen) -> Result<bool> {
    let Ok(Some(ours)) = hand::read(&folder.join(NOTE)) else { return Ok(false) };
    let Some(journal) = journal::whole(&ours) else { return Ok(false) };
    let key = grip::key(&journal.update, NEXT);
    if seen.untouched(&key) {
        return Ok(true);
    }
    let Some(there) = seen.text(journal::BIG)?.filter(|there| !there.is_empty()) else { return Ok(false) };
    Ok(there == ours || seen.signed(&key) && there.len() % PART == 0 && ours.starts_with(&there))
}

pub fn forget(folder: &Path, update: Option<&str>) -> Result<()> {
    let own = |line: Option<&Line>| matches!((line, update), (Some(Line::Update(own)), Some(update)) if own == update) || update.is_none();
    hand::gone(Who::Trail, &folder.join(TRAIL), &mut |seen: &mut Seen, _| -> std::result::Result<bool, Error> {
        Ok(seen.text(MOST)?.and_then(|data| parsed(&data)).is_some_and(|lines| own(lines.first())))
    })?;
    hand::gone(Who::Note, &folder.join(NOTE), &mut |seen: &mut Seen, _| -> std::result::Result<bool, Error> {
        Ok(seen.text(journal::BIG)?.and_then(|data| journal::whole(&data)).is_some_and(|journal| update.is_none_or(|update| journal.update == update)))
    })?;
    Ok(())
}

fn fresh(key: &str) -> Result<PathBuf> {
    let key = key.chars().filter(|sign| sign.is_ascii_alphanumeric() || *sign == '-').collect::<String>();
    Ok(crate::scratch()?.join(format!("{FRESH}{}", key.to_ascii_uppercase())))
}

fn packed(seen: &mut Seen, _: bool) -> std::result::Result<bool, Error> {
    Ok(seen.text(MOST)?.and_then(|data| String::from_utf8(data).ok()).is_some_and(|text| Files::unpack(&text).is_some()))
}

pub fn leave(key: &str, files: &Files) -> Result<()> {
    hand::store(Who::Fresh, &fresh(key)?, files.pack().as_bytes(), false, &mut packed)?;
    Ok(())
}

pub fn folder(folder: &Path) -> Result<()> {
    let stick = Stick::still(folder, None)?;
    let (mut paths, mut open) = (vec![], ["Contents", "PIONEER/USBANLZ", "PIONEER/Artwork"].map(str::to_owned).to_vec());
    while let Some(at) = open.pop() {
        for (name, inner) in stick.list(&at)? {
            if inner { &mut open } else { &mut paths }.push(format!("{at}/{name}"));
        }
    }
    let seals = each(paths.len(), &Unwatched, &|at, _| {
        let whole = || -> Result<Seal> { Ok(Seal { mark: stick.mark(&paths[at])?, sum: stick.hash(&paths[at])?.map_or(0, |hash| proof::sum(&hash)) }) };
        whole().map_err(|error| Fault::Refused(error.to_string()))
    })?;
    let mut files = Files::default();
    paths.iter().zip(seals).for_each(|(path, seal)| files.set(path, seal));
    leave(&stick.key, &files)
}

pub fn left(key: &str) -> Result<Option<String>> {
    let found = hand::read(&fresh(key)?)?.and_then(|data| String::from_utf8(data).ok());
    Ok(found.filter(|text| Files::unpack(text).is_some()))
}

pub fn taken(key: &str) -> Result<Files> {
    let found = left(key)?.and_then(|text| Files::unpack(&text)).unwrap_or_default();
    let _ = hand::gone(Who::Fresh, &fresh(key)?, &mut packed);
    Ok(found)
}

#[derive(Default)]
struct Slot {
    from: Option<Source>,
    seal: Option<Seal>,
}

fn begins(there: &mut dyn Read, source: &Source) -> Result<bool> {
    let mut from = match source.sums.is_empty() {
        true => {
            let Ok(mut from) = File::open(&source.file) else { return Ok(false) };
            from.seek(SeekFrom::Start(source.at))?;
            Some(from.take(source.size.unwrap_or(u64::MAX)))
        }
        false => None,
    };
    let mut sums = source.sums.as_bytes().chunks(WIDE);
    let (mut block, mut own) = (Vec::with_capacity(BLOCK), Vec::with_capacity(BLOCK));
    loop {
        block.clear();
        own.clear();
        if there.take(BLOCK as u64).read_to_end(&mut block)? == 0 {
            return Ok(true);
        }
        let mut parts = block.chunks(PART);
        let same = if let Some(from) = &mut from {
            from.take(block.len() as u64).read_to_end(&mut own)?;
            own.len() == block.len() && (own == block || parts.zip(own.chunks(PART)).all(|(part, own)| part == own || bare(part)))
        } else {
            parts.all(|part| sums.next().is_some_and(|own| own == sum(part).as_bytes() || bare(part)))
        };
        if !same {
            return Ok(false);
        }
    }
}

fn bare(part: &[u8]) -> bool {
    part.iter().all(|byte| *byte == 0)
}

pub struct Proofs<'a> {
    folder: &'a Path,
    journal: Option<&'a Journal>,
    slots: HashMap<String, Slot>,
    spent: Cell<Duration>,
}

impl<'a> Proofs<'a> {
    pub fn of(folder: &'a Path, journal: &'a Journal) -> Self {
        let mut slots = HashMap::<String, Slot>::new();
        for line in lines(folder, &journal.update) {
            match line {
                Line::Begun(slot, from) => slots.entry(slot).or_default().from = Some(from),
                Line::Done(slot, seal) => slots.entry(slot).or_default().seal = Some(seal),
                Line::Taken(slot) => { slots.remove(&slot); }
                _ => {}
            }
        }
        Self { folder, journal: Some(journal), slots, spent: Cell::default() }
    }

    pub fn none(folder: &'a Path) -> Self {
        Self { folder, journal: None, slots: HashMap::new(), spent: Cell::default() }
    }

    fn whole(&self, seen: &mut Seen, sum: u128) -> Result<bool> {
        let start = Instant::now();
        let same = proof::read(seen)? == sum;
        self.spent.set(self.spent.get() + start.elapsed());
        Ok(same)
    }

    pub fn slot(&self, path: &str, seen: &mut Seen) -> Result<bool> {
        let Some(journal) = self.journal else { return Ok(false) };
        if let Some(slot) = self.slots.get(path) {
            let begins = |seen: &mut Seen| -> Result<bool> {
                let Some(source) = &slot.from else { return Ok(false) };
                seen.file.rewind()?;
                begins(&mut seen.file, source)
            };
            if let Some(Seal { mark: Some(mark), sum }) = slot.seal {
                let (size, time) = (seen.look.size, seen.look.time);
                if (size, time, seen.look.born) == (mark.size, mark.time * SECOND, mark.time * SECOND) {
                    let ours = if sum == 0 { begins(seen)? } else { self.spent.get() > PATIENCE || self.whole(seen, sum)? };
                    if ours {
                        return Ok(true);
                    }
                }
            }
            if let Some(sum) = slot.seal.map(|seal| seal.sum).filter(|sum| *sum != 0) {
                return self.whole(seen, sum);
            }
            let key = grip::key(&journal.update, path);
            if seen.untouched(&key) {
                return Ok(true);
            }
            let full = |size| slot.from.as_ref().and_then(|source| source.size) == Some(size);
            let last = birth(journal.start);
            let dated = seen.signed(&key) || (seen.look.time, seen.look.born) == (last, last);
            if dated && seen.look.size > 0 && (seen.look.size % PART as u64 == 0 || full(seen.look.size)) && begins(seen)? {
                return Ok(true);
            }
        }
        match journal.moves.iter().find(|part| part.from == path) {
            Some(part) => self.whole(seen, proof::sum(&part.new)),
            None => Ok(false),
        }
    }

    pub fn made(&self, path: &str) -> bool {
        self.slots.contains_key(path)
    }

    pub fn journal(&self, seen: &mut Seen) -> Result<bool> {
        self.journal.map_or(Ok(false), |journal| journal.wrote(seen))
    }

    pub fn next(&self, seen: &mut Seen) -> Result<bool> {
        next(self.folder, seen)
    }
}
