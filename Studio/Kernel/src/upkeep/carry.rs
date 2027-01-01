use super::scan::Track;
use crate::watch::plain;
use serde::Serialize;
use std::collections::BTreeMap;

const ALONE: [&str; 12] = ["color", "genre", "label", "artist", "remixer", "composer", "original", "lyricist", "key", "subtitle", "isrc", "cover"];
const OLDEST: &str = "2001";

#[derive(Default)]
pub struct Detail(BTreeMap<&'static str, String>);

impl Detail {
    pub fn new(all: impl IntoIterator<Item = (&'static str, String)>) -> Self {
        Self(all.into_iter().filter(|(_, value)| !value.trim().is_empty() && value != "0").collect())
    }

    pub fn get(&self, name: &str) -> &str {
        self.0.get(name).map_or("", String::as_str)
    }

    fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Add {
    pub name: &'static str,
    pub from: String,
    pub text: Option<String>,
}

pub fn adds(keep: &Track, others: &[&Track]) -> Vec<Add> {
    let own = &keep.detail;
    let mut all = Vec::new();
    let mut take = |name: &'static str, from: &Track| {
        if from.detail.has(name) && (name == "added" || !own.has(name)) {
            all.push(Add { name, from: from.id.clone(), text: None });
        }
    };
    for name in ALONE {
        if let Some(from) = others.iter().find(|o| o.detail.has(name)) {
            take(name, from);
        }
    }

    let fits = |o: &Track| !own.has("track") || o.detail.get("track") == own.get("track");
    let same = |o: &Track| plain(o.detail.get("album")) == plain(own.get("album"));
    let offers = |o: &Track| ["track", "disc"].iter().any(|name| o.detail.has(name) && !own.has(name));
    let named = others.iter().find(|o| !own.has("album") && o.detail.has("album"));
    let shelf = named.or_else(|| others.iter().find(|o| same(o) && fits(o) && offers(o)));
    if let Some(from) = shelf {
        take("album", from);
        if fits(from) {
            take("track", from);
            take("disc", from);
        }
    }

    let day = |t: &Track| t.detail.get("released").chars().take(4).collect::<String>();
    let release = match (own.has("released"), own.has("year")) {
        (false, false) => others.iter().find(|o| o.detail.has("released")).or_else(|| others.iter().find(|o| o.detail.has("year"))),
        (false, true) => others.iter().find(|o| day(o) == own.get("year")),
        (true, false) => others.iter().find(|o| o.detail.get("year") == day(keep)),
        (true, true) => None,
    };
    if let Some(from) = release {
        take("released", from);
        take("year", from);
    }

    let first = others.iter().filter(|o| dated(o.detail.get("added"))).min_by_key(|o| o.detail.get("added"));
    if let Some(from) = first.filter(|o| !own.has("added") || o.detail.get("added") < own.get("added")) {
        take("added", from);
    }

    let texts: Vec<&str> = others.iter().map(|o| o.comment.as_str()).collect();
    if let Some(text) = joined(&keep.comment, &texts) {
        all.push(Add { name: "comment", from: keep.id.clone(), text: Some(text) });
    }
    all
}

fn dated(text: &str) -> bool {
    text.len() == 10 && text >= OLDEST && text.bytes().enumerate().all(|(n, b)| if n == 4 || n == 7 { b == b'-' } else { b.is_ascii_digit() })
}

fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn covers(whole: &str, part: &str) -> bool {
    let (whole, part) = (flat(whole), flat(part));
    let inside = |a: Option<char>, b: Option<char>| a.zip(b).is_some_and(|(a, b)| a.is_alphanumeric() && b.is_alphanumeric());
    let found = whole.match_indices(&part).any(|(at, _)| {
        !inside(whole[..at].chars().next_back(), part.chars().next()) && !inside(part.chars().next_back(), whole[at + part.len()..].chars().next())
    });
    found
}

fn pieces(text: &str) -> Vec<String> {
    text.split(" / ").map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned).collect()
}

struct Note {
    before: Vec<String>,
    tags: Vec<String>,
    after: Vec<String>,
}

impl Note {
    fn new(text: &str) -> Self {
        let marked = text.split_once("/*").and_then(|(before, rest)| rest.split_once("*/").map(|(tags, after)| (before, tags, after)));
        let (before, tags, after) = marked.unwrap_or((text, "", ""));
        Self { before: pieces(before), tags: pieces(tags), after: pieces(after) }
    }

    fn write(&self) -> String {
        let tags = if self.tags.is_empty() { String::new() } else { format!("/* {} */", self.tags.join(" / ")) };
        let parts = [self.before.join(" / "), tags, self.after.join(" / ")];
        parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
    }

    fn take(&mut self, other: Note, behind: bool) -> bool {
        let mut grown = false;
        for tag in other.tags {
            let known = |t: &String| flat(t) == flat(&tag);
            if !self.tags.iter().chain(&self.before).chain(&self.after).any(known) {
                self.tags.push(tag);
                grown = true;
            }
        }
        for piece in other.before.into_iter().chain(other.after) {
            if self.tags.iter().any(|t| flat(t) == flat(&piece)) || self.before.iter().chain(&self.after).any(|t| covers(t, &piece)) {
                continue;
            }
            grown = true;
            let mut spare = Some(piece.clone());
            for side in [&mut self.before, &mut self.after] {
                side.retain_mut(|t| {
                    if !covers(&piece, t) {
                        return true;
                    }
                    spare.take().map(|longer| *t = longer).is_some()
                });
            }
            if let Some(piece) = spare {
                if behind { self.after.push(piece) } else { self.before.push(piece) }
            }
        }
        grown
    }
}

pub fn joined(keep: &str, others: &[&str]) -> Option<String> {
    let mut all = std::iter::once(&keep).chain(others).filter(|t| !t.trim().is_empty());
    let first = *all.next()?;
    let mut note = Note::new(first);
    let behind = !note.tags.is_empty();
    let grown = all.fold(false, |grown, text| note.take(Note::new(text), behind) | grown);
    let text = if grown { format!("{}{}", if first.starts_with(' ') { " " } else { "" }, note.write()) } else { first.to_owned() };
    (text != keep).then_some(text)
}
