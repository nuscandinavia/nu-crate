use super::swap::Fault;
use super::{day, described, genre, long, number, text, Frame, Id3, Raw, Vorbis, GENRES};
use crate::art::synchsafe;
use crate::cover::safe;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type Fields = BTreeMap<String, String>;

pub(crate) const ORDER: [&str; 20] = [
    "title", "artist", "album", "albumartist", "genre", "date", "released", "year", "track", "disc", "comment", "bpm", "key", "label", "remixer", "composer",
    "originalartist", "lyricist", "isrc", "subtitle",
];

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Patch {
    pub from: u64,
    pub to: u64,
    pub with: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct Wants {
    pub fields: Fields,
    pub was: Fields,
    pub touched: BTreeSet<String>,
}

impl Wants {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str)
    }
    fn touch(&mut self, label: String) {
        self.touched.insert(label);
    }
    pub fn follows(&self, now: &str, held: &str) -> bool {
        let was = self.was.get("released").map_or("", String::as_str);
        now.is_empty() || [was, held].iter().any(|before| before.starts_with(now))
    }
    fn holds(&self, now: &str) -> bool {
        now.len() > 4 && self.get("released").or(self.was.get("released").map(String::as_str)).is_some_and(|day| day.starts_with(now))
    }
    fn lone(&self, name: &str, now: &str) -> Option<String> {
        if ["date", "year", "released"].iter().find(|own| self.fields.contains_key(**own)) != Some(&name) {
            return None;
        }
        let released = || self.get("released").filter(|value| !value.is_empty() && self.follows(now, "")).map(|value| cut(value, now));
        let year = || self.get("year").filter(|value| !self.holds(now) && if value.is_empty() { !now.is_empty() } else { !now.starts_with(value) })
            .map(|value| self.get("released").filter(|day| !value.is_empty() && day.starts_with(value)).map_or(value.to_owned(), |day| cut(day, now)));
        self.get("date").map(str::to_owned).or_else(released).or_else(year)
    }
}

pub(crate) fn cut(date: &str, like: &str) -> String {
    let n = if like.is_empty() { 10 } else { like.len() };
    date.get(..n).unwrap_or(date).into()
}

fn latin(text: &str) -> Option<Vec<u8>> {
    text.chars().map(|c| u8::try_from(c as u32).ok().filter(|b| !(0x80..0xa0).contains(b))).collect()
}

fn coded(v: u8, prior: Option<u8>, lead: &[u8], parts: &[&str]) -> Vec<u8> {
    let old = prior == Some(0) && parts.iter().all(|part| if v == 4 { part.is_ascii() } else { latin(part).is_some() });
    let encoding = if old { 0 } else if v == 4 { 3 } else { 1 };
    let mut out = vec![encoding];
    out.extend(lead);
    for (n, part) in parts.iter().enumerate() {
        match encoding {
            0 => out.extend(latin(part).unwrap_or_default()),
            1 => {
                out.extend([0xff, 0xfe]);
                out.extend(part.encode_utf16().flat_map(u16::to_le_bytes));
            }
            _ => out.extend(part.as_bytes()),
        }
        if n + 1 < parts.len() {
            out.extend(if encoding == 1 { &[0, 0][..] } else { &[0][..] });
        }
    }
    out
}

fn short(id: &[u8; 4]) -> [u8; 4] {
    for name in [b"TT2", b"TT3", b"TP1", b"TP2", b"TP4", b"TAL", b"TCO", b"TYE", b"TDA", b"TRK", b"TPA", b"COM", b"TBP", b"TKE", b"TPB", b"TCM", b"TOA", b"TXT", b"TRC", b"TXX"] {
        let name = [name[0], name[1], name[2], 0];
        if long(&name) == id {
            return name;
        }
    }
    *id
}

enum Slot {
    Old(usize),
    New([u8; 4], Vec<u8>),
}

struct Sheet<'a> {
    tag: &'a Id3,
    slots: Vec<Slot>,
    changed: bool,
}

pub(crate) fn frame_label(frame: &Frame, v: u8) -> String {
    let id = long(&frame.id);
    let name = String::from_utf8_lossy(id).trim_end_matches('\0').to_owned();
    let Some(body) = frame.plain(v) else { return format!("id3:{name}:sealed") };
    let about = match id {
        b"TXXX" => described(&body).map(|(about, _)| about),
        b"COMM" => comment(&body).map(|(_, about, _)| about),
        _ => None,
    };
    match about {
        Some(about) => format!("id3:{name}:{}", about.to_ascii_lowercase()),
        None => format!("id3:{name}"),
    }
}

fn comment(body: &[u8]) -> Option<([u8; 3], String, String)> {
    let (encoding, b) = body.split_first()?;
    let language = b.get(..3)?.try_into().ok()?;
    let mut rest = vec![*encoding];
    rest.extend(&b[3..]);
    let (about, words) = described(&rest)?;
    Some((language, about, words))
}

impl<'a> Sheet<'a> {
    fn new(tag: &'a Id3) -> Self {
        Sheet { tag, slots: (0..tag.frames.len()).map(Slot::Old).collect(), changed: false }
    }
    fn body(&self, at: usize) -> Option<Vec<u8>> {
        match &self.slots[at] {
            Slot::Old(n) => self.tag.frames[*n].plain(self.tag.version),
            Slot::New(_, body) => Some(body.clone()),
        }
    }
    fn id(&self, at: usize) -> [u8; 4] {
        let id = match &self.slots[at] {
            Slot::Old(n) => &self.tag.frames[*n].id,
            Slot::New(id, _) => id,
        };
        let mut out = [0; 4];
        out[..long(id).len()].copy_from_slice(long(id));
        out
    }
    fn find(&self, id: &[u8; 4]) -> Vec<usize> {
        (0..self.slots.len()).filter(|&at| &self.id(at) == id).collect()
    }
    fn text(&self, id: &[u8; 4]) -> Option<String> {
        self.find(id).first().and_then(|&at| self.body(at)).map(|b| text(&b))
    }
    fn swap(&mut self, id: &[u8; 4], at: Option<usize>, body: Vec<u8>) {
        let id = if self.tag.version == 2 { short(id) } else { *id };
        match at {
            Some(at) => self.slots[at] = Slot::New(id, body),
            None => {
                let at = self.find(b"APIC").first().copied().unwrap_or(self.slots.len());
                self.slots.insert(at, Slot::New(id, body));
            }
        }
        self.changed = true;
    }
    fn drop(&mut self, mut at: Vec<usize>) {
        at.sort_unstable();
        for at in at.into_iter().rev() {
            self.slots.remove(at);
            self.changed = true;
        }
    }
    fn words(&mut self, id: &[u8; 4], value: &str, wants: &mut Wants) -> Result<(), Fault> {
        let mut all = self.find(id);
        let label = format!("id3:{}", String::from_utf8_lossy(id));
        if all.iter().any(|&at| self.body(at).is_none()) {
            return Err(Fault::Tag);
        }
        if value.is_empty() {
            if !all.is_empty() {
                wants.touch(label);
                self.drop(all);
            }
            return Ok(());
        }
        let body = all.first().and_then(|&at| self.body(at));
        let now = body.as_deref().map(text).unwrap_or_default();
        let equal = match id {
            b"TCON" => genre(&now) == value,
            b"TBPM" => number(&now) == number(value),
            b"TRCK" | b"TPOS" => numbered(&now, value) == now,
            _ => now == value,
        };
        if equal {
            return Ok(());
        }
        let value = if matches!(id, b"TRCK" | b"TPOS") { numbered(&now, value) } else { value.to_owned() };
        let made = coded(self.tag.version, body.as_deref().and_then(|b| b.first().copied()), &[], &[&value]);
        wants.touch(label);
        if all.is_empty() {
            self.swap(id, None, made);
        } else {
            self.swap(id, Some(all.remove(0)), made);
            self.drop(all);
        }
        Ok(())
    }
    fn extra(&mut self, names: &[&str], value: &str, wants: &mut Wants) {
        let mut gone = vec![];
        for at in self.find(b"TXXX") {
            let Some(body) = self.body(at) else { continue };
            let Some((about, now)) = described(&body).filter(|(about, _)| names.contains(&about.to_ascii_lowercase().as_str())) else { continue };
            if now == value {
                continue;
            }
            wants.touch(format!("id3:TXXX:{}", about.to_ascii_lowercase()));
            if value.is_empty() {
                gone.push(at);
            } else {
                self.swap(b"TXXX", Some(at), coded(self.tag.version, body.first().copied(), &[], &[&about, value]));
            }
        }
        self.drop(gone);
    }
    fn comment(&mut self, value: &str, wants: &mut Wants) -> Result<(), Fault> {
        let (mut first, mut gone) = (None::<String>, vec![]);
        for at in self.find(b"COMM") {
            let Some(body) = self.body(at) else { return Err(Fault::Tag) };
            let Some((language, about, now)) = comment(&body) else { continue };
            let copy = about == "ID3v1 Comment";
            if !about.is_empty() && !copy {
                continue;
            }
            let label = format!("id3:COMM:{}", about.to_ascii_lowercase());
            if value.is_empty() || !copy && first.as_ref() == Some(&now) {
                wants.touch(label);
                gone.push(at);
                continue;
            }
            if !copy && first.is_some() {
                continue;
            }
            if !copy {
                first = Some(now.clone());
            }
            if now != value {
                wants.touch(label);
                self.swap(b"COMM", Some(at), coded(self.tag.version, body.first().copied(), &language, &[&about, value]));
            }
        }
        self.drop(gone);
        if first.is_none() && !value.is_empty() {
            wants.touch("id3:COMM:".into());
            self.swap(b"COMM", None, coded(self.tag.version, None, b"eng", &["", value]));
        }
        Ok(())
    }
    fn date(&self) -> String {
        if self.tag.version == 4 {
            return day(&self.text(b"TDRC").unwrap_or_default());
        }
        let (year, days) = (self.text(b"TYER").unwrap_or_default(), self.text(b"TDAT").unwrap_or_default());
        match days.as_bytes() {
            [a, b, c, d] if year.len() == 4 && days.bytes().all(|c| c.is_ascii_digit()) => format!("{year}-{}{}-{}{}", *c as char, *d as char, *a as char, *b as char),
            _ => day(&year),
        }
    }
    fn dated(&mut self, date: &str, wants: &mut Wants) -> Result<(), Fault> {
        if self.tag.version == 4 {
            return self.words(b"TDRC", date, wants);
        }
        let days = if date.len() == 10 { format!("{}{}", &date[8..10], &date[5..7]) } else { String::new() };
        self.words(b"TYER", date.get(..4).unwrap_or(""), wants)?;
        self.words(b"TDAT", &days, wants)
    }
    fn apply(&mut self, wants: &mut Wants) -> Result<(), Fault> {
        for name in ORDER {
            let Some(value) = wants.get(name).map(str::to_owned) else { continue };
            let id = match name {
                "title" => b"TIT2",
                "artist" => b"TPE1",
                "album" => b"TALB",
                "albumartist" => b"TPE2",
                "genre" => b"TCON",
                "track" => b"TRCK",
                "disc" => b"TPOS",
                "bpm" => {
                    self.extra(&["bpm", "bpm (beats per minute)"], &value, wants);
                    b"TBPM"
                }
                "key" => {
                    self.extra(&["initialkey", "initial key", "key"], &value, wants);
                    b"TKEY"
                }
                "label" => {
                    self.extra(&["label", "publisher"], &value, wants);
                    b"TPUB"
                }
                "remixer" => b"TPE4",
                "composer" => b"TCOM",
                "originalartist" => b"TOPE",
                "lyricist" => b"TEXT",
                "isrc" => {
                    self.extra(&["isrc"], &value, wants);
                    b"TSRC"
                }
                "subtitle" => b"TIT3",
                "comment" => {
                    self.comment(&value, wants)?;
                    continue;
                }
                "date" => {
                    self.dated(&value, wants)?;
                    continue;
                }
                "year" => {
                    let now = self.date();
                    if value.is_empty() || !now.starts_with(&value) {
                        if wants.holds(&now) && day(&self.text(b"TDRL").unwrap_or_default()).is_empty() {
                            if value.is_empty() || self.tag.version == 2 {
                                continue;
                            }
                            self.words(b"TDRL", &now, wants)?;
                        }
                        self.dated(&value, wants)?;
                    }
                    continue;
                }
                "released" => {
                    let (now, held) = (self.date(), day(&self.text(b"TDRL").unwrap_or_default()));
                    if self.tag.version > 2 {
                        self.words(b"TDRL", &value, wants)?;
                    }
                    if !value.is_empty() && (self.tag.version == 2 || wants.follows(&now, &held)) {
                        self.dated(&cut(&value, &now), wants)?;
                    }
                    continue;
                }
                _ => continue,
            };
            self.words(id, &value, wants)?;
        }
        Ok(())
    }
    fn frame(&self, id: &[u8; 4], flags: [u8; 2], body: &[u8], out: &mut Vec<u8>) -> Result<(), Fault> {
        let n = body.len();
        if n >= 1 << 24 && self.tag.version == 2 || n >= 1 << 28 {
            return Err(Fault::Tag);
        }
        if self.tag.version == 2 {
            out.extend(&id[..3]);
            out.extend(&(n as u32).to_be_bytes()[1..]);
        } else {
            out.extend(id);
            out.extend(if self.tag.version == 4 { safe(n) } else { (n as u32).to_be_bytes() });
            out.extend(flags);
        }
        out.extend(body);
        Ok(())
    }
}

pub(crate) struct Room {
    pub base: u64,
    pub fill: bool,
    pub grow: usize,
}

pub(crate) fn blank() -> Id3 {
    Id3 { version: 3, revision: 0, frames: vec![], spots: vec![], end: 10, rest: vec![], simple: false }
}

fn dirty(b: &[u8]) -> bool {
    b.iter().any(|&c| c != 0)
}

pub(crate) fn retag(raw: &[u8], room: Room, wants: &mut Wants) -> Result<(Vec<Patch>, u64), Fault> {
    let tag = if raw.is_empty() { blank() } else { Id3::parse(raw).ok_or(Fault::Tag)? };
    let (all, base) = (raw.len(), room.base);
    let mut sheet = Sheet::new(&tag);
    sheet.apply(wants)?;
    if !sheet.changed {
        return Ok((vec![], all as u64));
    }
    if raw.is_empty() || sheet.slots.is_empty() {
        wants.touch("id3".into());
    }
    if sheet.slots.is_empty() {
        return Ok((vec![Patch { from: base, to: base + all as u64, with: vec![] }], 0));
    }
    let fit = |used: usize, loose: bool| match used {
        _ if used <= all && loose => all,
        _ if used > all => used + room.grow,
        _ => used,
    };
    let limit = |n: usize| if n < super::TAG { Ok(safe(n)) } else { Err(Fault::Tag) };
    if !tag.simple {
        let mut out = vec![b'I', b'D', b'3', tag.version, tag.revision, 0, 0, 0, 0, 0];
        for slot in &sheet.slots {
            match slot {
                Slot::Old(n) => sheet.frame(&tag.frames[*n].id, tag.frames[*n].flags, &tag.frames[*n].body, &mut out)?,
                Slot::New(id, body) => sheet.frame(id, [0; 2], body, &mut out)?,
            }
        }
        if dirty(&tag.rest) {
            out.extend(&tag.rest);
        }
        let total = fit(out.len(), room.fill || !tag.rest.is_empty());
        out.resize(total, 0);
        out[6..10].copy_from_slice(&limit(total - 10)?);
        return Ok((vec![Patch { from: base, to: base + all as u64, with: out }], total as u64));
    }
    let (mut patches, mut from, mut fresh) = (vec![], 10, vec![]);
    let mut lay = |from: usize, to: usize, fresh: &mut Vec<u8>| {
        if from < to || !fresh.is_empty() {
            patches.push(Patch { from: base + from as u64, to: base + to as u64, with: std::mem::take(fresh) });
        }
    };
    for slot in &sheet.slots {
        match slot {
            Slot::Old(n) => {
                lay(from, tag.spots[*n], &mut fresh);
                from = tag.spots.get(n + 1).copied().unwrap_or(tag.end);
            }
            Slot::New(id, body) => sheet.frame(id, [0; 2], body, &mut fresh)?,
        }
    }
    lay(from, tag.end, &mut fresh);
    let used = (tag.end as i64 + patches.iter().map(|p| p.with.len() as i64 - (p.to - p.from) as i64).sum::<i64>()) as usize;
    let total = if dirty(&raw[tag.end..]) {
        used + all - tag.end
    } else {
        let total = fit(used, room.fill || !tag.rest.is_empty());
        let (old, new, at) = (all - tag.end, total - used, base + tag.end as u64);
        if new != old {
            patches.push(Patch { from: at, to: at + old.saturating_sub(new) as u64, with: vec![0; new.saturating_sub(old)] });
        }
        total
    };
    let held = if dirty(&raw[tag.end..]) { synchsafe(&raw[6..]).ok_or(Fault::Tag)? + used - tag.end } else { total - 10 };
    let size = limit(held)?;
    if raw[6..10] != size {
        patches.insert(0, Patch { from: base + 6, to: base + 10, with: size.to_vec() });
    }
    Ok((patches, total as u64))
}

pub(crate) fn numbered(now: &str, value: &str) -> String {
    let split = |s: &str| s.split_once('/').map_or((s.trim().to_owned(), String::new()), |(a, b)| (a.trim().to_owned(), b.trim().to_owned()));
    let ((n, of), (want, more)) = (split(now), split(value));
    let number = |s: &str| s.parse::<u32>().unwrap_or(0);
    if number(&n) == number(&want) && (more.is_empty() || number(&more) == number(&of)) {
        return now.into();
    }
    match if more.is_empty() { of } else { more } {
        of if of.is_empty() => want,
        of => format!("{want}/{of}"),
    }
}

pub(crate) fn seeded(raw: Raw, wants: &mut Wants) {
    for (name, value) in raw {
        if !value.is_empty() && !wants.fields.contains_key(&name) && ORDER.contains(&name.as_str()) {
            let value = if name == "date" { day(&value) } else { value };
            wants.fields.insert(name, value);
        }
    }
}

pub(crate) fn v1(old: &[u8], wants: &Wants) -> Vec<u8> {
    let mut out = old.to_vec();
    let mut lay = |from: usize, to: usize, value: &str| {
        let bytes: Vec<u8> = value.chars().map(|c| latin(&c.to_string()).map_or(b'?', |b| b[0])).take(to - from).collect();
        out[from..to].fill(0);
        out[from..from + bytes.len()].copy_from_slice(&bytes);
    };
    let numbered = old[125] == 0 && old[126] != 0;
    let was: Fields = super::v1(old).into_iter().collect();
    let differs = |name: &str, room: usize, value: &str| was.get(name).map_or("", String::as_str) != value.chars().take(room).collect::<String>().trim();
    for (name, from, to) in [("title", 3, 33), ("artist", 33, 63), ("album", 63, 93), ("comment", 97, if numbered { 125 } else { 127 })] {
        if let Some(value) = wants.get(name).filter(|value| differs(name, to - from, value)) {
            lay(from, to, value);
        }
    }
    let year = was.get("date").map_or("", String::as_str);
    let date = wants.get("date").or(wants.get("year")).or(wants.get("released").filter(|_| wants.follows(year, "")));
    if let Some(value) = date.and_then(|date| date.get(..4)).filter(|value| *value != year) {
        lay(93, 97, value);
    } else if wants.get("year") == Some("") && !year.is_empty() {
        lay(93, 97, "");
    }
    if let Some(value) = wants.get("genre").filter(|value| was.get("genre").map_or("", String::as_str) != *value) {
        out[127] = GENRES.split('|').position(|name| name.eq_ignore_ascii_case(value)).map_or(255, |n| n as u8);
    }
    if wants.get("track") == Some("") && numbered {
        out[126] = 0;
    }
    if let Some(n) = wants.get("track").and_then(|n| n.split('/').next()?.trim().parse::<u8>().ok()).filter(|n| *n > 0 && numbered) {
        out[126] = n;
    }
    out
}

pub(crate) fn rows(tag: Option<&Vorbis>, wants: &mut Wants) -> Option<Vec<u8>> {
    let mut all = tag.map_or(vec![], |tag| tag.rows.clone());
    let old = all.clone();
    for name in ORDER {
        let Some(value) = wants.get(name).map(str::to_owned) else { continue };
        let (names, fresh): (&[&str], &[&str]) = match name {
            "title" => (&["TITLE"], &["TITLE"]),
            "artist" => (&["ARTIST"], &["ARTIST"]),
            "album" => (&["ALBUM"], &["ALBUM"]),
            "albumartist" => (&["ALBUMARTIST", "ALBUM ARTIST"], &["ALBUMARTIST"]),
            "genre" => (&["GENRE"], &["GENRE"]),
            "track" => (&["TRACKNUMBER"], &["TRACKNUMBER"]),
            "disc" => (&["DISCNUMBER"], &["DISCNUMBER"]),
            "comment" => (&["COMMENT", "DESCRIPTION"], &["COMMENT"]),
            "bpm" => (&["BPM", "TEMPO"], &["BPM"]),
            "key" => (&["INITIALKEY", "KEY"], &["INITIALKEY"]),
            "label" => (&["ORGANIZATION", "LABEL", "PUBLISHER"], &["ORGANIZATION"]),
            "remixer" => (&["REMIXER", "MIXARTIST"], &["MIXARTIST"]),
            "composer" => (&["COMPOSER"], &["COMPOSER"]),
            "originalartist" => (&["ORIGINALARTIST", "ORIGINAL ARTIST"], &["ORIGINALARTIST"]),
            "lyricist" => (&["LYRICIST"], &["LYRICIST"]),
            "isrc" => (&["ISRC"], &["ISRC"]),
            "subtitle" => (&["SUBTITLE"], &["SUBTITLE"]),
            "date" => (&["DATE"], &["DATE"]),
            "year" | "released" => {
                let find = |name: &str| all.iter().find(|row| Vorbis::name(row) == name).map_or(String::new(), |row| Vorbis::value(row).trim().to_owned());
                let (now, held) = (day(&find("DATE")), day(&find("RELEASEDATE")));
                if name == "year" {
                    if value.is_empty() || !now.starts_with(&value) {
                        if wants.holds(&now) && held.is_empty() {
                            if value.is_empty() {
                                continue;
                            }
                            lay(&mut all, &["RELEASEDATE"], &["RELEASEDATE"], &now, wants);
                        }
                        lay(&mut all, &["DATE", "YEAR"], &["DATE"], &value, wants);
                    }
                    continue;
                }
                let main = wants.follows(&now, &held);
                if main && !value.is_empty() {
                    lay(&mut all, &["DATE"], &["DATE"], &cut(&value, &now), wants);
                }
                if !main || !held.is_empty() {
                    lay(&mut all, &["RELEASEDATE"], &["RELEASEDATE"], &value, wants);
                }
                continue;
            }
            _ => continue,
        };
        lay(&mut all, names, fresh, &value, wants);
    }
    if all == old {
        return None;
    }
    if tag.is_none() {
        wants.touch("vorbis".into());
    }
    let vendor = tag.map_or(&b"NU CRATE"[..], |tag| &tag.vendor);
    let mut out = (vendor.len() as u32).to_le_bytes().to_vec();
    out.extend(vendor);
    out.extend((all.len() as u32).to_le_bytes());
    for row in &all {
        out.extend((row.len() as u32).to_le_bytes());
        out.extend(row);
    }
    out.extend(tag.map_or(&[][..], |tag| &tag.tail));
    Some(out)
}

fn lay(all: &mut Vec<Vec<u8>>, names: &[&str], fresh: &[&str], value: &str, wants: &mut Wants) {
    let mut seen = BTreeSet::new();
    let mut joined: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for row in all.iter() {
        joined.entry(Vorbis::name(row)).or_default().push(Vorbis::value(row).trim().to_owned());
    }
    let equal = |name: &str, now: &str| match name {
        "BPM" | "TEMPO" => number(now) == number(value),
        "TRACKNUMBER" | "DISCNUMBER" => numbered(now, value) == now,
        _ => now == value,
    };
    all.retain_mut(|row| {
        let name = Vorbis::name(row);
        if !names.contains(&name.as_str()) || equal(&name, &joined[&name].join(" / ")) {
            seen.extend(names.contains(&name.as_str()).then_some(name));
            return true;
        }
        wants.touch(format!("vorbis:{name}"));
        if value.is_empty() || !seen.insert(name.clone()) {
            return false;
        }
        let value = if name == "TRACKNUMBER" || name == "DISCNUMBER" { numbered(&joined[&name][0], value) } else { value.to_owned() };
        let at = row.iter().position(|&c| c == b'=').unwrap_or(row.len());
        row.truncate(at);
        row.push(b'=');
        row.extend(value.as_bytes());
        true
    });
    if seen.is_empty() && !value.is_empty() {
        for name in fresh {
            wants.touch(format!("vorbis:{name}"));
            all.push(format!("{name}={value}").into_bytes());
        }
    }
}

pub(crate) fn listed(content: &[u8], wants: &mut Wants) -> Option<Vec<Patch>> {
    let mut items = vec![];
    let mut at = 4;
    while at + 8 <= content.len() {
        let n = u32::from_le_bytes(content[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = content.get(at + 8..at + 8 + n)?;
        items.push((<[u8; 4]>::try_from(&content[at..at + 4]).unwrap(), at, (at + 8 + n + n % 2).min(content.len()), body));
        at += 8 + n + n % 2;
    }
    if at < content.len() {
        return None;
    }
    let old = items.iter().any(|(_, _, _, body)| std::str::from_utf8(body).is_err());
    let missing = at > content.len();
    let (mut patches, mut fresh) = (vec![], if missing { vec![0] } else { vec![] });
    for name in ORDER {
        let Some(value) = wants.get(name).map(str::to_owned) else { continue };
        let ids: &[&[u8; 4]] = match name {
            "title" => &[b"INAM"],
            "artist" => &[b"IART"],
            "album" => &[b"IPRD"],
            "genre" => &[b"IGNR"],
            "comment" => &[b"ICMT"],
            "track" => &[b"ITRK", b"IPRT"],
            "label" => &[b"IPUB"],
            "composer" => &[b"IMUS"],
            "bpm" => &[b"IBPM"],
            "date" | "year" | "released" => &[b"ICRD"],
            _ => continue,
        };
        let mine: Vec<_> = items.iter().filter(|(id, ..)| ids.contains(&id)).collect();
        let now = mine.first().map_or(String::new(), |(_, _, _, body)| super::loose(body));
        let value = match name {
            "date" | "year" | "released" => {
                let held = day(&now);
                let beside = || (name == "year" && !value.is_empty() && !held.starts_with(&value) && wants.holds(&held)).then(|| value.clone());
                match wants.lone(name, &held).or_else(beside) {
                    Some(value) => value,
                    None => continue,
                }
            }
            "track" => numbered(&now, &value),
            _ => value,
        };
        if now == value || name == "bpm" && number(&now) == number(&value) {
            continue;
        }
        let made = |id: &[u8; 4]| {
            let mut body = latin(&value).filter(|_| old).unwrap_or_else(|| value.as_bytes().to_vec());
            body.push(0);
            let mut out = id.to_vec();
            out.extend((body.len() as u32).to_le_bytes());
            out.extend(&body);
            out.extend(vec![0; body.len() % 2]);
            out
        };
        for (n, (id, from, to, _)) in mine.iter().enumerate() {
            wants.touch(format!("info:{}", String::from_utf8_lossy(id)));
            patches.push(Patch { from: *from as u64, to: *to as u64, with: if n == 0 && !value.is_empty() { made(id) } else { vec![] } });
        }
        if mine.is_empty() && !value.is_empty() {
            wants.touch(format!("info:{}", String::from_utf8_lossy(ids[0])));
            fresh.extend(made(ids[0]));
        }
    }
    patches.sort_by_key(|patch| patch.from);
    if missing && patches.last().is_some_and(|patch| patch.to == content.len() as u64) {
        fresh.remove(0);
    }
    if fresh.len() > 1 {
        let at = content.len() as u64;
        patches.push(Patch { from: at, to: at, with: fresh });
    }
    Some(patches)
}

fn atom(name: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend(name);
    out.extend(body);
    out
}

fn data(kind: u32, body: &[u8]) -> Vec<u8> {
    let mut out = kind.to_be_bytes().to_vec();
    out.extend([0; 4]);
    out.extend(body);
    atom(b"data", &out)
}

pub(crate) fn item_label(name: &[u8], item: &[u8]) -> String {
    let base: String = name.iter().map(|&c| c as char).collect();
    match super::freeform(item).filter(|_| name == b"----") {
        Some(own) => format!("ilst:{base}:{own}"),
        None => format!("ilst:{base}"),
    }
}

pub(crate) fn items(b: &[u8], wants: &mut Wants) -> Option<Vec<Patch>> {
    let mut old = vec![];
    let mut at = 0u64;
    for (name, item) in super::boxes(b)? {
        old.push((name.to_vec(), super::freeform(item).filter(|_| name == b"----").unwrap_or_default(), at, at + 8 + item.len() as u64, item));
        at += 8 + item.len() as u64;
    }
    if at != b.len() as u64 {
        return None;
    }
    let words = |item: &[u8]| super::boxes(item).unwrap_or_default().into_iter().filter(|(n, _)| *n == b"data").filter_map(|(_, b)| b.get(8..))
        .map(|b| String::from_utf8_lossy(b).trim().to_owned()).collect::<Vec<_>>().join(" / ");
    let (mut patches, mut fresh) = (vec![], vec![]);
    let end = b.len() as u64;
    for name in ORDER {
        let Some(value) = wants.get(name).map(str::to_owned) else { continue };
        let (main, own, new): (&[u8], &[&str], &[&str]) = match name {
            "title" => (b"\xa9nam", &[], &[]),
            "artist" => (b"\xa9ART", &[], &[]),
            "album" => (b"\xa9alb", &[], &[]),
            "albumartist" => (b"aART", &[], &[]),
            "genre" => (b"\xa9gen", &[], &[]),
            "date" | "year" | "released" => (b"\xa9day", &[], &[]),
            "comment" => (b"\xa9cmt", &[], &[]),
            "composer" => (b"\xa9wrt", &[], &[]),
            "track" => (b"trkn", &[], &[]),
            "disc" => (b"disk", &[], &[]),
            "bpm" => (b"tmpo", &["bpm"], &[]),
            "key" => (b"", &["initialkey", "key"], &["KEY", "initialkey"]),
            "label" => (b"\xa9pub", &["label", "publisher", "organization"], &["LABEL"]),
            "remixer" => (b"", &["remixer"], &["REMIXER"]),
            "isrc" => (b"isrc", &["isrc"], &["ISRC"]),
            "lyricist" => (b"", &["lyricist"], &["LYRICIST"]),
            "originalartist" => (b"", &["original artist", "originalartist"], &["ORIGINAL ARTIST"]),
            "subtitle" => (b"", &["subtitle"], &["SUBTITLE"]),
            _ => continue,
        };
        let now = old.iter().find(|(name, ..)| name == main).map(|(_, _, _, _, item)| words(item)).unwrap_or_default();
        let value = match name {
            "date" | "year" | "released" => match wants.lone(name, &day(&now)) {
                Some(value) => value,
                None => continue,
            },
            _ => value,
        };
        let pair = |prior: Option<&[u8]>| -> Option<Vec<u8>> {
            let old = prior.and_then(|item| super::find(item, b"data")).and_then(|b| b.get(8..14)).map_or([0; 6], |b| b.try_into().unwrap());
            let (now, of) = (u16::from_be_bytes([old[2], old[3]]), u16::from_be_bytes([old[4], old[5]]));
            let mut parts = value.split('/').map(|s| s.trim().parse::<u16>().unwrap_or(0));
            let (n, more) = (parts.next().unwrap_or(0), parts.next().filter(|n| *n > 0).unwrap_or(of));
            if (n, more) == (now, of) {
                return None;
            }
            let mut out = vec![0, 0];
            out.extend(n.to_be_bytes());
            out.extend(more.to_be_bytes());
            out.extend(if main == b"trkn" { &[0, 0][..] } else { &[][..] });
            Some(data(0, &out))
        };
        let made = |prior: Option<&[u8]>| -> Option<Vec<u8>> {
            match name {
                "track" | "disc" => pair(prior),
                "bpm" => {
                    let n = number(&value).round() as u16;
                    let now = prior.and_then(|item| super::find(item, b"data")).and_then(|b| b.get(8..)).map_or(0, |b| b.iter().take(8).fold(0u64, |n, b| n << 8 | u64::from(*b)));
                    (now != u64::from(n)).then(|| data(21, &n.to_be_bytes()))
                }
                _ => (prior.map(words).as_deref() != Some(&value)).then(|| data(1, value.as_bytes())),
            }
        };
        let mut seen = false;
        for (id, own_name, from, to, item) in &old {
            let named = !own_name.is_empty() && own.contains(&own_name.as_str());
            let numeric = name == "genre" && id == b"gnre";
            if !(id == main || named || numeric) {
                continue;
            }
            let label = item_label(id, item);
            if value.is_empty() || numeric {
                wants.touch(label);
                patches.push(Patch { from: *from, to: *to, with: vec![] });
                continue;
            }
            let equal = |now: String| now == value || name == "bpm" && number(&now) == number(&value);
            let fresh = if named { (!equal(words(item))).then(|| data(1, value.as_bytes())) } else { made(Some(item)) };
            seen |= id == main || named && name != "bpm";
            let Some(fresh) = fresh else { continue };
            wants.touch(label);
            let mut body = vec![];
            if named {
                for (part, b) in super::boxes(item)?.into_iter().filter(|(part, _)| *part != b"data") {
                    body.extend(atom(part, b));
                }
            }
            body.extend(fresh);
            patches.push(Patch { from: *from, to: *to, with: atom(id, &body) });
        }
        if seen || value.is_empty() {
            continue;
        }
        if new.is_empty() {
            let Some(body) = made(None) else { continue };
            let made = atom(main, &body);
            wants.touch(item_label(main, &made[8..]));
            fresh.extend(made);
        }
        for own in new {
            let part = |name: &[u8], value: &[u8]| atom(name, &[&[0; 4][..], value].concat());
            let body = [part(b"mean", b"com.apple.iTunes"), part(b"name", own.as_bytes()), data(1, value.as_bytes())].concat();
            wants.touch(item_label(b"----", &body));
            fresh.extend(atom(b"----", &body));
        }
    }
    patches.sort_by_key(|patch| patch.from);
    if !fresh.is_empty() {
        patches.push(Patch { from: end, to: end, with: fresh });
    }
    Some(patches)
}
