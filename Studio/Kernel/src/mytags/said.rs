use super::{block, Id};
use crate::smart::fold;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Names {
    exact: HashMap<String, Vec<Id>>,
    folds: HashMap<String, Vec<Id>>,
    pub list: Vec<(Id, String)>,
}

impl Names {
    pub fn new(list: Vec<(Id, String)>) -> Self {
        let mut names = Self::default();
        for (id, name) in list.iter().filter(|(_, name)| !name.is_empty()) {
            names.exact.entry(name.clone()).or_default().push(*id);
            names.folds.entry(fold(name)).or_default().push(*id);
        }
        Self { list, ..names }
    }
    pub fn find(&self, word: &str) -> &[Id] {
        self.exact.get(word).or_else(|| self.folds.get(&fold(word))).map_or(&[], Vec::as_slice)
    }
}

#[derive(Default)]
pub struct Said {
    texts: HashMap<String, String>,
    pub tags: HashMap<String, Vec<Id>>,
    words: HashMap<String, Vec<Id>>,
    given: HashMap<String, (Id, String)>,
    pub loose: HashMap<Id, String>,
    list: Vec<(Id, String)>,
}

impl Said {
    fn read(&mut self, track: &str, names: &Names, taken: &impl Fn(Id) -> bool, real: &impl Fn(Id, &str) -> bool) {
        let words = self.texts.get(track).map(|text| block::read(text, &|word| !names.find(word).is_empty()).words).unwrap_or_default();
        let mut tags: Vec<Id> = vec![];
        for word in words {
            let mut ids = names.find(&word).to_vec();
            if ids.is_empty() {
                ids.push(self.stray(&word, names, taken));
            }
            let own = ids.iter().copied().find(|&id| ids.len() > 1 && real(id, track)).unwrap_or(ids[0]);
            if !tags.contains(&own) {
                tags.push(own);
            }
            self.words.insert(word, ids);
        }
        if tags.is_empty() {
            self.tags.remove(track);
        } else {
            self.tags.insert(track.to_owned(), tags);
        }
    }

    fn stray(&mut self, word: &str, names: &Names, taken: &impl Fn(Id) -> bool) -> Id {
        let own = fold(word);
        if let Some((id, _)) = self.given.get(&own) {
            return *id;
        }
        let mut id = own.bytes().fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
        while id <= 6 || id == Id::MAX || taken(id) || names.list.iter().any(|name| name.0 == id) || self.given.values().any(|other| other.0 == id) {
            id = id.wrapping_add(1);
        }
        self.given.insert(own, (id, word.to_owned()));
        id
    }

    pub fn hear(&mut self, tracks: Vec<(String, String)>, whole: bool, names: Names, taken: impl Fn(Id) -> bool, real: impl Fn(Id, &str) -> bool) {
        let all = whole || names.list != self.list;
        if whole {
            self.texts.clear();
        }
        let mut touched = vec![];
        for (track, text) in tracks {
            touched.push(track.clone());
            if text.contains(block::OPEN) {
                self.texts.insert(track, text);
            } else {
                self.texts.remove(&track);
            }
        }
        if all {
            self.tags.clear();
            self.words.clear();
            touched = self.texts.keys().cloned().collect();
            touched.sort();
        }
        for track in &touched {
            self.read(track, &names, &taken, &real);
        }
        self.list = names.list;
        self.count();
    }

    fn count(&mut self) {
        let used: HashSet<Id> = self.tags.values().flatten().copied().collect();
        self.loose = self.given.values().filter(|(id, _)| used.contains(id)).cloned().collect();
    }

    pub fn has(&self, track: &str, tag: Id) -> bool {
        self.tags.get(track).is_some_and(|tags| tags.contains(&tag))
    }

    pub fn forget(&mut self, tag: Id) {
        self.words.retain(|_, ids| !ids.contains(&tag));
    }

    pub fn put(&mut self, tag: Id, on: bool, tracks: &[String]) {
        for track in tracks {
            let tags = self.tags.entry(track.clone()).or_default();
            tags.retain(|own| *own != tag);
            if on {
                tags.push(tag);
            }
            if tags.is_empty() {
                self.tags.remove(track);
            }
        }
    }

    pub fn rewrite<'a>(&'a self, text: &str, tags: &[Id], names: &Names, name: impl Fn(Id) -> &'a str, on: bool, whole: bool) -> Option<String> {
        let sense = |word: &str| -> &[Id] {
            self.words.get(word).map(Vec::as_slice).unwrap_or_else(|| names.find(word))
        };
        let block = block::read(text, &|word| !sense(word).is_empty());
        let stray = |id: &Id| self.loose.contains_key(id);
        if !on && block.words.is_empty() && !tags.iter().any(stray) {
            return None;
        }
        let mut left = tags.to_vec();
        let mut kept: Vec<&str> = vec![];
        for word in &block.words {
            let ids = sense(word);
            if ids.is_empty() {
                kept.push(word);
                continue;
            }
            let own = fold(word);
            let Some(hit) = ids.iter().copied().filter(|id| left.contains(id)).min_by_key(|&id| fold(name(id)) != own) else { continue };
            let now = fold(name(hit));
            kept.push(if now == own { word } else { name(hit) });
            left.retain(|&id| id != hit && fold(name(id)) != now);
        }
        let more: Vec<&str> = left.into_iter().map(name).collect();
        let next = block::write(text, &block, &kept, &more, whole);
        let same = more.is_empty() && kept.iter().copied().eq(block.words.iter().map(String::as_str));
        (!same && next != text).then_some(next)
    }
}

pub fn keep(old: &str, new: &str, names: &Names) -> String {
    let known = |word: &str| !names.find(word).is_empty();
    let own = block::read(old, &known);
    if own.words.is_empty() || !block::read(new, &known).words.is_empty() {
        return new.to_owned();
    }
    let words: Vec<&str> = own.words.iter().map(String::as_str).collect();
    block::write(new, &block::Block::default(), &words, &[], false)
}
