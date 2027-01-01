use crate::{
    bond,
    finger::{self, Print},
    known::Past,
    ledger::Entry,
    look::{fold, sibling, Held},
    proof::{self, Files},
    stick::{clean, Stamp, Stick},
    Result,
};
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    path::PathBuf,
    sync::Mutex,
};
use ::stick::{files::Fnv, model::Song, receipt};

pub struct Owned<'a> {
    stick: &'a Stick,
    files: &'a Files,
    prints: HashMap<String, &'a Print>,
    sums: HashMap<String, u64>,
    seen: Mutex<BTreeMap<String, Kind>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Known {
    pub stamp: Stamp,
    pub sum: u128,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Ours(Known),
    Other,
    Gone,
}

fn sums(held: &Held) -> HashMap<String, u64> {
    let mut out = HashMap::new();
    for song in held.manifest.iter().flat_map(|receipt| &receipt.songs) {
        let Some(row) = held.track(song.id).filter(|row| fold(&row.path) == fold(&song.path)) else { continue };
        if song.sum != 0 && !song.theirs {
            out.insert(fold(&row.path), song.sum);
        }
        if !row.analysis.is_empty() {
            out.extend(song.sums.iter().map(|(ext, sum)| (fold(&sibling(&row.analysis, ext)), *sum)));
        }
    }
    out
}

impl<'a> Owned<'a> {
    pub fn new(stick: &'a Stick, held: &'a Held, past: &'a Past) -> Self {
        let own = past.ledger.tracks.values().filter(|entry| !older(entry) && entry.print != Print::default());
        Self {
            stick,
            files: past.files(),
            prints: own.map(|entry| (fold(&entry.audio), entry.wrote.as_ref().unwrap_or(&entry.print))).collect(),
            sums: sums(held),
            seen: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn file(&self, path: &str) -> Result<Kind> {
        let key = fold(path);
        if let Some(known) = self.seen.lock().map_err(|_| "Could not read every song")?.get(&key) {
            return Ok(*known);
        }
        let kind = self.look(clean(path)?, &key)?;
        self.seen.lock().map_err(|_| "Could not read every song")?.insert(key, kind);
        Ok(kind)
    }

    pub fn sure(&self, path: &str) -> Result<Kind> {
        let (kind, key) = (self.file(path)?, fold(path));
        let (Kind::Ours(known), Some(receipt)) = (kind, self.sums.get(&key)) else { return Ok(kind) };
        if known.sum != 0 || !key.starts_with("contents/") {
            return Ok(kind);
        }
        let (sum, own) = self.read(clean(path)?)?;
        let kind = if own == *receipt { Kind::Ours(Known { sum, ..known }) } else { Kind::Other };
        self.seen.lock().map_err(|_| "Could not read every song")?.insert(key, kind);
        Ok(kind)
    }

    pub fn ours(&self, path: &str) -> Result<bool> {
        Ok(matches!(self.file(path)?, Kind::Ours(_)))
    }

    pub fn whole(&self, path: &str) -> Result<Option<bool>> {
        let known = self.files.get(path).sum != 0 || self.sums.contains_key(&fold(path));
        known.then(|| self.ours(path)).transpose()
    }

    pub fn looked(&self) -> BTreeMap<String, Known> {
        let seen = self.seen.lock().unwrap_or_else(|held| held.into_inner());
        seen.iter().filter_map(|(path, kind)| match kind { Kind::Ours(known) => Some((path.clone(), *known)), _ => None }).collect()
    }

    fn look(&self, path: &str, key: &str) -> Result<Kind> {
        let Some(stamp) = self.stick.stamp(path)? else {
            return Ok(if self.stick.holds(path)? { Kind::Other } else { Kind::Gone });
        };
        let seal = self.files.get(path);
        if seal.mark == Some(stamp.mark()) && !stamp.late(self.stick.start) && self.sampled(path, key)? {
            return Ok(Kind::Ours(Known { stamp, sum: seal.sum }));
        }
        let receipt = self.sums.get(key).copied();
        if seal.sum == 0 && receipt.is_none() {
            return Ok(Kind::Other);
        }
        let (sum, own) = self.read(path)?;
        let same = seal.sum != 0 && seal.sum == sum || receipt == Some(own);
        Ok(if same && self.stick.stamp(path)? == Some(stamp) { Kind::Ours(Known { stamp, sum }) } else { Kind::Other })
    }

    fn sampled(&self, path: &str, key: &str) -> Result<bool> {
        let Some(print) = self.prints.get(key) else { return Ok(true) };
        Ok(self.stick.open_file(path)?.map(|mut file| finger::print(&mut file)).transpose()?.is_some_and(|there| finger::alike(print, &there)))
    }

    fn read(&self, path: &str) -> Result<(u128, u64)> {
        let Some(file) = self.stick.open_file(path)? else { return Ok((0, 0)) };
        let mut both = Both { file, sum: Fnv::default() };
        let hash = crate::stick::digest(&mut both, &mut |_| crate::progress::check())?.0;
        Ok((proof::sum(&hash), both.sum.value()))
    }
}

struct Both {
    file: File,
    sum: Fnv,
}

impl std::io::Read for Both {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let count = self.file.read(into)?;
        self.sum.add(&into[..count]);
        Ok(count)
    }
}

fn older(entry: &Entry) -> bool {
    entry.wrote.is_none() && entry.sound.is_some_and(|mark| mark.size != entry.print.size)
}

pub fn made_again(stick: &Stick, held: &Held, row: &Song, source: &mut File, turned: &dyn Fn() -> Result<PathBuf>) -> Result<bool> {
    let known = held.manifest.iter().flat_map(|receipt| &receipt.songs).find(|song: &&receipt::Entry| song.id == row.id && song.first != 0 && song.sum != 0);
    let open = || -> Result<File> { Ok(stick.open_file(&row.path)?.ok_or("A song on the USB is missing")?) };
    if let Some(known) = known {
        if bond::hashed(source)? == known.first && bond::hashed(&mut open()?)? == known.sum {
            return Ok(true);
        }
    }
    finger::same(&mut File::open(turned()?)?, &mut open()?)
}
