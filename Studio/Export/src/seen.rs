use crate::{ledger, look::{self, Trace}, stick::Mark, Result};
use ::stick::{hand::{self, Who}, model::Cue};
use std::{collections::BTreeMap, path::Path};

pub const SEEN: &str = "seen.bin";
pub const SCAN: &str = "scan.bin";
const HEAD: &[u8] = b"NUSEEN";
const VERSION: u8 = 1;
const PROOF: usize = 8;
const KINDS: [&str; 3] = ["DAT", "EXT", "2EX"];
const RATING: u8 = 1;
const RATING_APART: u8 = 2;
const COLOR: u8 = 4;
const COLOR_APART: u8 = 8;
const CUES: u8 = 16;
const CUES_APART: u8 = 32;
const CONTENT: u8 = 64;
const ENDS: u8 = 1;
const ACTIVE: u8 = 2;
const NOTED: u8 = 4;
const TINTED: u8 = 8;
const BEATS: u8 = 16;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marked {
    pub left: Vec<Cue>,
    pub marks: BTreeMap<String, Mark>,
    pub apart: Option<(u32, u32)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub content: u64,
    pub rating: Option<Trace>,
    pub color: Option<Trace>,
    pub cues: Option<Marked>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub token: String,
    pub update: String,
    pub when: String,
    pub rows: BTreeMap<u64, Row>,
}

pub fn place(path: &str) -> u64 {
    let hash = blake3::hash(look::fold(path).as_bytes());
    hash.as_bytes()[..8].iter().fold(0, |sum, byte| sum << 8 | u64::from(*byte))
}

pub fn put(out: &mut Vec<u8>, mut value: u64) {
    while value >= 128 {
        out.push(value as u8 | 128);
        value >>= 7;
    }
    out.push(value as u8);
}

fn text(out: &mut Vec<u8>, text: &str) {
    put(out, text.len() as u64);
    out.extend(text.as_bytes());
}

fn trace(out: &mut Vec<u8>, trace: Trace) {
    out.push(trace.left);
    if !trace.calm() {
        out.extend([trace.old, trace.new]);
    }
}

fn cue(out: &mut Vec<u8>, cue: &Cue) {
    let has = |on: bool, bit: u8| if on { bit } else { 0 };
    let (tinted, beats) = (cue.shade != 0 || cue.code != 0, cue.beats != 0 || cue.per != 0);
    out.extend([cue.kind, has(cue.end.is_some(), ENDS) | has(cue.active, ACTIVE) | has(!cue.note.is_empty(), NOTED) | has(tinted, TINTED) | has(beats, BEATS)]);
    put(out, cue.at.into());
    if let Some(end) = cue.end {
        put(out, end.into());
    }
    if !cue.note.is_empty() {
        text(out, &cue.note);
    }
    if tinted {
        out.extend([cue.shade, cue.code]);
    }
    if beats {
        put(out, cue.beats.into());
        put(out, cue.per.into());
    }
}

impl Marked {
    fn write(&self, out: &mut Vec<u8>) {
        out.push(KINDS.iter().enumerate().fold(0, |bits, (at, kind)| bits | u8::from(self.marks.contains_key(*kind)) << at));
        for mark in KINDS.iter().filter_map(|kind| self.marks.get(*kind)) {
            put(out, mark.size);
            put(out, (mark.time << 1 ^ mark.time >> 63) as u64);
        }
        if let Some((anlz, one)) = self.apart {
            out.extend(anlz.to_be_bytes());
            out.extend(one.to_be_bytes());
        }
        put(out, self.left.len() as u64);
        self.left.iter().for_each(|own| cue(out, own));
    }

    fn read(from: &mut Bytes, apart: bool) -> Option<Self> {
        let mut out = Self::default();
        let bits = from.byte()?;
        for (_, kind) in KINDS.iter().enumerate().filter(|(at, _)| bits >> at & 1 == 1) {
            let (size, time) = (from.number()?, from.number()?);
            out.marks.insert((*kind).to_owned(), Mark { size, time: (time >> 1) as i64 ^ -((time & 1) as i64) });
        }
        if apart {
            out.apart = Some((from.sum()?, from.sum()?));
        }
        for _ in 0..from.number()? {
            out.left.push(from.cue()?);
        }
        Some(out)
    }
}

pub struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(head)
    }

    pub fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|byte| byte[0])
    }

    pub fn number(&mut self) -> Option<u64> {
        let mut out = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            out |= u64::from(byte & 127) << shift;
            if byte < 128 {
                return Some(out);
            }
        }
        None
    }

    pub fn long(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }

    fn sum(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    fn text(&mut self) -> Option<String> {
        let len = self.number()?.try_into().ok()?;
        String::from_utf8(self.take(len)?.to_vec()).ok()
    }

    fn trace(&mut self, apart: bool) -> Option<Trace> {
        let left = self.byte()?;
        Some(if apart { Trace { old: self.byte()?, new: self.byte()?, left } } else { Trace::even(left) })
    }

    fn cue(&mut self) -> Option<Cue> {
        let (kind, bits) = (self.byte()?, self.byte()?);
        let mut out = Cue { kind, active: bits & ACTIVE != 0, at: self.number()?.try_into().ok()?, ..Cue::default() };
        if bits & ENDS != 0 {
            out.end = Some(self.number()?.try_into().ok()?);
        }
        if bits & NOTED != 0 {
            out.note = self.text()?;
        }
        if bits & TINTED != 0 {
            (out.shade, out.code) = (self.byte()?, self.byte()?);
        }
        if bits & BEATS != 0 {
            (out.beats, out.per) = (self.number()?.try_into().ok()?, self.number()?.try_into().ok()?);
        }
        Some(out)
    }
}

pub fn sealed(mut out: Vec<u8>) -> Vec<u8> {
    let proof = blake3::hash(&out);
    out.extend(&proof.as_bytes()[..PROOF]);
    out
}

pub fn unsealed(data: &[u8]) -> Option<&[u8]> {
    let (body, proof) = data.split_at_checked(data.len().checked_sub(PROOF)?)?;
    (blake3::hash(body).as_bytes()[..PROOF] == *proof).then_some(body)
}

impl Row {
    fn write(&self, out: &mut Vec<u8>) {
        let bit = |on: bool, bit: u8| if on { bit } else { 0 };
        let apart = |trace: Option<Trace>| trace.is_some_and(|trace| !trace.calm());
        out.push(bit(self.rating.is_some(), RATING) | bit(apart(self.rating), RATING_APART)
            | bit(self.color.is_some(), COLOR) | bit(apart(self.color), COLOR_APART)
            | bit(self.cues.is_some(), CUES) | bit(self.cues.as_ref().is_some_and(|cues| cues.apart.is_some()), CUES_APART)
            | bit(self.content != 0, CONTENT));
        if self.content != 0 {
            put(out, self.content);
        }
        self.rating.into_iter().chain(self.color).for_each(|own| trace(out, own));
        if let Some(cues) = &self.cues {
            cues.write(out);
        }
    }

    fn read(from: &mut Bytes) -> Option<Self> {
        let bits = from.byte()?;
        let has = |bit: u8| bits & bit != 0;
        Some(Self {
            content: if has(CONTENT) { from.number()? } else { 0 },
            rating: if has(RATING) { Some(from.trace(has(RATING_APART))?) } else { None },
            color: if has(COLOR) { Some(from.trace(has(COLOR_APART))?) } else { None },
            cues: if has(CUES) { Some(Marked::read(from, has(CUES_APART))?) } else { None },
        })
    }

    pub fn blank(&self) -> bool {
        self.rating.is_none() && self.color.is_none() && self.cues.is_none()
    }
}

impl Seen {
    pub fn write(&self) -> Vec<u8> {
        let mut out = HEAD.to_vec();
        out.push(VERSION);
        for own in [&self.token, &self.update, &self.when] {
            text(&mut out, own);
        }
        let rows = self.rows.iter().filter(|(_, row)| !row.blank());
        put(&mut out, rows.clone().count() as u64);
        for (place, row) in rows {
            out.extend(place.to_be_bytes());
            row.write(&mut out);
        }
        sealed(out)
    }

    fn parse(data: &[u8]) -> Option<Self> {
        let mut from = Bytes(unsealed(data)?.strip_prefix(HEAD)?);
        from.byte().filter(|version| *version == VERSION)?;
        let mut out = Self { token: from.text()?, update: from.text()?, when: from.text()?, rows: BTreeMap::new() };
        for _ in 0..from.number()? {
            out.rows.insert(from.long()?, Row::read(&mut from)?);
        }
        from.0.is_empty().then_some(out)
    }

    pub fn read(folder: &Path, name: &str) -> Result<Option<Self>> {
        let path = folder.join(name);
        let Some(data) = ledger::data(&path)? else { return Ok(None) };
        if data.strip_prefix(HEAD).and_then(<[u8]>::first).is_some_and(|version| *version > VERSION) {
            return Err("This USB was read by a newer NU CRATE".into());
        }
        let found = Self::parse(&data);
        if found.is_none() {
            ledger::beside(&path)?;
        }
        Ok(found)
    }

    pub fn store(&self, folder: &Path, name: &str) -> Result<()> {
        let (path, data) = (folder.join(name), self.write());
        if hand::read(&path)?.is_some_and(|there| there == data) {
            return Ok(());
        }
        ledger::store(Who::Record, &path, &data, &|data| Self::parse(data).is_some())
    }
}
