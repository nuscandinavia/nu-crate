use crate::{
    bond,
    ledger::{Entry, Ledger},
    look::{self, fold, Base, Held, Trace},
    mirror,
    proof::Files,
    seen::{place, Row, Seen, SEEN},
    stick::Stick,
    Result,
};
use ::stick::{model::Cue, receipt};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::OnceLock,
};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Was<T> {
    Unknown,
    Known(T),
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Open {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating: Option<Was<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Was<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cues: Option<Was<Vec<Cue>>>,
}

impl Open {
    pub fn none(&self) -> bool {
        self == &Self::default()
    }
}

type Before<'a, T> = (Option<&'a T>, Option<&'a Was<T>>);

fn change<T: Clone>(now: &T, (left, open): Before<T>, same: &dyn Fn(&T, &T) -> bool, blank: bool) -> Option<Was<T>> {
    let was = match (open, left) {
        (Some(Was::Known(was)), _) | (None, Some(was)) => was,
        _ => return (!blank).then_some(Was::Unknown),
    };
    (!same(now, was)).then(|| Was::Known(was.clone()))
}

type Level<'a> = (Trace, Option<&'a Was<u8>>);

pub struct Past {
    pub ledger: Ledger,
    seen: HashMap<u32, Row>,
    ratings: BTreeMap<u32, (u8, u8)>,
    cues: Option<OnceLock<HashMap<u32, Vec<Cue>>>>,
    late: bool,
    stale: bool,
    files: OnceLock<Files>,
}

pub struct Entries<'a> {
    rows: HashMap<u32, &'a str>,
    paths: HashMap<String, u32>,
}

impl<'a> Entries<'a> {
    pub fn new(held: &'a Held) -> Self {
        let songs = &held.library.songs;
        Self { rows: songs.iter().map(|song| (song.id, song.path.as_str())).collect(), paths: songs.iter().map(|song| (fold(&song.path), song.id)).collect() }
    }

    pub fn find(&self, id: u32, path: &str) -> Option<u32> {
        self.rows.get(&id).filter(|there| alike(there, path)).map(|_| id).or_else(|| self.paths.get(&fold(path)).copied())
    }
}

pub fn alike(a: &str, b: &str) -> bool {
    a == b || fold(a) == fold(b)
}

fn overlaid(entry: &mut Entry, row: &Row) {
    if let Some(rating) = row.rating {
        (entry.rating, entry.open.rating) = (rating.left, None);
    }
    if let Some(color) = row.color {
        (entry.color, entry.open.color) = (color.left, None);
    }
    if let Some(cues) = &row.cues {
        entry.cues = Some(cues.left.clone());
        (entry.anlz, entry.apart, entry.open.cues) = (cues.marks.clone(), cues.apart, None);
    }
}

impl Past {
    pub fn new(mut ledger: Ledger, folder: &Path, held: &Held) -> Result<Self> {
        let files = OnceLock::new();
        if ledger.files.is_none() {
            let _ = files.set(Files::old(&ledger, held));
        }
        let receipt = held.manifest.as_ref();
        let ratings = receipt.map(bond::ratings).unwrap_or_default();
        let when = receipt.map_or("", |receipt| receipt.when.as_str());
        let late = !ratings.is_empty() && when > ledger.written.as_str();
        let (mut rows, mut stale) = (HashMap::new(), false);
        if let Some(mut seen) = Seen::read(folder, SEEN)? {
            stale = (seen.update.as_str(), seen.when.as_str()) != (ledger.update.as_str(), when);
            let news = late && when != seen.when;
            let places = held.library.songs.iter().map(|song| (place(&song.path), song.id));
            let moved = ledger.update != seen.update;
            let even = |trace: &mut Option<Trace>| *trace = trace.map(|trace| if moved { Trace::even(trace.left) } else { trace });
            let own = |(place, id)| {
                let mut row = seen.rows.remove(&place)?;
                [&mut row.rating, &mut row.color].into_iter().for_each(even);
                (!(news && ratings.contains_key(&id))).then_some((id, row))
            };
            rows = places.filter_map(own).collect();
            stale |= !seen.rows.is_empty();
            let entries = Entries::new(held);
            for entry in ledger.tracks.values_mut() {
                let Some(id) = entries.find(entry.id, &entry.audio) else { continue };
                if moved {
                    rows.remove(&id);
                } else if let Some(row) = rows.get(&id) {
                    overlaid(entry, row);
                }
            }
        }
        let cues = receipt.and_then(|receipt| receipt.state.as_ref()).is_some_and(|state| state.new.is_some());
        Ok(Self { ledger, seen: rows, ratings, cues: cues.then(OnceLock::new), late, stale, files })
    }

    pub fn files(&self) -> &Files {
        self.files.get_or_init(|| self.ledger.files.as_deref().and_then(Files::unpack).unwrap_or_default())
    }

    pub fn keep(&self, folder: &Path, held: &Held) -> Result<()> {
        if !self.stale {
            return Ok(());
        }
        let rows = held.library.songs.iter().filter_map(|song| Some((place(&song.path), self.seen.get(&song.id)?.clone())));
        Seen { update: self.ledger.update.clone(), when: when(held), rows: rows.collect(), ..Seen::default() }.store(folder, SEEN)
    }

    pub fn settle(&self, stick: &Stick, held: &mut Held, work: &Path) -> Result<()> {
        let mut base = self.ratings.iter().map(|(id, (rating, color))| (*id, [Some(Trace::even(*rating)), Some(Trace::even(*color))])).collect::<HashMap<_, _>>();
        let own = self.ledger.tracks.values().filter(|entry| !self.late(entry.id) && held.track(entry.id).is_some_and(|row| alike(&row.path, &entry.audio)));
        base.extend(own.map(|entry| (entry.id, [Some(Trace::even(entry.rating)), Some(Trace::even(entry.color))])));
        for (id, row) in &self.seen {
            let both = base.entry(*id).or_default();
            *both = [row.rating.or(both[0]), row.color.or(both[1])];
        }
        let decks = bond::decks(stick, held, work)?;
        if held.crossed {
            mirror::align(stick, held)?;
        }
        held.settle(&|id| base.get(&id).copied().unwrap_or_default(), &decks);
        Ok(())
    }

    fn late(&self, id: u32) -> bool {
        self.late && self.ratings.contains_key(&id)
    }

    pub fn rating<'a>(&'a self, id: u32, entry: Option<&'a Entry>) -> Option<Level<'a>> {
        let seen = self.seen.get(&id).and_then(|row| row.rating);
        if let Some(entry) = entry.filter(|_| !self.late(id)) {
            return Some((seen.unwrap_or(Trace::even(entry.rating)), entry.open.rating.as_ref()));
        }
        seen.or_else(|| Some(Trace::even(self.ratings.get(&id)?.0))).map(|trace| (trace, None))
    }

    pub fn color<'a>(&'a self, id: u32, entry: Option<&'a Entry>) -> Option<Level<'a>> {
        let seen = self.seen.get(&id).and_then(|row| row.color);
        if let Some(entry) = entry.filter(|_| !self.late(id)) {
            return Some((seen.unwrap_or(Trace::even(entry.color)), entry.open.color.as_ref()));
        }
        seen.or_else(|| Some(Trace::even(self.ratings.get(&id)?.1))).map(|trace| (trace, None))
    }

    fn receipt(&self, held: &Held, id: u32) -> Option<&[Cue]> {
        let cues = self.cues.as_ref().filter(|_| self.ratings.contains_key(&id))?;
        let read = || held.manifest.iter().filter_map(|receipt| receipt.state.as_ref()).flat_map(receipt::cues).collect();
        Some(cues.get_or_init(read).get(&id).map_or(&[], Vec::as_slice))
    }

    pub fn cues<'a>(&'a self, held: &Held, id: u32, entry: Option<&'a Entry>) -> Option<Base<'a>> {
        if let Some(entry) = entry.filter(|_| !self.late(id) || self.cues.is_none()) {
            return Some(Base { left: entry.cues.as_deref().unwrap_or_default(), tints: true, apart: entry.apart, marks: Some(&entry.anlz), open: entry.open.cues.as_ref() });
        }
        if let Some(cues) = self.seen.get(&id).and_then(|row| row.cues.as_ref()) {
            return Some(Base { left: &cues.left, tints: true, apart: cues.apart, marks: Some(&cues.marks), open: None });
        }
        self.receipt(held, id).map(|left| Base { left, tints: false, apart: None, marks: None, open: None })
    }
}

pub fn when(held: &Held) -> String {
    held.manifest.as_ref().map(|receipt| receipt.when.clone()).unwrap_or_default()
}

pub fn level(now: u8, known: Option<Level>) -> Option<Was<u8>> {
    let left = known.map(|(trace, _)| trace.left);
    change(&now, (left.as_ref(), known.and_then(|(_, open)| open)), &|a, b| a == b, now == 0)
}

pub fn cues(now: &[Cue], known: Option<&Base>) -> Option<Was<Vec<Cue>>> {
    let left = known.map(|base| base.left.to_vec());
    let open = known.and_then(|base| base.open);
    let tints = known.is_none_or(|base| base.tints);
    change(&now.to_vec(), (left.as_ref(), open), &|a, b| look::same(a, b, tints), now.is_empty())
}
