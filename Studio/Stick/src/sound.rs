use crate::model::{Fault, Result};
use coded::Coded;
use plain::{Cell, Head, Plain, Plan};
use start::Trim;
use std::{fs::File, path::Path};

mod coded;
mod plain;
mod start;
mod turn;

pub use turn::{turn, Aim};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mp3,
    Aac,
    Alac,
    Flac,
    Wav,
    Aiff,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub kind: Kind,
    pub rate: u32,
    pub channels: usize,
    pub bits: Option<u32>,
    pub depth: u32,
    pub frames: Option<u64>,
    pub plays: bool,
}

enum From {
    Plain(Plan, Plain, Kind),
    Coded(Box<Coded>),
}

fn open(path: &Path, whole: bool) -> Result<From> {
    let io = |error| Fault::Source(path.into(), error);
    let file = File::open(path).map_err(io)?;
    match plain::head(&file).map_err(io)? {
        Head::Known(plan, kind) => Ok(From::Plain(plan, Plain::new(file, plan), kind)),
        Head::Wrong(why) => Err(Fault::Sound(why.into())),
        Head::Other => Coded::open(file, path, whole).map(|coded| From::Coded(Box::new(coded))),
    }
}

fn facts(from: &From, path: &Path) -> Facts {
    let end = path.extension().map(|end| end.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match from {
        From::Plain(plan, _, kind) => {
            let whole = matches!(plan.cell, Cell::Whole16 | Cell::Whole24) && plan.channels <= 2;
            let plays = match kind {
                Kind::Wav => end == "wav",
                _ => matches!(end.as_str(), "aif" | "aiff") && plan.big && !plan.named && matches!(plan.rate, 44_100 | 48_000),
            };
            Facts {
                kind: *kind,
                rate: plan.rate,
                channels: plan.channels,
                bits: Some(plan.cell.bits()),
                depth: plan.cell.bits(),
                frames: Some(plan.frames),
                plays: whole && plays,
            }
        }
        From::Coded(coded) => {
            Facts {
                kind: coded.kind,
                rate: coded.rate,
                channels: coded.channels,
                bits: coded.bits,
                depth: coded.depth,
                frames: coded.frames,
                plays: coded.kind == Kind::Mp3 && end == "mp3" && (1..=2).contains(&coded.channels),
            }
        }
    }
}

pub fn look(path: &Path) -> Result<Facts> {
    open(path, false).map(|from| facts(&from, path))
}

pub fn number(path: &Path, facts: &Facts) -> u16 {
    let end = path.extension().map(|end| end.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match end.as_str() {
        "mp3" => 1,
        "aac" => 2,
        "mp4" => 3,
        "m4a" if facts.kind == Kind::Alac => 6,
        "m4a" => 4,
        "flac" => 5,
        "wav" => 11,
        "aif" | "aiff" => 12,
        _ => 0,
    }
}

#[derive(Default)]
pub struct Block {
    sides: Vec<Vec<f32>>,
    count: usize,
}

impl Block {
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn sides(&self) -> (&[f32], &[f32]) {
        match self.sides.as_slice() {
            [] => (&[], &[]),
            [only] => (only, only),
            [left, right, ..] => (left, right),
        }
    }

    pub fn pairs(&self, out: &mut Vec<[i16; 2]>) {
        let cut = |value: f32| (value.clamp(-1.0, 1.0) * 32_768.0) as i16;
        let (left, right) = self.sides();
        out.clear();
        out.extend(left.iter().zip(right).map(|(&l, &r)| [cut(l), cut(r)]));
    }

    pub fn mono(&self, out: &mut Vec<f32>) {
        out.clear();
        match self.sides.as_slice() {
            [] => {}
            [only] => out.extend_from_slice(only),
            [left, right] => out.extend(left.iter().zip(right).map(|(l, r)| (l + r) / 2.0)),
            [first, rest @ ..] => {
                let share = self.sides.len() as f32;
                out.extend((0..first.len()).map(|n| rest.iter().fold(first[n], |sum, side| sum + side[n]) / share));
            }
        }
    }

    fn reset(&mut self, channels: usize) {
        self.sides.resize(channels, Vec::new());
        self.sides.iter_mut().for_each(Vec::clear);
        self.count = 0;
    }
}

const STEP: u64 = 16_384;

pub struct Stream {
    from: From,
    rate: u32,
    channels: usize,
    trim: Trim,
    seen: u64,
}

impl Stream {
    pub fn open(path: &Path) -> Result<Self> {
        let mut from = open(path, true)?;
        let (rate, channels, trim) = match &mut from {
            From::Plain(plan, ..) => (plan.rate, plan.channels, Trim::default()),
            From::Coded(coded) => {
                let trim = coded.begin()?;
                (coded.rate, coded.channels, trim)
            }
        };
        Ok(Self { from, rate, channels, trim, seen: 0 })
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn damaged(&self) -> bool {
        match &self.from {
            From::Plain(plan, ..) => self.seen < plan.frames,
            From::Coded(coded) => {
                coded.damaged > 0
                    || coded.exact.is_some_and(|frames| frames != self.seen)
                    || coded.approximate.is_some_and(|frames| frames.abs_diff(self.seen) > 4096)
            }
        }
    }

    pub fn next(&mut self, block: &mut Block) -> Result<bool> {
        block.reset(self.channels);
        if self.trim.lead > 0 {
            let count = self.trim.lead.min(STEP);
            block.sides.iter_mut().for_each(|side| side.resize(count as usize, 0.0));
            self.trim.lead -= count;
            block.count = count as usize;
            return Ok(true);
        }
        loop {
            let mut count = match &mut self.from {
                From::Plain(_, plain, _) => plain.next(&mut block.sides)?,
                From::Coded(coded) => coded.next(&mut block.sides)?,
            };
            if count == 0 {
                return Ok(false);
            }
            self.seen += count as u64;
            if self.trim.skip > 0 {
                let off = self.trim.skip.min(count as u64) as usize;
                self.trim.skip -= off as u64;
                count -= off;
                block.sides.iter_mut().for_each(|side| drop(side.drain(..off)));
            }
            if let Some(left) = &mut self.trim.length {
                count = count.min(usize::try_from(*left).unwrap_or(usize::MAX));
                *left -= count as u64;
                block.sides.iter_mut().for_each(|side| side.truncate(count));
            }
            if count > 0 {
                block.count = count;
                return Ok(true);
            }
        }
    }
}

#[cfg(test)]
mod tests;
