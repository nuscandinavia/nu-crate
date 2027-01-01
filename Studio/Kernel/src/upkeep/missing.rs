use super::files::{kind, lossless, mark, steady, stem, words, File};
use super::job::Job;
use super::scan::{Memory, Track};
use super::shape;
use super::sound::{facts, Facts, Sound};
use crate::watch::plain;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

const HEARD: f32 = 0.7;
const FAINT: f32 = 0.45;
const EXACT: f64 = 0.15;
const ROUGH: f64 = 1.01;
const TRIED: usize = 8;
const SHOWN: usize = 4;

#[derive(Serialize, Clone, Debug)]
pub struct Choice {
    pub path: String,
    pub why: String,
    pub fits: bool,
    pub sure: bool,
    pub facts: Facts,
}

#[derive(Serialize, Debug)]
pub struct Lost {
    pub id: String,
    pub options: Vec<Choice>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Name {
    Other,
    Close,
    Stem,
    Full,
}

struct Named {
    full: String,
    stem: String,
    words: String,
    said: HashSet<String>,
}

impl Named {
    fn new(track: &Track) -> Self {
        let full = plain(track.path.rsplit('/').next().unwrap_or_default());
        let mut said: HashSet<String> = words(&track.title).into_iter().collect();
        said.extend(words(track.artist.split([',', '&']).next().unwrap_or_default()));
        Self { stem: stem(&full).to_owned(), words: words(stem(&full)).join(" "), full, said }
    }

    fn near(&self, file: &File) -> Name {
        if file.name == self.full {
            Name::Full
        } else if file.stem == self.stem {
            Name::Stem
        } else if file.words == self.words || self.said.len() > 2 && self.said.iter().all(|w| file.words.split(' ').any(|x| x == w)) {
            Name::Close
        } else {
            Name::Other
        }
    }
}

struct Shelf<'a> {
    files: &'a [File],
    facts: Vec<OnceLock<Option<Facts>>>,
    names: HashMap<&'a str, Vec<usize>>,
    said: HashMap<&'a str, Vec<usize>>,
}

impl<'a> Shelf<'a> {
    fn new(files: &'a [File]) -> Self {
        let mut names: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut said: HashMap<&str, Vec<usize>> = HashMap::new();
        for (n, file) in files.iter().enumerate() {
            names.entry(&file.stem).or_default().push(n);
            for word in file.words.split(' ').collect::<HashSet<_>>() {
                said.entry(word).or_default().push(n);
            }
        }
        Self { files, facts: files.iter().map(|_| OnceLock::new()).collect(), names, said }
    }

    fn facts(&self, n: usize) -> Option<&Facts> {
        self.facts[n].get_or_init(|| facts(Path::new(&self.files[n].path))).as_ref()
    }

    fn named(&self, own: &Named) -> Vec<(Name, usize)> {
        let mut found: HashSet<usize> = self.names.get(&*own.stem).into_iter().flatten().copied().collect();
        let rare = |words: &mut dyn Iterator<Item = &str>| {
            words.map(|w| self.said.get(w).map_or(&[][..], Vec::as_slice)).min_by_key(|l| l.len()).unwrap_or(&[]).to_vec()
        };
        found.extend(rare(&mut own.words.split(' ')));
        found.extend(rare(&mut own.said.iter().map(String::as_str)));
        let mut all: Vec<_> = found.into_iter().map(|n| (own.near(&self.files[n]), n)).filter(|f| f.0 > Name::Other).collect();
        all.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        all
    }
}

fn judge(track: &Track, own: &Named, shelf: &Shelf, n: usize, memory: &Mutex<Memory>) -> Option<(Choice, f64)> {
    let file = &shelf.files[n];
    let now = shelf.facts(n)?.clone();
    let name = own.near(file);
    let away = (now.seconds - track.length()).abs();
    let long = away <= if track.shape.is_some() { EXACT } else { ROUGH };
    let size = track.size == Some(file.stamp.size);
    let same = steady(kind(&track.path), &now);
    let choice = |why: &str, fits: bool, sure: bool| {
        Some((Choice { path: file.path.clone(), why: why.to_owned(), fits, sure, facts: now.clone() }, away))
    };
    let heard = track.shape.as_ref().filter(|_| away < 1.5).map(|shape| {
        let key = format!("{:016x}:{:016x}", track.drawn, mark(&file.path, file.stamp));
        if let Some(known) = memory.lock().unwrap().heard(&key) {
            return known;
        }
        let found = Sound::read(Path::new(&file.path)).and_then(|s| shape::drawn(&s)).map_or(0., |d| shape::alike(&d, shape));
        memory.lock().unwrap().hear(key, found);
        found
    });
    let called = name >= Name::Stem;
    if track.length() <= 0. {
        return if called { choice(if size { "Same name and size" } else { "Same name" }, true, name >= Name::Full && size) } else { None };
    }
    if name >= Name::Full && size && long && heard.is_none_or(|h| h >= FAINT) {
        return choice("Same name, length and size", true, true);
    }
    match heard {
        Some(heard) if heard >= HEARD => {
            let why = if called { "Same name, length and sound" } else { "Same length and sound, other name" };
            if same { choice(why, true, long) } else { choice(&format!("{why}, other format"), true, false) }
        }
        Some(_) if called => choice("Same name, other sound", false, false),
        None if called && long && track.shape.is_none() => choice("Same name and length", true, false),
        None if called => choice("Same name, other length", false, false),
        _ => None,
    }
}

pub fn find(job: &Job, gone: &[&Track], files: &[File], memory: &Mutex<Memory>) -> Option<Vec<Lost>> {
    let shelf = Shelf::new(files);
    let first = job.each(gone, |track| {
        let own = Named::new(track);
        shelf.named(&own).into_iter().take(TRIED).filter_map(|(_, n)| judge(track, &own, &shelf, n, memory)).collect::<Vec<_>>()
    })?;
    let open: Vec<usize> = (0..gone.len()).filter(|&n| gone[n].shape.is_some() && !first[n].iter().any(|c| c.0.fits)).collect();
    let mut found = first;
    if !open.is_empty() {
        let all: Vec<usize> = (0..files.len()).collect();
        job.enter(super::scan::SEARCH, all.len() + open.len());
        job.each(&all, |&n| shelf.facts(n).is_some())?;
        let mut lengths: Vec<(f64, usize)> = all.into_iter().filter_map(|n| Some((shelf.facts(n)?.seconds, n))).collect();
        lengths.sort_by(|a, b| a.0.total_cmp(&b.0));
        let more = job.each(&open, |&at| {
            let track = gone[at];
            let own = Named::new(track);
            let from = lengths.partition_point(|l| l.0 < track.length() - EXACT);
            let mut near: Vec<_> = lengths[from..].iter().take_while(|l| l.0 <= track.length() + EXACT).collect();
            near.sort_by(|a, b| {
                let size = |n: usize| track.size == Some(files[n].stamp.size);
                size(b.1).cmp(&size(a.1)).then((a.0 - track.length()).abs().total_cmp(&(b.0 - track.length()).abs()))
            });
            let tried = near.into_iter().take(TRIED * 2).filter(|l| own.near(&files[l.1]) == Name::Other);
            tried.filter_map(|l| judge(track, &own, &shelf, l.1, memory)).collect::<Vec<_>>()
        })?;
        for (at, more) in open.into_iter().zip(more) {
            found[at].extend(more);
        }
    }
    let mut wanted: BTreeMap<String, usize> = BTreeMap::new();
    let mut lost: Vec<Lost> = gone
        .iter()
        .zip(found)
        .map(|(track, mut options)| {
            let ending = |path: &str| path.rsplit_once('.').map(|(_, end)| end.to_lowercase());
            let own = ending(&track.path);
            options.sort_by(|a, b| {
                let rank = |c: &Choice| (c.sure, c.fits, lossless(c.facts.kind), ending(&c.path) == own);
                rank(&b.0).cmp(&rank(&a.0)).then(a.1.total_cmp(&b.1)).then(a.0.path.cmp(&b.0.path))
            });
            let mut options: Vec<Choice> = options.into_iter().map(|o| o.0).take(SHOWN).collect();
            if options.iter().filter(|o| o.fits).count() > 1 {
                options.iter_mut().for_each(|o| o.sure = false);
            }
            for option in options.iter().filter(|o| o.fits) {
                *wanted.entry(option.path.clone()).or_default() += 1;
            }
            Lost { id: track.id.clone(), options }
        })
        .collect();
    for option in lost.iter_mut().flat_map(|l| &mut l.options) {
        if wanted.get(&option.path).is_some_and(|n| *n > 1) {
            option.sure = false;
        }
    }
    Some(lost)
}
