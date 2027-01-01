use crate::{
    audio::picture,
    ledger::Ledger,
    look::{fold, sibling, Held},
    mirror::pictures,
    pool::Song,
    seen::{place, put, Bytes},
    stick::{digest, Mark, Stamp, Stick, GRAIN, SECOND},
    Result,
};
use ::stick::hand::Seen;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::HashMap, fs, io::Seek, path::Path};

const VERSION: u8 = 1;
const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn sum(hash: &str) -> u128 {
    hash.get(..32).and_then(|part| u128::from_str_radix(part, 16).ok()).unwrap_or(0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seal {
    pub mark: Option<Mark>,
    pub sum: u128,
}

pub fn read(seen: &mut Seen) -> Result<u128> {
    seen.file.rewind()?;
    Ok(sum(&digest(&mut seen.file, &mut |_| Ok(()))?.0))
}

impl Seal {
    pub fn dated(&self, size: u64, time: i64, start: i64) -> bool {
        time.saturating_add(GRAIN) <= start && self.mark.is_some_and(|mark| (mark.size, mark.time * SECOND) == (size, time))
    }

    pub fn proves(&self, seen: &mut Seen, last: bool, stick: &Stick) -> Result<bool> {
        let dated = self.dated(seen.look.size, seen.look.time, stick.start);
        Ok(dated && (!last || stick.quick) || self.sum != 0 && read(seen)? == self.sum)
    }
}

pub fn same(seen: &mut Seen, was: Option<Stamp>, hash: &str, start: i64) -> Result<bool> {
    let still = was.is_some_and(|was| (was.size, was.time) == (seen.look.size, seen.look.time) && !was.late(start));
    Ok(still || !hash.is_empty() && read(seen)? == sum(hash))
}

impl Serialize for Seal {
    fn serialize<S: Serializer>(&self, to: S) -> std::result::Result<S::Ok, S::Error> {
        let sum = if self.sum == 0 { String::new() } else { format!("{:032x}", self.sum) };
        (self.mark.map(|mark| (mark.size, mark.time)), sum).serialize(to)
    }
}

impl<'de> Deserialize<'de> for Seal {
    fn deserialize<D: Deserializer<'de>>(from: D) -> std::result::Result<Self, D::Error> {
        let (mark, sum) = <(Option<(u64, i64)>, String)>::deserialize(from)?;
        Ok(Self { mark: mark.map(|(size, time)| Mark { size, time }), sum: self::sum(&sum) })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Files(HashMap<u64, Seal>);

fn wrapped(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len() * 4 / 3 + 4);
    for part in data.chunks(3) {
        let word = part.iter().enumerate().fold(0, |word, (at, byte)| word | u32::from(*byte) << (16 - 8 * at));
        out.extend((0..=part.len()).map(|at| char::from(SIGNS[(word >> (18 - 6 * at) & 63) as usize])));
    }
    out
}

fn unwrapped(text: &str) -> Option<Vec<u8>> {
    let mut back = [255_u8; 256];
    SIGNS.iter().zip(0..).for_each(|(sign, value)| back[usize::from(*sign)] = value);
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for part in text.as_bytes().chunks(4) {
        let mut word = 0;
        for (at, sign) in part.iter().enumerate() {
            let value = back[usize::from(*sign)];
            if value > 63 {
                return None;
            }
            word |= u32::from(value) << (18 - 6 * at);
        }
        out.extend(&word.to_be_bytes()[1..part.len()]);
    }
    Some(out)
}

impl Files {
    pub fn get(&self, path: &str) -> Seal {
        self.0.get(&place(path)).copied().unwrap_or_default()
    }

    pub fn set(&mut self, path: &str, seal: Seal) {
        self.0.insert(place(path), seal);
    }

    pub fn pack(&self) -> String {
        let mut rows = self.0.iter().collect::<Vec<_>>();
        rows.sort_unstable_by_key(|(place, _)| **place);
        let mut out = vec![VERSION];
        for (place, seal) in rows {
            out.extend(place.to_be_bytes());
            out.extend(seal.sum.to_be_bytes());
            let (size, time) = seal.mark.map_or((0, 0), |mark| (mark.size + 1, mark.time.max(0) as u64));
            put(&mut out, size);
            put(&mut out, time);
        }
        wrapped(&out)
    }

    pub fn unpack(text: &str) -> Option<Self> {
        let data = unwrapped(text)?;
        let mut from = Bytes(&data);
        let mut out = Self::default();
        if from.byte()? != VERSION {
            return None;
        }
        while !from.0.is_empty() {
            let place = from.long()?;
            let sum = u128::from(from.long()?) << 64 | u128::from(from.long()?);
            let (size, time) = (from.number()?, from.number()?);
            let mark = size.checked_sub(1).map(|size| Mark { size, time: time as i64 });
            out.0.insert(place, Seal { mark, sum });
        }
        Some(out)
    }

    pub fn old(ledger: &Ledger, held: &Held) -> Self {
        let mut out = Self::default();
        for entry in ledger.tracks.values() {
            let Some(row) = held.track(entry.id).filter(|row| fold(&row.path) == fold(&entry.audio)) else { continue };
            if entry.sound.is_some() {
                out.set(&row.path, Seal { mark: entry.sound, sum: 0 });
            }
            for (ext, mark) in &entry.anlz {
                out.set(&sibling(&row.analysis, ext), Seal { mark: Some(*mark), sum: 0 });
            }
            for path in pictures(held.cover(row)).iter().filter(|path| path.ends_with("_m.jpg")) {
                out.set(path, Seal { mark: None, sum: sum(&entry.facts.cover) });
            }
        }
        out
    }

    pub fn learn(&mut self, ledger: &Ledger, held: &Held, songs: &[Song]) {
        let hashed = |image: &Path, medium: bool| fs::read(picture(image, medium)).map(|data| blake3::hash(&data).to_hex().to_string()).ok();
        for song in songs {
            let Some(entry) = ledger.tracks.get(&song.id.to_string()).filter(|entry| !entry.facts.cover.is_empty()) else { continue };
            let small = held.track(entry.id).into_iter().flat_map(|row| pictures(held.cover(row))).filter(|path| !path.ends_with("_m.jpg"));
            let small = small.filter(|path| self.get(path).sum == 0).collect::<Vec<_>>();
            let Some(image) = song.track.cover().filter(|_| !small.is_empty()) else { continue };
            if hashed(&image, true).as_ref() != Some(&entry.facts.cover) {
                continue;
            }
            let sum = hashed(&image, false).map_or(0, |hash| sum(&hash));
            small.iter().for_each(|path| self.set(path, Seal { mark: None, sum }));
        }
    }

    pub fn left<'a>(&self, used: impl Iterator<Item = &'a String>, wrote: &HashMap<String, Seal>) -> Self {
        let mut out = Self::default();
        for path in used {
            if let Some(seal) = wrote.get(path).copied().or_else(|| self.0.get(&place(path)).copied()) {
                out.set(path, seal);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packed_record_reads_back() {
        for count in [0, 1, 2, 3, 50] {
            let mut files = Files::default();
            for n in 0..count {
                let mark = (n % 5 != 0).then_some(Mark { size: n * n * 977, time: 1_700_000_000 + n as i64 * 2 });
                files.set(&format!("Contents/{n}"), Seal { mark, sum: u128::from(n) << 90 | u128::from(n) });
            }
            let text = files.pack();
            assert_eq!(Files::unpack(&text), Some(files.clone()));
            assert_eq!(files.pack(), text);
            if count > 1 {
                assert_eq!(Files::unpack(&text[..text.len() - 6]), None);
                assert_eq!(Files::unpack(&text.replacen('A', "%", 1)), None);
            }
        }
    }

    #[test]
    fn a_digest_is_the_first_half_of_the_hash() {
        let hash = blake3::hash(b"song").to_hex().to_string();
        assert_eq!(format!("{:032x}", sum(&hash)), hash[..32]);
        assert_eq!((sum(""), sum("xyz")), (0, 0));
    }
}
