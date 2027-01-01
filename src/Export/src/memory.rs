use crate::{
    ledger, look,
    seen::{put, sealed, unsealed, Bytes},
    Result,
};
use ::stick::hand::Who;
use std::path::Path;

const FILE: &str = "tapes.bin";
const HEAD: &[u8] = b"NUTAPE";
const VERSION: u8 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct Tape {
    pub sum: [u8; 16],
    pub place: u64,
    pub print: u64,
    pub size: u64,
    pub time: i64,
}

pub fn place(key: &str, path: &str) -> u64 {
    let hash = blake3::hash(format!("{key}/{}", look::fold(path)).as_bytes());
    hash.as_bytes()[..8].iter().fold(0, |sum, byte| sum << 8 | u64::from(*byte))
}

impl Tape {
    pub fn new(sum: &str, key: &str, path: &str, size: u64, time: i64, print: u64) -> Result<Self> {
        let sum = u128::from_str_radix(sum.get(..32).ok_or("Missing sum")?, 16)?.to_be_bytes();
        Ok(Self { sum, place: place(key, path), print, size, time })
    }
}

#[derive(Default, Debug, PartialEq)]
pub struct Memory(Vec<Tape>);

impl Memory {
    pub fn has(&self, fits: impl Fn(&Tape) -> bool) -> bool {
        self.0.iter().any(fits)
    }

    pub fn add(&mut self, tape: Tape) {
        self.0.retain(|own| own.place != tape.place || own.sum != tape.sum);
        self.0.push(tape);
    }

    fn write(&self) -> Vec<u8> {
        let mut out = HEAD.to_vec();
        out.push(VERSION);
        for tape in &self.0 {
            out.extend(tape.sum);
            out.extend(tape.place.to_be_bytes());
            out.extend(tape.print.to_be_bytes());
            put(&mut out, tape.size);
            put(&mut out, (tape.time << 1 ^ tape.time >> 63) as u64);
        }
        sealed(out)
    }

    fn parse(data: &[u8]) -> Option<Self> {
        let mut from = Bytes(unsealed(data)?.strip_prefix(HEAD)?);
        from.byte().filter(|version| *version == VERSION)?;
        let mut out = vec![];
        while !from.0.is_empty() {
            let sum = from.take(16)?.try_into().ok()?;
            let (place, print, size, time) = (from.long()?, from.long()?, from.number()?, from.number()?);
            out.push(Tape { sum, place, print, size, time: (time >> 1) as i64 ^ -((time & 1) as i64) });
        }
        Some(Self(out))
    }

    pub fn read(record: &Path) -> Result<Self> {
        let path = record.join(FILE);
        let Some(data) = ledger::data(&path)? else { return Ok(Self::default()) };
        if data.strip_prefix(HEAD).and_then(<[u8]>::first).is_some_and(|version| *version > VERSION) {
            return Err("The list of copied recordings is from a newer NU CRATE".into());
        }
        let found = Self::parse(&data);
        if found.is_none() {
            ledger::beside(&path)?;
        }
        Ok(found.unwrap_or_default())
    }

    pub fn store(&self, record: &Path) -> Result<()> {
        ledger::store(Who::Record, &record.join(FILE), &self.write(), &|data| Self::parse(data).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn copied_recordings_are_remembered_in_little_room() {
        let dir = tempfile::tempdir_in("target").unwrap();
        let mut memory = Memory::default();
        for n in 0..100_u64 {
            let sum = blake3::hash(&n.to_be_bytes()).to_hex();
            memory.add(Tape::new(&sum, "0011223344556677", &format!("PIONEER REC/REC{n}.WAV"), 2_000_000_000 + n, 1_790_000_000 - n as i64 * 1_900_000_000 / 90, n * 77).unwrap());
        }
        memory.store(dir.path()).unwrap();
        assert_eq!(Memory::read(dir.path()).unwrap(), memory);
        assert!(fs::metadata(dir.path().join(FILE)).unwrap().len() < 4_400);
        memory.add(memory.0[7].clone());
        assert_eq!(memory.0.len(), 100);
        let data = memory.write();
        assert!((0..data.len()).all(|at| Memory::parse(&data[..at]).is_none()));
        fs::write(dir.path().join(FILE), &data[..900]).unwrap();
        assert_eq!(Memory::read(dir.path()).unwrap(), Memory::default());
        assert!(dir.path().join("tapes.damaged-1.bin").exists());
        fs::write(dir.path().join(FILE), b"NUTAPE\x02").unwrap();
        assert!(Memory::read(dir.path()).is_err());
    }
}
